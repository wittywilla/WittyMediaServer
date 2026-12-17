// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::{sync::Arc, time::Duration};

use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header};
use ureq::{
    Agent,
    config::Config,
    tls::{Certificate, RootCerts, TlsConfig, TlsProvider},
};

use crate::{
    body::Body,
    error::Error,
    proxy::{bypasses_proxy, proxy_from_parts},
    redirect::{Redirects, resolve},
};

/// Where requests go through a proxy.
#[derive(Clone, Debug, Default)]
pub enum ProxyMode {
    /// The usual settings: `ALL_PROXY`, `HTTPS_PROXY`, `HTTP_PROXY` (either case) and `NO_PROXY`.
    #[default]
    Environment,
    /// Never use a proxy.
    Off,
    /// This `http://` proxy, except for the hosts in the `NO_PROXY` style list.
    Fixed {
        /// The proxy's address, like `http://127.0.0.1:3128`.
        address: String,
        /// Comma separated hosts that go straight out.
        no_proxy: String,
    },
}

/// How a [`Client`] behaves.
#[derive(Clone, Debug)]
pub struct Options {
    /// Sent as `User-Agent` on every request.
    pub user_agent: String,
    /// How long connecting may take.
    pub connect_timeout: Duration,
    /// How long the other side may stay silent while an answer or body is read.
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
    pub fn read_all(self, limit: u64) -> Result<Vec<u8>, Error> {
        self.body.read_all(limit)
    }
}

/// The client. Cheap to clone; connections are shared between clones.
#[derive(Clone)]
pub struct Client {
    direct: Agent,
    proxied: Option<(Agent, Arc<ureq::Proxy>)>,
}

impl Client {
    /// Builds a client.
    pub fn new(options: Options) -> Result<Client, Error> {
        let tls = tls_config(&options);
        let make = |proxy: Option<ureq::Proxy>| {
            let config = Config::builder()
                .user_agent(options.user_agent.clone())
                .timeout_connect(Some(options.connect_timeout))
                .timeout_per_read(Some(options.read_timeout))
                .http_status_as_error(false)
                .max_redirects(0)
                .max_redirects_will_error(false)
                .proxy(proxy)
                .tls_config(tls.clone())
                .build();
            Agent::new_with_config(config)
        };
        let proxy = match &options.proxy {
            ProxyMode::Off => None,
            ProxyMode::Environment => ureq::Proxy::try_from_env(),
            ProxyMode::Fixed { address, no_proxy } => Some(proxy_from_parts(address, no_proxy)?),
        };
        let proxied = proxy.map(|p| (make(Some(p.clone())), Arc::new(p)));
        Ok(Client { direct: make(None), proxied })
    }

    /// Sends a request and returns the answer, whatever its status. Blocks until the headers are in.
    pub fn send(&self, request: Request) -> Result<Response, Error> {
        let Request { mut method, mut uri, mut headers, mut body, redirects } = request;
        let mut followed = 0u32;
        loop {
            let response = self.once(&method, &uri, &headers, &body)?;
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

    fn once(
        &self,
        method: &Method,
        uri: &Uri,
        headers: &[(HeaderName, HeaderValue)],
        body: &[u8],
    ) -> Result<Response, Error> {
        if uri.host().is_none() || !matches!(uri.scheme_str(), Some("http" | "https")) {
            return Err(Error::BadAddress(uri.to_string()));
        }
        let agent = match &self.proxied {
            Some((agent, proxy)) if !bypasses_proxy(proxy, uri) => agent,
            _ => &self.direct,
        };
        let mut builder = http::Request::builder().method(method.clone()).uri(uri.clone());
        for (name, value) in headers {
            builder = builder.header(name, value);
        }
        let request = builder.body(body.to_vec()).map_err(|e| Error::BadAddress(e.to_string()))?;
        let response = agent.run(request)?;
        let (parts, body) = response.into_parts();
        let length = body.content_length();
        Ok(Response {
            status: parts.status,
            headers: parts.headers,
            uri: uri.clone(),
            body: Body::new(body.into_reader(), length),
        })
    }
}

/// The TLS setup: the ring crypto, and the system's certificates unless the caller named its own roots.
fn tls_config(options: &Options) -> TlsConfig {
    // The ring provider has no post-quantum key exchange yet; the servers this talks to do not need one.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let roots = if options.extra_roots.is_empty() {
        RootCerts::PlatformVerifier
    } else {
        let certs: Vec<Certificate<'static>> =
            options.extra_roots.iter().map(|der| Certificate::from_der(der).to_owned()).collect();
        RootCerts::new_with_certs(&certs)
    };
    TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(provider)
        .root_certs(roots)
        .build()
}
