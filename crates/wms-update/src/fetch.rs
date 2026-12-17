// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Downloads from the project's GitHub releases, and from nowhere else.
//!
//! Modules' releases use it too, so everything this server installs comes the same way.

use std::{
    io::Read,
    time::{Duration, SystemTime},
};

use http::{StatusCode, Uri};
use wms_net::{Body, Client, Options, Redirects, Request, Response};

use crate::{
    Error,
    error::{LONGEST_WAIT, RateLimited},
    release::{API_BASE, GhRelease, allowed_url},
};

/// The largest release list read.
const MAX_FEED_BYTES: u64 = 2 << 20;

/// A repository's releases, unless nothing changed.
#[derive(Debug)]
pub struct Releases {
    /// The list, empty when `unchanged`.
    pub list: Vec<GhRelease>,
    /// Goes with the next call, so an unchanged answer costs nothing.
    pub etag: String,
    /// Nothing changed since the answer that carried the tag asked with.
    pub unchanged: bool,
}

/// Asks GitHub for files, and refuses every other address, redirects included.
#[derive(Clone)]
pub struct Fetcher {
    client: Client,
    api_base: String,
    loopback: bool,
}

impl Fetcher {
    /// A fetcher for GitHub.
    pub fn new(user_agent: &str) -> Result<Fetcher, Error> {
        Fetcher::build(user_agent, API_BASE.to_owned(), false)
    }

    /// A fetcher for a fake GitHub on this machine, which only tests and development builds have.
    #[cfg(any(test, feature = "dev-feed"))]
    pub fn for_development(user_agent: &str, api_base: &str) -> Result<Fetcher, Error> {
        Fetcher::build(user_agent, api_base.trim_end_matches('/').to_owned(), true)
    }

    fn build(user_agent: &str, api_base: String, loopback: bool) -> Result<Fetcher, Error> {
        let client = Client::new(Options::new(user_agent))?;
        Ok(Fetcher { client, api_base, loopback })
    }

    /// Whether this fetcher talks to a fake GitHub on this machine (tests and development builds only).
    pub fn is_development(&self) -> bool {
        self.loopback
    }

    /// Whether an address may be fetched.
    pub fn allows(&self, url: &Uri) -> bool {
        allowed_url(url, self.loopback)
    }

    fn checked(&self, raw: &str) -> Result<Uri, Error> {
        raw.parse::<Uri>().ok().filter(|u| self.allows(u)).ok_or_else(|| Error::Refused(raw.to_owned()))
    }

    /// Asks for an address. Only a 200 comes back; the rest are the right error.
    pub async fn get(&self, raw: &str, accept: Option<&str>) -> Result<Response, Error> {
        self.send(raw, accept, None).await?.ok_or(Error::Status(304))
    }

    async fn send(&self, raw: &str, accept: Option<&str>, etag: Option<&str>) -> Result<Option<Response>, Error> {
        let url = self.checked(raw)?;
        let loopback = self.loopback;
        // Redirects stay on GitHub's own hosts, five at most.
        let mut request = Request::get(url).follow(Redirects::new(5, move |to| allowed_url(to, loopback)));
        if let Some(accept) = accept {
            request = request.header("accept", accept);
        }
        if let Some(etag) = etag.filter(|e| !e.is_empty()) {
            request = request.header("if-none-match", etag);
        }
        let client = self.client.clone();
        let res = tokio::task::spawn_blocking(move || client.send(request))
            .await
            .map_err(|e| Error::Network(e.to_string()))??;
        match res.status() {
            StatusCode::OK => Ok(Some(res)),
            StatusCode::NOT_MODIFIED if etag.is_some() => Ok(None),
            StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => Err(refused(&res, SystemTime::now())),
            StatusCode::NOT_FOUND => Err(Error::NotFound),
            other => Err(Error::Status(other.as_u16())),
        }
    }

    /// Downloads a small file completely, refusing anything larger than `limit`.
    pub async fn small(&self, raw: &str, limit: u64) -> Result<Vec<u8>, Error> {
        let res = self.get(raw, None).await?;
        read_limited(res, limit, raw).await
    }

    /// One release of a repository, by its tag.
    pub async fn release_by_tag(&self, repo: &str, tag: &str) -> Result<GhRelease, Error> {
        let url = format!("{}/repos/{repo}/releases/tags/{}", self.api_base, escape(tag));
        let res = self.get(&url, Some("application/vnd.github+json")).await?;
        let bytes = read_limited(res, MAX_FEED_BYTES, &url).await?;
        serde_json::from_slice(&bytes).map_err(|e| Error::Unreadable(format!("The release can't be read: {e}")))
    }

    /// A repository's releases, newest first as GitHub gives them.
    pub async fn releases(&self, repo: &str) -> Result<Vec<GhRelease>, Error> {
        let url = format!("{}/repos/{repo}/releases?per_page=20", self.api_base);
        let res = self.get(&url, Some("application/vnd.github+json")).await?;
        parse_list(&read_limited(res, MAX_FEED_BYTES, &url).await?)
    }

    /// A repository's releases unless they are unchanged since the answer that carried `etag`. An unchanged answer
    /// isn't counted against GitHub's limit, so asking often for many modules stays cheap.
    pub async fn releases_since(&self, repo: &str, etag: &str) -> Result<Releases, Error> {
        let url = format!("{}/repos/{repo}/releases?per_page=30", self.api_base);
        let Some(res) = self.send(&url, Some("application/vnd.github+json"), Some(etag)).await? else {
            return Ok(Releases { list: Vec::new(), etag: etag.to_owned(), unchanged: true });
        };
        let new_etag = res.header("etag").unwrap_or("").to_owned();
        // Thirty releases, each with notes of up to 125 KB on GitHub's side.
        let mut list = parse_list(&read_limited(res, 4 * MAX_FEED_BYTES, &url).await?)?;
        list.truncate(100);
        Ok(Releases { list, etag: new_etag, unchanged: false })
    }

    /// Streams a download. The caller reads the body; a file is never held whole in memory.
    pub async fn download(&self, raw: &str) -> Result<Download, Error> {
        let res = self.get(raw, Some("application/octet-stream")).await?;
        Ok(Download { length: res.content_length(), body: Some(res.into_body()) })
    }
}

fn parse_list(bytes: &[u8]) -> Result<Vec<GhRelease>, Error> {
    serde_json::from_slice(bytes).map_err(|e| Error::Unreadable(format!("The release list can't be read: {e}")))
}

fn escape(tag: &str) -> String {
    tag.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// A download in progress, read a piece at a time.
pub struct Download {
    length: Option<u64>,
    body: Option<Body>,
}

/// How much one read of a download takes.
const CHUNK: usize = 256 * 1024;

impl Download {
    /// The size the other side announced, when it did.
    pub fn content_length(&self) -> Option<u64> {
        self.length
    }

    /// The next piece, or `None` at the end. Reading waits on a worker thread, so the async caller isn't blocked.
    pub async fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, Error> {
        let Some(mut body) = self.body.take() else { return Ok(None) };
        let (body, piece) = tokio::task::spawn_blocking(move || {
            let mut buf = vec![0u8; CHUNK];
            let read = body.read(&mut buf);
            (body, read.map(|n| (buf, n)))
        })
        .await
        .map_err(|e| Error::Network(e.to_string()))?;
        let (mut buf, n) = piece.map_err(wms_net::Error::from)?;
        if n == 0 {
            return Ok(None);
        }
        buf.truncate(n);
        self.body = Some(body);
        Ok(Some(buf))
    }
}

/// Reads a body, stopping with an error past `limit`.
async fn read_limited(res: Response, limit: u64, what: &str) -> Result<Vec<u8>, Error> {
    match tokio::task::spawn_blocking(move || res.read_all(limit)).await.map_err(|e| Error::Network(e.to_string()))? {
        Err(wms_net::Error::TooLarge) => Err(Error::TooLarge(what.to_owned())),
        other => Ok(other?),
    }
}

/// Turns a 403 or 429 into the right error. GitHub also answers 403 for one repository it won't serve, which says
/// nothing about the others, so only an answer that says it is about the limit makes everything wait.
fn refused(res: &Response, now: SystemTime) -> Error {
    let header = |name: &str| res.header(name).map(str::trim);
    if res.status() == StatusCode::TOO_MANY_REQUESTS
        || header("retry-after").is_some()
        || header("x-ratelimit-remaining") == Some("0")
    {
        let mut until = now + Duration::from_secs(3600);
        if let Some(seconds) = header("retry-after").and_then(|s| s.parse::<u64>().ok()) {
            until = now + Duration::from_secs(seconds);
        } else if let Some(at) = header("x-ratelimit-reset").and_then(|s| s.parse::<u64>().ok()).filter(|n| *n > 0) {
            until = SystemTime::UNIX_EPOCH + Duration::from_secs(at);
        }
        until = until.min(now + LONGEST_WAIT);
        return Error::RateLimited(RateLimited { until });
    }
    Error::Status(res.status().as_u16())
}
