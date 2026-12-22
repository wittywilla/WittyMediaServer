// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Fetching a pinned file to disk, piece by piece so it is never held in memory, and refusing it
//! unless its SHA-256 is the pinned one.

use std::future::Future;
use std::io::Read;
use std::path::Path;
use std::pin::Pin as Pinned;

use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::error::{Error, Result};
use crate::pins::Pin;

/// How far a download is: bytes so far, and the whole length when the other side said.
pub type OnBytes<'a> = dyn Fn(u64, Option<u64>) + Send + Sync + 'a;

/// Puts what is at an address into a file. The one door to the internet for the install, so tests
/// can answer from files of their own.
pub trait Downloader: Send + Sync {
    /// Writes at most `max` bytes of `url` to `to`.
    fn download<'a>(
        &'a self,
        url: &'a str,
        to: &'a Path,
        max: u64,
        progress: &'a OnBytes<'a>,
    ) -> Pinned<Box<dyn Future<Output = Result<()>> + Send + 'a>>;
}

/// The program's HTTP client. Follows a few `https` redirects (releases are kept on another host).
pub struct HttpDownloader {
    client: wms_net::Client,
}

impl HttpDownloader {
    /// A client with the system's proxy and certificates.
    pub fn new() -> Result<HttpDownloader> {
        let options = wms_net::Options::new("WittyMediaServer");
        let client = wms_net::Client::new(options).map_err(|e| Error::Install(e.to_string()))?;
        Ok(HttpDownloader { client })
    }

    async fn get(&self, url: &str, to: &Path, max: u64, progress: &OnBytes<'_>) -> Result<()> {
        let net = |e: wms_net::Error| Error::Install(e.to_string());
        let uri: http::Uri = url.parse().map_err(|_| Error::Install("a bad address".into()))?;
        let host = uri.host().unwrap_or("?").to_owned();
        let redirects = wms_net::Redirects { max: 5, allow: std::sync::Arc::new(|u| u.scheme_str() == Some("https")) };
        let res = self.client.send(wms_net::Request::get(uri).follow(redirects)).await.map_err(net)?;
        if !res.status().is_success() {
            return Err(Error::Install(format!("{host} answered {}", res.status())));
        }
        let total = res.content_length();
        let mut body = res.into_body().limit(max);
        let mut file = tokio::fs::File::create(to).await?;
        let mut done = 0u64;
        while let Some(piece) = body.chunk().await.map_err(net)? {
            file.write_all(&piece).await?;
            done += piece.len() as u64;
            progress(done, total);
        }
        file.flush().await?;
        Ok(())
    }
}

impl Downloader for HttpDownloader {
    fn download<'a>(
        &'a self,
        url: &'a str,
        to: &'a Path,
        max: u64,
        progress: &'a OnBytes<'a>,
    ) -> Pinned<Box<dyn Future<Output = Result<()>> + Send + 'a>> {
        Box::pin(self.get(url, to, max, progress))
    }
}

/// The SHA-256 of a file, in hex, read a piece at a time.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 128 << 10];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hex(&hash.finalize()))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Downloads a pinned file to `to`. A file that isn't what was pinned is removed.
pub async fn fetch_pinned(
    downloader: &dyn Downloader,
    pin: &Pin,
    to: &Path,
    max: u64,
    progress: &OnBytes<'_>,
) -> Result<()> {
    if let Some(dir) = to.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    let got = match downloader.download(&pin.url, to, max, progress).await {
        Ok(()) => {
            let path = to.to_owned();
            tokio::task::spawn_blocking(move || sha256_file(&path)).await.map_err(std::io::Error::other)?
        }
        Err(e) => {
            let _ = tokio::fs::remove_file(to).await;
            return Err(e);
        }
    };
    if got? != pin.sha256 {
        let _ = tokio::fs::remove_file(to).await;
        return Err(Error::Checksum(pin.name.clone()));
    }
    Ok(())
}
