// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Downloads from the project's GitHub releases, and from nowhere else.
//!
//! Modules' releases use it too, so everything this server installs comes the same way.

use std::{
    sync::Once,
    time::{Duration, SystemTime},
};

use futures_util::StreamExt;
use reqwest::{Response, StatusCode, Url, redirect};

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
    client: reqwest::Client,
    api_base: String,
    loopback: bool,
}

/// Installs the crypto the TLS library needs, once for the program. Another crate having done it first is fine.
fn init_tls() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // The ring provider has no post-quantum key exchange yet; GitHub does not need one.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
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
        init_tls();
        let client = reqwest::Client::builder()
            .user_agent(user_agent)
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(60))
            .redirect(redirect::Policy::custom(move |attempt| {
                if attempt.previous().len() >= 5 || !allowed_url(attempt.url(), loopback) {
                    attempt.error("refusing a redirect away from GitHub")
                } else {
                    attempt.follow()
                }
            }))
            .build()?;
        Ok(Fetcher { client, api_base, loopback })
    }

    /// Whether this fetcher talks to a fake GitHub on this machine (tests and development builds only).
    pub fn is_development(&self) -> bool {
        self.loopback
    }

    /// Whether an address may be fetched.
    pub fn allows(&self, url: &Url) -> bool {
        allowed_url(url, self.loopback)
    }

    fn checked(&self, raw: &str) -> Result<Url, Error> {
        Url::parse(raw).ok().filter(|u| self.allows(u)).ok_or_else(|| Error::Refused(raw.to_owned()))
    }

    /// Asks for an address. Only a 200 comes back; the rest are the right error.
    pub async fn get(&self, raw: &str, accept: Option<&str>) -> Result<Response, Error> {
        self.send(raw, accept, None).await?.ok_or(Error::Status(304))
    }

    async fn send(&self, raw: &str, accept: Option<&str>, etag: Option<&str>) -> Result<Option<Response>, Error> {
        let url = self.checked(raw)?;
        let mut request = self.client.get(url);
        if let Some(accept) = accept {
            request = request.header(reqwest::header::ACCEPT, accept);
        }
        if let Some(etag) = etag.filter(|e| !e.is_empty()) {
            request = request.header(reqwest::header::IF_NONE_MATCH, etag);
        }
        let res = request.send().await?;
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
        let new_etag = res.headers().get(reqwest::header::ETAG).and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
        // Thirty releases, each with notes of up to 125 KB on GitHub's side.
        let mut list = parse_list(&read_limited(res, 4 * MAX_FEED_BYTES, &url).await?)?;
        list.truncate(100);
        Ok(Releases { list, etag: new_etag, unchanged: false })
    }

    /// Streams a download. The caller reads the body; a file is never held whole in memory.
    pub async fn download(&self, raw: &str) -> Result<Response, Error> {
        self.get(raw, Some("application/octet-stream")).await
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

/// Reads a body, stopping with an error past `limit`.
async fn read_limited(res: Response, limit: u64, what: &str) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let mut body = res.bytes_stream();
    while let Some(chunk) = body.next().await {
        let chunk = chunk?;
        if out.len() as u64 + chunk.len() as u64 > limit {
            return Err(Error::TooLarge(what.to_owned()));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Turns a 403 or 429 into the right error. GitHub also answers 403 for one repository it won't serve, which says
/// nothing about the others, so only an answer that says it is about the limit makes everything wait.
fn refused(res: &Response, now: SystemTime) -> Error {
    let header = |name: &str| res.headers().get(name).and_then(|v| v.to_str().ok()).map(str::trim);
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
