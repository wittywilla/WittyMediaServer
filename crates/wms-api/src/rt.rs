// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the generated router stands on.

use std::{future::Future, time::Duration};

use axum::{
    body::Body,
    extract::{RawPathParams, Request},
    response::{IntoResponse, Response},
};
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header, request::Parts};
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
    pub max_body: Option<usize>,
}

impl Operation {
    /// The largest body it takes. Someone who isn't signed in gets little room.
    pub fn body_limit(&self) -> usize {
        self.max_body.unwrap_or(if self.auth == Auth::Public { 16 << 10 } else { 1 << 20 })
    }

    fn body_time(&self) -> Duration {
        Duration::from_secs(if self.auth == Auth::Public { 15 } else { 60 })
    }
}

/// What a server brings to the router: who is calling.
pub trait Host: Clone + Send + Sync + 'static {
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
        };
        Problem { body: Box::new(body), headers: HeaderMap::new() }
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

    /// Names the field that's wrong, as a JSON Pointer.
    pub fn field(mut self, pointer: impl Into<String>) -> Self {
        self.body.field = Some(pointer.into());
        self
    }

    /// Says how long to wait before trying again.
    pub fn retry_after(mut self, wait: Duration) -> Self {
        self.headers.insert(header::RETRY_AFTER, HeaderValue::from(wait.as_secs().max(1)));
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
        Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right")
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

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let status = u16::try_from(self.body.status).ok().and_then(|s| StatusCode::from_u16(s).ok());
        let mut response = write_json(status.unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), &self.body);
        response.headers_mut().extend(self.headers);
        response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/problem+json"));
        response
    }
}

/// A body that is bytes as they are, with what they are.
#[derive(Debug, Clone)]
pub struct Upload {
    /// The content type it came with, one the contract names.
    pub content_type: String,
    /// The bytes.
    pub bytes: bytes::Bytes,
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
    /// A parameter of the path.
    pub fn path(&self, name: &str) -> Result<String, Problem> {
        let found = self.path.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
        found.ok_or_else(|| Problem::internal(&format!("{} has no {name} in its path", self.operation.id)))
    }

    /// The query, checked against the contract.
    pub fn query<Q: DeserializeOwned + Validate>(&self) -> Result<Q, Problem> {
        let query: Q = serde_urlencoded::from_str(self.parts.uri.query().unwrap_or_default())
            .map_err(|e| Problem::unreadable(format!("The address's query is wrong: {e}.")))?;
        query.validate("")?;
        Ok(query)
    }

    /// What the request says its body is, without parameters, in lower case.
    fn content_type(&self) -> String {
        let kind = self.parts.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
        kind.split(';').next().unwrap_or_default().trim().to_ascii_lowercase()
    }

    /// A body that is bytes as they are, such as a picture, of one of the content types the contract names. Its size
    /// is the operation's `x-witty-max-body`.
    pub async fn upload(self, allowed: &[&str]) -> Result<Upload, Problem> {
        let content_type = self.content_type();
        if !allowed.contains(&content_type.as_str()) {
            return Err(Problem::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "wrong_type",
                "That kind of file isn't taken here",
            )
            .detail(format!("The Content-Type must be one of: {}.", allowed.join(", "))));
        }
        Ok(Upload { content_type, bytes: self.read().await? })
    }

    /// The body, checked against the contract.
    pub async fn body<B: DeserializeOwned + Validate>(self) -> Result<B, Problem> {
        let bytes = self.read_json().await?;
        decode(&bytes)
    }

    /// The whole JSON body, within the operation's limit and time. Not generic, so every operation shares it.
    #[inline(never)]
    async fn read_json(self) -> Result<bytes::Bytes, Problem> {
        // Anything but JSON is refused: a form on another site can send text, but not this type.
        if self.content_type() != "application/json" {
            return Err(Problem::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "not_json", "Send JSON")
                .detail("The Content-Type must be application/json."));
        }
        self.read().await
    }

    /// The whole body, within the operation's limit and time.
    #[inline(never)]
    async fn read(self) -> Result<bytes::Bytes, Problem> {
        let limit = self.operation.body_limit();
        let read = Limited::new(self.body, limit).collect();
        match tokio::time::timeout(self.operation.body_time(), read).await {
            Err(_) => Err(Problem::new(StatusCode::REQUEST_TIMEOUT, "too_slow", "The request took too long to arrive")),
            Ok(Err(e)) if e.is::<LengthLimitError>() => {
                Err(Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "The request is too large")
                    .detail(format!("At most {limit} bytes.")))
            }
            Ok(Err(_)) => Err(Problem::unreadable("It stopped part-way.".into())),
            Ok(Ok(body)) => Ok(body.to_bytes()),
        }
    }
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

/// Checks the caller, then runs the handler.
pub async fn run<S, F, R>(
    host: S,
    operation: &'static Operation,
    params: RawPathParams,
    request: Request,
    handler: F,
) -> Response
where
    S: Host,
    F: FnOnce(S, S::Ctx, Call) -> R,
    R: Future<Output = Result<Response, Problem>> + Send,
{
    match let_in(&host, operation, params, request).await {
        Ok((ctx, call)) => handler(host, ctx, call).await.unwrap_or_else(IntoResponse::into_response),
        Err(refused) => refused.into_response(),
    }
}

/// Who is calling, and the call: the part of [`run`] every operation of one host shares.
#[inline(never)]
async fn let_in<S: Host>(
    host: &S,
    operation: &'static Operation,
    params: RawPathParams,
    request: Request,
) -> Result<(S::Ctx, Call), Problem> {
    let (parts, body) = request.into_parts();
    let path = params.iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
    let ctx = host.authorize(operation, &parts).await?;
    Ok((ctx, Call { operation, path, parts, body }))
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
