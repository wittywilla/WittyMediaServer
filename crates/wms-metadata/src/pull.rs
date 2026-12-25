// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A file taken piece by piece, for what is too big for [`Fetch`](crate::Fetch) to hold. The server's one is the same
//! guarded client, so every connection is checked against the addresses a name resolves to. Tests bring their own.

use std::time::Duration;

use url::Url;

use crate::fetch::{BoxFuture, FetchError};

/// How long the headers of an answer may take.
const ANSWER_WITHIN: Duration = Duration::from_secs(60);

/// The pieces of a body as they arrive.
pub trait Chunks: Send {
    /// The next piece, or `None` at the end.
    fn next(&mut self) -> BoxFuture<'_, Result<Option<Vec<u8>>, FetchError>>;
}

/// The start of an answer: its body is still to be read.
pub struct Pulled {
    /// The HTTP status.
    pub status: u16,
    /// Headers, names in lower case.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Box<dyn Chunks>,
}

impl Pulled {
    /// A header's value.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

impl std::fmt::Debug for Pulled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pulled").field("status", &self.status).finish_non_exhaustive()
    }
}

/// Asks for a file.
pub trait Pull: Send + Sync {
    /// One GET, from byte `from` on when it isn't 0, only if the file still is what `mark` says (an `ETag` or a date).
    /// Redirects are not followed: the caller looks at each.
    fn pull<'a>(
        &'a self,
        url: &'a Url,
        from: u64,
        mark: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Pulled, FetchError>>;
}

struct NetBody(wms_net::Body);

impl Chunks for NetBody {
    fn next(&mut self) -> BoxFuture<'_, Result<Option<Vec<u8>>, FetchError>> {
        Box::pin(async move {
            match self.0.chunk().await {
                Ok(piece) => Ok(piece.map(|p| p.to_vec())),
                Err(e) => Err(crate::http::map_err(e)),
            }
        })
    }
}

impl Pull for crate::http::HttpFetch {
    fn pull<'a>(
        &'a self,
        url: &'a Url,
        from: u64,
        mark: Option<&'a str>,
    ) -> BoxFuture<'a, Result<Pulled, FetchError>> {
        Box::pin(async move {
            let uri: http::Uri = url.as_str().parse().map_err(|_| FetchError::Refused)?;
            let mut ask = wms_net::Request::get(uri).header("Accept-Encoding", "identity");
            if from > 0 {
                ask = ask.header("Range", &format!("bytes={from}-"));
                if let Some(mark) = mark {
                    ask = ask.header("If-Range", mark);
                }
            }
            let sent = tokio::time::timeout(ANSWER_WITHIN, self.strict().send(ask));
            let answer = sent.await.map_err(|_| FetchError::Timeout)?.map_err(crate::http::map_err)?;
            let status = answer.status().as_u16();
            let headers = answer
                .headers()
                .iter()
                .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.as_str().to_ascii_lowercase(), v.to_string())))
                .collect();
            Ok(Pulled { status, headers, body: Box::new(NetBody(answer.into_body())) })
        })
    }
}
