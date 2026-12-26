// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The lookups a scan makes on its own (LIB-033 to LIB-035, LIB-127), artwork choices (LIB-121)
//! and credits for titles matched before credits existed (LIB-122).

use std::collections::BTreeSet;

use crate::error::{Error, Result};
use crate::merge::{MatchState, TitleKind, TitleState};
use crate::model::{ArtCandidate, CreditIn, Details, Kind, LibType, Source};
use crate::sources::Sources;

/// How far a network-facts fill has got.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FactsProgress {
    /// Running now.
    pub running: bool,
    /// Shows to do.
    pub total: u64,
    /// Done.
    pub done: u64,
    /// Shows that got something.
    pub found: u64,
}

/// What the owner's picture chooser can offer for a title.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArtworkChoices {
    /// Posters, best first.
    pub posters: Vec<ArtCandidate>,
    /// Backdrops.
    pub backdrops: Vec<ArtCandidate>,
    /// Banners.
    pub banners: Vec<ArtCandidate>,
    /// Logos.
    pub logos: Vec<ArtCandidate>,
}

impl Sources {
    /// A film's details found by name (and year) when a library is scanned (LIB-035): TMDB when a
    /// key is set (the first result of the year, else the first result without the year); else
    /// Wikidata when it is on. `NotFound` when neither knows it.
    pub async fn lookup_film(&self, name: &str, year: Option<i32>) -> Result<Details> {
        if self.cfg.tmdb().is_some() {
            let mut found = self.tmdb_search_movies_year(name, year).await?;
            if found.is_empty() && year.is_some() {
                found = self.tmdb_search_movies_year(name, None).await?;
            }
            let first = found.first().ok_or(Error::NotFound)?;
            return self.details(&Source::Tmdb, &first.id).await;
        }
        if self.cfg.wikidata_on {
            return self.lookup_film_wikidata(name, year).await;
        }
        Err(Error::NotAvailable("a movie source".into()))
    }

    /// What Wikidata and Wikipedia say of a film found by name (and year).
    pub async fn lookup_film_wikidata(&self, name: &str, year: Option<i32>) -> Result<Details> {
        Ok(crate::clean::clean_details(self.wikidata_film(name, year).await?))
    }

    /// A show's series details found by name (LIB-033): AniList for anime libraries; else TheTVDB
    /// when a key is set; else TVmaze when it is on.
    pub async fn lookup_series(&self, lib: LibType, name: &str, year: Option<i32>) -> Result<Details> {
        let d = if lib == LibType::Anime {
            self.anilist_find(name, year).await?
        } else if self.cfg.tvdb_key().is_some() {
            let ids = self.tvdb_search_ids(name, year).await?;
            let id = ids.first().ok_or(Error::NotFound)?;
            self.tvdb_series(id).await?
        } else if self.cfg.tvmaze_on {
            self.tvmaze_find(name, year).await?
        } else {
            return Err(Error::NotAvailable("a show source".into()));
        };
        Ok(crate::clean::clean_details(d))
    }

    /// The show's episodes from whichever source a show was matched with, or found by name.
    pub async fn series_episodes(
        &self,
        lib: LibType,
        source: Option<&Source>,
        id: &str,
    ) -> Result<crate::model::Episodes> {
        match source {
            Some(s) => self.episodes(s, id).await,
            None if lib == LibType::Anime => self.episodes(&Source::Anilist, id).await,
            None if self.cfg.tvdb_key().is_some() => self.episodes(&Source::Tvdb, id).await,
            None => self.episodes(&Source::Tvmaze, id).await,
        }
    }

    /// The network and air slot of a show (LIB-127): its match's source when it has one; else, for a
    /// show with no match, a search by name. `None` when nothing says (that show is then not asked
    /// again by the caller).
    pub async fn lookup_facts(
        &self,
        lib: LibType,
        provider: Option<&(Source, String)>,
        title: &str,
        year: Option<i32>,
    ) -> Option<Details> {
        if let Some((s, id)) = provider
            && !id.is_empty()
            && self.is_available(s)
        {
            return self.details(s, id).await.ok();
        }
        if provider.is_some() {
            return None;
        }
        self.lookup_series(lib, title, year).await.ok()
    }

    /// Fills only what a title is missing with these facts: an owner's edits and NFO files win.
    /// Returns whether anything was learned.
    pub fn merge_network_facts(
        network: &mut String,
        air_days: &mut Vec<String>,
        air_time: &mut String,
        d: &Details,
    ) -> bool {
        let had = network.clone();
        if network.is_empty() {
            *network = d.network.clone();
        }
        *air_days = d.air_days.clone();
        *air_time = d.air_time.clone();
        *network != had || !air_time.is_empty()
    }

    /// Pictures every source offers for a title matched with `source`/`id`, for the picker.
    pub async fn artwork(&self, source: &Source, id: &str) -> Result<ArtworkChoices> {
        let d = self.details(source, id).await?;
        let mk = |l: &[String], single: &str| -> Vec<ArtCandidate> {
            let mut seen = BTreeSet::new();
            let mut out = Vec::new();
            for u in l.iter().map(String::as_str).chain(std::iter::once(single)) {
                if !u.is_empty() && seen.insert(u.to_string()) {
                    out.push(ArtCandidate { url: u.to_string(), source: source.clone() });
                }
            }
            out
        };
        Ok(ArtworkChoices {
            posters: mk(&d.posters, &d.poster),
            backdrops: mk(&d.backdrops, &d.backdrop),
            banners: mk(&d.banners, &d.banner),
            logos: mk(&d.logos, &d.logo),
        })
    }

    /// The people of a title matched with a service, for one matched before credits existed
    /// (LIB-122): from TMDB, TheTVDB or TVmaze. Other sources have no people to give.
    pub async fn credits(&self, source: &Source, id: &str) -> Result<Vec<CreditIn>> {
        match source {
            Source::Tmdb => self.tmdb_movie_credits(id).await,
            Source::TmdbTv => Ok(self.details(source, id).await?.credits),
            Source::Tvdb => Ok(self.tvdb_series_people(id).await?.0),
            Source::Tvmaze => self.tvmaze_show_credits(id).await,
            _ => Err(Error::NotAvailable(source.label())),
        }
    }

    /// Searches TMDB for films, narrowing by year when one is given.
    pub(crate) async fn tmdb_search_movies_year(
        &self,
        name: &str,
        year: Option<i32>,
    ) -> Result<Vec<crate::model::Candidate>> {
        match year {
            Some(y) => {
                let v = self
                    .tmdb_get("/search/movie", &[("query", name), ("include_adult", "false"), ("year", &y.to_string())])
                    .await?;
                Ok(crate::jv::arr(crate::jv::at(&v, "results")).iter().map(|r| self.tmdb_movie_candidate(r)).collect())
            }
            None => self.tmdb_search_movies(name).await,
        }
    }
}

/// How sure the stored match is, 0 to 100, and the reasons.
pub fn confidence_for(t: &TitleState, file_name: &str, file_year: Option<i32>, lib: LibType) -> (u8, Vec<String>) {
    let kind = if t.kind == TitleKind::Show { Kind::Show } else { Kind::Movie };
    let year = t.field("year").parse::<i32>().ok();
    let want_year = file_year;
    crate::matching::score_match(file_name, want_year, lib, t.field("title"), year, kind)
}

/// The state a title shows in the match queue: `manual`, `none`, `unmatched`, `low` (under the
/// review threshold) or `ok`.
pub fn state_of(t: &TitleState, confidence: u8) -> &'static str {
    match t.meta.match_state {
        MatchState::Manual => "manual",
        MatchState::None => "none",
        _ if t.provider.is_none() => "unmatched",
        _ if confidence < crate::matching::REVIEW_BELOW => "low",
        _ => "ok",
    }
}
