// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the generated router stands on.

use std::{
    collections::BTreeMap,
    convert::Infallible,
    future::Future,
    pin::Pin,
    str::FromStr,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use axum::{
    Router,
    body::{Body, Bytes},
    extract::{FromRequestParts, RawPathParams, Request},
    response::{IntoResponse, Response},
    routing::{MethodFilter, MethodRouter},
};
use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header, request::Parts};
use http_body_util::{BodyExt, LengthLimitError, Limited};
use serde::{Serialize, de::DeserializeOwned};
use witty_client_api::{Invalid, Validate, types};

/// Who may call an operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    /// Anyone.
    Public,
    /// Anyone signed in.
    User,
    /// An adult or an administrator.
    Adult,
    /// An administrator.
    Admin,
}

/// One operation of the contract.
#[derive(Debug)]
pub struct Operation {
    /// Its `operationId`.
    pub id: &'static str,
    /// Its method.
    pub method: &'static str,
    /// Its path, under the base path.
    pub path: &'static str,
    /// Who may call it.
    pub auth: Auth,
    /// Whether it's agreed but not built.
    pub planned: bool,
    /// The largest body it takes, when the contract sets one.
    pub max_body: Option<u64>,
}

impl Operation {
    /// The largest body it takes. Someone who isn't signed in gets little room.
    pub fn body_limit(&self) -> u64 {
        self.max_body.unwrap_or(if self.auth == Auth::Public { 16 << 10 } else { 1 << 20 })
    }

    fn body_time(&self) -> Duration {
        Duration::from_secs(if self.auth == Auth::Public { 15 } else { 60 })
    }
}

/// What a server brings to the router: who is calling.
pub trait Host: Send + Sync + 'static {
    /// What a handler is told about the caller.
    type Ctx: Send;

    /// Decides whether this caller may use this operation. Nothing else of the request is read before it says yes.
    fn authorize(
        &self,
        operation: &'static Operation,
        request: &Parts,
    ) -> impl Future<Output = Result<Self::Ctx, Problem>> + Send;
}

/// What a handler answers.
pub type Outcome<T> = Result<Reply<T>, Problem>;

/// A value to answer with, and any headers to go with it.
#[derive(Debug)]
pub struct Reply<T> {
    value: T,
    headers: HeaderMap,
}

impl<T> Reply<T> {
    /// What it answers with, for a handler that builds its answer from another's.
    pub fn into_value(self) -> T {
        self.value
    }

    /// Adds a header.
    pub fn header(mut self, name: HeaderName, value: HeaderValue) -> Self {
        self.headers.append(name, value);
        self
    }
}

impl<T> From<T> for Reply<T> {
    fn from(value: T) -> Self {
        Reply { value, headers: HeaderMap::new() }
    }
}

/// An error, on its way to the caller.
#[derive(Debug)]
pub struct Problem {
    body: Box<types::Problem>,
    headers: HeaderMap,
}

impl Problem {
    /// An error with a status, a stable code and a short title.
    pub fn new(status: StatusCode, code: &str, title: &str) -> Self {
        let body = types::Problem {
            title: title.into(),
            status: status.as_u16().into(),
            code: code.into(),
            detail: None,
            fix: None,
            field: None,
            current: None,
            errors: None,
            tries_left: None,
            retry_at: None,
            retry_after: None,
        };
        Problem { body: Box::new(body), headers: HeaderMap::new() }
    }

    /// The status it answers with.
    pub fn status(&self) -> u16 {
        u16::try_from(self.body.status).unwrap_or(500)
    }

    /// Its stable code.
    pub fn code(&self) -> &str {
        &self.body.code
    }

    /// What it says, fit to show: the more, when there is more, else the title.
    pub fn words(&self) -> String {
        self.body.detail.clone().unwrap_or_else(|| self.body.title.clone())
    }

    /// The fields of the request that are wrong, each with what is wrong with it; empty when it isn't about a field.
    pub fn errors(&self) -> &[types::FieldError] {
        self.body.errors.as_deref().unwrap_or_default()
    }

    /// A write to the play queue that was based on a version that has been replaced since: the queue as it is now.
    pub fn stale_queue(current: types::Queue) -> Self {
        let mut problem =
            Problem::new(StatusCode::PRECONDITION_FAILED, "stale_queue", "The queue was changed since you last looked");
        problem.body.current = Some(current);
        problem
    }

    /// Adds more about it, fit to show.
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.body.detail = Some(detail.into());
        self
    }

    /// Adds what to do about it.
    pub fn fix(mut self, fix: impl Into<String>) -> Self {
        self.body.fix = Some(fix.into());
        self
    }

    /// Names the field that's wrong, as a JSON Pointer. Its words are the detail, or the title.
    pub fn field(self, pointer: impl Into<String>) -> Self {
        let words = self.body.detail.clone().unwrap_or_else(|| self.body.title.clone());
        self.wrong(pointer, words)
    }

    /// Adds one more wrong field, with what is wrong with it; the first one is also `field`.
    pub fn wrong(mut self, pointer: impl Into<String>, detail: impl Into<String>) -> Self {
        let pointer = pointer.into();
        self.body.field.get_or_insert_with(|| pointer.clone());
        self.body.errors.get_or_insert_with(Vec::new).push(types::FieldError { field: pointer, detail: detail.into() });
        self
    }

    /// The first field that's wrong, as a JSON Pointer, and what is wrong with it.
    pub fn wrong_field(&self) -> Option<(&str, &str)> {
        self.body.errors.as_deref()?.first().map(|e| (e.field.as_str(), e.detail.as_str()))
    }

    /// Says how long to wait before trying again.
    pub fn retry_after(mut self, wait: Duration) -> Self {
        let seconds = wait.as_secs().max(1);
        self.headers.insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        self.body.retry_after = Some(i32::try_from(seconds).unwrap_or(i32::MAX));
        self
    }

    /// Says when it can be tried again, as a time to show.
    pub fn retry_at(mut self, at: impl Into<String>) -> Self {
        self.body.retry_at = Some(at.into());
        self
    }

    /// Says how many more wrong tries there are before the next one has to wait.
    pub fn tries_left(mut self, left: i32) -> Self {
        self.body.tries_left = Some(left);
        self
    }

    /// Not there, or not for this person: the two look the same.
    pub fn not_found() -> Self {
        Problem::new(StatusCode::NOT_FOUND, "not_found", "There's nothing here")
    }

    /// Not signed in.
    pub fn signed_out() -> Self {
        let mut problem = Problem::new(StatusCode::UNAUTHORIZED, "signed_out", "Sign in first");
        problem.headers.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        problem
    }

    /// Signed in, but not allowed.
    pub fn forbidden() -> Self {
        Problem::new(StatusCode::FORBIDDEN, "forbidden", "This account isn't allowed to do that")
    }

    /// Something failed that isn't the caller's fault. The reason goes to the log, never to the caller.
    pub fn internal(error: &dyn std::fmt::Display) -> Self {
        tracing::error!(%error, "a request failed");
        Problem::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", "Something went wrong on the server")
            .detail("The server's log has the details.")
    }

    /// In the contract, but not built yet.
    pub fn planned(operation: &str) -> Self {
        Problem::new(StatusCode::NOT_IMPLEMENTED, "planned", "This server can't do that yet")
            .detail(format!("{operation} is planned and isn't built yet."))
    }

    fn invalid(wrong: Invalid) -> Self {
        let name = wrong.pointer.rsplit('/').find(|p| p.parse::<usize>().is_err()).unwrap_or_default();
        Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
            .detail(format!("`{name}` {}.", wrong.message))
            .field(wrong.pointer)
    }

    fn unreadable(detail: String) -> Self {
        Problem::new(StatusCode::BAD_REQUEST, "unreadable", "The request couldn't be read").detail(detail)
    }
}

impl From<Invalid> for Problem {
    fn from(wrong: Invalid) -> Self {
        Problem::invalid(wrong)
    }
}

/// The error an answer carries, kept beside its body (in the response's extensions) so that the server can say it in the
/// language of whoever asked without reading the body back.
#[derive(Debug, Clone)]
pub struct Written(pub Box<types::Problem>);

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let status = u16::try_from(self.body.status).ok().and_then(|s| StatusCode::from_u16(s).ok());
        let mut response = write_json(status.unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), &self.body);
        response.headers_mut().extend(self.headers);
        response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/problem+json"));
        response.extensions_mut().insert(Written(self.body));
        response
    }
}

/// One request, after its caller was let in.
#[derive(Debug)]
pub struct Call {
    operation: &'static Operation,
    path: Vec<(String, String)>,
    parts: Parts,
    body: Body,
}

impl Call {
    /// A parameter of the path, as the contract's type.
    pub fn path<T: FromStr>(&self, name: &str) -> Result<T, Problem> {
        let raw = self.raw_path(name)?;
        raw.parse().map_err(|_| wrong_path(name))
    }

    #[inline(never)]
    fn raw_path(&self, name: &str) -> Result<&str, Problem> {
        let found = self.path.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
        found.ok_or_else(|| Problem::internal(&format!("{} has no {name} in its path", self.operation.id)))
    }

    /// The query, checked against the contract.
    pub fn query<Q: DeserializeOwned + Validate>(&self) -> Result<Q, Problem> {
        let query: Q = serde_urlencoded::from_str(self.parts.uri.query().unwrap_or_default())
            .map_err(|e| Problem::unreadable(format!("The address's query is wrong: {e}.")))?;
        query.validate("")?;
        Ok(query)
    }

    /// The body, checked against the contract.
    pub async fn body<B: DeserializeOwned + Validate>(self) -> Result<B, Problem> {
        let bytes = self.read_json().await?;
        decode(&bytes)
    }

    /// A body of bytes of one of these types, read as it comes, within the operation's limit and time.
    pub async fn upload(mut self, types: &[&str]) -> Result<Upload, Problem> {
        let kind = self.parts.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
        let kind = kind.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
        if !types.iter().any(|t| *t == "*/*" || t.eq_ignore_ascii_case(&kind)) {
            let problem =
                Problem::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "wrong_type", "This kind of file isn't taken here")
                    .detail(format!("Send one of: {}.", types.join(", ")));
            return Err(refused(problem, &mut self.body).await);
        }
        let limit = self.operation.body_limit();
        let length = self.parts.headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
        if length.is_some_and(|n| n > limit) {
            return Err(refused(too_large(limit), &mut self.body).await);
        }
        Ok(Upload {
            kind,
            body: self.body,
            limit,
            read: 0,
            length,
            wait: self.operation.body_time(),
            by: tokio::time::Instant::now() + self.operation.body_time(),
        })
    }

    /// The whole JSON body, within the operation's limit and time. Not generic, so every operation shares it.
    #[inline(never)]
    async fn read_json(mut self) -> Result<axum::body::Bytes, Problem> {
        let kind = self.parts.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
        // Anything but JSON is refused: a form on another site can send text, but not this type.
        if !kind.split(';').next().unwrap_or_default().trim().eq_ignore_ascii_case("application/json") {
            let problem = Problem::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "not_json", "Send JSON")
                .detail("The Content-Type must be application/json.");
            return Err(refused(problem, &mut self.body).await);
        }
        self.read().await
    }

    /// The whole body, within the operation's limit and time.
    #[inline(never)]
    async fn read(self) -> Result<bytes::Bytes, Problem> {
        let limit = self.operation.body_limit();
        let read = Limited::new(self.body, usize::try_from(limit).unwrap_or(usize::MAX)).collect();
        match tokio::time::timeout(self.operation.body_time(), read).await {
            Err(_) => Err(Problem::new(StatusCode::REQUEST_TIMEOUT, "too_slow", "The request took too long to arrive")),
            // What is left of a body that was too big is not read: the connection ends with the answer.
            Ok(Err(e)) if e.is::<LengthLimitError>() => Err(closing(too_large(limit))),
            Ok(Err(_)) => Err(Problem::unreadable("It stopped part-way.".into())),
            Ok(Ok(body)) => Ok(body.to_bytes()),
        }
    }
}

/// The most of a refused request's body that is read and dropped before the answer, and the longest that takes.
/// Enough for an upload that is a little over its limit to be read to its end, which a sender on the same network
/// does in well under the time; reading costs no memory, as each piece is dropped.
const DRAIN_BYTES: usize = 64 << 20;
const DRAIN_TIME: std::time::Duration = std::time::Duration::from_secs(2);

/// An answer to a request whose body wasn't wanted. It is answered while the sender may still be sending, and a
/// connection that ends with unread data in it is reset by some systems (Windows), which throws the answer away
/// before the sender has read it. So the body is read first, as far as the limits above; if more is left than that,
/// the answer says the connection ends with it, so the sender isn't left mid-send.
async fn refused(problem: Problem, body: &mut Body) -> Problem {
    if drained(body, DRAIN_BYTES).await { problem } else { closing(problem) }
}

/// Reads and drops what is left of a body, up to `left` bytes and a second. Whether it all went.
async fn drained(body: &mut Body, mut left: usize) -> bool {
    tokio::time::timeout(DRAIN_TIME, async {
        loop {
            match body.frame().await {
                None => return true,
                Some(Err(_)) => return false,
                Some(Ok(frame)) => {
                    left = left.saturating_sub(frame.into_data().map_or(0, |d| d.len()));
                    if left == 0 {
                        return false;
                    }
                }
            }
        }
    })
    .await
    .unwrap_or(false)
}

/// An answer after which the connection ends.
fn closing(mut problem: Problem) -> Problem {
    problem.headers.insert(header::CONNECTION, HeaderValue::from_static("close"));
    problem
}

/// A JSON body as the operation's input, checked against the contract. Only where the JSON went wrong is told,
/// never serde's words, which can repeat a value from the body (a password).
fn decode<B: DeserializeOwned + Validate>(bytes: &[u8]) -> Result<B, Problem> {
    let body: B = serde_json::from_slice(bytes).map_err(|e| unreadable_json(e.line(), e.column(), e.is_data()))?;
    body.validate("")?;
    Ok(body)
}

#[inline(never)]
fn unreadable_json(line: usize, column: usize, data: bool) -> Problem {
    let what = if data { "has something the contract doesn't take" } else { "isn't JSON" };
    Problem::unreadable(format!("The body {what}, at line {line}, column {column}."))
}

/// A file sent as it is, read a piece at a time.
#[derive(Debug)]
pub struct Upload {
    /// Its type, from the request's Content-Type, in lower case.
    pub kind: String,
    body: Body,
    limit: u64,
    read: u64,
    /// What the request said it would send, if it said.
    length: Option<u64>,
    /// How long it may go without sending anything.
    wait: Duration,
    by: tokio::time::Instant,
}

impl Upload {
    /// A file read from a body a router didn't hand over (one served before it), with no limit but the time it may be
    /// silent. [`Upload::at_most`] then sets the limit.
    pub fn of(kind: String, body: Body, length: Option<u64>, wait: Duration) -> Self {
        Upload { kind, body, limit: u64::MAX, read: 0, length, wait, by: tokio::time::Instant::now() + wait }
    }

    /// Takes no more than this, when it's less than the limit it has. A length it was told that is already over is
    /// refused here, before any of the body is read.
    pub fn at_most(&mut self, bytes: usize) -> Result<(), Problem> {
        self.limit = self.limit.min(u64::try_from(bytes).unwrap_or(u64::MAX));
        let said = self.length.unwrap_or(0);
        if self.read.max(said) > self.limit { Err(too_large(self.limit)) } else { Ok(()) }
    }

    /// A refusal of this upload, once a little of what is still arriving is read, so that the sender reads the answer.
    pub async fn refuse(&mut self, problem: Problem) -> Problem {
        refused(problem, &mut self.body).await
    }

    /// All of it at once, for the small files that are read whole (pictures, `.wittyinfo` files).
    pub async fn all(mut self) -> Result<Bytes, Problem> {
        let mut all = Vec::new();
        while let Some(piece) = self.chunk().await? {
            all.extend_from_slice(&piece);
        }
        Ok(all.into())
    }

    /// The next piece, or `None` at the end. Too much, too slow, or cut off is a problem to answer with.
    pub async fn chunk(&mut self) -> Result<Option<Bytes>, Problem> {
        loop {
            let frame = match tokio::time::timeout_at(self.by, self.body.frame()).await {
                Err(_) => {
                    return Err(Problem::new(StatusCode::REQUEST_TIMEOUT, "too_slow", "The upload took too long"));
                }
                Ok(None) => return Ok(None),
                Ok(Some(Err(_))) => return Err(Problem::unreadable("It stopped part-way.".into())),
                Ok(Some(Ok(frame))) => frame,
            };
            if let Ok(data) = frame.into_data() {
                self.read += data.len() as u64;
                if self.read > self.limit {
                    return Err(too_large(self.limit));
                }
                self.by = tokio::time::Instant::now() + self.wait;
                return Ok(Some(data));
            }
        }
    }
}

#[inline(never)]
fn too_large(limit: u64) -> Problem {
    Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "The request is too large")
        .detail(format!("At most {limit} bytes."))
}

#[inline(never)]
fn wrong_path(name: &str) -> Problem {
    Problem::new(StatusCode::NOT_FOUND, "not_found", "There's nothing here")
        .detail(format!("The address's {name} isn't right."))
}

/// What a handler is working on: its answer, once it has it.
pub type Answering = Pin<Box<dyn Future<Output = Result<Response, Problem>> + Send>>;

type Handle = Arc<dyn Fn(Request) -> Pin<Box<dyn Future<Output = Response> + Send>> + Send + Sync>;

/// One operation and what answers it, for [`router`].
pub struct Route(&'static Operation, Handle);

impl std::fmt::Debug for Route {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Route").field(&self.0.id).finish()
    }
}

/// An operation answered by `answer`, once the host has let the caller in. Only the answer is the operation's own
/// code: who is calling, the path and the body are read by code all operations of one host share.
pub fn on<S: Host, F>(operation: &'static Operation, host: &Arc<S>, answer: F) -> Route
where
    F: Fn(Arc<S>, S::Ctx, Call) -> Result<Answering, Problem> + Send + Sync + 'static,
{
    let host = Arc::clone(host);
    let answer = Arc::new(answer);
    Route(
        operation,
        Arc::new(move |request| {
            let (host, answer) = (Arc::clone(&host), Arc::clone(&answer));
            Box::pin(async move {
                let answered = match let_in(&*host, operation, request).await {
                    Ok((ctx, call)) => match answer(host, ctx, call) {
                        Ok(answering) => answering.await,
                        Err(refused) => Err(refused),
                    },
                    Err(refused) => Err(refused),
                };
                answered.unwrap_or_else(IntoResponse::into_response)
            })
        }),
    )
}

/// Who is calling, and the call: the part every operation of one host shares.
#[inline(never)]
async fn let_in<S: Host>(host: &S, operation: &'static Operation, request: Request) -> Result<(S::Ctx, Call), Problem> {
    let (mut parts, body) = request.into_parts();
    let path = path_of(&mut parts).await;
    let ctx = host.authorize(operation, &parts).await?;
    Ok((ctx, Call { operation, path, parts, body }))
}

#[inline(never)]
async fn path_of(parts: &mut Parts) -> Vec<(String, String)> {
    match RawPathParams::from_request_parts(parts, &()).await {
        Ok(params) => params.iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect(),
        Err(_) => Vec::new(),
    }
}

/// The routes, one handler type for them all, so axum's code is there once.
pub fn router(routes: Vec<Route>) -> Router {
    let mut paths: BTreeMap<&'static str, MethodRouter> = BTreeMap::new();
    for Route(operation, handle) in routes {
        let methods = paths.remove(operation.path).unwrap_or_else(MethodRouter::new);
        paths.insert(operation.path, methods.on_service(filter(operation.method), Serve(handle)));
    }
    paths.into_iter().fold(Router::new(), |router, (path, methods)| router.route(path, methods))
}

#[inline(never)]
fn filter(method: &str) -> MethodFilter {
    Method::from_str(method).ok().and_then(|m| MethodFilter::try_from(m).ok()).unwrap_or(MethodFilter::GET)
}

#[derive(Clone)]
struct Serve(Handle);

impl tower::Service<Request> for Serve {
    type Response = Response;
    type Error = Infallible;
    type Future = Pin<Box<dyn Future<Output = Result<Response, Infallible>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: Request) -> Self::Future {
        let answering = (self.0)(request);
        Box::pin(async move { Ok(answering.await) })
    }
}

/// An answer in JSON.
pub fn json<T: Serialize>(status: u16, reply: Reply<T>) -> Response {
    let mut response = write_json(StatusCode::from_u16(status).unwrap_or(StatusCode::OK), &reply.value);
    response.headers_mut().extend(reply.headers);
    response
}

/// An answer with nothing in it.
pub fn empty(reply: Reply<()>) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().extend(reply.headers);
    response
}

/// An answer the handler made itself.
pub fn raw(reply: Reply<Response>) -> Response {
    let mut response = reply.value;
    response.headers_mut().extend(reply.headers);
    response
}

fn write_json(status: StatusCode, value: &impl Serialize) -> Response {
    match serde_json::to_vec(value) {
        Ok(body) => {
            let mut response = (status, body).into_response();
            let headers = response.headers_mut();
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
            // Answers are about one person, at one moment. An operation that can be cached says so itself.
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
        Err(error) => {
            tracing::error!(%error, "an answer couldn't be written");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn sent(bytes: usize, said: Option<u64>) -> Upload {
        Upload::of("application/zip".into(), Body::from(vec![7u8; bytes]), said, Duration::from_secs(5))
    }

    #[tokio::test]
    async fn an_upload_over_its_size_is_refused_up_front_when_its_length_is_known() {
        let mut up = sent(100, Some(100));
        assert_eq!(up.at_most(50).unwrap_err().status(), 413);
        let mut up = sent(100, Some(100));
        assert!(up.at_most(100).is_ok());
    }

    #[tokio::test]
    async fn an_upload_over_its_size_stops_as_it_streams_in() {
        let mut up = sent(100, None);
        assert!(up.at_most(50).is_ok(), "nothing said, so nothing to refuse yet");
        assert_eq!(up.chunk().await.unwrap_err().status(), 413);
        let mut up = sent(40, None);
        up.at_most(50).unwrap();
        assert_eq!(up.chunk().await.unwrap().map(|c| c.len()), Some(40));
        assert!(up.chunk().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn what_is_left_of_a_refused_body_is_read_up_to_a_cap() {
        assert!(drained(&mut sent(100, None).body, 1000).await);
        assert!(!drained(&mut sent(100, None).body, 10).await);
    }

    #[test]
    fn a_problem_lists_every_wrong_field_and_names_the_first() {
        let p = Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", "Some fields aren't right")
            .wrong("/name", "Give a name.")
            .wrong("/password", "Use at least 8 characters.");
        assert_eq!(p.body.field.as_deref(), Some("/name"));
        let errors = p.body.errors.unwrap_or_default();
        assert_eq!(errors.len(), 2);
        assert_eq!((errors[1].field.as_str(), errors[1].detail.as_str()), ("/password", "Use at least 8 characters."));
    }

    #[test]
    fn one_field_is_also_in_the_list_with_the_detail() {
        let p = Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
            .detail("Too long.")
            .field("/a");
        let errors = p.body.errors.unwrap_or_default();
        assert_eq!((errors[0].field.as_str(), errors[0].detail.as_str()), ("/a", "Too long."));
    }
}
