// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Musixmatch, with the owner's key. Lyrics need one of its paid plans; a refusal comes back as
//! [`OnlineError::NeedsPlan`]. Timed lyrics come from its subtitle service, words alone from its lyrics service.
//! It matches one song at a time and has no ids to ask again by, so a result's id is what was asked.

use serde_json::Value;
use url::form_urlencoded::{Serializer, parse};
use wms_metadata::Fetch;

use super::{Found, OnlineError, Provider, Query, Reply, get_json};

const HOME: &str = "https://api.musixmatch.com/ws/1.1";
const NAME: &str = "Musixmatch";

/// One call; `None` when it has nothing.
async fn call(fetch: &dyn Fetch, key: &str, path: &str, q: &Query) -> Result<Option<Value>, OnlineError> {
    // The serializer isn't `Send`, so it is gone before anything is awaited.
    let url = {
        let mut v = Serializer::new(String::new());
        v.append_pair("apikey", key).append_pair("format", "json");
        v.append_pair("q_track", &q.title).append_pair("q_artist", &q.artist);
        if let Some(sec) = q.seconds() {
            v.append_pair("f_subtitle_length", &sec.to_string()).append_pair("f_subtitle_length_max_deviation", "4");
        }
        format!("{HOME}/{path}?{}", v.finish())
    };
    let Reply::Json(mut json) = get_json(fetch, url, NAME).await? else {
        return Err(OnlineError::Unreachable(NAME));
    };
    // The real status is inside the answer.
    match json["message"]["header"]["status_code"].as_i64() {
        Some(200) => Ok(Some(json["message"]["body"].take())),
        Some(404) => Ok(None),
        Some(401..=403) => Err(OnlineError::NeedsPlan),
        Some(_) => Err(OnlineError::Unreachable(NAME)),
        None => Err(OnlineError::Unreadable(NAME)),
    }
}

pub(super) async fn get(fetch: &dyn Fetch, key: &str, q: &Query) -> Result<Option<Found>, OnlineError> {
    let mut found = Found {
        provider: Provider::Musixmatch,
        id: id_of(q),
        title: q.title.clone(),
        artist: q.artist.clone(),
        album: q.album.clone(),
        duration_ms: q.duration_ms,
        synced: String::new(),
        plain: String::new(),
        instrumental: false,
    };
    // A plan may have the words and not their timing.
    match call(fetch, key, "matcher.subtitle.get", q).await {
        Ok(body) => {
            let subtitle = body.as_ref().and_then(|b| b["subtitle"]["subtitle_body"].as_str()).unwrap_or_default();
            if !subtitle.trim().is_empty() {
                found.synced = subtitle.to_string();
                return Ok(Some(found));
            }
        }
        Err(OnlineError::NeedsPlan) => {}
        Err(e) => return Err(e),
    }
    let Some(body) = call(fetch, key, "matcher.lyrics.get", q).await? else { return Ok(None) };
    found.plain = body["lyrics"]["lyrics_body"].as_str().unwrap_or_default().to_string();
    found.instrumental = body["lyrics"]["instrumental"].as_i64() == Some(1);
    Ok(found.says_something().then_some(found))
}

fn id_of(q: &Query) -> String {
    let mut v = Serializer::new(String::new());
    v.append_pair("artist", &q.artist).append_pair("title", &q.title);
    if let Some(d) = q.duration_ms {
        v.append_pair("length", &d.to_string());
    }
    v.finish()
}

pub(super) async fn search(fetch: &dyn Fetch, key: &str, q: &Query) -> Result<Vec<Found>, OnlineError> {
    if q.title.trim().is_empty() {
        return Ok(Vec::new());
    }
    Ok(get(fetch, key, q).await?.into_iter().collect())
}

pub(super) async fn by_id(fetch: &dyn Fetch, key: &str, id: &str) -> Result<Option<Found>, OnlineError> {
    if id.len() > 4096 {
        return Ok(None);
    }
    let mut q = Query::default();
    for (name, value) in parse(id.as_bytes()) {
        match &*name {
            "artist" => q.artist = value.into_owned(),
            "title" => q.title = value.into_owned(),
            "length" => q.duration_ms = value.parse().ok(),
            _ => {}
        }
    }
    if q.title.is_empty() {
        return Ok(None);
    }
    get(fetch, key, &q).await
}
