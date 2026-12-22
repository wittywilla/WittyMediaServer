// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Stream tokens: what a player or a picture is given in place of the sign-in's token.
//!
//! A player that has to put its token in a playlist's address can't send one with the pieces either, so the playlist
//! names them with a stream token. It opens only what its scope names, only for reading, for a few hours, and only
//! while the sign-in it came from lasts. A playlist in a player's cache or a log is worth little.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use crate::{Core, Error, Viewer, now};

/// How long a stream token works: long enough for a long film with a pause in it. A player that outlasts it is
/// refused and opens the playlist again.
pub const STREAM_LIFETIME: i64 = 6 * 60 * 60;

const PREFIX: &str = "st1.";

/// The first part of an address (under the API's base) that a page opens without being able to send a header.
const AREAS: [&str; 11] =
    ["items", "radio", "shows", "artwork", "hls", "music", "people", "media", "logos", "games", "logs"];

/// The parts of an address that mean a picture, a file or a stream, not a page of data.
const KINDS: [&str; 18] = [
    "stream", "file", "poster", "backdrop", "art", "image", "photo", "thumb", "hls", "preview", "download", "canvas",
    "stems", "page", "epub", "scene", "badge", "files",
];

/// Whether an address (under the API's base) is one a page opens with an `<img>`, a `<video>` or a download link, so
/// that a token may be given in the address: only for reading, and only these.
pub fn media_path(path: &str) -> bool {
    if path.contains("..") || path.len() > 512 {
        return false;
    }
    let mut parts = path.trim_start_matches('/').split('/');
    let first = parts.next().unwrap_or_default();
    AREAS.contains(&first) && (first == "hls" || parts.any(|p| KINDS.contains(&p)))
}

/// A key for signing, made fresh at every start.
pub(crate) fn new_key() -> Result<[u8; 32], Error> {
    let mut key = [0u8; 32];
    getrandom::fill(&mut key).map_err(|e| Error::Crypto(e.to_string()))?;
    Ok(key)
}

impl Core {
    fn sign_stream(&self, payload: &[u8]) -> Result<Hmac<Sha256>, Error> {
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(&self.inner.stream_key)
            .map_err(|e| Error::Crypto(e.to_string()))?;
        mac.update(payload);
        Ok(mac)
    }

    /// Makes a stream token from this sign-in for one scope: the start of the addresses it opens, such as
    /// `/items/12/stream`. Says when it ends.
    pub fn stream_token(&self, viewer: &Viewer, scope: &str) -> Result<(String, i64), Error> {
        if !scope.starts_with('/') || !media_path(&format!("{}/", scope.trim_end_matches('/'))) {
            return Err(Error::invalid("/scope", "That isn't an address a stream token can open."));
        }
        let ends = now() + STREAM_LIFETIME;
        let mut payload = ends.to_be_bytes().to_vec();
        payload.extend_from_slice(&viewer.session.to_be_bytes());
        payload.extend_from_slice(scope.as_bytes());
        let signature = self.sign_stream(&payload)?.finalize().into_bytes();
        let (payload, signature) = (URL_SAFE_NO_PAD.encode(&payload), URL_SAFE_NO_PAD.encode(signature));
        Ok((format!("{PREFIX}{payload}.{signature}"), ends))
    }

    /// Whether this is a stream token, and not a sign-in's own token.
    pub fn is_stream_token(token: &str) -> bool {
        token.starts_with(PREFIX)
    }

    /// Who a stream token is for, when it opens `path` (under the API's base): signed by this run of the server, not
    /// run out, for an address inside its scope, and from a sign-in that still lasts.
    pub async fn stream_viewer(&self, token: &str, path: &str) -> Result<Option<Viewer>, Error> {
        let Some((payload, signature)) = token.strip_prefix(PREFIX).and_then(|t| t.split_once('.')) else {
            return Ok(None);
        };
        let (Ok(payload), Ok(signature)) = (URL_SAFE_NO_PAD.decode(payload), URL_SAFE_NO_PAD.decode(signature)) else {
            return Ok(None);
        };
        if payload.len() <= 16 || self.sign_stream(&payload)?.verify_slice(&signature).is_err() {
            return Ok(None);
        }
        let (ends, rest) = payload.split_at(8);
        let (session, scope) = rest.split_at(8);
        let ends = i64::from_be_bytes(ends.try_into().map_err(|_| Error::Crypto("a stream token's end".into()))?);
        let session =
            i64::from_be_bytes(session.try_into().map_err(|_| Error::Crypto("a stream token's sign-in".into()))?);
        let scope = String::from_utf8_lossy(scope);
        if now() > ends || !media_path(path) || !path.starts_with(scope.as_ref()) {
            return Ok(None);
        }
        self.viewer_of(session).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_files_and_streams_may_carry_a_token_in_the_address() {
        for yes in
            ["/items/12/stream", "/items/12/poster", "/hls/abc/index.m3u8", "/logs/files/a.log", "/shows/3/art/1"]
        {
            assert!(media_path(yes), "{yes}");
        }
        for no in ["/me", "/sessions", "/items/12", "/items/../me/stream", "/accounts/1/limits", "/stream", ""] {
            assert!(!media_path(no), "{no}");
        }
    }
}
