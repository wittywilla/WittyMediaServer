// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the sources are built from: keys, switches, addresses and pacing.

use std::fmt;
use std::time::Duration;

use crate::agents::Agent;

/// A key or PIN. Never shown: `Debug` and `Display` hide it, and errors are scrubbed with
/// [`Secret::scrub`].
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Wraps a key (surrounding spaces are dropped).
    pub fn new(s: impl Into<String>) -> Self {
        Secret(s.into().trim().to_string())
    }
    /// The key, for the one place that sends it.
    pub fn expose(&self) -> &str {
        &self.0
    }
    /// Whether there is no key.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// Takes the key out of a piece of text, wherever it appears.
    pub fn scrub(&self, text: &str) -> String {
        if self.0.is_empty() { text.to_string() } else { text.replace(&self.0, "***") }
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_empty() { "Secret(empty)" } else { "Secret(***)" })
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// Which title an AniList answer is named by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TitleLang {
    /// English where there is one (the default).
    #[default]
    English,
    /// Romaji.
    Romaji,
    /// The native script.
    Native,
}

impl TitleLang {
    /// Reads the `animeTitles` setting.
    pub fn parse(s: &str) -> Self {
        match s {
            "romaji" => TitleLang::Romaji,
            "native" => TitleLang::Native,
            _ => TitleLang::English,
        }
    }
}

/// The gap each service asks for between requests.
#[derive(Debug, Clone, Copy)]
pub struct Pacing {
    /// AniList: about 30 a minute.
    pub anilist: Duration,
    /// TVmaze: 20 per 10 seconds.
    pub tvmaze: Duration,
    /// Wikimedia: one at a time with a short gap.
    pub wikimedia: Duration,
    /// The least wait after a "too many requests" before trying again.
    pub retry_floor: Duration,
}

impl Default for Pacing {
    fn default() -> Self {
        Pacing {
            anilist: Duration::from_millis(2100),
            tvmaze: Duration::from_millis(520),
            wikimedia: Duration::from_millis(200),
            retry_floor: Duration::from_secs(2),
        }
    }
}

impl Pacing {
    /// No waiting, for tests.
    pub fn off() -> Self {
        Pacing {
            anilist: Duration::ZERO,
            tvmaze: Duration::ZERO,
            wikimedia: Duration::ZERO,
            retry_floor: Duration::ZERO,
        }
    }
}

/// Everything a [`crate::Sources`] is built from.
#[derive(Debug, Clone)]
pub struct Config {
    /// The TMDB key (a short v3 key or a long v4 read token). Without it there is no TMDB.
    pub tmdb_key: Option<Secret>,
    /// TheTVDB key and PIN (the PIN only for user-supported keys).
    pub tvdb: Option<(Secret, Secret)>,
    /// Whether TVmaze is used (default on).
    pub tvmaze_on: bool,
    /// Whether Wikidata is used for films when there is no TMDB key (default on).
    pub wikidata_on: bool,
    /// Which AniList title language to show.
    pub anime_titles: TitleLang,
    /// The owner's custom agents, in order.
    pub agents: Vec<Agent>,
    /// The country whose certificates are kept (`US` by default).
    pub rating_country: String,
    /// The language of descriptions and posters, such as `de` or `pt-BR`. Empty or English asks for nothing more.
    pub language: String,
    /// Gaps between requests.
    pub pacing: Pacing,
    /// Where each service lives. Replaced in tests.
    pub urls: Urls,
}

/// The services' addresses.
#[derive(Debug, Clone)]
pub struct Urls {
    /// TMDB API.
    pub tmdb: String,
    /// TMDB image host.
    pub tmdb_image: String,
    /// TheTVDB API.
    pub tvdb: String,
    /// TVmaze API.
    pub tvmaze: String,
    /// AniList GraphQL.
    pub anilist: String,
    /// Wikidata API.
    pub wikidata: String,
    /// Wikimedia Commons API.
    pub commons: String,
    /// English Wikipedia page summaries.
    pub wikipedia_summary: String,
}

impl Default for Urls {
    fn default() -> Self {
        Urls {
            tmdb: "https://api.themoviedb.org/3".into(),
            tmdb_image: "https://image.tmdb.org/t/p/".into(),
            tvdb: "https://api4.thetvdb.com/v4".into(),
            tvmaze: "https://api.tvmaze.com".into(),
            anilist: "https://graphql.anilist.co".into(),
            wikidata: "https://www.wikidata.org/w/api.php".into(),
            commons: "https://commons.wikimedia.org/w/api.php".into(),
            wikipedia_summary: "https://en.wikipedia.org/api/rest_v1/page/summary/".into(),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            tmdb_key: None,
            tvdb: None,
            tvmaze_on: true,
            wikidata_on: true,
            anime_titles: TitleLang::English,
            agents: vec![],
            rating_country: "US".into(),
            language: String::new(),
            pacing: Pacing::default(),
            urls: Urls::default(),
        }
    }
}

impl Config {
    /// The language to lay over the English one, when another is chosen.
    pub(crate) fn other_language(&self) -> Option<&str> {
        let tag = self.language.as_str();
        (!tag.is_empty() && crate::language::short(tag) != "en").then_some(tag)
    }
    /// The TMDB key, if one is set.
    pub fn tmdb(&self) -> Option<&Secret> {
        self.tmdb_key.as_ref().filter(|k| !k.is_empty())
    }
    /// The TheTVDB key and PIN, if a key is set.
    pub fn tvdb_key(&self) -> Option<&(Secret, Secret)> {
        self.tvdb.as_ref().filter(|(k, _)| !k.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_never_show() {
        let c = Config {
            tmdb_key: Some(Secret::new("abc123secret")),
            tvdb: Some((Secret::new("tvdbsecret"), Secret::new("1234"))),
            ..Default::default()
        };
        let shown = format!("{c:?}");
        assert!(!shown.contains("abc123secret") && !shown.contains("tvdbsecret") && !shown.contains("1234"), "{shown}");
        assert_eq!(Secret::new("abc").scrub("a failure for key abc here"), "a failure for key *** here");
        assert_eq!(format!("{}", Secret::new("abc")), "***");
    }
}
