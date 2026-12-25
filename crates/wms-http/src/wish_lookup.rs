// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Titles looked up by name for someone about to wish for one, and their pictures. A device never gets a metadata
//! service's address: it gets one of this server's, made for the account that looked, and the server fetches the
//! picture and writes it again from its pixels.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, header};
use wms_api::{Outcome, Problem};
use wms_core::Viewer;
use wms_library_screens::{Suggestion, TitleLookup};
use wms_metadata::merge::TitleKind;
use wms_metadata::{Kind, LibType, SearchQuery};
use wms_screens::BoxFuture;

use crate::App;
use crate::api::{library_problem, problem};
use crate::scan::Scan;

/// Lookups one account may make in [`WINDOW`].
const MOST_LOOKUPS: usize = 20;
const WINDOW: Duration = Duration::from_secs(60);
/// How long a picture's address works, and how many are kept.
const PICTURE_KEPT: Duration = Duration::from_secs(600);
const MOST_PICTURES: usize = 500;
/// How long a search box waits for the services.
const ANSWER_WITHIN: Duration = Duration::from_secs(6);
/// The most titles answered, and the biggest picture read.
const MOST_FOUND: usize = 6;
const MAX_PICTURE: u64 = 8 << 20;

#[derive(Default)]
struct State {
    asked: HashMap<i64, VecDeque<Instant>>,
    /// By token: whose it is, the service's address, and when it was made.
    pictures: HashMap<String, (i64, String, Instant)>,
}

/// What people wishing for a title have looked up.
#[derive(Default)]
pub(crate) struct Looked(Mutex<State>);

impl Looked {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts a lookup, unless the account has made too many lately.
    pub(crate) fn may_look(&self, account: i64, now: Instant) -> bool {
        let mut state = self.state();
        let asked = state.asked.entry(account).or_default();
        while asked.front().is_some_and(|at| now.duration_since(*at) >= WINDOW) {
            asked.pop_front();
        }
        let may = asked.len() < MOST_LOOKUPS;
        if may {
            asked.push_back(now);
        }
        may
    }

    /// The token of this address for this account.
    pub(crate) fn keep(&self, account: i64, url: &str) -> Option<String> {
        let mut state = self.state();
        state.pictures.retain(|_, (_, _, at)| at.elapsed() < PICTURE_KEPT);
        let had = state.pictures.iter_mut().find(|(_, (a, u, _))| *a == account && u == url);
        if let Some((token, kept)) = had {
            kept.2 = Instant::now();
            return Some(token.clone());
        }
        if state.pictures.len() >= MOST_PICTURES {
            let oldest = state.pictures.iter().min_by_key(|(_, (_, _, at))| *at).map(|(t, _)| t.clone());
            state.pictures.remove(&oldest?);
        }
        let mut random = [0_u8; 16];
        getrandom::fill(&mut random).ok()?;
        let token: String = random.iter().map(|b| format!("{b:02x}")).collect();
        state.pictures.insert(token.clone(), (account, url.to_owned(), Instant::now()));
        Some(token)
    }

    /// The address behind a token, for the account it was made for.
    fn address(&self, account: i64, token: &str) -> Option<String> {
        let state = self.state();
        let (_, url, _) =
            state.pictures.get(token).filter(|(a, _, at)| *a == account && at.elapsed() < PICTURE_KEPT)?;
        Some(url.clone())
    }
}

/// The lookups of the wishes page, through the metadata services as the settings have them.
pub(crate) struct Lookups(pub(crate) Arc<Scan>);

impl std::fmt::Debug for Lookups {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Lookups")
    }
}

impl TitleLookup for Lookups {
    fn on(&self) -> BoxFuture<'_, bool> {
        Box::pin(async move {
            self.0
                .sources()
                .await
                .is_ok_and(|s| !s.meta.source_labels(TitleKind::Film, LibType::Movies, "movies").is_empty())
        })
    }

    fn suggest<'a>(&'a self, account: i64, words: String) -> BoxFuture<'a, Vec<Suggestion>> {
        Box::pin(async move {
            let looked = &self.0.shared.work.wishes;
            if !looked.may_look(account, Instant::now()) {
                return Vec::new();
            }
            let Ok(sources) = self.0.sources().await else { return Vec::new() };
            let query = SearchQuery::typed(TitleKind::Film, LibType::Movies, &words, None);
            let Ok(answer) = tokio::time::timeout(ANSWER_WITHIN, sources.meta.search(&query)).await else {
                return Vec::new();
            };
            let mut found: Vec<Suggestion> = Vec::new();
            for c in answer.results {
                let show = c.kind == Kind::Show;
                let known = found
                    .iter()
                    .any(|f| f.show == show && f.year == c.year && f.title.to_lowercase() == c.title.to_lowercase());
                if known || c.title.trim().is_empty() {
                    continue;
                }
                let picture = Some(c.poster.as_str())
                    .filter(|p| p.starts_with("https://") || p.starts_with("http://"))
                    .and_then(|p| looked.keep(account, p))
                    .map(|token| format!("/api/v2/pictures/wish-{token}"))
                    .unwrap_or_default();
                found.push(Suggestion { title: c.title, year: c.year, show, picture });
                if found.len() == MOST_FOUND {
                    break;
                }
            }
            found
        })
    }
}

impl App {
    /// A looked-up title's picture, for the account that looked it up.
    pub(crate) async fn wish_picture(&self, viewer: &Viewer, token: &str) -> Outcome<Response> {
        let none = || Problem::not_found().detail("There is no such picture.");
        // Limits may have been set since the address was made.
        if !viewer.account.role.is_adult() || !viewer.limits.is_none() {
            return Err(none());
        }
        let url = self.scan.shared.work.wishes.address(viewer.account.id, token).ok_or_else(none)?;
        let sources = self.scan.sources().await.map_err(problem)?;
        let kept = self.library.check_picture(&url, &sources).await.map_err(library_problem)?;
        let path = kept.strip_prefix("cache:").and_then(|name| sources.images.path_of(name).ok()).ok_or_else(none)?;
        if std::fs::metadata(&path).map_err(|_| none())?.len() > MAX_PICTURE {
            return Err(none());
        }
        let bytes = tokio::fs::read(path).await.map_err(|_| none())?;
        let (clean, ext) = wms_pictures::clean_picture(&bytes).map_err(|_| none())?;
        let kind = if ext == ".png" { "image/png" } else { "image/jpeg" };
        let mut response = clean.into_response();
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=300"));
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        Ok(response.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookups_are_counted_per_account_and_pictures_are_the_lookers_own() {
        let looked = Looked::default();
        let now = Instant::now();
        assert!((0..MOST_LOOKUPS).all(|_| looked.may_look(1, now)));
        assert!(!looked.may_look(1, now));
        assert!(looked.may_look(2, now));
        assert!(looked.may_look(1, now + WINDOW));
        let token = looked.keep(1, "https://pictures.example/a.jpg");
        let token = token.unwrap_or_default();
        assert_eq!(looked.address(1, &token).as_deref(), Some("https://pictures.example/a.jpg"));
        assert_eq!(looked.address(2, &token), None);
    }
}
