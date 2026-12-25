// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Metadata sources and matching: TMDB, TheTVDB, TVmaze, AniList, Wikidata and custom agents. No database.
//!
//! [`Sources`] is built from a [`Config`] and anything that can [`Fetch`] a web address. It searches
//! every source at once, scores what comes back, and reads details, episodes, artwork, credits,
//! logos and where-to-watch listings. The pure parts (scoring, cleaning, and merging a match into
//! a title with locks, provenance, preview and undo) live in [`matching`], [`clean`] and [`merge`]
//! and need no network at all.

#![cfg_attr(test, allow(clippy::unwrap_used))]

pub mod agents;
pub mod anilist;
pub mod artists;
pub mod certificate;
pub mod clean;
pub mod config;
pub mod error;
pub mod fetch;
pub mod find_extras;
pub mod http;
pub mod jv;
mod language;
pub mod limits;
pub mod listings;
pub mod logos;
pub mod lookups;
pub mod matching;
pub mod merge;
pub mod model;
pub mod musicbrainz;
pub mod pull;
pub mod sources;
pub mod text;
pub mod tmdb;
pub mod tvdb;
pub mod tvmaze;
pub mod wikidata;

pub use config::{Config, Pacing, Secret, TitleLang, Urls};
pub use error::{Error, Result};
pub use fetch::{Fetch, FetchError, FixtureFetch, Request, Response};
pub use http::HttpFetch;
pub use model::{Candidate, CreditIn, Details, EpisodeMeta, Episodes, Kind, LibType, Source};
pub use sources::{Kept, SearchQuery, SearchResult, Sources};

#[cfg(test)]
mod tests;
