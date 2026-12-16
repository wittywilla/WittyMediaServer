// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How the gate reaches a stream: a client that holds a stream from the internet to the internet,
//! checking each connection as it is made, so a name that changes what it points at can't get around it.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use base64::Engine as _;
use bytes::Bytes;
use http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use http_body_util::{BodyExt, Empty, combinators::UnsyncBoxBody};
use hyper_util::client::legacy::{
    Client,
    connect::{Connected, Connection},
};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use percent_encoding::percent_decode_str;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use url::Url;

use crate::addr::{MachineNets, Reach, SystemNets};

/// A boxed future.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A response's body, streamed.
pub type Body = UnsyncBoxBody<Bytes, io::Error>;

/// Something went wrong reaching a stream's server. The message never holds an address, which can
/// hold a login.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{0}")]
pub struct UpstreamError(String);

impl UpstreamError {
    /// An error with this message, which has to leave addresses out.
    pub fn new(message: impl Into<String>) -> UpstreamError {
        UpstreamError(message.into())
    }
}

/// What the gate asks a stream's server for: always a GET.
#[derive(Debug, Clone)]
pub struct UpstreamRequest {
    /// The address, which may hold a login.
    pub url: Url,
    /// The headers to send.
    pub headers: HeaderMap,
}

/// What a stream's server answered, after any redirects.
pub struct UpstreamResponse {
    /// The status.
    pub status: StatusCode,
    /// The headers.
    pub headers: HeaderMap,
    /// The address the answer came from: where relative addresses in it are resolved from.
    pub url: Url,
    /// The body, not yet read.
    pub body: Body,
}

/// A way to reach a stream's server.
pub trait Upstream: Send + Sync {
    /// Asks for `request.url`, following redirects.
    fn get(&self, request: UpstreamRequest) -> BoxFuture<'_, Result<UpstreamResponse, UpstreamError>>;
}

/// Redirects followed before giving up.
const MAX_REDIRECTS: usize = 7;
const DIAL_TIMEOUT: Duration = Duration::from_secs(15);
const TLS_TIMEOUT: Duration = Duration::from_secs(15);
const HEADER_TIMEOUT: Duration = Duration::from_secs(30);
const IDLE_TIMEOUT: Duration = Duration::from_secs(90);
const IDLE_PER_HOST: usize = 4;

/// The real client. [`Reach::Internet`] refuses every connection that isn't to the public internet,
/// checking the address a name resolved to as the connection is made; [`Reach::Home`] goes anywhere
/// but the addresses a cloud host answers questions about itself on.
pub struct NetClient {
    client: Client<Connector, Empty<Bytes>>,
    reach: Reach,
}

impl NetClient {
    /// A client with this reach, that looks at this machine's own cards for the networks it must
    /// not lead back to.
    pub fn new(reach: Reach) -> NetClient {
        NetClient::with_nets(reach, Arc::new(SystemNets::default()))
    }

    /// A client that gets this machine's networks from `nets`.
    pub fn with_nets(reach: Reach, nets: Arc<dyn MachineNets>) -> NetClient {
        let connector = Connector { reach, nets, tls: tls_connector() };
        let client = Client::builder(TokioExecutor::new())
            .pool_timer(TokioTimer::new())
            .pool_idle_timeout(IDLE_TIMEOUT)
            .pool_max_idle_per_host(IDLE_PER_HOST)
            .build(connector);
        NetClient { client, reach }
    }

    /// Which side of the network edge this client keeps its stream on.
    pub fn reach(&self) -> Reach {
        self.reach
    }

    async fn fetch(&self, request: UpstreamRequest) -> Result<UpstreamResponse, UpstreamError> {
        let UpstreamRequest { mut url, mut headers } = request;
        let mut redirects = 0;
        loop {
            let uri = bare_uri(&url)?;
            let mut req = http::Request::get(uri)
                .body(Empty::<Bytes>::new())
                .map_err(|_| UpstreamError::new("that isn't an address"))?;
            *req.headers_mut() = headers.clone();
            if !req.headers().contains_key(header::AUTHORIZATION)
                && let Some(auth) = basic_auth(&url)
            {
                req.headers_mut().insert(header::AUTHORIZATION, auth);
            }
            let res = tokio::time::timeout(HEADER_TIMEOUT, self.client.request(req))
                .await
                .map_err(|_| UpstreamError::new("the stream's server took too long to answer"))?
                .map_err(|e| describe(&e))?;
            let (parts, body) = res.into_parts();
            if matches!(parts.status.as_u16(), 301 | 302 | 303 | 307 | 308)
                && let Some(location) = parts.headers.get(header::LOCATION).and_then(|v| v.to_str().ok())
            {
                let next = url.join(location).map_err(|_| UpstreamError::new("too many or unsafe redirects"))?;
                if redirects >= MAX_REDIRECTS || !matches!(next.scheme(), "http" | "https") {
                    return Err(UpstreamError::new("too many or unsafe redirects"));
                }
                redirects += 1;
                if next.host_str() != url.host_str() {
                    for h in [
                        header::AUTHORIZATION,
                        header::COOKIE,
                        header::WWW_AUTHENTICATE,
                        header::HeaderName::from_static("cookie2"),
                    ] {
                        headers.remove(h);
                    }
                }
                url = next;
                continue;
            }
            return Ok(UpstreamResponse {
                status: parts.status,
                headers: parts.headers,
                url,
                body: body.map_err(io::Error::other).boxed_unsync(),
            });
        }
    }
}

impl Upstream for NetClient {
    fn get(&self, request: UpstreamRequest) -> BoxFuture<'_, Result<UpstreamResponse, UpstreamError>> {
        Box::pin(self.fetch(request))
    }
}

/// The address as a request line wants it: no login, no fragment.
fn bare_uri(url: &Url) -> Result<Uri, UpstreamError> {
    let mut u = url.clone();
    let _ = u.set_username("");
    let _ = u.set_password(None);
    u.set_fragment(None);
    u.as_str().parse().map_err(|_| UpstreamError::new("that isn't an address"))
}

fn basic_auth(url: &Url) -> Option<HeaderValue> {
    if url.username().is_empty() && url.password().is_none() {
        return None;
    }
    let user = percent_decode_str(url.username()).decode_utf8_lossy();
    let pass = percent_decode_str(url.password().unwrap_or("")).decode_utf8_lossy();
    let mut v = HeaderValue::from_str(&format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"))
    ))
    .ok()?;
    v.set_sensitive(true);
    Some(v)
}

/// What a client error means, without the address it quotes.
fn describe(err: &hyper_util::client::legacy::Error) -> UpstreamError {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(e) = source {
        if let Some(c) = e.downcast_ref::<ConnectError>() {
            return UpstreamError::new(c.0);
        }
        source = e.source();
    }
    if err.is_connect() {
        UpstreamError::new("the stream's server could not be reached")
    } else {
        UpstreamError::new("the stream's server answered in a way that can't be read")
    }
}

#[derive(Debug, Clone, Copy, thiserror::Error)]
#[error("{0}")]
struct ConnectError(&'static str);

#[derive(Clone)]
struct Connector {
    reach: Reach,
    nets: Arc<dyn MachineNets>,
    tls: Option<TlsConnector>,
}

#[allow(deprecated)] // the ring provider has no post-quantum key exchange, which a live stream has no need of
fn tls_connector() -> Option<TlsConnector> {
    let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .ok()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Some(TlsConnector::from(Arc::new(config)))
}

impl Connector {
    async fn connect(self, uri: Uri) -> Result<TokioIo<Conn>, ConnectError> {
        let https = match uri.scheme_str() {
            Some("http") => false,
            Some("https") => true,
            _ => return Err(ConnectError("the stream's address isn't a web address")),
        };
        let host = uri.host().ok_or(ConnectError("the stream's address has no server"))?;
        let host = host.trim_start_matches('[').trim_end_matches(']').to_owned();
        let port = uri.port_u16().unwrap_or(if https { 443 } else { 80 });
        let tcp = tokio::time::timeout(DIAL_TIMEOUT, self.dial(&host, port))
            .await
            .map_err(|_| ConnectError("the stream's server took too long to answer"))??;
        if !https {
            return Ok(TokioIo::new(Conn::Plain(tcp)));
        }
        let tls = self.tls.as_ref().ok_or(ConnectError("a secure connection can't be made"))?;
        let name = rustls::pki_types::ServerName::try_from(host)
            .map_err(|_| ConnectError("the stream's address isn't a valid server name"))?;
        let stream = tokio::time::timeout(TLS_TIMEOUT, tls.connect(name, tcp))
            .await
            .map_err(|_| ConnectError("the secure connection took too long to make"))?
            .map_err(|_| ConnectError("the secure connection to the stream's server failed"))?;
        Ok(TokioIo::new(Conn::Tls(Box::new(stream))))
    }

    /// Every address the name gives is checked as it is tried, so a name that changes what it points
    /// at between a look and a connection gets nothing.
    async fn dial(&self, host: &str, port: u16) -> Result<TcpStream, ConnectError> {
        let found: Vec<_> = tokio::net::lookup_host((host, port))
            .await
            .map_err(|_| ConnectError("the stream's server could not be found"))?
            .collect();
        if found.is_empty() {
            return Err(ConnectError("the stream's server could not be found"));
        }
        let mut refused = true;
        let mut failed = None;
        for sa in found {
            if !self.reach.allows(sa.ip(), self.nets.as_ref()) {
                continue;
            }
            refused = false;
            match TcpStream::connect(sa).await {
                Ok(s) => {
                    let _ = s.set_nodelay(true);
                    return Ok(s);
                }
                Err(_) => failed = Some(ConnectError("the stream's server could not be reached")),
            }
        }
        Err(if refused {
            ConnectError("refusing to connect: not an address this stream may reach")
        } else {
            failed.unwrap_or(ConnectError("the stream's server could not be reached"))
        })
    }
}

impl tower::Service<Uri> for Connector {
    type Response = TokioIo<Conn>;
    type Error = ConnectError;
    type Future = BoxFuture<'static, Result<TokioIo<Conn>, ConnectError>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), ConnectError>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, uri: Uri) -> Self::Future {
        Box::pin(self.clone().connect(uri))
    }
}

/// A connection, with or without TLS.
enum Conn {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl Connection for Conn {
    fn connected(&self) -> Connected {
        Connected::new()
    }
}

impl AsyncRead for Conn {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Conn::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Conn::Tls(s) => Pin::new(s).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Conn {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Conn::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Conn::Tls(s) => Pin::new(s).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Conn::Plain(s) => Pin::new(s).poll_flush(cx),
            Conn::Tls(s) => Pin::new(s).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Conn::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Conn::Tls(s) => Pin::new(s).poll_shutdown(cx),
        }
    }
}
