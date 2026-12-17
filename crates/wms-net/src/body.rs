// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::time::Duration;

use bytes::Bytes;
use http_body_util::BodyExt;
use hyper::body::Incoming;

use crate::error::Error;

/// A response body, read piece by piece. Nothing is held in memory unless the caller keeps it.
pub struct Body {
    inner: Incoming,
    length: Option<u64>,
    limit: Option<u64>,
    read: u64,
    wait: Duration,
    // Keeps the connection's task and, with it, the connection, until the body is dropped.
    _conn: tokio::task::JoinHandle<()>,
}

impl Drop for Body {
    fn drop(&mut self) {
        self._conn.abort();
    }
}

impl Body {
    pub(crate) fn new(inner: Incoming, length: Option<u64>, wait: Duration, conn: tokio::task::JoinHandle<()>) -> Body {
        Body { inner, length, limit: None, read: 0, wait, _conn: conn }
    }

    /// The length the other side announced, when it did.
    pub fn content_length(&self) -> Option<u64> {
        self.length
    }

    /// Refuses to hand out more than `bytes` in all: reading past it fails with [`Error::TooLarge`].
    #[must_use]
    pub fn limit(mut self, bytes: u64) -> Body {
        self.limit = Some(bytes);
        self
    }

    /// The next piece, or `None` at the end.
    pub async fn chunk(&mut self) -> Result<Option<Bytes>, Error> {
        loop {
            let frame = tokio::time::timeout(self.wait, self.inner.frame()).await.map_err(|_| Error::Timeout)?;
            let Some(frame) = frame else { return Ok(None) };
            let frame = frame.map_err(|e| Error::Network(e.to_string()))?;
            let Ok(data) = frame.into_data() else { continue };
            self.read += data.len() as u64;
            if self.limit.is_some_and(|limit| self.read > limit) {
                return Err(Error::TooLarge);
            }
            if !data.is_empty() {
                return Ok(Some(data));
            }
        }
    }

    /// Reads everything, refusing anything larger than `limit` bytes.
    pub async fn read_all(mut self, limit: u64) -> Result<Vec<u8>, Error> {
        self.limit = Some(limit);
        if self.length.is_some_and(|n| n > limit) {
            return Err(Error::TooLarge);
        }
        let mut out = Vec::new();
        while let Some(piece) = self.chunk().await? {
            out.extend_from_slice(&piece);
        }
        Ok(out)
    }
}
