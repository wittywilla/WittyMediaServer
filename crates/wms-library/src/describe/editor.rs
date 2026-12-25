// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the administrator's metadata editor needs beyond the match tools: editing fields and locks, leaving a title
//! alone, editing many titles at once, the history of changes and undoing a group of them, taking a title out of the
//! library and bringing it back, and the pictures a title could use.

use std::collections::{BTreeMap, BTreeSet};
use std::io::BufReader;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};
use wms_core::Change;
use wms_db::rusqlite::{Connection, OptionalExtension, params};
use wms_metadata::merge::{TitleKind, field_names};
use wms_metadata::{Source, merge};
use wms_pictures::{
    MAX_ART_PIXELS, TitlePoster, clean_picture, decode, grab_frame, made_poster_name, poster_frame_time,
    render_title_poster, web_address,
};
use wms_scan::sidecars::wittyinfo;

use super::pictures::Ffmpeg;
use super::run::read_inputs;
use super::store::{self, ART_FIELDS};
use super::{Sources, art, history};
use crate::events::ItemChange;
use crate::{Error, Library, now};

/// How many titles one bulk edit takes.
pub const MAX_BULK: usize = 500;

/// A title for the editor's header: what it is called, where its file is and what kind it is.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TitleInfo {
    /// The title's id.
    pub id: i64,
    /// Its library.
    pub library_id: i64,
    /// `movie`, `show` or `episode`.
    pub kind: &'static str,
    /// Its name.
    pub name: String,
    /// The name of its file, or of its folder for a show.
    pub file: String,
    /// Where it is, which is where a removal is remembered by.
    pub path: String,
    /// When its record last changed, in seconds.
    pub updated_at: i64,
    /// Its length.
    pub runtime_ms: Option<i64>,
    /// The intro's end was found by the server, not typed.
    pub intro_auto: bool,
}

/// What a person typed in the editor.
#[derive(Debug, Clone, Default)]
pub struct TitleEdit {
    /// Field to new value.
    pub fields: Vec<(String, String)>,
    /// Fields to lock.
    pub lock: Vec<String>,
    /// Fields to unlock.
    pub unlock: Vec<String>,
    /// Lock every field.
    pub lock_all: bool,
    /// Unlock every field.
    pub unlock_all: bool,
    /// A change that doesn't lock what it changes.
    pub keep_unlocked: bool,
}

/// What a bulk edit asks.
#[derive(Debug, Clone, Default)]
pub struct BulkEdit {
    /// Field to value, for every title that has the field.
    pub set: Vec<(String, String)>,
    /// Genres to add.
    pub add_genres: Vec<String>,
    /// Genres to take away.
    pub remove_genres: Vec<String>,
    /// Tags to add.
    pub add_tags: Vec<String>,
    /// Tags to take away.
    pub remove_tags: Vec<String>,
    /// Fields to lock.
    pub lock: Vec<String>,
    /// Fields to unlock.
    pub unlock: Vec<String>,
}

/// What a bulk edit did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkReport {
    /// Titles changed.
    pub done: usize,
    /// Titles that couldn't be, with why.
    pub failed: Vec<String>,
    /// The group of changes, to undo together.
    pub batch: String,
}

/// A group of changes that undo takes back together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryEntry {
    /// Its name.
    pub batch: String,
    /// When it was made, in seconds.
    pub at: i64,
    /// The account that made it.
    pub account: Option<i64>,
    /// What was done: `edit`, `match`, `refresh`...
    pub action: String,
    /// The first title it touched.
    pub title: String,
    /// How many titles it touched.
    pub count: i64,
    /// It has been undone.
    pub undone: bool,
}

/// What undoing a group did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndoneBatch {
    /// This many titles were put back.
    Undone(usize),
    /// No group has that name.
    NothingToUndo,
    /// The group was undone before.
    AlreadyUndone,
}

/// A title taken out of its library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemovedTitle {
    /// Where it is.
    pub path: String,
    /// Its name.
    pub title: String,
    /// The library it was taken from.
    pub library_id: i64,
    /// When, in seconds.
    pub at: i64,
}

/// A picture a title could use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtChoice {
    /// A `cache:` picture, a file of a library, or a web address.
    pub url: String,
    /// Where it comes from: `you`, `local` or a service.
    pub source: String,
    /// The same in words.
    pub source_label: String,
    /// It is the title's picture now.
    pub selected: bool,
}

/// The pictures a title could use, once each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtChoices {
    /// The pictures.
    pub candidates: Vec<ArtChoice>,
    /// Sources that couldn't answer.
    pub warnings: Vec<String>,
}

/// A picture from Wikimedia Commons a title uses, and what its licence asks to be said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtCredit {
    /// The title.
    pub item: i64,
    /// Its name.
    pub title: String,
    /// Whether it is a show.
    pub show: bool,
    /// `poster`, `backdrop`, `banner` or `logo`.
    pub kind: String,
    /// The file, its licence and its author.
    pub picture: wms_metadata::wikidata::CommonsPicture,
}

/// Which services list a title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TitleListings {
    /// `(key, name)` of each service.
    pub platforms: Vec<(String, String)>,
    /// When the title was last asked about, in seconds; 0 for never.
    pub as_of: i64,
    /// The region the answer is for.
    pub region: String,
    /// Whether listings are turned on.
    pub on: bool,
}

fn not_a_title(e: Error) -> Error {
    match e {
        Error::Invalid { .. } => Error::NotFound,
        e => e,
    }
}

/// A list of `|`-joined words with some taken out and some put in. Words are compared without regard to case.
pub(crate) fn list_change(current: &str, add: &[String], remove: &[String]) -> String {
    let drop: BTreeSet<String> = remove.iter().map(|w| w.trim().to_lowercase()).collect();
    let mut out: Vec<String> = current
        .split('|')
        .map(str::trim)
        .filter(|w| !w.is_empty() && !drop.contains(&w.to_lowercase()))
        .map(str::to_owned)
        .collect();
    for w in add.iter().map(|w| w.trim()).filter(|w| !w.is_empty()) {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(w)) {
            out.push(w.to_owned());
        }
    }
    out.join("|")
}

/// Whether `path` is a file inside one of the library folders, once links are followed.
fn library_file(c: &Connection, path: &str) -> Result<bool, Error> {
    let Ok(real) = std::fs::canonicalize(path) else { return Ok(false) };
    if !real.is_file() {
        return Ok(false);
    }
    let mut stmt = c.prepare_cached("SELECT path FROM library_folders")?;
    let roots: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(roots.iter().filter_map(|r| std::fs::canonicalize(r).ok()).any(|r| real.starts_with(r)))
}

impl Library {
    /// What the editor's header says about a title. `NotFound` for anything that isn't a film, a show or an episode.
    pub async fn title_info(&self, item: i64) -> Result<TitleInfo, Error> {
        self.db
            .read(move |c| {
                let t = store::load(c, item).map_err(not_a_title)?;
                let (updated_at, path): (i64, String) = c.query_row(
                    "SELECT updated_at, coalesce((SELECT path FROM media_files m WHERE m.item_id = items.id
                       ORDER BY part LIMIT 1), '') FROM items WHERE id = ?1",
                    [item],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                let path = if path.is_empty() { t.key.clone() } else { path };
                let file =
                    Path::new(&path).file_name().map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
                let intro_auto = t.state.has_field("introEnd")
                    && !t.state.field("introEnd").is_empty()
                    && t.state.source_of("introEnd") != Some(Source::You);
                Ok(TitleInfo {
                    id: item,
                    library_id: t.library_id,
                    kind: match t.state.kind {
                        TitleKind::Film => "movie",
                        TitleKind::Show => "show",
                        TitleKind::Episode => "episode",
                    },
                    name: t.state.field("title").to_owned(),
                    file,
                    path,
                    updated_at,
                    runtime_ms: t.runtime_ms,
                    intro_auto,
                })
            })
            .await
    }

    /// Turns what a person gave for a picture into one the title may keep: a web address is fetched into the image
    /// cache, a `cache:` picture must be there, and any other must be a file in a library. Empty takes the picture away.
    pub async fn check_picture(&self, value: &str, s: &Sources) -> Result<String, Error> {
        let value = value.trim();
        if value.is_empty() {
            return Ok(String::new());
        }
        let bad = || Error::invalid("fields", "That picture isn't a web address or a file in one of your libraries.");
        if web_address(value).is_ok() {
            return art::fetch_ref(s, value)
                .await
                .ok_or_else(|| Error::invalid("fields", "That picture couldn't be fetched, or isn't a picture."));
        }
        if let Some(name) = value.strip_prefix("cache:") {
            return if s.images.contains(name) { Ok(value.to_owned()) } else { Err(bad()) };
        }
        let path = value.to_owned();
        if self.db.read(move |c| library_file(c, &path)).await? { Ok(value.to_owned()) } else { Err(bad()) }
    }

    /// Applies what a person typed in the editor: field values (each becomes theirs and, unless they say not to,
    /// locked) and locks. The change is remembered for undo; its group's name is returned. A picture given as a web
    /// address is fetched first.
    pub async fn edit_title(
        &self,
        item: i64,
        mut edit: TitleEdit,
        account: Option<i64>,
        s: &Sources,
    ) -> Result<String, Error> {
        for (f, v) in &mut edit.fields {
            if ART_FIELDS.contains(&f.as_str()) {
                *v = self.check_picture(v, s).await?;
            }
        }
        let (lib, batch) = self
            .db
            .write(move |tx| {
                let mut t = store::load(tx, item).map_err(not_a_title)?;
                let batch = history::new_batch();
                let all: Vec<String> = field_names(t.state.kind).iter().map(|f| (*f).to_owned()).collect();
                for f in edit.lock.iter().chain(&edit.unlock) {
                    if !t.state.has_field(f) {
                        return Err(Error::invalid("lock", format!("this title has no field called {f}")));
                    }
                }
                history::remember(tx, &t, &batch, "edit", account)?;
                if !edit.fields.is_empty() {
                    let changes: BTreeMap<String, String> = edit.fields.iter().cloned().collect();
                    t.state.edit_fields(&changes, !edit.keep_unlocked).map_err(|e| Error::invalid("fields", e.0))?;
                }
                for f in &edit.lock {
                    t.state.meta.locks.insert(f.clone());
                }
                for f in &edit.unlock {
                    t.state.meta.locks.remove(f);
                }
                if edit.lock_all {
                    t.state.meta.locks.extend(all);
                }
                if edit.unlock_all {
                    t.state.meta.locks.clear();
                }
                let country = store::default_country(tx);
                store::save(tx, &mut t, &country)?;
                Ok::<_, Error>((t.library_id, batch))
            })
            .await?;
        self.items_changed(lib, &[item]).await;
        Ok(batch)
    }

    /// Rates a title whose age rating isn't known as one for all ages in the server’s rating country, as an
    /// administrator’s own choice: locked, and undone like any other edit. A rating that is known is left alone.
    pub async fn allow_for_all(
        &self,
        item: i64,
        country: &'static str,
        account: Option<i64>,
        s: &Sources,
    ) -> Result<String, Error> {
        let (kind, age): (String, Option<i64>) = self
            .db
            .read(move |c| {
                let row = |r: &wms_db::rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
                c.query_row("SELECT kind, min_age FROM items WHERE id = ?1", [item], row)
                    .optional()?
                    .ok_or(Error::NotFound)
            })
            .await?;
        if age != Some(wms_core::UNKNOWN_AGE) {
            return Err(Error::invalid("id", "The server knows this title’s age rating, so it is left as it is."));
        }
        let rating = wms_core::ratings::all_ages(country, kind != "movie");
        let edit = TitleEdit { fields: vec![("contentRating".into(), rating.into())], ..TitleEdit::default() };
        self.edit_title(item, edit, account, s).await
    }

    /// Puts one field back to what the source said, remembered for undo.
    pub async fn revert_title_field(&self, item: i64, field: &str, account: Option<i64>) -> Result<String, Error> {
        let field = field.to_owned();
        let (lib, batch) = self
            .db
            .write(move |tx| {
                let mut t = store::load(tx, item).map_err(not_a_title)?;
                let batch = history::new_batch();
                history::remember(tx, &t, &batch, "revert", account)?;
                t.state.revert_field(&field).map_err(|e| Error::invalid("field", e.0))?;
                let country = store::default_country(tx);
                store::save(tx, &mut t, &country)?;
                Ok::<_, Error>((t.library_id, batch))
            })
            .await?;
        self.items_changed(lib, &[item]).await;
        Ok(batch)
    }

    /// Stops matching a title, or (`keep`) keeps what it has and only stops asking. Remembered for undo.
    pub async fn leave_title(&self, item: i64, keep: bool, account: Option<i64>) -> Result<String, Error> {
        let (lib, batch) = self
            .db
            .write(move |tx| {
                let mut t = store::load(tx, item).map_err(not_a_title)?;
                let batch = history::new_batch();
                history::remember(tx, &t, &batch, "leave", account)?;
                t.state.meta.match_state = if keep { merge::MatchState::Manual } else { merge::MatchState::None };
                let country = store::default_country(tx);
                store::save(tx, &mut t, &country)?;
                Ok::<_, Error>((t.library_id, batch))
            })
            .await?;
        self.items_changed(lib, &[item]).await;
        Ok(batch)
    }

    /// Changes many titles in one group, so one undo takes them all back. A title that can't take the change is
    /// named in `failed` and left as it was; ids that aren't titles are skipped.
    pub async fn bulk_edit(
        &self,
        items: &[i64],
        mut edit: BulkEdit,
        account: Option<i64>,
        s: &Sources,
    ) -> Result<BulkReport, Error> {
        if items.is_empty() || items.len() > MAX_BULK {
            return Err(Error::invalid("titles", "Choose from 1 to 500 titles."));
        }
        for (f, v) in &mut edit.set {
            if ART_FIELDS.contains(&f.as_str()) {
                *v = self.check_picture(v, s).await?;
            }
        }
        let items = items.to_vec();
        let (report, libs) = self
            .db
            .write(move |tx| {
                let batch = history::new_batch();
                let country = store::default_country(tx);
                let (mut done, mut failed) = (0, Vec::new());
                let mut libs = BTreeMap::<i64, Vec<i64>>::new();
                for id in items {
                    let Ok(t) = store::load(tx, id) else { continue };
                    let name = t.state.field("title").to_owned();
                    let mut next = t.clone();
                    let mut changes: BTreeMap<String, String> =
                        edit.set.iter().filter(|(f, _)| next.state.has_field(f)).cloned().collect();
                    if next.state.has_field("genres") && (!edit.add_genres.is_empty() || !edit.remove_genres.is_empty())
                    {
                        let v = list_change(next.state.field("genres"), &edit.add_genres, &edit.remove_genres);
                        changes.insert("genres".into(), v);
                    }
                    if next.state.has_field("tags") && (!edit.add_tags.is_empty() || !edit.remove_tags.is_empty()) {
                        let v = list_change(next.state.field("tags"), &edit.add_tags, &edit.remove_tags);
                        changes.insert("tags".into(), v);
                    }
                    if let Err(e) = next.state.edit_fields(&changes, true) {
                        failed.push(format!("{name}: {}", e.0));
                        continue;
                    }
                    let lockable: Vec<String> = edit.lock.iter().filter(|f| next.state.has_field(f)).cloned().collect();
                    next.state.meta.locks.extend(lockable);
                    for f in &edit.unlock {
                        next.state.meta.locks.remove(f);
                    }
                    history::remember(tx, &t, &batch, "bulk", account)?;
                    store::save(tx, &mut next, &country)?;
                    libs.entry(next.library_id).or_default().push(id);
                    done += 1;
                }
                Ok::<_, Error>((BulkReport { done, failed, batch }, libs))
            })
            .await?;
        for (library, items) in libs {
            self.items_changed(library, &items).await;
        }
        Ok(report)
    }

    /// Recent groups of changes, newest first. At most 200.
    pub async fn meta_history(&self, limit: usize) -> Result<Vec<HistoryEntry>, Error> {
        let limit = i64::try_from(if limit == 0 || limit > 200 { 50 } else { limit }).unwrap_or(50);
        self.db
            .read(move |c| {
                let mut stmt = c.prepare(
                    "SELECT g.batch, g.at, g.account, g.action, g.n, g.undone, coalesce(i.title, '')
                     FROM (SELECT batch, max(at) AS at, min(account_id) AS account, min(action) AS action,
                                  count(*) AS n, min(undone) AS undone, min(item_id) AS item, max(id) AS last
                           FROM item_history GROUP BY batch ORDER BY last DESC LIMIT ?1) g
                     LEFT JOIN items i ON i.id = g.item ORDER BY g.last DESC",
                )?;
                let rows = stmt
                    .query_map([limit], |r| {
                        Ok(HistoryEntry {
                            batch: r.get(0)?,
                            at: r.get(1)?,
                            account: r.get(2)?,
                            action: r.get(3)?,
                            count: r.get(4)?,
                            undone: r.get::<_, i64>(5)? != 0,
                            title: r.get(6)?,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok::<_, Error>(rows)
            })
            .await
    }

    /// Puts back a group of changes, the newest first. Titles since deleted are skipped.
    pub async fn undo_batch(&self, batch: &str) -> Result<UndoneBatch, Error> {
        let batch = batch.to_owned();
        let (out, libs) = self
            .db
            .write(move |tx| {
                let rows: Vec<(i64, i64, String, bool)> = tx
                    .prepare("SELECT id, item_id, before, undone FROM item_history WHERE batch = ?1 ORDER BY id DESC")?
                    .query_map([&batch], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0)))?
                    .collect::<Result<_, _>>()?;
                if rows.is_empty() {
                    return Ok((UndoneBatch::NothingToUndo, BTreeMap::new()));
                }
                if rows.iter().any(|r| r.3) {
                    return Ok((UndoneBatch::AlreadyUndone, BTreeMap::new()));
                }
                let country = store::default_country(tx);
                let (mut n, mut libs, mut seen) = (0, BTreeMap::<i64, Vec<i64>>::new(), BTreeSet::new());
                for (_, item, before, _) in &rows {
                    if let Some((library, changed)) = crate::music_edit::undo(tx, before)? {
                        if !changed.is_empty() {
                            libs.entry(library).or_default().extend(changed);
                        }
                        n += 1;
                        continue;
                    }
                    let Ok(mut t) = store::load(tx, *item) else { continue };
                    let Ok(snap) = serde_json::from_str(before) else { continue };
                    history::restore(tx, &mut t, snap, &country)?;
                    if seen.insert(*item) {
                        libs.entry(t.library_id).or_default().push(*item);
                        n += 1;
                    }
                }
                tx.execute("UPDATE item_history SET undone = 1 WHERE batch = ?1", [&batch])?;
                Ok::<_, Error>((UndoneBatch::Undone(n), libs))
            })
            .await?;
        for (library, items) in libs {
            self.items_changed(library, &items).await;
        }
        Ok(out)
    }

    /// Takes a title (and, for a show, everything in it) out of its library without touching its files: it is hidden,
    /// and a scan doesn't show it again until it is restored. Returns where it was and its library.
    pub async fn remove_title(&self, item: i64) -> Result<(String, i64), Error> {
        let info = self.title_info(item).await?;
        let (path, lib, name) = (info.path.clone(), info.library_id, info.name.clone());
        let gone = self
            .db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO title_removals (item_id, library_id, path, title, at) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT (item_id) DO UPDATE SET path = ?3, title = ?4, at = ?5",
                    params![item, lib, path, name, now()],
                )?;
                tx.execute(
                    "WITH RECURSIVE under (id) AS (SELECT ?1 UNION SELECT i.id FROM items i JOIN under u ON i.parent_id = u.id)
                     UPDATE items SET hidden = 1 WHERE id IN (SELECT id FROM under)",
                    [item],
                )?;
                with_all_inside(tx, item)
            })
            .await?;
        self.core.tell(Change::Items { library: lib });
        self.emit_items(lib, ItemChange::Removed, gone).await;
        Ok((info.path, info.library_id))
    }

    /// What was taken out of libraries, the newest first (at most 500). `library` of `None` is every library.
    pub async fn removed_titles(&self, library: Option<i64>) -> Result<Vec<RemovedTitle>, Error> {
        self.db
            .read(move |c| {
                let mut stmt = c.prepare(
                    "SELECT path, title, library_id, at FROM title_removals WHERE (?1 IS NULL OR library_id = ?1)
                       AND item_id NOT IN (SELECT item_id FROM held_titles WHERE item_id IS NOT NULL)
                     ORDER BY at DESC, item_id DESC LIMIT 500",
                )?;
                Ok::<_, Error>(
                    stmt.query_map([library], |r| {
                        Ok(RemovedTitle { path: r.get(0)?, title: r.get(1)?, library_id: r.get(2)?, at: r.get(3)? })
                    })?
                    .collect::<Result<_, _>>()?,
                )
            })
            .await
    }

    /// Brings back what was removed from this path. `NotFound` when nothing was.
    pub async fn restore_removed(&self, path: &str) -> Result<(), Error> {
        let path = path.to_owned();
        let libs = self
            .db
            .write(move |tx| {
                let rows: Vec<(i64, i64)> = tx
                    .prepare("SELECT item_id, library_id FROM title_removals WHERE path = ?1")?
                    .query_map([&path], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<_, _>>()?;
                if rows.is_empty() {
                    return Err(Error::NotFound);
                }
                let mut back = BTreeMap::<i64, Vec<i64>>::new();
                for (item, library) in &rows {
                    tx.execute(
                        "WITH RECURSIVE under (id) AS (SELECT ?1 UNION SELECT i.id FROM items i JOIN under u ON i.parent_id = u.id)
                         UPDATE items SET hidden = 0 WHERE id IN (SELECT id FROM under)",
                        [item],
                    )?;
                    // What came in while it was hidden was never put in the search.
                    let shown = with_all_inside(tx, *item)?;
                    for id in &shown {
                        crate::search::index(tx, *id)?;
                    }
                    back.entry(*library).or_default().extend(shown);
                }
                tx.execute("DELETE FROM title_removals WHERE path = ?1", [&path])?;
                Ok::<_, Error>(back)
            })
            .await?;
        for (library, items) in libs {
            self.core.tell(Change::Items { library });
            self.emit_items(library, ItemChange::Added, items).await;
        }
        Ok(())
    }

    /// Checks that bytes are a picture, writes it again from its pixels so nothing but the picture survives, and keeps
    /// it in the image cache. Returns its `cache:` reference.
    pub async fn stage_picture(&self, bytes: Vec<u8>, s: &Sources) -> Result<String, Error> {
        let cache = s.images.clone();
        tokio::task::spawn_blocking(move || {
            let (clean, _) = clean_picture(&bytes).map_err(|e| Error::invalid("picture", e.to_string()))?;
            cache.put(&clean).map(|p| p.reference()).map_err(|e| Error::invalid("picture", e.to_string()))
        })
        .await
        .map_err(|_| Error::invalid("picture", "The picture couldn't be read."))?
    }

    /// A picture from the title's video, kept in the image cache. Returns its `cache:` reference. `NotFound` for
    /// a title without a file; `Invalid` when FFmpeg can't take one.
    pub async fn frame_of(&self, item: i64, s: &Sources, ffmpeg: Option<Ffmpeg>) -> Result<String, Error> {
        let (media, runtime) = self
            .db
            .read(move |c| {
                let t = store::load(c, item).map_err(not_a_title)?;
                let media: Option<String> = c
                    .query_row(
                        "SELECT path FROM media_files WHERE item_id = ?1 AND missing = 0 ORDER BY part LIMIT 1",
                        [item],
                        |r| r.get(0),
                    )
                    .optional()?;
                Ok::<_, Error>((media, t.runtime_ms))
            })
            .await?;
        let Some(media) = media else {
            return Err(Error::invalid("title", "A show has no video of its own: choose one of its episodes."));
        };
        let run = ffmpeg.ok_or_else(|| Error::invalid("frame", "No picture could be taken from this video."))?;
        let key = Sha256::digest(format!("grab|{media}"));
        let name = format!("frame-{}.jpg", data_hex(&key[..10]));
        let path = s.images.path_of(&name).map_err(|e| Error::invalid("frame", e.to_string()))?;
        let at = poster_frame_time(runtime.unwrap_or(0) as f64 / 1000.0);
        let input = vec!["-i".to_owned(), media];
        let made = path.clone();
        tokio::task::spawn_blocking(move || grab_frame(&*run, &input, at, 600, &made))
            .await
            .map_err(|_| Error::invalid("frame", "No picture could be taken from this video."))?
            .map_err(|_| Error::invalid("frame", "No picture could be taken from this video."))?;
        Ok(format!("cache:{name}"))
    }

    /// A poster made from words, on a colour or over a frame from the video. Kept in the image cache; returns its
    /// `cache:` reference. Nothing about the title changes.
    pub async fn made_poster(
        &self,
        item: i64,
        poster: TitlePoster,
        s: &Sources,
        ffmpeg: Option<Ffmpeg>,
    ) -> Result<String, Error> {
        let under: Option<PathBuf> = if poster.frame {
            let reference = self.frame_of(item, s, ffmpeg).await?;
            s.images.path_of(reference.trim_start_matches("cache:")).ok()
        } else {
            None
        };
        let cache = s.images.clone();
        tokio::task::spawn_blocking(move || {
            let name = made_poster_name(&poster, false);
            let image = match &under {
                Some(p) => {
                    let file = std::fs::File::open(p).map_err(|e| Error::invalid("frame", e.to_string()))?;
                    Some(
                        decode(BufReader::new(file), MAX_ART_PIXELS)
                            .map_err(|e| Error::invalid("frame", e.to_string()))?,
                    )
                }
                None => None,
            };
            let bytes = render_title_poster(&poster, image.as_ref())
                .map_err(|e| Error::invalid("titleposter", e.to_string()))?;
            let target = cache.path_of(&name).map_err(|e| Error::invalid("titleposter", e.to_string()))?;
            wms_pictures::write_atomic(&target, &bytes).map_err(|e| Error::invalid("titleposter", e.to_string()))?;
            Ok::<_, Error>(format!("cache:{name}"))
        })
        .await
        .map_err(|_| Error::invalid("titleposter", "The poster couldn't be made."))?
    }

    /// Every picture the title's own folder and its match's service have for a kind of picture, once each, with the
    /// current one first.
    pub async fn art_choices(&self, item: i64, kind: &str, s: &Sources) -> Result<ArtChoices, Error> {
        if !ART_FIELDS.contains(&kind) {
            return Err(Error::invalid("kind", "That isn't a kind of artwork."));
        }
        let inp = self.db.read(move |c| read_inputs(c, item)).await.map_err(not_a_title)?;
        if !inp.title.state.has_field(kind) {
            return Err(Error::invalid("kind", format!("this title has no {kind}")));
        }
        let mut out: Vec<ArtChoice> = Vec::new();
        let mut seen = BTreeSet::new();
        let current = inp.title.state.field(kind).to_owned();
        let mut add = |url: &str, source: &str, label: String| {
            if !url.is_empty() && seen.insert(url.to_owned()) {
                out.push(ArtChoice {
                    url: url.to_owned(),
                    source: source.to_owned(),
                    source_label: label,
                    selected: url == current,
                });
            }
        };
        let own = inp.title.state.source_of(kind);
        add(
            &current,
            &own.as_ref().map_or_else(|| "local".to_owned(), Source::as_str),
            own.as_ref().map_or_else(|| "Beside the file".to_owned(), Source::label),
        );
        // The pictures the title's own `.wittyinfo` holds for the kind, the one it shows first.
        let info_paths: Vec<PathBuf> = match (inp.title.state.kind, &inp.at.media) {
            (TitleKind::Show, _) => {
                inp.at.show_dir.as_deref().map(|d| wittyinfo::show_paths(d, None, None)).unwrap_or_default()
            }
            (_, Some(m)) => wittyinfo::item_paths(&m.to_string_lossy(), false, inp.at.disc),
            _ => Vec::new(),
        };
        let (cache, role) = (s.images.clone(), kind.to_owned());
        let held =
            tokio::task::spawn_blocking(move || info_pictures(&info_paths, &role, &cache)).await.unwrap_or_default();
        for reference in held {
            add(&reference, "wittyinfo", Source::WittyInfo.label());
        }
        // What sits beside the media.
        let dir = match inp.title.state.kind {
            TitleKind::Show => inp.at.show_dir.clone(),
            _ => inp.at.media.as_deref().and_then(Path::parent).map(Path::to_path_buf),
        };
        if let Some(dir) = dir {
            let names = beside_pictures(&dir, inp.at.media.as_deref(), inp.title.state.kind);
            for p in names {
                add(&p.to_string_lossy(), "local", Source::Local.label());
            }
        }
        let mut warnings = Vec::new();
        let pick = |all: wms_metadata::lookups::ArtworkChoices| match kind {
            "poster" => all.posters,
            "backdrop" => all.backdrops,
            "banner" => all.banners,
            _ => all.logos,
        };
        let mut asked: BTreeSet<String> = BTreeSet::new();
        let mut total = 0usize;
        let mut ask = |list: Vec<wms_metadata::model::ArtCandidate>, add: &mut dyn FnMut(&str, &str, String)| {
            for c in list {
                if total < 120 {
                    total += 1;
                    add(&c.url, &c.source.as_str(), c.source.label());
                }
            }
        };
        if let Some((source, id)) = inp.title.state.provider.clone() {
            asked.insert(source.as_str());
            match s.meta.artwork(&source, &id).await {
                Ok(all) => ask(pick(all), &mut add),
                Err(_) => warnings.push(format!("{} couldn't answer just now.", source.label())),
            }
        }
        // The best result on each other source that has pictures, unless the title is set to have no match.
        if inp.title.state.meta.match_state == merge::MatchState::None {
            return Ok(ArtChoices { candidates: out, warnings });
        }
        if let Ok(found) = self.match_search(item, "", None, s).await {
            for c in found.results.iter().filter(|c| c.score >= wms_metadata::matching::AUTO_MATCH_SCORE) {
                if !asked.insert(c.source.as_str()) {
                    continue;
                }
                match s.meta.artwork(&c.source, &c.id).await {
                    Ok(all) => ask(pick(all), &mut add),
                    Err(_) => warnings.push(format!("{} couldn't answer just now.", c.source.label())),
                }
            }
        }
        Ok(ArtChoices { candidates: out, warnings })
    }

    /// Where each picture from Wikimedia Commons came from, for the titles the viewer may see.
    pub async fn art_credits(&self, viewer: &wms_core::Viewer) -> Result<Vec<ArtCredit>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let (limits_sql, args) = crate::items::limits(&viewer);
                let sql = format!(
                    "SELECT i.id, i.title, i.kind = 'show', a.key, a.value
                     FROM {}, json_each(i.extra, '$.artCredits') a
                     WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) ORDER BY i.sort_title, i.id, a.key",
                    crate::items::FROM
                );
                type Row = (i64, String, bool, String, String);
                let rows: Vec<Row> = c
                    .prepare(&sql)?
                    .query_map(wms_db::rusqlite::params_from_iter(&args), |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                    })?
                    .collect::<Result<_, _>>()?;
                Ok(rows
                    .into_iter()
                    .filter_map(|(item, title, show, kind, said)| {
                        let picture = serde_json::from_str(&said).ok()?;
                        Some(ArtCredit { item, title, show, kind, picture })
                    })
                    .collect())
            })
            .await
    }

    /// Which services list a title.
    pub async fn title_listings(&self, item: i64) -> Result<TitleListings, Error> {
        self.db
            .read(move |c| {
                let on: bool = c
                    .query_row("SELECT value FROM describe_kv WHERE key = 'listingsOn'", [], |r| r.get::<_, String>(0))
                    .optional()?
                    .as_deref()
                    == Some("1");
                let region: String = c
                    .query_row("SELECT value FROM describe_kv WHERE key = 'listingsRegion'", [], |r| r.get(0))
                    .optional()?
                    .unwrap_or_else(|| "US".into());
                if !on {
                    return Ok(TitleListings { platforms: Vec::new(), as_of: 0, region, on });
                }
                let mut stmt = c.prepare(
                    "SELECT service, name FROM item_listings WHERE item_id = ?1 ORDER BY name COLLATE NOCASE",
                )?;
                let platforms =
                    stmt.query_map([item], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<_>, _>>()?;
                let as_of: i64 = c
                    .query_row("SELECT checked_at FROM listing_checks WHERE item_id = ?1", [item], |r| r.get(0))
                    .optional()?
                    .unwrap_or(0);
                Ok::<_, Error>(TitleListings { platforms, as_of, region, on })
            })
            .await
    }
}

fn data_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The pictures in a title's own folder. A film that shares its folder with other files only offers pictures named for
/// it; a show or a film alone in its folder offers every picture there.
fn beside_pictures(dir: &Path, media: Option<&Path>, kind: TitleKind) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let stem = media.and_then(Path::file_stem).map(|s| s.to_string_lossy().to_lowercase());
    let mut found: Vec<PathBuf> = read
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| wms_pictures::ARTWORK_EXTS.contains(&format!(".{}", e.to_lowercase()).as_str()))
        })
        .filter(|p| match (kind, &stem) {
            (TitleKind::Show, _) | (_, None) => true,
            (_, Some(stem)) => p
                .file_stem()
                .map(|s| s.to_string_lossy().to_lowercase())
                .is_some_and(|s| s.starts_with(stem.as_str()) || !s.contains(' ') && s.len() < 40),
        })
        .collect();
    found.sort();
    found.truncate(200);
    found
}

impl Library {
    /// What refreshing a title from its sources would change, and nothing is changed.
    pub async fn refresh_preview(&self, item: i64, s: &Sources) -> Result<merge::MatchPreview, Error> {
        let inp = self.db.read(move |c| read_inputs(c, item)).await.map_err(not_a_title)?;
        let q = super::run::query_for(&inp);
        let (source, id) = s.meta.refresh_target(&inp.title.state, &q).await.map_err(|m| Error::invalid("match", m))?;
        self.match_preview(item, source, &id, s).await
    }

    /// Searches for matches to one title and keeps the best as its suggestions, unless a person has chosen already.
    /// A source that couldn't answer is `Source`, not "nothing found".
    pub async fn suggest_title(&self, item: i64, s: &Sources) -> Result<Vec<wms_metadata::Candidate>, Error> {
        let inp = self.db.read(move |c| read_inputs(c, item)).await.map_err(not_a_title)?;
        let res = s.meta.search(&super::run::query_for(&inp)).await;
        let list = wms_metadata::sources::pick_suggestions(&res).map_err(Error::Source)?;
        let (country, kept) = (inp.lib.country.clone(), list.clone());
        let lib = self
            .db
            .write(move |tx| {
                let mut t = store::load(tx, item)?;
                if t.state.meta.match_state == merge::MatchState::Auto {
                    t.state.meta.suggestions = kept;
                    t.state.meta.suggested_at = now();
                    if !t.state.meta.suggestions.is_empty() && t.state.provider.is_none() {
                        t.match_word = "needs-look".into();
                    }
                    store::save(tx, &mut t, &country)?;
                }
                Ok::<_, Error>(t.library_id)
            })
            .await?;
        self.core.tell(Change::Items { library: lib });
        Ok(list)
    }
}

/// A library a title can be moved to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MoveOption {
    /// The library.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Its kind.
    pub kind: String,
}

/// Where a title can go, or why it can't.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MoveInfo {
    /// There is somewhere to go.
    pub can: bool,
    /// Why not, in words.
    pub why: String,
    /// The libraries it can go to.
    pub options: Vec<MoveOption>,
    /// It was moved here, from this library.
    pub moved_from: Option<(i64, String)>,
}

/// Which kinds of library hold the same kind of title.
fn family(kind: &str) -> &str {
    match kind {
        "movies" | "discs" | "videos" | "commercials" => "film",
        "shows" | "anime" => "tv",
        other => other,
    }
}

/// A title and everything in it.
fn with_all_inside(c: &Connection, item: i64) -> Result<Vec<i64>, Error> {
    let mut stmt = c.prepare(
        "WITH RECURSIVE under (id) AS (SELECT ?1 UNION SELECT i.id FROM items i JOIN under u ON i.parent_id = u.id)
         SELECT id FROM under",
    )?;
    let ids = stmt.query_map([item], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(ids)
}

fn move_info(c: &Connection, item: i64) -> Result<MoveInfo, Error> {
    let none = |why: &str| MoveInfo { can: false, why: why.to_owned(), options: Vec::new(), moved_from: None };
    let (kind, library): (String, i64) =
        c.query_row("SELECT kind, library_id FROM items WHERE id = ?1", [item], |r| Ok((r.get(0)?, r.get(1)?)))?;
    if kind == "episode" {
        return Ok(none("This is an episode, so it stays with its show. Move the show instead."));
    }
    let version: bool =
        c.query_row("SELECT EXISTS (SELECT 1 FROM item_links WHERE item_id = ?1)", [item], |r| r.get(0))?;
    let attached = version || kind == "extra";
    if attached {
        return Ok(none("This is attached to another title, so it goes where that goes."));
    }
    let mut stmt = c.prepare("SELECT id, name, kind FROM libraries ORDER BY name COLLATE NOCASE")?;
    let libs: Vec<(i64, String, String)> =
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    let Some(current) = libs.iter().find(|l| l.0 == library) else {
        return Ok(none("The library it's in has gone."));
    };
    let options: Vec<MoveOption> = libs
        .iter()
        .filter(|l| l.0 != library && family(&l.2) == family(&current.2))
        .map(|l| MoveOption { id: l.0, name: l.1.clone(), kind: l.2.clone() })
        .collect();
    let from: Option<i64> =
        c.query_row("SELECT from_library FROM library_moves WHERE item_id = ?1", [item], |r| r.get(0)).optional()?;
    let moved_from = from.and_then(|f| libs.iter().find(|l| l.0 == f).map(|l| (l.0, l.1.clone())));
    let can = !options.is_empty();
    let why = if can {
        String::new()
    } else {
        let words = if family(&current.2) == "film" {
            "movie or video"
        } else if family(&current.2) == "tv" {
            "TV"
        } else {
            current.2.as_str()
        };
        format!("There's no other {words} library to move it to.")
    };
    Ok(MoveInfo { can, why, options, moved_from })
}

impl Library {
    /// Where a title can move to, or why it can't.
    pub async fn move_options(&self, item: i64) -> Result<MoveInfo, Error> {
        self.db.read(move |c| move_info(c, item)).await
    }

    /// Puts a title, and what is inside it, in another library of the same kind. Its files stay where they are: the
    /// libraries' scans are told to leave it with the library that now holds it.
    pub async fn move_title(&self, item: i64, to: i64) -> Result<(), Error> {
        let (from, moved) = self
            .db
            .write(move |tx| {
                let info = move_info(tx, item)?;
                if !info.options.iter().any(|o| o.id == to) {
                    return Err(Error::invalid(
                        "library",
                        if info.why.is_empty() { "It can't move to that library." } else { &info.why },
                    ));
                }
                let from: i64 = tx.query_row("SELECT library_id FROM items WHERE id = ?1", [item], |r| r.get(0))?;
                let ids = with_all_inside(tx, item)?;
                for &id in &ids {
                    let origin: i64 = tx
                        .query_row("SELECT from_library FROM library_moves WHERE item_id = ?1", [id], |r| r.get(0))
                        .optional()?
                        .unwrap_or(from);
                    tx.execute("UPDATE items SET library_id = ?2 WHERE id = ?1", params![id, to])?;
                    tx.execute("UPDATE library_moves SET to_library = ?2 WHERE item_id = ?1", params![id, to])?;
                    if origin == to {
                        tx.execute("DELETE FROM library_moves WHERE item_id = ?1", [id])?;
                    } else {
                        tx.execute(
                            "INSERT INTO library_moves (item_id, from_library, to_library, title, moved_at)
                             VALUES (?1, ?2, ?3, (SELECT title FROM items WHERE id = ?1), ?4)
                             ON CONFLICT (item_id) DO UPDATE SET to_library = ?3, moved_at = ?4",
                            params![id, origin, to, now()],
                        )?;
                    }
                }
                Ok::<_, Error>((from, ids))
            })
            .await?;
        // The library it left shows one title fewer; the titles themselves are the same ones, changed.
        self.items_changed(from, &[]).await;
        self.items_changed(to, &moved).await;
        Ok(())
    }
}

impl Library {
    /// Where a title's picture of this role is kept: a `cache:` reference or a path. `None` when it has none.
    pub async fn art_location(&self, item: i64, role: &str) -> Result<Option<String>, Error> {
        let role = role.to_owned();
        self.db
            .read(move |c| {
                Ok(c.query_row(
                    "SELECT location FROM item_pictures WHERE item_id = ?1 AND role = ?2",
                    params![item, role],
                    |r| r.get(0),
                )
                .optional()?)
            })
            .await
    }
}

/// Every picture a `.wittyinfo` holds for a role, kept in the image cache, as `cache:` references.
fn info_pictures(paths: &[PathBuf], role: &str, cache: &wms_pictures::ImageCache) -> Vec<String> {
    for p in paths {
        let Ok(file) = std::fs::File::open(p) else { continue };
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        let Ok(data) = wittyinfo::read_limited(file, size, wittyinfo::MAX_FILE) else { return Vec::new() };
        let Ok(info) = wittyinfo::parse(&data) else { return Vec::new() };
        let names: Vec<String> =
            witty_format::info::pictures(&info).into_iter().filter(|p| p.role == role).map(|p| p.file).collect();
        return wittyinfo::members(&data, &names)
            .into_iter()
            .filter_map(|(_, bytes)| cache.put(&bytes).ok().map(|s| s.reference()))
            .collect();
    }
    Vec::new()
}
