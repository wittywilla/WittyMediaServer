// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The one door to the internet. Every source asks through [`Fetch`], so tests answer from recorded
//! fixtures ([`FixtureFetch`]) and the real server answers through [`crate::http::HttpFetch`].

use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;

/// A boxed future, so [`Fetch`] can be used as `dyn Fetch`.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The request methods the services need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// Read something.
    Get,
    /// Send a body (TheTVDB's login, AniList's questions).
    Post,
}

/// One request.
#[derive(Clone)]
pub struct Request {
    /// GET or POST.
    pub method: Method,
    /// The address.
    pub url: String,
    /// Headers to send.
    pub headers: Vec<(String, String)>,
    /// A body, for POST.
    pub body: Option<Vec<u8>>,
    /// How long the whole request may take.
    pub timeout: Duration,
    /// The most bytes of answer that are read; more is an error.
    pub max_bytes: usize,
    /// Whether redirects are followed (https only, a few at most). Off unless the source needs them.
    pub follow_redirects: bool,
    /// The address was typed by the owner (a custom agent), so a private address may be reached
    /// for the first hop. Anything it redirects to is the internet only.
    pub trusted_host: bool,
}

impl Request {
    /// A GET with the usual limits.
    pub fn get(url: impl Into<String>) -> Self {
        Request {
            method: Method::Get,
            url: url.into(),
            headers: vec![],
            body: None,
            timeout: Duration::from_secs(20),
            max_bytes: crate::limits::DEFAULT.max_bytes,
            follow_redirects: crate::limits::DEFAULT.follow_redirects,
            trusted_host: false,
        }
    }
    /// A POST of some JSON text.
    pub fn post_json(url: impl Into<String>, body: String) -> Self {
        let mut r = Request::get(url);
        r.method = Method::Post;
        r.body = Some(body.into_bytes());
        r.headers.push(("Content-Type".into(), "application/json".into()));
        r
    }
    /// Adds a header.
    pub fn header(mut self, k: &str, v: &str) -> Self {
        self.headers.push((k.to_string(), v.to_string()));
        self
    }
    /// Sets the time limit.
    pub fn timeout(mut self, d: Duration) -> Self {
        self.timeout = d;
        self
    }
    /// Applies a source's limits (answer size, redirects) from [`crate::limits`].
    pub fn limits(mut self, l: crate::limits::Limits) -> Self {
        self.max_bytes = l.max_bytes;
        self.follow_redirects = l.follow_redirects;
        self
    }
    /// Sets the answer size cap.
    pub fn max_bytes(mut self, n: usize) -> Self {
        self.max_bytes = n;
        self
    }
}

impl std::fmt::Debug for Request {
    /// Never shows keys: the `api_key` query value and the Authorization header are hidden.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("url", &redact_url(&self.url))
            .field("headers", &self.headers.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>())
            .finish()
    }
}

/// An address with the value of `api_key` (and similar) hidden.
pub fn redact_url(u: &str) -> String {
    let Some((head, query)) = u.split_once('?') else { return u.to_string() };
    let q: Vec<String> = query
        .split('&')
        .map(|p| match p.split_once('=') {
            Some((k, _)) if matches!(k, "api_key" | "apikey" | "key" | "token" | "pin") => format!("{k}=***"),
            _ => p.to_string(),
        })
        .collect();
    format!("{head}?{}", q.join("&"))
}

/// What came back.
#[derive(Debug, Clone)]
pub struct Response {
    /// The HTTP status.
    pub status: u16,
    /// Headers, names in lower case.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Vec<u8>,
}

impl Response {
    /// A 200 with a body.
    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        Response { status: 200, headers: vec![], body: body.into() }
    }
    /// A header's value.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// Why a request could not be made. The text never holds the address.
#[derive(Debug, Clone, thiserror::Error)]
pub enum FetchError {
    /// The address is on this machine or the local network, or not http(s), or a redirect was not allowed.
    #[error("refusing to connect: not an address on the internet")]
    Refused,
    /// The answer was bigger than allowed.
    #[error("the answer is too big")]
    TooBig,
    /// Took too long.
    #[error("timed out")]
    Timeout,
    /// Anything else on the network.
    #[error("network error: {0}")]
    Network(String),
}

/// Something that makes requests. Cheap to share: a server holds one in an `Arc`.
pub trait Fetch: Send + Sync {
    /// Makes one request and returns what came back, whatever the status.
    fn fetch(&self, req: Request) -> BoxFuture<'_, Result<Response, FetchError>>;
}

type Reply = Box<dyn Fn(&Request) -> Result<Response, FetchError> + Send + Sync>;

/// A [`Fetch`] that answers from fixtures, for tests: routes are tried in the order they were
/// added, the first whose text is inside the request address (and method, if given) answers.
/// Every request is recorded.
#[derive(Default)]
pub struct FixtureFetch {
    routes: Mutex<Vec<(Option<Method>, String, Reply)>>,
    log: Mutex<Vec<Request>>,
}

impl FixtureFetch {
    /// No routes: everything is a 404.
    pub fn new() -> Self {
        Self::default()
    }
    /// Answers requests whose address contains `part` with this JSON.
    pub fn json(self, part: &str, value: serde_json::Value) -> Self {
        let body = value.to_string();
        self.reply(None, part, move |_| Ok(Response::ok(body.clone())))
    }
    /// Answers requests whose address contains `part` with a status and a body.
    pub fn status(self, part: &str, status: u16, body: &str) -> Self {
        let body = body.to_string();
        self.reply(None, part, move |_| Ok(Response { status, headers: vec![], body: body.clone().into_bytes() }))
    }
    /// Answers requests whose address contains `part` with raw bytes (a picture, say).
    pub fn bytes(self, part: &str, body: Vec<u8>) -> Self {
        self.reply(None, part, move |_| Ok(Response::ok(body.clone())))
    }
    /// Answers with a function of the request.
    pub fn reply(
        self,
        method: Option<Method>,
        part: &str,
        f: impl Fn(&Request) -> Result<Response, FetchError> + Send + Sync + 'static,
    ) -> Self {
        if let Ok(mut r) = self.routes.lock() {
            r.push((method, part.to_string(), Box::new(f)));
        }
        self
    }
    /// Every request made so far.
    pub fn requests(&self) -> Vec<Request> {
        self.log.lock().map(|l| l.clone()).unwrap_or_default()
    }
    /// How many requests had an address containing `part`.
    pub fn count(&self, part: &str) -> usize {
        self.requests().iter().filter(|r| r.url.contains(part)).count()
    }
}

impl Fetch for FixtureFetch {
    fn fetch(&self, req: Request) -> BoxFuture<'_, Result<Response, FetchError>> {
        Box::pin(async move {
            if let Ok(mut l) = self.log.lock() {
                l.push(req.clone());
            }
            let routes = self.routes.lock().map_err(|_| FetchError::Network("fixture poisoned".into()))?;
            for (m, part, f) in routes.iter() {
                if req.url.contains(part.as_str()) && m.is_none_or(|m| m == req.method) {
                    return f(&req);
                }
            }
            Ok(Response { status: 404, headers: vec![], body: b"{}".to_vec() })
        })
    }
}
