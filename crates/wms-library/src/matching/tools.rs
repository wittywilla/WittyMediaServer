// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Search, preview, apply, undo, remove and refresh for one title.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use wms_core::Change;
use wms_metadata::SearchQuery;
use wms_metadata::merge::{self, MatchPreview, MatchState, TitleKind, field_names};
use wms_metadata::model::{Episodes, Source};
use wms_metadata::sources::SearchResult;

use crate::describe::run::{fill_episode, read_inputs};
use crate::describe::store::{self, ART_FIELDS};
use crate::describe::{Sources, art, credits, history};
use crate::{Error, Library};

/// One field on the match page: its value, where it came from and whether it is locked (LIB-043, LIB-044).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldRow {
    /// The field.
    pub field: String,
    /// Its name for people.
    pub label: String,
    /// Its value as text; a list is joined with `|`.
    pub value: String,
    /// Where it came from: `you`, `file`, `nfo`, `tmdb`...
    pub source: Option<String>,
    /// The same in words: "You", "File name", "NFO file"...
    pub source_label: Option<String>,
    /// A person owns it: nothing changes it but them.
    pub locked: bool,
    /// What a service said before a person typed over it: Revert puts it back.
    pub revert_to: Option<String>,
    /// Who said it, in words.
    pub revert_from: Option<String>,
}

/// A title's details for the match page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MatchPage {
    /// The title.
    pub id: i64,
    /// Its fields.
    pub fields: Vec<FieldRow>,
    /// The service of its match.
    pub provider: Option<String>,
    /// Its id there.
    pub provider_id: Option<String>,
    /// `auto`, `manual` or `none`.
    pub mode: String,
    /// The link to its page on the service.
    pub url: Option<String>,
    /// How sure the match is, 0 to 100, and why.
    pub confidence: u8,
    /// The reasons, in words.
    pub reasons: Vec<String>,
    /// What was suggested in the background.
    pub suggestions: Vec<wms_metadata::Candidate>,
    /// Whether anything can be undone.
    pub can_undo: bool,
}

/// What choosing a match did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchApplied {
    /// The fields that changed.
    pub applied: Vec<String>,
    /// Episodes filled from the show's list.
    pub episodes: usize,
    /// The group of changes this was, which undo takes back together.
    pub batch: String,
}

/// What a refresh did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshReport {
    /// The group of changes this was, which undo takes back together.
    pub batch: String,
    /// The service it asked.
    pub source: Source,
    /// The title's id there.
    pub id: String,
    /// The fields that changed.
    pub applied: Vec<String>,
    /// Episodes filled.
    pub episodes: usize,
}

/// What an undo put back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoneStep {
    /// What was done, in a word: `match`, `edit`, `refresh`...
    pub action: String,
    /// How many titles it put back (a show's episodes go with it).
    pub titles: usize,
}

/// A source's failure as the library says it: no such title is "not found", anything else is the source's trouble.
pub(crate) fn source_error(e: wms_metadata::Error) -> Error {
    if e.is_not_found() { Error::NotFound } else { Error::Source(e.to_string()) }
}

fn episode_ids(c: &wms_db::rusqlite::Connection, show: i64) -> Result<Vec<i64>, Error> {
    let mut stmt = c.prepare_cached(
        "SELECT e.id FROM items e LEFT JOIN items s ON s.id = e.parent_id
         WHERE e.kind = 'episode' AND (e.parent_id = ?1 OR s.parent_id = ?1) ORDER BY e.id",
    )?;
    Ok(stmt.query_map([show], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

impl Library {
    /// The details of a title and where each came from, for the match page (LIB-043, LIB-044).
    pub async fn match_page(&self, item: i64) -> Result<MatchPage, Error> {
        self.db
            .read(move |c| {
                let inp = read_inputs(c, item)?;
                let t = &inp.title;
                let fields = field_names(t.state.kind)
                    .iter()
                    .map(|f| {
                        let src = t.state.source_of(f);
                        FieldRow {
                            field: (*f).into(),
                            label: merge::field_label(f).into(),
                            value: t.state.field(f).into(),
                            source: src.as_ref().map(Source::as_str),
                            source_label: src.as_ref().map(Source::label),
                            locked: t.state.meta.locks.contains(*f),
                            revert_to: t.state.meta.baseline.get(*f).map(|b| b.value.clone()),
                            revert_from: t
                                .state
                                .meta
                                .baseline
                                .get(*f)
                                .map(|b| b.source.as_ref().map_or_else(|| "A service".into(), Source::label)),
                        }
                    })
                    .collect();
                let (confidence, reasons) = super::queue::confidence_of(&inp);
                let can_undo = c.query_row(
                    "SELECT EXISTS (SELECT 1 FROM item_history WHERE item_id = ?1 AND undone = 0)",
                    [item],
                    |r| r.get::<_, bool>(0),
                )?;
                Ok(MatchPage {
                    id: item,
                    fields,
                    provider: t.state.provider.as_ref().map(|(s, _)| s.as_str()),
                    provider_id: t.state.provider.as_ref().map(|(_, i)| i.clone()),
                    mode: match t.state.meta.match_state {
                        MatchState::Auto => "auto",
                        MatchState::Manual => "manual",
                        MatchState::None => "none",
                    }
                    .into(),
                    url: t.state.provider.as_ref().map(|(s, i)| wms_metadata::matching::source_url(s, i)),
                    confidence,
                    reasons,
                    suggestions: t.state.meta.suggestions.clone(),
                    can_undo,
                })
            })
            .await
    }

    /// Searches every source for a match (LIB-032, LIB-039, LIB-040). `typed` is what someone typed: a name, a name
    /// and year, or an exact id or address; empty is the automatic search for this title.
    pub async fn match_search(
        &self,
        item: i64,
        typed: &str,
        year: Option<i32>,
        s: &Sources,
    ) -> Result<SearchResult, Error> {
        let inp = self.db.read(move |c| read_inputs(c, item)).await?;
        let mut q = if typed.trim().is_empty() {
            SearchQuery::for_title(&inp.title.state, inp.lib.lib, &inp.file_name, inp.file_year)
        } else {
            SearchQuery::typed(inp.title.state.kind, inp.lib.lib, typed, year)
        };
        if year.is_some() {
            q.year = year;
        }
        Ok(s.meta.search(&q).await)
    }

    /// Says what choosing a result would change, and changes nothing (LIB-045). For a show it also says how many of
    /// its episodes the service knows.
    pub async fn match_preview(&self, item: i64, source: Source, id: &str, s: &Sources) -> Result<MatchPreview, Error> {
        let inp = self.db.read(move |c| read_inputs(c, item)).await?;
        let d = s.meta.details(&source, id).await.map_err(source_error)?;
        let mut episodes = None;
        if inp.title.state.kind == TitleKind::Show && !inp.episodes.is_empty() {
            let listed = s.meta.series_episodes(inp.lib.lib, Some(&source), id).await.unwrap_or_default();
            let files: Vec<(i32, i32)> = inp.episodes.iter().map(|e| (e.1, e.2)).collect();
            episodes = Some(merge::preview_episodes(&files, &listed));
        }
        merge::preview_match(&inp.title.state, &d, episodes).map_err(|e| Error::invalid("match", e.0))
    }

    /// Chooses a match (LIB-046). `fields` names the fields to take, ticked or not; `None` takes the ones a preview
    /// ticks. Locked fields stay either way. The choice is remembered for undo, with who made it.
    pub async fn match_apply(
        &self,
        item: i64,
        source: Source,
        id: &str,
        fields: Option<BTreeSet<String>>,
        account: Option<i64>,
        s: &Sources,
    ) -> Result<MatchApplied, Error> {
        let inp = self.db.read(move |c| read_inputs(c, item)).await?;
        merge::check_match_source(inp.title.state.kind, Some(&source)).map_err(|e| Error::invalid("match", e.0))?;
        let mut d = s.meta.details(&source, id).await.map_err(source_error)?;
        let diff = merge::diff_details(&inp.title.state, &d);
        let take: BTreeSet<String> = diff
            .iter()
            .filter(|c| !c.locked && fields.as_ref().map_or(c.apply, |f| f.contains(&c.field)))
            .map(|c| c.field.clone())
            .collect();
        let wanted: BTreeSet<String> = take.iter().filter(|f| ART_FIELDS.contains(&f.as_str())).cloned().collect();
        let art_credits = art::localize(s, &mut d, &inp.title.state, &wanted).await;
        let eps = if inp.title.state.kind == TitleKind::Show && !inp.episodes.is_empty() {
            s.meta.series_episodes(inp.lib.lib, Some(&source), id).await.ok()
        } else {
            None
        };
        let lib = inp.lib.id;
        let country = inp.lib.country.clone();
        let out = self
            .db
            .write(move |tx| {
                let mut t = store::load(tx, item)?;
                let batch = history::new_batch();
                history::remember(tx, &t, &batch, "match", account)?;
                let rep =
                    merge::apply_match(&mut t.state, &d, Some(&take)).map_err(|e| Error::invalid("match", e.0))?;
                art::set_art_credits(&mut t.extra, &rep.applied, &art_credits);
                if t.runtime_ms.is_none()
                    && let Some(m) = rep.runtime_min
                {
                    t.runtime_ms = Some(i64::from(m) * 60_000);
                }
                if let Some((days, time)) = &rep.air {
                    if days.is_empty() && time.is_empty() {
                        t.extra.remove("airDays");
                        t.extra.remove("airTime");
                    } else {
                        t.extra.insert("airDays".into(), serde_json::Value::from(days.clone()));
                        t.extra.insert("airTime".into(), serde_json::Value::from(time.clone()));
                    }
                }
                store::save(tx, &mut t, &country)?;
                if let (Some(list), Some(src)) = (&rep.credits, rep.credits_source) {
                    let l: Vec<_> = list.iter().filter_map(|c| credits::stored_of(src, c)).collect();
                    credits::set_source(tx, item, src, &l)?;
                    credits::drop_other_services(tx, item, src)?;
                }
                let mut filled = 0;
                if let Some(list) = &eps {
                    filled = fill_episodes(tx, item, &source, list, &batch, account, &country)?;
                }
                Ok::<_, Error>(MatchApplied { applied: rep.applied, episodes: filled, batch })
            })
            .await?;
        self.core.tell(Change::Items { library: lib });
        Ok(out)
    }

    /// Takes a title's match away (LIB-048): what a service gave goes, what a person set stays, and the title is left
    /// as its file name suggests. It is marked "no match", and no lookup is made for it until someone chooses one.
    pub async fn match_remove(&self, item: i64, account: Option<i64>) -> Result<String, Error> {
        let inp = self.db.read(move |c| read_inputs(c, item)).await?;
        let (name, year) = (inp.file_name.clone(), inp.file_year);
        let lib = inp.lib.id;
        let country = inp.lib.country.clone();
        let batch = self
            .db
            .write(move |tx| {
                let mut t = store::load(tx, item)?;
                let batch = history::new_batch();
                history::remember(tx, &t, &batch, "remove-match", account)?;
                t.state.remove_match(&name, year);
                store::save(tx, &mut t, &country)?;
                credits::drop_other_services(tx, item, "")?;
                if t.state.kind == TitleKind::Show {
                    for eid in episode_ids(tx, item)? {
                        let mut e = store::load(tx, eid)?;
                        history::remember(tx, &e, &batch, "remove-match", account)?;
                        let stem = episode_file_title(tx, eid);
                        e.state.remove_match(&stem, None);
                        store::save(tx, &mut e, &country)?;
                        credits::drop_other_services(tx, eid, "")?;
                    }
                }
                Ok::<_, Error>(batch)
            })
            .await?;
        self.core.tell(Change::Items { library: lib });
        Ok(batch)
    }

    /// Undoes the last change to a title's details (LIB-047). A show's episodes that changed with it go back with it.
    pub async fn match_undo(&self, item: i64) -> Result<UndoneStep, Error> {
        let lib: i64 = self
            .db
            .read(move |c| {
                c.query_row("SELECT library_id FROM items WHERE id = ?1", [item], |r| r.get(0))
                    .map_err(|_| Error::NotFound)
            })
            .await?;
        let out = self
            .db
            .write(move |tx| {
                let country = store::default_country(tx);
                let last: Option<(i64, String, String)> = wms_db::rusqlite::OptionalExtension::optional(tx.query_row(
                    "SELECT id, batch, action FROM item_history WHERE item_id = ?1 AND undone = 0 ORDER BY id DESC LIMIT 1",
                    [item],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                ))?;
                let Some((_, batch, action)) = last else {
                    return Err(Error::invalid("undo", "There is nothing to undo."));
                };
                // The whole batch, the newest first: the others of a show go back with it.
                let rows: Vec<i64> = tx
                    .prepare("SELECT DISTINCT item_id FROM item_history WHERE batch = ?1 AND undone = 0")?
                    .query_map([&batch], |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                let mut n = 0;
                for id in rows {
                    // Only this batch's own step: undo_last takes the newest, which this batch's is for each.
                    if history::undo_last(tx, id, &country)?.is_some() {
                        n += 1;
                    }
                }
                Ok::<_, Error>(UndoneStep { action, titles: n })
            })
            .await?;
        self.core.tell(Change::Items { library: lib });
        Ok(out)
    }

    /// Applies what a person typed (LIB-043, LIB-044): each changed field becomes theirs and, unless they say not to,
    /// locked. The old values are kept for Revert and undo.
    pub async fn edit_item(
        &self,
        item: i64,
        changes: BTreeMap<String, String>,
        lock: bool,
        account: Option<i64>,
    ) -> Result<(), Error> {
        let lib = self
            .db
            .write(move |tx| {
                let mut t = store::load(tx, item)?;
                history::remember(tx, &t, &history::new_batch(), "edit", account)?;
                t.state.edit_fields(&changes, lock).map_err(|e| Error::invalid("fields", e.0))?;
                let country = store::default_country(tx);
                store::save(tx, &mut t, &country)?;
                Ok::<_, Error>(t.library_id)
            })
            .await?;
        self.core.tell(Change::Items { library: lib });
        Ok(())
    }

    /// Goes back to what the source said for a field, and unlocks it.
    pub async fn revert_field(&self, item: i64, field: &str, account: Option<i64>) -> Result<(), Error> {
        let field = field.to_string();
        let lib = self
            .db
            .write(move |tx| {
                let mut t = store::load(tx, item)?;
                history::remember(tx, &t, &history::new_batch(), "revert", account)?;
                t.state.revert_field(&field).map_err(|e| Error::invalid("field", e.0))?;
                let country = store::default_country(tx);
                store::save(tx, &mut t, &country)?;
                Ok::<_, Error>(t.library_id)
            })
            .await?;
        self.core.tell(Change::Items { library: lib });
        Ok(())
    }

    /// Locks or unlocks fields without changing them.
    pub async fn set_locks(&self, item: i64, fields: &[String], locked: bool) -> Result<(), Error> {
        let fields = fields.to_vec();
        self.db
            .write(move |tx| {
                let mut t = store::load(tx, item)?;
                for f in &fields {
                    if !t.state.has_field(f) {
                        return Err(Error::invalid("fields", format!("this title has no field called {f}")));
                    }
                    if locked {
                        t.state.meta.locks.insert(f.clone());
                    } else {
                        t.state.meta.locks.remove(f);
                    }
                }
                let country = store::default_country(tx);
                store::save(tx, &mut t, &country)
            })
            .await
    }

    /// Fetches a title's details again from its match, or from the best result when the file name makes that nearly
    /// certain (LIB-036). A title with no match and no sure result says so; a title the owner said has no match is
    /// left alone.
    pub async fn refresh_item(
        &self,
        item: i64,
        only: Option<BTreeSet<String>>,
        account: Option<i64>,
        s: &Sources,
    ) -> Result<RefreshReport, Error> {
        let inp = self.db.read(move |c| read_inputs(c, item)).await?;
        let q = crate::describe::run::query_for(&inp);
        let (source, id) = s.meta.refresh_target(&inp.title.state, &q).await.map_err(|m| Error::invalid("match", m))?;
        let mut d = s.meta.details(&source, &id).await.map_err(source_error)?;
        let wanted: BTreeSet<String> = ART_FIELDS
            .iter()
            .filter(|f| inp.title.state.has_field(f) && only.as_ref().is_none_or(|o| o.contains(**f)))
            .map(|f| (*f).to_string())
            .collect();
        let art_credits = art::localize(s, &mut d, &inp.title.state, &wanted).await;
        let eps = if inp.title.state.kind == TitleKind::Show && !inp.episodes.is_empty() {
            s.meta.series_episodes(inp.lib.lib, Some(&source), &id).await.ok()
        } else {
            None
        };
        let (lib, country) = (inp.lib.id, inp.lib.country.clone());
        let src2 = source.clone();
        let (applied, episodes, batch) = self
            .db
            .write(move |tx| {
                let mut t = store::load(tx, item)?;
                let batch = history::new_batch();
                history::remember(tx, &t, &batch, "refresh", account)?;
                let prev = t.state.clone();
                let rep = merge::apply_refresh(&mut t.state, &d, only.as_ref());
                t.state.keep_locked(&prev);
                art::set_art_credits(&mut t.extra, &rep.applied, &art_credits);
                if t.runtime_ms.is_none()
                    && let Some(m) = rep.runtime_min
                {
                    t.runtime_ms = Some(i64::from(m) * 60_000);
                }
                store::save(tx, &mut t, &country)?;
                if let (Some(list), Some(src)) = (&rep.credits, rep.credits_source) {
                    let l: Vec<_> = list.iter().filter_map(|c| credits::stored_of(src, c)).collect();
                    credits::set_source(tx, item, src, &l)?;
                }
                let mut filled = 0;
                if let Some(list) = &eps {
                    filled = fill_episodes(tx, item, &src2, list, &batch, account, &country)?;
                }
                Ok::<_, Error>((rep.applied, filled, batch))
            })
            .await?;
        self.core.tell(Change::Items { library: lib });
        Ok(RefreshReport { batch, source, id, applied, episodes })
    }
}

/// An episode's title as its file says it, for putting it back.
fn episode_file_title(c: &wms_db::rusqlite::Connection, id: i64) -> String {
    let path: Option<String> = wms_db::rusqlite::OptionalExtension::optional(c.query_row(
        "SELECT path FROM media_files WHERE item_id = ?1 ORDER BY part LIMIT 1",
        [id],
        |r| r.get(0),
    ))
    .ok()
    .flatten();
    let stem = path
        .as_deref()
        .and_then(|p| std::path::Path::new(p).file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let (n, _) = wms_scan::names::parse_name(&stem);
    n
}

/// Fills a show's episodes from the list of its match, remembering each as it was.
pub(crate) fn fill_episodes(
    tx: &wms_db::rusqlite::Connection,
    show: i64,
    source: &Source,
    list: &Episodes,
    batch: &str,
    account: Option<i64>,
    country: &str,
) -> Result<usize, Error> {
    let mut n = 0;
    for eid in episode_ids(tx, show)? {
        let mut e = store::load(tx, eid)?;
        let before = e.state.clone();
        history::remember(tx, &e, batch, "match", account)?;
        if let Some(rep) = fill_episode(&mut e, source, list) {
            if let (Some(c), Some(src)) = (&rep.credits, rep.credits_source) {
                let l: Vec<_> = c.iter().filter_map(|c| credits::stored_of(src, c)).collect();
                credits::set_source(tx, eid, src, &l)?;
            }
            if e.state != before {
                store::save(tx, &mut e, country)?;
                n += 1;
                continue;
            }
        }
        // Nothing changed: no step to undo.
        tx.execute(
            "DELETE FROM item_history WHERE id = (SELECT max(id) FROM item_history WHERE item_id = ?1 AND batch = ?2)",
            wms_db::rusqlite::params![eid, batch],
        )?;
    }
    Ok(n)
}
