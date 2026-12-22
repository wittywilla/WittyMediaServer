// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! MusicBrainz (CC0 data) and the Cover Art Archive: the year and the cover of an album. Only the album's and the
//! artist's names are told. No key is needed; callers ask no more than once a second.

use serde::Deserialize;

use crate::fetch::{Fetch, Request};

/// Where albums are searched.
pub const SEARCH_URL: &str = "https://musicbrainz.org/ws/2/release-group";
/// Where their covers are, the album's id and a size after it.
pub const COVER_URL: &str = "https://coverartarchive.org/release-group/";
const AGENT: &str = "WittyMediaServer/0.10 (https://github.com/wittywilla/WittyMediaServer)";
/// The least score, of 100, a result has to have.
const SURE: u32 = 90;

/// An album as MusicBrainz knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Album {
    /// Its id.
    pub id: String,
    /// The year it first came out.
    pub year: Option<u16>,
}

/// The service didn't answer, or not in a way that can be read. Asked again another time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unanswered;

#[derive(Deserialize, Default)]
#[serde(default)]
struct Found {
    #[serde(rename = "release-groups")]
    groups: Vec<Group>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Group {
    id: String,
    score: u32,
    title: String,
    #[serde(rename = "first-release-date")]
    released: String,
    #[serde(rename = "artist-credit")]
    credit: Vec<Credit>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Credit {
    name: String,
}

/// A name with only what tells it apart: letters and figures, small, without what stands in brackets.
fn fold(name: &str) -> String {
    let mut depth = 0u32;
    let mut out = String::new();
    for c in name.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            c if depth == 0 && c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ => {}
        }
    }
    out
}

fn quoted(words: &str) -> String {
    format!("\"{}\"", words.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Whether an id is safe to put in an address: a UUID.
fn is_id(id: &str) -> bool {
    id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// The address of an album's front cover, 500 pixels across.
pub fn cover_address(id: &str) -> Option<String> {
    is_id(id).then(|| format!("{COVER_URL}{id}/front-500"))
}

/// The album of this name by this artist. Nothing when no result is surely it.
pub async fn album(fetch: &dyn Fetch, artist: &str, title: &str) -> Result<Option<Album>, Unanswered> {
    let (want_title, want_artist) = (fold(title), fold(artist));
    if want_title.is_empty() || want_artist.is_empty() {
        return Ok(None);
    }
    let query = format!("releasegroup:{} AND artist:{}", quoted(title), quoted(artist));
    let address = url::Url::parse_with_params(SEARCH_URL, [("query", query.as_str()), ("fmt", "json"), ("limit", "5")])
        .map_err(|_| Unanswered)?;
    let request = Request::get(address.as_str()).header("User-Agent", AGENT).max_bytes(1 << 20);
    let answer = fetch.fetch(request).await.map_err(|_| Unanswered)?;
    if answer.status != 200 {
        return Err(Unanswered);
    }
    let found: Found = serde_json::from_slice(&answer.body).map_err(|_| Unanswered)?;
    let sure = found.groups.into_iter().find(|g| {
        g.score >= SURE
            && is_id(&g.id)
            && fold(&g.title) == want_title
            && g.credit.iter().any(|c| fold(&c.name) == want_artist)
    });
    Ok(sure.map(|g| Album {
        year: g.released.get(..4).and_then(|y| y.parse().ok()).filter(|y| *y > 1800),
        id: g.id,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_compared_without_case_marks_or_brackets() {
        assert_eq!(fold("Paper Boats (Deluxe Edition)"), "paperboats");
        assert_eq!(fold("paper-boats!"), "paperboats");
    }

    #[test]
    fn only_an_id_goes_into_an_address() {
        assert!(cover_address("../../etc").is_none());
        assert!(cover_address("0123abcd-0123-abcd-0123-0123456789ab").is_some());
    }
}
