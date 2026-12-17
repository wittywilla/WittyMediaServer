// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::{pin::Pin, sync::Arc, time::Duration};

use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header};
use http_body_util::Full;
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};
use tokio_rustls::TlsConnector;

use crate::{
    body::Body,
    error::Error,
    proxy::{ProxyConfig, ProxyTarget, bare_host},
    redirect::{Redirects, resolve},
    tls,
};

/// Where requests go through a proxy.
#[derive(Clone, Debug, Default)]
pub enum ProxyMode {
    /// The usual settings: `ALL_PROXY`, `HTTPS_PROXY`, `HTTP_PROXY` (either case) and `NO_PROXY`.
    #[default]
    Environment,
    /// Never use a proxy.
    Off,
    /// These settings, whatever the environment says.
    Config(ProxyConfig),
}

/// How a [`Client`] behaves.
#[derive(Clone, Debug)]
pub struct Options {
    /// Sent as `User-Agent` on every request.
    pub user_agent: String,
    /// How long connecting (including the secure handshake and a proxy's answer) may take.
    pub connect_timeout: Duration,
    /// How long the other side may stay silent before its answer or between pieces of a body.
    pub read_timeout: Duration,
    /// Where requests go through a proxy.
    pub proxy: ProxyMode,
    /// Extra trusted root certificates, DER encoded. When any are given they are the only roots trusted: meant for
    /// tests against a local server, never for real use.
    pub extra_roots: Vec<Vec<u8>>,
}

impl Options {
    /// The defaults: 20 s to connect, 60 s of silence, the environment's proxy, the system's certificates.
    pub fn new(user_agent: impl Into<String>) -> Options {
        Options {
            user_agent: user_agent.into(),
            connect_timeout: Duration::from_secs(20),
            read_timeout: Duration::from_secs(60),
            proxy: ProxyMode::Environment,
            extra_roots: Vec::new(),
        }
    }
}

/// One request: a method, an address, headers and a body held in memory.
pub struct Request {
    method: Method,
    uri: Uri,
    headers: Vec<(HeaderName, HeaderValue)>,
    body: Vec<u8>,
    redirects: Option<Redirects>,
}

impl Request {
    /// A request with this method to this address.
    pub fn new(method: Method, uri: Uri) -> Request {
        Request { method, uri, headers: Vec::new(), body: Vec::new(), redirects: None }
    }

    /// A GET request.
    pub fn get(uri: Uri) -> Request {
        Request::new(Method::GET, uri)
    }

    /// A POST request with this body.
    pub fn post(uri: Uri, body: impl Into<Vec<u8>>) -> Request {
        Request::new(Method::POST, uri).body(body)
    }

    /// Adds a header. A name or value that isn't valid is left out.
    #[must_use]
    pub fn header(mut self, name: &str, value: &str) -> Request {
        if let (Ok(n), Ok(v)) = (HeaderName::from_bytes(name.as_bytes()), HeaderValue::from_str(value)) {
            self.headers.push((n, v));
        }
        self
    }

    /// Sets the body.
    #[must_use]
    pub fn body(mut self, body: impl Into<Vec<u8>>) -> Request {
        self.body = body.into();
        self
    }

    /// Follows redirects as `redirects` says. Without it a redirect is just the answer.
    #[must_use]
    pub fn follow(mut self, redirects: Redirects) -> Request {
        self.redirects = Some(redirects);
        self
    }
}

/// An answer: status and headers now, the body as a stream.
pub struct Response {
    status: StatusCode,
    headers: HeaderMap,
    uri: Uri,
    body: Body,
}

impl Response {
    /// The status code.
    pub fn status(&self) -> StatusCode {
        self.status
    }

    /// The headers.
    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    /// One header as text, when present and readable.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }

    /// The address this answer came from, after any redirects followed.
    pub fn uri(&self) -> &Uri {
        &self.uri
    }

    /// The length the other side announced for the body, when it did.
    pub fn content_length(&self) -> Option<u64> {
        self.body.content_length()
    }

    /// The body as a stream.
    pub fn into_body(self) -> Body {
        self.body
    }

    /// Reads the whole body, refusing anything larger than `limit` bytes.
    pub async fn read_all(self, limit: u64) -> Result<Vec<u8>, Error> {
        self.body.read_all(limit).await
    }
}

/// A connection of either kind.
trait Io: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}
type BoxedIo = Pin<Box<dyn Io>>;

/// The client. Cheap to clone. Each request uses a connection of its own, so nothing sits idle between requests.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

struct Inner {
    user_agent: HeaderValue,
    connect_timeout: Duration,
    read_timeout: Duration,
    proxy: ProxyConfig,
    tls: TlsConnector,
}

impl Client {
    /// Builds a client.
    pub fn new(options: Options) -> Result<Client, Error> {
        let proxy = match options.proxy {
            ProxyMode::Off => ProxyConfig::default(),
            ProxyMode::Environment => ProxyConfig::from_environment(),
            ProxyMode::Config(c) => c,
        };
        let user_agent = HeaderValue::from_str(&options.user_agent).map_err(|e| Error::BadAddress(e.to_string()))?;
        Ok(Client {
            inner: Arc::new(Inner {
                user_agent,
                connect_timeout: options.connect_timeout,
                read_timeout: options.read_timeout,
                proxy,
                tls: TlsConnector::from(tls::config(&options.extra_roots)?),
            }),
        })
    }

    /// Sends a request and returns the answer, whatever its status, once its headers are in.
    pub async fn send(&self, request: Request) -> Result<Response, Error> {
        let Request { mut method, mut uri, mut headers, mut body, redirects } = request;
        let mut followed = 0u32;
        loop {
            let response = self.once(&method, &uri, &headers, &body).await?;
            let Some(rules) = redirects.as_ref().filter(|_| response.status().is_redirection()) else {
                return Ok(response);
            };
            let Some(location) = response.header("location") else { return Ok(response) };
            let target = resolve(&uri, location).ok_or(Error::RedirectRefused)?;
            if followed >= rules.max || !(rules.allow)(&target) {
                return Err(Error::RedirectRefused);
            }
            followed += 1;
            // 303 always, and 301 and 302 for POST, turn into a GET without a body. 307 and 308 keep both.
            let status = response.status();
            if status == StatusCode::SEE_OTHER
                || (matches!(status, StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND) && method == Method::POST)
            {
                method = Method::GET;
                body = Vec::new();
            }
            // Credentials don't follow a request to another host.
            if target.authority() != uri.authority() {
                headers.retain(|(n, _)| n != header::AUTHORIZATION && n != header::COOKIE);
            }
            uri = target;
        }
    }

    async fn once(
        &self,
        method: &Method,
        uri: &Uri,
        headers: &[(HeaderName, HeaderValue)],
        body: &[u8],
    ) -> Result<Response, Error> {
        let inner = &self.inner;
        let https = match uri.scheme_str() {
            Some("https") => true,
            Some("http") => false,
            _ => return Err(Error::BadAddress(uri.to_string())),
        };
        let (Some(host), Some(authority)) = (bare_host(uri), uri.authority()) else {
            return Err(Error::BadAddress(uri.to_string()));
        };
        let port = uri.port_u16().unwrap_or(if https { 443 } else { 80 });
        let proxy = inner.proxy.proxy_for(uri);
        let io = timeout(inner.connect_timeout, self.connect(&host, port, https, proxy.as_ref()))
            .await
            .map_err(|_| Error::Timeout)??;

        // A plain request through a proxy names the whole address; every other one only the path.
        let through_plain_proxy = proxy.is_some() && !https;
        let target = if through_plain_proxy {
            uri.to_string()
        } else {
            uri.path_and_query().map_or("/", |p| p.as_str()).to_owned()
        };
        let mut builder = http::Request::builder()
            .method(method.clone())
            .uri(target)
            .header(header::HOST, authority.as_str())
            .header(header::USER_AGENT, inner.user_agent.clone())
            .header(header::CONNECTION, "close");
        if let Some(auth) = proxy.as_ref().filter(|_| through_plain_proxy).and_then(|p| p.auth.as_ref()) {
            builder = builder.header(header::PROXY_AUTHORIZATION, auth);
        }
        for (name, value) in headers {
            builder = builder.header(name, value);
        }
        let request =
            builder.body(Full::new(Bytes::copy_from_slice(body))).map_err(|e| Error::BadAddress(e.to_string()))?;

        let (mut sender, conn) =
            hyper::client::conn::http1::handshake(TokioIo::new(io)).await.map_err(|e| Error::Network(e.to_string()))?;
        let task = tokio::spawn(async move {
            let _ = conn.await;
        });
        let sent = timeout(inner.read_timeout, sender.send_request(request)).await;
        let response = match sent {
            Ok(Ok(response)) => response,
            Ok(Err(e)) => {
                task.abort();
                return Err(Error::Network(e.to_string()));
            }
            Err(_) => {
                task.abort();
                return Err(Error::Timeout);
            }
        };
        let (parts, incoming) = response.into_parts();
        let length =
            parts.headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
        Ok(Response {
            status: parts.status,
            headers: parts.headers,
            uri: uri.clone(),
            body: Body::new(incoming, length, inner.read_timeout, task),
        })
    }

    /// Opens the connection: straight, or through a proxy (CONNECT for https), with TLS on top for https.
    async fn connect(&self, host: &str, port: u16, https: bool, proxy: Option<&ProxyTarget>) -> Result<BoxedIo, Error> {
        let net = |e: std::io::Error| Error::Network(format!("{host}: {e}"));
        let mut io: BoxedIo = match proxy {
            None => Box::pin(TcpStream::connect((host, port)).await.map_err(net)?),
            Some(p) => {
                let mut tcp = TcpStream::connect((p.host.as_str(), p.port)).await.map_err(net)?;
                if https {
                    tunnel(&mut tcp, host, port, p.auth.as_deref()).await?;
                }
                Box::pin(tcp)
            }
        };
        if https {
            let name = ServerName::try_from(host.to_owned()).map_err(|_| Error::BadAddress(host.to_owned()))?;
            let secured = self.inner.tls.connect(name, io).await.map_err(|e| Error::Network(format!("{host}: {e}")))?;
            io = Box::pin(secured);
        }
        Ok(io)
    }
}

/// Asks a proxy to open a tunnel to `host:port` and waits for its yes.
async fn tunnel(tcp: &mut TcpStream, host: &str, port: u16, auth: Option<&str>) -> Result<(), Error> {
    let target = if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
    let mut ask = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
    if let Some(auth) = auth {
        ask.push_str(&format!("Proxy-Authorization: {auth}\r\n"));
    }
    ask.push_str("\r\n");
    let io = |e: std::io::Error| Error::Proxy(e.to_string());
    tcp.write_all(ask.as_bytes()).await.map_err(io)?;
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 8192 || tcp.read(&mut byte).await.map_err(io)? == 0 {
            return Err(Error::Proxy("it hung up".to_owned()));
        }
        head.push(byte[0]);
    }
    let line = String::from_utf8_lossy(&head);
    let status = line.lines().next().unwrap_or("");
    if status.split_whitespace().nth(1) == Some("200") { Ok(()) } else { Err(Error::Proxy(status.to_owned())) }
}
