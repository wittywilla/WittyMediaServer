// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::future::Future;

use bytes::Bytes;
use http::{HeaderValue, Method, Request, Response, header};
use serde::{Serialize, de::DeserializeOwned};

use crate::{BASE_PATH, Secret, types::Problem};

/// Carries one request to the server and brings back the whole answer.
///
/// The request's address is only a path, such as `/api/v2/me`. The transport knows which server it's for.
pub trait Transport {
    /// Why a request never got an answer.
    type Error: std::error::Error + Send + Sync + 'static;

    /// Sends it.
    fn send(&self, request: Request<Bytes>) -> impl Future<Output = Result<Response<Bytes>, Self::Error>> + Send;
}

/// Why a call failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The server answered that it can't. `detail` is fit to show.
    #[error("{}", .0.detail.as_deref().unwrap_or(&.0.title))]
    Problem(Box<Problem>),
    /// The server couldn't be reached.
    #[error("the server couldn't be reached: {0}")]
    Transport(Box<dyn std::error::Error + Send + Sync>),
    /// The answer isn't what the contract says, or the request couldn't be written.
    #[error("the server's answer couldn't be read: {0}")]
    Contract(String),
}

/// A typed client.
#[derive(Debug, Clone)]
pub struct Client<T> {
    transport: T,
    token: Option<Secret>,
}

impl<T: Transport> Client<T> {
    /// A client that isn't signed in.
    pub fn new(transport: T) -> Self {
        Client { transport, token: None }
    }

    /// The same client, signed in with `token`.
    pub fn with_token(self, token: Secret) -> Self {
        Client { token: Some(token), ..self }
    }

    pub(crate) async fn send<A: DeserializeOwned>(
        &self,
        method: Method,
        path: String,
        body: Option<&impl Serialize>,
    ) -> Result<A, Error> {
        let answer = self.exchange(method, path, body).await?;
        serde_json::from_slice(&answer).map_err(|e| Error::Contract(e.to_string()))
    }

    pub(crate) async fn send_empty(
        &self,
        method: Method,
        path: String,
        body: Option<&impl Serialize>,
    ) -> Result<(), Error> {
        self.exchange(method, path, body).await.map(drop)
    }

    /// Sends bytes as they are, with what they are, and reads a JSON answer.
    // For a generated call that sends a file and is answered with a body; none does yet.
    #[allow(dead_code)]
    pub(crate) async fn upload<A: DeserializeOwned>(
        &self,
        method: Method,
        path: String,
        content_type: &str,
        body: Bytes,
    ) -> Result<A, Error> {
        let answer = self.upload_raw(method, path, content_type, body).await?;
        serde_json::from_slice(&answer).map_err(|e| Error::Contract(e.to_string()))
    }

    /// The same, for an answer with nothing in it.
    #[allow(dead_code, reason = "for a contract operation that takes bytes and answers with nothing")]
    pub(crate) async fn upload_empty(
        &self,
        method: Method,
        path: String,
        content_type: &str,
        body: Bytes,
    ) -> Result<(), Error> {
        self.upload_raw(method, path, content_type, body).await.map(drop)
    }

    /// The same, for an answer that is read as it came.
    pub(crate) async fn upload_raw(
        &self,
        method: Method,
        path: String,
        content_type: &str,
        body: Bytes,
    ) -> Result<Bytes, Error> {
        self.request(method, path, Some((content_type, body))).await
    }

    /// The answer's bytes, as they came.
    pub(crate) async fn exchange(
        &self,
        method: Method,
        path: String,
        body: Option<&impl Serialize>,
    ) -> Result<Bytes, Error> {
        let body = match body {
            Some(body) => Some((
                "application/json",
                Bytes::from(serde_json::to_vec(body).map_err(|e| Error::Contract(e.to_string()))?),
            )),
            None => None,
        };
        self.request(method, path, body).await
    }

    async fn request(&self, method: Method, path: String, body: Option<(&str, Bytes)>) -> Result<Bytes, Error> {
        let contract = |e: &dyn std::fmt::Display| Error::Contract(e.to_string());
        let mut request = Request::builder().method(method).uri(path).header(header::ACCEPT, "application/json");
        if let Some(token) = &self.token {
            let mut value = HeaderValue::try_from(format!("Bearer {}", token.expose())).map_err(|e| contract(&e))?;
            value.set_sensitive(true);
            request = request.header(header::AUTHORIZATION, value);
        }
        let body = match body {
            Some((content_type, body)) => {
                request = request.header(header::CONTENT_TYPE, content_type);
                body
            }
            None => Bytes::new(),
        };
        let request = request.body(body).map_err(|e| contract(&e))?;
        let answer = self.transport.send(request).await.map_err(|e| Error::Transport(Box::new(e)))?;
        let (status, body) = (answer.status(), answer.into_body());
        if status.is_success() {
            return Ok(body);
        }
        Err(match serde_json::from_slice::<Problem>(&body) {
            Ok(problem) => Error::Problem(Box::new(problem)),
            // Something between the app and the server answered, such as a proxy.
            Err(_) => Error::Contract(format!("status {status}, with no explanation")),
        })
    }
}

/// The address of `pieces`, each made safe to be one part of a path.
/// The address of an operation. An id of `.` or `..` would leave its place once a URL parser read it, and an empty one
/// would name nothing, so they're refused before anything is sent.
pub(crate) fn path(pieces: &[&str]) -> Result<String, Error> {
    let mut out = String::from(BASE_PATH);
    for piece in pieces {
        if matches!(*piece, "" | "." | "..") {
            return Err(Error::Contract(format!("'{piece}' isn't an id")));
        }
        out.push('/');
        for byte in piece.bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'~' | b'.' => out.push(byte as char),
                _ => out.push_str(&format!("%{byte:02X}")),
            }
        }
    }
    Ok(out)
}

pub(crate) fn with_query(path: String, query: &impl Serialize) -> Result<String, Error> {
    let query = serde_urlencoded::to_string(query).map_err(|e| Error::Contract(e.to_string()))?;
    Ok(if query.is_empty() { path } else { format!("{path}?{query}") })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ItemSort, ListItemsQuery};

    #[test]
    fn a_piece_of_a_path_stays_one_piece() {
        assert_eq!(path(&["items", "a/b?c d"]).expect("an id"), "/api/v2/items/a%2Fb%3Fc%20d");
        assert_eq!(path(&["items", "a.b"]).expect("an id"), "/api/v2/items/a.b");
        for id in ["", ".", ".."] {
            assert!(matches!(path(&["items", id, "progress"]), Err(Error::Contract(_))), "{id:?}");
        }
    }

    #[test]
    fn a_query_leaves_out_what_is_not_asked() {
        let query = ListItemsQuery { sort: Some(ItemSort::Added), limit: Some(20), ..Default::default() };
        assert_eq!(with_query("/x".into(), &query).expect("query"), "/x?sort=added&limit=20");
        assert_eq!(with_query("/x".into(), &ListItemsQuery::default()).expect("query"), "/x");
    }
}
