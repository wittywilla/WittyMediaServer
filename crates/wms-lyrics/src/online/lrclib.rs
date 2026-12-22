// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! LRCLIB (<https://lrclib.net>): a free, open database of timed lyrics with no key and no account, or the owner's
//! own copy of it.

use serde::Deserialize;
use url::form_urlencoded::Serializer;
use wms_metadata::Fetch;

use super::{Found, OnlineError, Provider, Query, Reply, best_match, get_json};

/// The public service.
pub(super) const HOME: &str = "https://lrclib.net";
/// The most search results taken.
const MAX_RESULTS: usize = 30;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[derive(Default)]
struct Record {
    id: i64,
    track_name: Option<String>,
    artist_name: Option<String>,
    album_name: Option<String>,
    duration: Option<f64>,
    instrumental: Option<bool>,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

impl Record {
    fn found(self, provider: Provider) -> Found {
        Found {
            provider,
            id: self.id.to_string(),
            title: self.track_name.unwrap_or_default(),
            artist: self.artist_name.unwrap_or_default(),
            album: self.album_name.unwrap_or_default(),
            duration_ms: self.duration.filter(|d| d.is_finite() && *d > 0.0).map(|d| (d * 1000.0) as i64),
            synced: self.synced_lyrics.unwrap_or_default(),
            plain: self.plain_lyrics.unwrap_or_default(),
            instrumental: self.instrumental.unwrap_or_default(),
        }
    }
}

fn name(provider: Provider) -> &'static str {
    if provider == Provider::Mirror { "your LRCLIB server" } else { "LRCLIB" }
}

fn record<T: serde::de::DeserializeOwned>(v: serde_json::Value, provider: Provider) -> Result<T, OnlineError> {
    serde_json::from_value(v).map_err(|_| OnlineError::Unreadable(name(provider)))
}

pub(super) async fn get(
    fetch: &dyn Fetch,
    base: &str,
    provider: Provider,
    q: &Query,
) -> Result<Option<Found>, OnlineError> {
    // The serializer isn't `Send`, so it is gone before anything is awaited.
    let url = {
        let mut v = Serializer::new(String::new());
        v.append_pair("artist_name", &q.artist).append_pair("track_name", &q.title);
        if !q.album.is_empty() {
            v.append_pair("album_name", &q.album);
        }
        if let Some(sec) = q.seconds() {
            v.append_pair("duration", &sec.to_string());
        }
        format!("{base}/api/get?{}", v.finish())
    };
    if let Reply::Json(json) = get_json(fetch, url, name(provider)).await? {
        let found = record::<Record>(json, provider)?.found(provider);
        if found.says_something() {
            return Ok(Some(found));
        }
    }
    // The exact lookup wants album and length to match. Tags often differ, so search, and keep only a result of
    // about the same length.
    Ok(best_match(search(fetch, base, provider, q, "").await?, q))
}

pub(super) async fn search(
    fetch: &dyn Fetch,
    base: &str,
    provider: Provider,
    q: &Query,
    words: &str,
) -> Result<Vec<Found>, OnlineError> {
    let url = {
        let mut v = Serializer::new(String::new());
        if words.trim().is_empty() {
            v.append_pair("track_name", &q.title);
            if !q.artist.is_empty() {
                v.append_pair("artist_name", &q.artist);
            }
        } else {
            v.append_pair("q", words.trim());
        }
        format!("{base}/api/search?{}", v.finish())
    };
    match get_json(fetch, url, name(provider)).await? {
        Reply::Json(json) => {
            let rows: Vec<Record> = record(json, provider)?;
            Ok(rows.into_iter().take(MAX_RESULTS).map(|r| r.found(provider)).collect())
        }
        Reply::Missing => Err(OnlineError::Unreachable(name(provider))),
    }
}

pub(super) async fn by_id(
    fetch: &dyn Fetch,
    base: &str,
    provider: Provider,
    id: &str,
) -> Result<Option<Found>, OnlineError> {
    // Only a number goes into the address.
    let Ok(id) = id.parse::<i64>() else { return Ok(None) };
    match get_json(fetch, format!("{base}/api/get/{id}"), name(provider)).await? {
        Reply::Json(json) => Ok(Some(record::<Record>(json, provider)?.found(provider))),
        Reply::Missing => Ok(None),
    }
}
