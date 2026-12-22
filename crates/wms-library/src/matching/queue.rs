// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The match queue (LIB-049) and the background search for matches (LIB-050).

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use wms_core::Change;
use wms_db::rusqlite::{Connection, params};
use wms_metadata::merge::{MatchState, TitleKind};
use wms_metadata::sources::pick_suggestions;
use wms_metadata::{Candidate, lookups};

use crate::describe::Sources;
use crate::describe::run::{Inputs, read_inputs};
use crate::describe::store;
use crate::{Error, Library, now};

/// How sure the stored match of a title is, 0 to 100, and why (LIB-049): 100 for a chosen match or a "no match"
/// answer, 0 for a title with no match, otherwise the score of its name and year against the file's.
pub(crate) fn confidence_of(inp: &Inputs) -> (u8, Vec<String>) {
    let t = &inp.title.state;
    match t.meta.match_state {
        MatchState::Manual => (100, vec!["You chose this match".into()]),
        MatchState::None => (100, vec!["You said it has no match".into()]),
        MatchState::Auto if t.provider.is_none() => (0, vec!["No source has placed it yet".into()]),
        MatchState::Auto => lookups::confidence_for(t, &inp.file_name, inp.file_year, inp.lib.lib),
    }
}

/// What to list.
#[derive(Debug, Clone, Default)]
pub struct QueueQuery {
    /// Only this library.
    pub library: Option<i64>,
    /// Only this state: `unmatched`, `low`, `ok`, `manual` or `none`. Empty or `review`: what needs a look (`unmatched` and `low`); `all` is everything.
    pub state: Option<String>,
    /// Only titles whose name or file name holds this text, in any case.
    pub search: Option<String>,
    /// At most this many (1 to 500, default 100).
    pub limit: Option<usize>,
    /// Rows to skip.
    pub offset: usize,
}

/// One title in the queue.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QueueRow {
    /// Its number.
    pub id: i64,
    /// Its library.
    pub library_id: i64,
    /// `movie` or `show`.
    pub kind: String,
    /// Its title now.
    pub title: String,
    /// Its year now.
    pub year: Option<i32>,
    /// The name its file or folder suggests.
    pub file_name: String,
    /// The service of its match.
    pub provider: Option<String>,
    /// `unmatched`, `low`, `ok`, `manual` or `none`.
    pub state: String,
    /// How sure, 0 to 100.
    pub confidence: u8,
    /// Why, in words.
    pub reasons: Vec<String>,
    /// What the background search found.
    pub suggestions: Vec<Candidate>,
    /// The id of its match at its service.
    pub provider_id: Option<String>,
    /// Its service's name, for showing.
    pub source_label: Option<String>,
    /// Its page at the service.
    pub url: Option<String>,
    /// Its picture now.
    pub poster: String,
    /// When it last changed.
    pub updated_at: i64,
}

/// A page of the queue.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MatchQueue {
    /// The rows.
    pub rows: Vec<QueueRow>,
    /// How many there are in all.
    pub total: usize,
    /// How many titles each tab holds, before the search: `review`, `unmatched`, `low`, `ok`, `manual`, `none`, `all`.
    pub counts: std::collections::BTreeMap<String, usize>,
}

/// How a background search is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SuggestStatus {
    /// Running now.
    pub running: bool,
    /// The library; `None` is every library.
    pub library: Option<i64>,
    /// Titles to do.
    pub total: usize,
    /// Done.
    pub done: usize,
    /// Titles that got suggestions.
    pub found: usize,
}

/// What a background search did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SuggestReport {
    /// Titles looked at.
    pub looked: usize,
    /// Titles that got at least one suggestion.
    pub found: usize,
    /// Titles whose sources couldn't answer, so they are asked again next time.
    pub failed: usize,
    /// It was cut short.
    pub stopped: bool,
}

impl Library {
    /// How the background search is doing, for this library instance.
    pub fn suggest_status(&self) -> SuggestStatus {
        self.state.suggest.lock().map(|s| *s).unwrap_or_default()
    }

    fn set_suggest(&self, f: impl FnOnce(&mut SuggestStatus)) {
        if let Ok(mut s) = self.state.suggest.lock() {
            f(&mut s);
        }
    }
}

/// Titles of a library (or of every library) that are looked up, by id.
fn queue_ids(c: &Connection, library: Option<i64>) -> Result<Vec<i64>, Error> {
    let mut sql = String::from(
        "SELECT i.id FROM items i JOIN libraries l ON l.id = i.library_id
         WHERE i.kind IN ('movie', 'show') AND i.missing = 0 AND l.kind IN ('movies', 'discs', 'shows', 'anime')",
    );
    if library.is_some() {
        sql.push_str(" AND i.library_id = ?1");
    }
    sql.push_str(" ORDER BY i.sort_title, i.id");
    let mut stmt = c.prepare(&sql)?;
    let rows = if let Some(l) = library {
        stmt.query_map([l], |r| r.get(0))?.collect::<Result<_, _>>()?
    } else {
        stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    Ok(rows)
}

fn row_of(inp: &Inputs, updated_at: i64) -> QueueRow {
    let (confidence, reasons) = confidence_of(inp);
    let t = &inp.title.state;
    QueueRow {
        id: inp.title.id,
        library_id: inp.title.library_id,
        kind: if t.kind == TitleKind::Show { "show" } else { "movie" }.into(),
        title: t.field("title").into(),
        year: t.field("year").parse().ok(),
        file_name: inp.file_name.clone(),
        provider: t.provider.as_ref().map(|(s, _)| s.as_str()),
        state: lookups::state_of(t, confidence).into(),
        confidence,
        reasons,
        suggestions: t.meta.suggestions.clone(),
        provider_id: t.provider.as_ref().map(|(_, id)| id.clone()),
        source_label: t.provider.as_ref().map(|(s, _)| s.label()),
        url: t.provider.as_ref().map(|(s, id)| wms_metadata::matching::source_url(s, id)).filter(|u| !u.is_empty()),
        poster: t.field("poster").into(),
        updated_at,
    }
}

fn updated_at(c: &Connection, id: i64) -> i64 {
    c.query_row("SELECT updated_at FROM items WHERE id = ?1", [id], |r| r.get(0)).unwrap_or(0)
}

impl Library {
    /// The titles that need a look, by state, with the confidence in each match and why (LIB-049).
    pub async fn match_queue(&self, q: QueueQuery) -> Result<MatchQueue, Error> {
        self.db
            .read(move |c| {
                let want = |s: &str| match q.state.as_deref() {
                    None | Some("") | Some("review") | Some("needs-look") => s == "unmatched" || s == "low",
                    Some("all") => true,
                    Some(w) => w == s,
                };
                let limit = q.limit.unwrap_or(100).clamp(1, 500);
                let search = q.search.as_deref().map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty());
                let mut counts: std::collections::BTreeMap<String, usize> =
                    ["review", "unmatched", "low", "ok", "manual", "none", "all"]
                        .iter()
                        .map(|k| ((*k).to_owned(), 0))
                        .collect();
                let mut shown = Vec::new();
                for id in queue_ids(c, q.library)? {
                    let inp = match read_inputs(c, id) {
                        Ok(i) => i,
                        Err(Error::NotFound | Error::Invalid { .. }) => continue,
                        Err(e) => return Err(e),
                    };
                    let row = row_of(&inp, updated_at(c, id));
                    *counts.entry("all".into()).or_default() += 1;
                    *counts.entry(row.state.clone()).or_default() += 1;
                    if row.state == "unmatched" || row.state == "low" {
                        *counts.entry("review".into()).or_default() += 1;
                    }
                    if !want(&row.state) {
                        continue;
                    }
                    if let Some(t) = &search
                        && !row.title.to_lowercase().contains(t.as_str())
                        && !row.file_name.to_lowercase().contains(t.as_str())
                    {
                        continue;
                    }
                    shown.push(row);
                }
                // The least sure first, then by name.
                shown.sort_by(|a, b| {
                    a.confidence.cmp(&b.confidence).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                });
                let total = shown.len();
                let rows = shown.into_iter().skip(q.offset).take(limit).collect();
                Ok(MatchQueue { rows, total, counts })
            })
            .await
    }

    /// Searches the sources in the background for every title that needs a look, of one library or of all, and keeps
    /// the best six results of each as suggestions (LIB-050). Nothing is chosen for anyone. One run at a time: a second
    /// call while one runs is refused. `stop` ends it early. `each` is told how far the run is, once the titles are
    /// counted and after each one.
    pub async fn suggest_matches(
        &self,
        library: Option<i64>,
        s: &Sources,
        stop: &AtomicBool,
        each: &(dyn Fn(SuggestStatus) + Send + Sync),
    ) -> Result<SuggestReport, Error> {
        {
            let mut st =
                self.state.suggest.lock().map_err(|_| Error::invalid("library", "A search is already running."))?;
            if st.running {
                return Err(Error::invalid(
                    "library",
                    "A search for matches is already running. Wait for it to finish.",
                ));
            }
            *st = SuggestStatus { running: true, library, total: 0, done: 0, found: 0 };
        }
        let r = self.suggest_inner(library, s, stop, each).await;
        self.set_suggest(|st| st.running = false);
        r
    }

    async fn suggest_inner(
        &self,
        library: Option<i64>,
        s: &Sources,
        stop: &AtomicBool,
        each: &(dyn Fn(SuggestStatus) + Send + Sync),
    ) -> Result<SuggestReport, Error> {
        let ids = self
            .db
            .read(move |c| {
                let mut out = Vec::new();
                for id in queue_ids(c, library)? {
                    if let Ok(inp) = read_inputs(c, id) {
                        let (conf, _) = confidence_of(&inp);
                        let row = row_of(&inp, 0);
                        if row.suggestions.is_empty() && (row.state == "unmatched" || (row.state == "low" && conf < 70))
                        {
                            out.push(id);
                        }
                    }
                }
                Ok::<_, Error>(out)
            })
            .await?;
        self.set_suggest(|st| st.total = ids.len());
        each(self.suggest_status());
        let mut rep = SuggestReport::default();
        let mut touched = std::collections::BTreeSet::new();
        for id in ids {
            if stop.load(Ordering::Relaxed) {
                rep.stopped = true;
                break;
            }
            // A title may have gone since they were counted.
            let inp = match self.db.read(move |c| read_inputs(c, id)).await {
                Ok(inp) => inp,
                Err(Error::NotFound) => {
                    self.set_suggest(|st| st.done += 1);
                    each(self.suggest_status());
                    continue;
                }
                Err(e) => return Err(e),
            };
            let res = s.meta.search(&crate::describe::run::query_for(&inp)).await;
            rep.looked += 1;
            match pick_suggestions(&res) {
                Ok(list) => {
                    let found = !list.is_empty();
                    let country = inp.lib.country.clone();
                    touched.insert(inp.title.library_id);
                    self.db
                        .write(move |tx| {
                            let mut t = store::load(tx, id)?;
                            // A person may have chosen while this ran.
                            if t.state.meta.match_state != MatchState::Auto {
                                return Ok::<_, Error>(());
                            }
                            t.state.meta.suggestions = list;
                            t.state.meta.suggested_at = now();
                            if found && t.state.provider.is_none() {
                                t.match_word = "needs-look".into();
                            }
                            store::save(tx, &mut t, &country)?;
                            Ok(())
                        })
                        .await?;
                    if found {
                        rep.found += 1;
                        self.set_suggest(|st| st.found += 1);
                    }
                }
                Err(_) => rep.failed += 1,
            }
            self.set_suggest(|st| st.done += 1);
            each(self.suggest_status());
        }
        rep.stopped |= stop.load(Ordering::Relaxed);
        for library in touched {
            self.core.tell(Change::Items { library });
        }
        Ok(rep)
    }

    /// How many titles of a library have suggestions waiting.
    pub async fn suggestion_count(&self, library: i64) -> Result<i64, Error> {
        self.db
            .read(move |c| {
                Ok(c.query_row(
                    "SELECT count(*) FROM match_suggestions m JOIN items i ON i.id = m.item_id WHERE i.library_id = ?1",
                    params![library],
                    |r| r.get(0),
                )?)
            })
            .await
    }
}
