// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a scan writes: items, their files, markers, side files and pictures, in one transaction for each folder. Every
//! function is blocking and takes the connection of the transaction it belongs to.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use serde_json::{Map, Value};
use wms_db::rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use wms_scan::markers::Marker;
use wms_scan::names::{ExtraType, MatchRule, RuleSet};

use super::types::ScanMode;
use crate::{Error, for_modules::HELD_ENTRY};

/// What one run of a scan is, as the database remembers it (LIB-002, LIB-006).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Run {
    /// A name for this walk, in milliseconds: files this walk saw carry it in `media_files.seen`.
    pub token: i64,
    /// The mode the run was asked for.
    pub mode: ScanMode,
    /// When the run began, Unix seconds. It survives a restart.
    pub since: i64,
    /// A restart cut it short and it is carrying on.
    pub resumed: bool,
    /// The whole library was queued to be described already.
    pub queued: bool,
}

impl Run {
    pub(crate) fn full(&self) -> bool {
        self.mode == ScanMode::Full
    }
}

/// Starts a run, or carries on the one a restart cut short (unless a full rescan is asked for over a changes run).
pub(crate) fn begin_run(c: &Connection, library: i64, mode: ScanMode, now: i64, token: i64) -> Result<Run, Error> {
    let row: Option<(String, i64, i64)> = c
        .query_row("SELECT mode, started_at, queued FROM library_scans WHERE library_id = ?1", [library], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?;
    if let Some((saved, since, queued)) = row {
        let saved = ScanMode::from_word(&saved).unwrap_or_default();
        if !(mode == ScanMode::Full && saved != ScanMode::Full) {
            return Ok(Run { token, mode: saved, since, resumed: true, queued: queued != 0 });
        }
    }
    c.execute(
        "INSERT INTO library_scans (library_id, mode, started_at, queued) VALUES (?1, ?2, ?3, 0)
         ON CONFLICT (library_id) DO UPDATE SET mode = excluded.mode, started_at = excluded.started_at, queued = 0",
        params![library, mode.word(), now],
    )?;
    Ok(Run { token, mode, since: now, resumed: false, queued: false })
}

/// Forgets a run: it finished, or was ended for good.
pub(crate) fn end_run(c: &Connection, library: i64) -> Result<(), Error> {
    c.execute("DELETE FROM library_scans WHERE library_id = ?1", [library])?;
    Ok(())
}

/// The runs a restart cut short, oldest first.
pub(crate) fn unfinished(c: &Connection) -> Result<Vec<(i64, ScanMode, i64)>, Error> {
    let mut q = c.prepare("SELECT library_id, mode, started_at FROM library_scans ORDER BY started_at, library_id")?;
    let rows = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (library, mode, since) = row?;
        out.push((library, ScanMode::from_word(&mode).unwrap_or_default(), since));
    }
    Ok(out)
}

/// Notes that every item of the library has been queued to be described, so a restart doesn't queue them again.
pub(crate) fn mark_queued(c: &Connection, library: i64) -> Result<(), Error> {
    c.execute("UPDATE library_scans SET queued = 1 WHERE library_id = ?1", [library])?;
    Ok(())
}

/// When each library was last scanned, in seconds; those that never were aren't in it.
pub(crate) fn last_scans(c: &Connection) -> Result<HashMap<i64, i64>, Error> {
    let mut query = c.prepare_cached("SELECT library_id, last_scan_at FROM library_options WHERE last_scan_at > 0")?;
    let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Notes when a library was last scanned.
/// The newest title there is before a scan, in a library that was scanned before. A first scan finds everything, which
/// is no news.
pub(crate) fn newest_before(c: &Connection, library: i64) -> Result<Option<i64>, Error> {
    let scanned: bool = c.query_row(
        "SELECT EXISTS (SELECT 1 FROM library_options WHERE library_id = ?1 AND last_scan_at IS NOT NULL)",
        [library],
        |r| r.get(0),
    )?;
    Ok(if scanned { Some(c.query_row("SELECT ifnull(max(id), 0) FROM items", [], |r| r.get(0))?) } else { None })
}

pub(crate) fn touch_last_scan(c: &Connection, library: i64, now: i64) -> Result<(), Error> {
    c.execute(
        "INSERT INTO library_options (library_id, last_scan_at) VALUES (?1, ?2)
         ON CONFLICT (library_id) DO UPDATE SET last_scan_at = excluded.last_scan_at",
        params![library, now],
    )?;
    Ok(())
}

/// A library's own words about how to scan it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Options {
    pub rating_country: Option<String>,
    pub rules: Vec<MatchRule>,
    /// A library of commercials that is shown with the others.
    pub show_main: bool,
}

/// Reads a library's rules (LIB-030) and the country whose certificates it keeps.
pub(crate) fn options(c: &Connection, library: i64) -> Result<Options, Error> {
    let text: Option<String> =
        c.query_row("SELECT options FROM library_options WHERE library_id = ?1", [library], |r| r.get(0)).optional()?;
    let json: Value = text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let rating_country = json.get("ratingCountry").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
    let mut q = c.prepare(
        "SELECT id, position, pattern, lookup, tags, extra, enabled FROM library_rules WHERE library_id = ?1
         ORDER BY position, id",
    )?;
    let rows = q.query_map([library], |r| {
        let tags: String = r.get(4)?;
        let extra: String = r.get(5)?;
        Ok(MatchRule {
            id: r.get(0)?,
            position: r.get(1)?,
            pattern: r.get(2)?,
            lookup: r.get(3)?,
            tags: serde_json::from_str(&tags).unwrap_or_default(),
            extra: ExtraType::parse(&extra),
            enabled: r.get::<_, i64>(6)? != 0,
        })
    })?;
    let rules = rows.collect::<Result<Vec<_>, _>>()?;
    let show_main = json.get("showMain").and_then(Value::as_bool).unwrap_or(false);
    Ok(Options { rating_country, rules, show_main })
}

/// The rules ready to test, over the library's folders.
pub(crate) fn rule_set(options: &Options, roots: &[std::path::PathBuf]) -> RuleSet {
    RuleSet::lenient(roots.to_vec(), options.rules.clone())
}

// ------------------------------------------------------------------------------------------------ what is known

/// What the library already holds about a file (LIB-012).
#[derive(Debug, Clone)]
pub(crate) struct Known {
    pub size: i64,
    pub modified: i64,
    pub read_at: i64,
    /// It was tried, and couldn't be read.
    pub unread: bool,
    /// A module's scan made it what it is, so the server's own scan has not read it.
    pub taken: bool,
}

const CHUNK: usize = 400;

/// Which of these files are marked missing, or belong to a title that is.
pub(crate) fn marked_missing(c: &Connection, paths: &[String]) -> Result<std::collections::HashSet<String>, Error> {
    let mut out = std::collections::HashSet::new();
    for chunk in paths.chunks(CHUNK) {
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT m.path FROM media_files m JOIN items i ON i.id = m.item_id
             WHERE m.path IN ({marks}) AND (m.missing <> 0 OR i.missing <> 0)"
        );
        let mut q = c.prepare(&sql)?;
        for row in q.query_map(params_from_iter(chunk.iter()), |r| r.get::<_, String>(0))? {
            out.insert(row?);
        }
    }
    Ok(out)
}

/// The module that made most of a library's items, by its id.
pub(crate) fn made_by(c: &Connection, library: i64) -> Result<Option<String>, Error> {
    let sql = "SELECT identified_by FROM items
               WHERE library_id = ?1 AND identified_by IS NOT NULL AND json_extract(extra, '$.moduleKind') IS NOT NULL
               GROUP BY identified_by ORDER BY count(*) DESC, identified_by LIMIT 1";
    Ok(c.query_row(sql, [library], |r| r.get(0)).optional()?)
}

/// Looks up a folder's files in one go.
pub(crate) fn known(c: &Connection, paths: &[String]) -> Result<HashMap<String, Known>, Error> {
    let mut out = HashMap::with_capacity(paths.len());
    for chunk in paths.chunks(CHUNK) {
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT m.path, m.item_id, m.size, m.modified, m.read_at, m.unread IS NOT NULL,
                    i.identified_by IS NOT NULL AND json_extract(i.extra, '$.moduleKind') IS NOT NULL
             FROM media_files m JOIN items i ON i.id = m.item_id WHERE m.path IN ({marks})"
        );
        let mut q = c.prepare(&sql)?;
        let rows = q.query_map(params_from_iter(chunk.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                Known { size: r.get(2)?, modified: r.get(3)?, read_at: r.get(4)?, unread: r.get(5)?, taken: r.get(6)? },
            ))
        })?;
        for row in rows {
            let (path, k) = row?;
            out.insert(path, k);
        }
    }
    Ok(out)
}

/// Whether a known file may be left as it is: same size and time, read before (one that couldn't be is tried each time:
/// a newer FFmpeg or its drive's return may help), and, in a full rescan, read since it
/// began (LIB-002).
/// Times are whole seconds: one read in the second the full rescan began may have been read before it, so it is read.
pub(crate) fn unchanged(k: &Known, size: u64, mtime_ns: i64, run: &Run) -> bool {
    !k.taken
        && !k.unread
        && k.size == size as i64
        && k.modified == mtime_ns
        && k.read_at > 0
        && (!run.full() || k.read_at > run.since)
}

/// Says a folder's unchanged files were seen, and brings back any that had gone.
pub(crate) fn touch(c: &Connection, paths: &[String], token: i64) -> Result<(), Error> {
    for chunk in paths.chunks(CHUNK) {
        let marks = vec!["?"; chunk.len()].join(",");
        let mut args: Vec<wms_db::rusqlite::types::Value> = vec![token.into()];
        args.extend(chunk.iter().map(|p| p.clone().into()));
        c.execute(
            &format!(
                "UPDATE items SET missing = 0 WHERE missing = 1 AND id IN
                   (SELECT item_id FROM media_files WHERE path IN ({}))",
                vec!["?"; chunk.len()].join(",")
            ),
            params_from_iter(chunk.iter()),
        )?;
        c.execute(
            &format!("UPDATE media_files SET seen = ?, missing = 0 WHERE path IN ({marks})"),
            params_from_iter(args.iter()),
        )?;
    }
    Ok(())
}

/// Gives an item the new path of the file that moved.
pub(crate) fn rebase(c: &Connection, item: i64, old: &str, new: &str) -> Result<(), Error> {
    c.execute("UPDATE items SET key = ?3 WHERE id = ?1 AND key = ?2", params![item, old, new])?;
    c.execute("UPDATE media_files SET path = ?3 WHERE item_id = ?1 AND path = ?2", params![item, old, new])?;
    Ok(())
}

/// An item that was at a file's id before the file moved here, when the old path is gone from the disk. A system
/// that has no file ids (Windows, where std doesn't offer them) finds it by the file's size and modified time instead:
/// a rename keeps both, and the move is only taken when exactly one file that is gone from its place fits.
pub(crate) fn moved_from(
    c: &Connection,
    library: i64,
    file_id: Option<&str>,
    size: u64,
    modified: i64,
) -> Result<Option<(i64, String)>, Error> {
    let found: Vec<(i64, String)> = match file_id {
        Some(id) => {
            let mut q = c.prepare_cached(
                "SELECT m.item_id, m.path FROM media_files m JOIN items i ON i.id = m.item_id
                 WHERE i.library_id = ?1 AND m.file_id = ?2 AND m.size = ?3
                   AND json_extract(i.extra, '$.heldEntry') IS NULL LIMIT 4",
            )?;
            let rows = q.query_map(params![library, id, size as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<Result<_, _>>()?
        }
        None => {
            let mut q = c.prepare_cached(
                "SELECT m.item_id, m.path FROM media_files m JOIN items i ON i.id = m.item_id
                 WHERE i.library_id = ?1 AND m.file_id IS NULL AND m.size = ?2 AND m.modified = ?3 AND m.part = 0
                   AND json_extract(i.extra, '$.heldEntry') IS NULL LIMIT 8",
            )?;
            let rows = q.query_map(params![library, size as i64, modified], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<Result<_, _>>()?
        }
    };
    let mut gone = found.into_iter().filter(|(_, old)| !Path::new(old).exists());
    let first = gone.next();
    Ok(match (file_id, first) {
        (Some(_), first) => first,
        // By size and time alone, two candidates are two guesses: none is taken.
        (None, Some(one)) if gone.next().is_none() => Some(one),
        (None, _) => None,
    })
}

// ------------------------------------------------------------------------------------------------ writing items

/// A file of an item.
#[derive(Debug, Clone, Default)]
pub(crate) struct FileRow {
    pub path: String,
    pub size: i64,
    pub modified: i64,
    pub file_id: Option<String>,
    /// `MediaInfo` as JSON.
    pub probe: Option<String>,
    /// Why it couldn't be read, in words.
    pub unread: Option<String>,
}

/// A subtitle or other file beside an item.
#[derive(Debug, Clone)]
pub(crate) struct SideRow {
    pub role: &'static str,
    pub path: String,
    pub facts: Value,
}

/// A picture beside an item or inside its file.
#[derive(Debug, Clone)]
pub(crate) struct Pic {
    pub role: &'static str,
    pub source: &'static str,
    pub location: String,
}

/// An item as a scan sees it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Draft {
    /// What is inside its files isn't read yet.
    pub unread: bool,
    pub kind: String,
    pub key: String,
    pub parent: Option<i64>,
    pub title: String,
    pub sort_title: String,
    pub year: Option<i64>,
    pub number: Option<i64>,
    pub number_end: Option<i64>,
    pub disc_number: Option<i64>,
    pub artist: Option<String>,
    pub album_artist: Option<String>,
    pub album: Option<String>,
    pub genres: Option<Vec<String>>,
    pub runtime_ms: Option<i64>,
    pub content_rating: Option<String>,
    pub min_age: Option<i64>,
    pub tags: Vec<String>,
    /// Kept out of browsing and search (commercials).
    pub hidden: bool,
    /// Its files changed or are new: describe it again.
    pub describe: bool,
    /// Keys of `extra` the scan owns; the rest of what is there stays.
    pub extra: Map<String, Value>,
    pub files: Vec<FileRow>,
    /// Some: the scan's own markers are rewritten to these.
    pub markers: Option<Vec<Marker>>,
    /// Some: the subtitles beside it are rewritten to these.
    pub subtitles: Option<Vec<SideRow>>,
    /// Some: the pictures beside it are these; ones that went are dropped.
    pub pictures: Option<Vec<Pic>>,
    /// Set `identified_by` to none: the scan identified it again.
    pub reidentify: bool,
}

impl Draft {
    pub(crate) fn new(kind: &str, key: impl Into<String>, title: impl Into<String>) -> Draft {
        let title = title.into();
        Draft {
            kind: kind.into(),
            key: key.into(),
            sort_title: wms_scan::names::sort_title(&title),
            title,
            ..Draft::default()
        }
    }
}

/// What saving an item came to.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code, reason = "read by callers that report what changed")]
pub(crate) struct Saved {
    pub id: i64,
    pub is_new: bool,
    /// Anything was written.
    pub changed: bool,
}

fn json_list(v: &[String]) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "[]".into())
}

/// The entry of a module that has one of these files.
pub(crate) fn entry_holding(c: &Connection, files: &[FileRow]) -> Result<Option<i64>, Error> {
    let sql =
        format!("SELECT i.id FROM media_files m JOIN items i ON i.id = m.item_id WHERE m.path = ?1 AND {HELD_ENTRY}");
    for f in files {
        if let Some(id) = c.prepare_cached(&sql)?.query_row([&f.path], |r| r.get(0)).optional()? {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// The files that entries of modules have in this library.
pub(crate) fn entry_files(c: &Connection, library: i64) -> Result<Vec<String>, Error> {
    let sql = format!(
        "SELECT m.path FROM media_files m JOIN items i ON i.id = m.item_id WHERE i.library_id = ?1 AND {HELD_ENTRY}"
    );
    let found = c.prepare_cached(&sql)?.query_map([library], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(found)
}

/// Saves an item: adds it, or brings what the scan owns up to date. A title the owner locked, or one that has been
/// matched, keeps its details; what the scan reads from the files (numbers, files, markers) is always current.
pub(crate) fn save(c: &Connection, library: i64, d: &Draft, run: &Run, now: i64) -> Result<Saved, Error> {
    // A module gave this file to an item of its own while the scan was reading it.
    if let Some(id) = entry_holding(c, &d.files)? {
        return Ok(Saved { id, is_new: false, changed: false });
    }
    // What sits inside a title belongs where the title is: a show moved to another library keeps its new episodes.
    let scanning = library;
    let library = match d.parent {
        Some(p) => {
            c.query_row("SELECT library_id FROM items WHERE id = ?1", [p], |r| r.get(0)).optional()?.unwrap_or(library)
        }
        None => library,
    };
    type Row = (
        i64,
        String,
        String,
        String,
        i64,
        String,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        String,
        Option<String>,
    );
    let existing: Option<Row> = c
        .query_row(
            "SELECT id, locks, match_state, extra, missing, title, number, number_end, disc_number, year, sort_title,
                    album FROM items WHERE library_id = ?1 AND key = ?3 AND (kind = ?2
                      OR ?2 IN ('movie', 'show') AND kind IN ('movie', 'show')
                         AND EXISTS (SELECT 1 FROM json_each(items.locks) WHERE value = 'kind'))
                    ORDER BY kind = ?2 DESC LIMIT 1",
            params![library, d.kind, d.key],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                ))
            },
        )
        .optional()?;
    if existing.is_none()
        && let Some(id) = moved_away(c, scanning, d)?
    {
        // A title that was moved to another library stays there, whatever happened to its files since.
        return Ok(Saved { id, is_new: false, changed: false });
    }
    let extra_new = |old: &str, found: &Map<String, Value>| -> String {
        let mut m: Map<String, Value> = serde_json::from_str(old).unwrap_or_default();
        for (k, v) in found {
            if v.is_null() {
                m.remove(k); // null says the scan found nothing of it any more
            } else {
                m.insert(k.clone(), v.clone());
            }
        }
        Value::Object(m).to_string()
    };
    let (id, is_new, mut changed) = match existing {
        None => {
            // What is new inside a removed show stays out of sight with the rest of it.
            let hidden = d.hidden
                || match d.parent {
                    Some(p) => c
                        .query_row("SELECT hidden FROM items WHERE id = ?1", [p], |r| r.get::<_, i64>(0))
                        .optional()?
                        .is_some_and(|h| h != 0),
                    None => false,
                };
            c.execute(
                "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, number, number_end,
                   disc_number, year, genres, tags, runtime_ms, artist, album_artist, album, content_rating, min_age,
                   extra, hidden, added_at, updated_at, describe)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20,
                   ?21, ?21, 1)",
                params![
                    library,
                    d.parent,
                    d.kind,
                    d.key,
                    d.title,
                    d.sort_title,
                    d.number,
                    d.number_end,
                    d.disc_number,
                    d.year,
                    json_list(d.genres.as_deref().unwrap_or(&[])),
                    json_list(&d.tags),
                    d.runtime_ms,
                    d.artist,
                    d.album_artist,
                    d.album,
                    d.content_rating,
                    d.min_age,
                    extra_new("{}", &d.extra),
                    i64::from(hidden),
                    now,
                ],
            )?;
            let id = c.last_insert_rowid();
            if library != scanning {
                // The files are still in the folders of the library that found them; the new library's scans must
                // not take them for gone.
                c.execute(
                    "INSERT OR IGNORE INTO library_moves (item_id, from_library, to_library, title, moved_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![id, scanning, library, d.title, now],
                )?;
            }
            (id, true, true)
        }
        Some((id, locks, state, extra, was_missing, title, number, number_end, disc, year, sort, album)) => {
            let locks: Vec<String> = serde_json::from_str(&locks).unwrap_or_default();
            let locked = |f: &str| locks.iter().any(|l| l == f);
            // A title that someone or something else named keeps its name; the file's name only names the unmatched.
            // Nor is a title whose module described it from inside the file, until the file changes.
            let described = extra.contains("\"described\":true");
            let names_it = state == "unmatched" && !described;
            let new_title = if names_it && !locked("title") { d.title.clone() } else { title.clone() };
            let new_sort =
                if names_it && !locked("title") && !locked("sortTitle") { d.sort_title.clone() } else { sort.clone() };
            let new_year = if d.year.is_some() && names_it && !locked("year") { d.year } else { year };
            let new_album =
                if d.album.is_some() && !locked("album") && !described { d.album.clone() } else { album.clone() };
            let new_number = if described { number.or(d.number) } else { d.number };
            let same = new_title == title
                && new_sort == sort
                && new_year == year
                && new_number == number
                && d.number_end == number_end
                && d.disc_number == disc
                && new_album == album
                && was_missing == 0
                && !d.describe
                && d.files.is_empty();
            // An edition a person set stays, whatever a naming rule reads from the path.
            let mut found = d.extra.clone();
            if locked("edition") {
                found.remove("edition");
            }
            if d.reidentify {
                // What a module said of it goes with the module.
                for key in ["moduleKind", crate::for_modules::MODULE_WORD, "moduleGroup", "facets"] {
                    found.insert(key.into(), Value::Null);
                }
            }
            // An unchanged item is not saved again (LIB-012): not even its timestamp moves.
            if same && !extra_differs(c, id, &found)? && !parent_differs(c, id, d.parent)? {
                (id, false, false)
            } else {
                c.execute(
                    "UPDATE items SET parent_id = ?2, title = ?3, sort_title = ?4, year = ?5, number = ?6,
                       number_end = ?7, disc_number = ?8, runtime_ms = coalesce(?9, runtime_ms),
                       artist = coalesce(?10, artist), album_artist = coalesce(?11, album_artist), album = ?12,
                       content_rating = coalesce(?13, content_rating), min_age = coalesce(?14, min_age),
                       genres = coalesce(?15, genres), extra = ?16, missing = 0, updated_at = ?17,
                       describe = CASE WHEN ?18 THEN 1 ELSE describe END
                     WHERE id = ?1",
                    params![
                        id,
                        d.parent,
                        new_title,
                        new_sort,
                        new_year,
                        new_number,
                        d.number_end,
                        d.disc_number,
                        d.runtime_ms,
                        d.artist,
                        d.album_artist,
                        new_album,
                        d.content_rating,
                        d.min_age,
                        d.genres.as_deref().map(json_list),
                        extra_new(&extra, &found),
                        now,
                        d.describe,
                    ],
                )?;
                (id, false, true)
            }
        }
    };
    if d.reidentify && changed {
        c.execute("UPDATE items SET identified_by = NULL, play_route = NULL, route_by = NULL, described_by = NULL WHERE id = ?1", [id])?;
    }
    if !d.files.is_empty() {
        let keep: Vec<&str> = d.files.iter().map(|f| f.path.as_str()).collect();
        let marks = vec!["?"; keep.len()].join(",");
        let mut args: Vec<&dyn wms_db::rusqlite::ToSql> = vec![&id];
        args.extend(keep.iter().map(|p| p as &dyn wms_db::rusqlite::ToSql));
        c.execute(&format!("DELETE FROM media_files WHERE item_id = ? AND path NOT IN ({marks})"), args.as_slice())?;
        for (part, f) in d.files.iter().enumerate() {
            c.execute(
                "INSERT INTO media_files (item_id, part, path, size, modified, file_id, probe, probed_by, missing, seen,
                   read_at, unread) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9, ?10, ?11)
                 ON CONFLICT (path) DO UPDATE SET item_id = excluded.item_id, part = excluded.part,
                   size = excluded.size, modified = excluded.modified, file_id = excluded.file_id,
                   probe = excluded.probe, probed_by = excluded.probed_by, missing = 0, seen = excluded.seen,
                   read_at = excluded.read_at, unread = excluded.unread",
                params![
                    id,
                    part as i64,
                    f.path,
                    f.size,
                    f.modified,
                    f.file_id,
                    f.probe,
                    f.probe.as_ref().map(|_| "ffprobe"),
                    run.token,
                    if d.unread { 0 } else { now },
                    f.unread
                ],
            )?;
        }
        changed = true;
    }
    if let Some(ms) = &d.markers {
        // The scan rewrites what it read from the file's chapters; markers an administrator set stay (LIB-102).
        c.execute("DELETE FROM markers WHERE item_id = ?1 AND source = 'chapters'", [id])?;
        for m in ms {
            c.execute(
                "INSERT OR REPLACE INTO markers (item_id, kind, source, start_ms, end_ms, label)
                 VALUES (?1, ?2, 'chapters', ?3, ?4, ?5)",
                params![id, m.kind.as_str(), m.start_ms, m.end_ms, m.label],
            )?;
        }
    }
    if let Some(subs) = &d.subtitles {
        c.execute("DELETE FROM side_files WHERE item_id = ?1 AND role = 'subtitle'", [id])?;
        for s in subs {
            c.execute(
                "INSERT OR REPLACE INTO side_files (item_id, role, path, facts) VALUES (?1, ?2, ?3, ?4)",
                params![id, s.role, s.path, s.facts.to_string()],
            )?;
        }
    }
    if let Some(pics) = &d.pictures {
        save_pictures(c, id, pics)?;
    }
    if is_new || changed {
        crate::module_rating::keep(c, id)?;
    }
    let hidden_now: bool = c.query_row("SELECT hidden != 0 FROM items WHERE id = ?1", [id], |r| r.get(0))?;
    if !d.hidden && !hidden_now && (is_new || changed) {
        crate::search::index(c, id)?;
    }
    Ok(Saved { id, is_new, changed })
}

/// Before a module's claim is saved: the item that has its files becomes the claim's, so what is known of the title
/// (its matches, what was watched) is kept. Says whether the claim is what the library already has.
pub(crate) fn hand_over(c: &Connection, library: i64, d: &Draft, module: &str) -> Result<bool, Error> {
    let Some(first) = d.files.first() else { return Ok(false) };
    if entry_holding(c, &d.files)?.is_some() {
        return Ok(true);
    }
    let held: Option<i64> = c
        .query_row(
            "SELECT id FROM items WHERE library_id = ?1 AND kind = ?2 AND key = ?3",
            params![library, d.kind, d.key],
            |r| r.get(0),
        )
        .optional()?;
    if held.is_none() {
        let mut owner = None;
        for f in &d.files {
            owner = c
                .query_row(
                    "SELECT i.id FROM media_files m JOIN items i ON i.id = m.item_id
                     WHERE m.path = ?1 AND i.library_id = ?2",
                    params![f.path, library],
                    |r| r.get(0),
                )
                .optional()?;
            if owner.is_some() {
                break;
            }
        }
        // One that also holds files the module didn't claim stays what those are.
        if let Some(id) = owner {
            let mut q = c.prepare_cached("SELECT path FROM media_files WHERE item_id = ?1 AND missing = 0")?;
            for path in q.query_map([id], |r| r.get::<_, String>(0))? {
                let path = path?;
                if d.files.iter().all(|f| f.path != path) {
                    return Ok(false);
                }
            }
        }
        if owner.is_none()
            && let Some((item, old)) =
                moved_from(c, library, first.file_id.as_deref(), first.size as u64, first.modified)?
        {
            rebase(c, item, &old, &first.path)?;
            owner = Some(item);
        }
        if let Some(id) = owner {
            c.execute(
                "UPDATE items SET key = ?3, parent_id = NULL, kind = CASE
                   WHEN EXISTS (SELECT 1 FROM json_each(items.locks) WHERE value = 'kind') THEN kind ELSE ?2 END
                 WHERE id = ?1",
                params![id, d.kind, d.key],
            )?;
        }
    }
    let word = d.extra.get("moduleKind").and_then(Value::as_str);
    let same: bool = c.query_row(
        "SELECT EXISTS (SELECT 1 FROM items i JOIN media_files m ON m.item_id = i.id AND m.path = i.key
           WHERE i.library_id = ?1 AND i.kind = ?2 AND i.key = ?3 AND i.identified_by = ?4
             AND json_extract(i.extra, '$.moduleKind') IS ?5 AND i.missing = 0 AND m.size = ?6 AND m.modified = ?7)",
        params![library, d.kind, d.key, module, word, first.size, first.modified],
        |r| r.get(0),
    )?;
    Ok(same)
}

/// The files of the item a module made of a group, in order.
pub(crate) fn group_files(
    c: &Connection,
    library: i64,
    module: &str,
    group: &str,
) -> Result<Vec<std::path::PathBuf>, Error> {
    let mut q = c.prepare_cached(
        "SELECT m.path FROM media_files m JOIN items i ON i.id = m.item_id
         WHERE i.library_id = ?1 AND i.identified_by = ?2 AND json_extract(i.extra, '$.moduleGroup') = ?3
           AND i.missing = 0 AND m.missing = 0 ORDER BY i.id, m.part",
    )?;
    let rows = q.query_map(params![library, module, group], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?.into_iter().map(Into::into).collect())
}

/// The title this draft is, when it was moved out of `library` into another one.
fn moved_away(c: &Connection, library: i64, d: &Draft) -> Result<Option<i64>, Error> {
    let same: Option<i64> = c
        .query_row(
            "SELECT i.id FROM items i JOIN library_moves lm ON lm.item_id = i.id
             WHERE lm.from_library = ?1 AND i.library_id != ?1 AND i.kind = ?2 AND i.key = ?3",
            params![library, d.kind, d.key],
            |r| r.get(0),
        )
        .optional()?;
    Ok(same)
}

fn extra_differs(c: &Connection, id: i64, extra: &Map<String, Value>) -> Result<bool, Error> {
    if extra.is_empty() {
        return Ok(false);
    }
    let old: String = c.query_row("SELECT extra FROM items WHERE id = ?1", [id], |r| r.get(0))?;
    let old: Map<String, Value> = serde_json::from_str(&old).unwrap_or_default();
    Ok(extra.iter().any(|(k, v)| if v.is_null() { old.contains_key(k) } else { old.get(k) != Some(v) }))
}

fn parent_differs(c: &Connection, id: i64, parent: Option<i64>) -> Result<bool, Error> {
    let old: Option<i64> = c.query_row("SELECT parent_id FROM items WHERE id = ?1", [id], |r| r.get(0))?;
    Ok(old != parent)
}

/// Keeps the pictures beside an item as the scan found them. A picture someone chose or a service gave stays unless
/// there is a picture beside the media for its role: beside wins (LIB-059 order), and a picture beside that is gone is
/// dropped, so the next describe looks for another. One a module gave stays for as long as the item is a module's. A picture a person chose by hand, and the roles of a locked poster
/// or backdrop field, are never touched.
pub(crate) fn save_pictures(c: &Connection, item: i64, pics: &[Pic]) -> Result<(), Error> {
    let locked = locked_pictures(c, item)?;
    let locked = |role: &str| locked.iter().any(|l| *l == role);
    for p in pics.iter().filter(|p| !locked(p.role)) {
        c.execute(
            "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (item_id, role) DO UPDATE SET source = excluded.source, location = excluded.location,
               width = NULL, height = NULL
             WHERE item_pictures.source <> 'you'
               AND (item_pictures.source IN ('beside', 'embedded', 'made', 'module') OR excluded.source = 'beside')",
            params![item, p.role, p.source, p.location],
        )?;
    }
    let roles: BTreeSet<&str> = pics.iter().map(|p| p.role).collect();
    let mut stale = Vec::new();
    {
        let mut q = c.prepare(
            "SELECT p.role FROM item_pictures p JOIN items i ON i.id = p.item_id
             WHERE p.item_id = ?1 AND (p.source IN ('beside', 'embedded')
               OR (p.source = 'module' AND json_extract(i.extra, '$.moduleKind') IS NULL))",
        )?;
        for row in q.query_map([item], |r| r.get::<_, String>(0))? {
            let role = row?;
            if !roles.contains(role.as_str()) && !locked(&role) {
                stale.push(role);
            }
        }
    }
    for role in stale {
        c.execute("DELETE FROM item_pictures WHERE item_id = ?1 AND role = ?2", params![item, role])?;
    }
    Ok(())
}

/// The picture roles a title's locked fields keep. An album's cover is its poster, and so is an episode's still.
fn locked_pictures(c: &Connection, item: i64) -> Result<Vec<&'static str>, Error> {
    let (kind, locks): (String, String) =
        c.query_row("SELECT kind, locks FROM items WHERE id = ?1", [item], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let locks: Vec<String> = serde_json::from_str(&locks).unwrap_or_default();
    let mut roles = Vec::new();
    for lock in &locks {
        match lock.as_str() {
            "poster" if kind == "episode" => roles.push("thumbnail"),
            "poster" => roles.extend(["poster", "cover"]),
            "backdrop" => roles.push("backdrop"),
            "banner" => roles.push("banner"),
            "logo" => roles.push("logo"),
            _ => {}
        }
    }
    Ok(roles)
}

// ------------------------------------------------------------------------------------------------ tidying

/// A module's entry stays whatever became of its file, which is looked for by name: the walk leaves it out.
fn entry_files_seen(c: &Connection, library: i64, offline: &[std::path::PathBuf]) -> Result<(), Error> {
    for path in entry_files(c, library)? {
        if !offline.iter().any(|o| Path::new(&path).starts_with(o)) {
            let gone = !Path::new(&path).is_file();
            c.execute("UPDATE media_files SET missing = ?2 WHERE path = ?1 AND missing != ?2", params![path, gone])?;
        }
    }
    Ok(())
}

/// Marks what a scan didn't see as missing, and what it saw again as back (LIB-011). `offline` are places that
/// couldn't be looked at: what they held is kept (LIB-010).
/// The titles of a library that are there, as far as the last scan saw.
pub(crate) fn live_items(c: &Connection, library: i64) -> Result<Vec<i64>, Error> {
    let mut q = c.prepare_cached("SELECT id FROM items WHERE library_id = ?1 AND missing = 0")?;
    let rows = q.query_map([library], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(crate) fn mark_missing(
    c: &Connection,
    library: i64,
    run: &Run,
    offline: &[std::path::PathBuf],
    scope: Option<&[super::types::Scope]>,
) -> Result<u64, Error> {
    let mut gone: Vec<i64> = Vec::new();
    {
        let mut q = c.prepare(
            "SELECT m.id, m.path FROM media_files m JOIN items i ON i.id = m.item_id
             WHERE i.library_id = ?1 AND m.missing = 0 AND m.seen != ?2 AND json_extract(i.extra, '$.heldEntry') IS NULL
               AND NOT EXISTS (SELECT 1 FROM library_moves lm WHERE lm.item_id = i.id AND lm.to_library = ?1)",
        )?;
        for row in q.query_map(params![library, run.token], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
            let (id, path) = row?;
            // A scan kept to part of the library says nothing of the rest.
            let looked = scope.is_none_or(|scope| scope.iter().any(|s| s.holds(Path::new(&path))));
            if looked && !offline.iter().any(|o| Path::new(&path).starts_with(o)) {
                gone.push(id);
            }
        }
    }
    entry_files_seen(c, library, offline)?;
    let n = gone.len() as u64;
    for chunk in gone.chunks(CHUNK) {
        let marks = vec!["?"; chunk.len()].join(",");
        c.execute(
            &format!("UPDATE media_files SET missing = 1 WHERE id IN ({marks})"),
            params_from_iter(chunk.iter()),
        )?;
    }
    // Files first, then what holds them, then what holds those.
    c.execute(
        "UPDATE items SET missing = 1 WHERE library_id = ?1 AND missing = 0 AND json_extract(extra, '$.heldEntry') IS NULL
           AND EXISTS (SELECT 1 FROM media_files m WHERE m.item_id = items.id)
           AND NOT EXISTS (SELECT 1 FROM media_files m WHERE m.item_id = items.id AND m.missing = 0)",
        [library],
    )?;
    // A title whose files all went to another one, as when a module makes one item of several discs.
    c.execute(
        "UPDATE items SET missing = 1 WHERE library_id = ?1 AND missing = 0 AND json_extract(extra, '$.heldEntry') IS NULL
           AND kind IN ('movie', 'extra', 'episode', 'video', 'track')
           AND NOT EXISTS (SELECT 1 FROM media_files m WHERE m.item_id = items.id)",
        [library],
    )?;
    c.execute(
        "UPDATE items SET missing = 0 WHERE library_id = ?1 AND missing = 1
           AND EXISTS (SELECT 1 FROM media_files m WHERE m.item_id = items.id AND m.missing = 0)",
        [library],
    )?;
    // One that holds others is there while something in it is, or a file of its own: a film made a series by hand.
    for kinds in [&["season", "album"][..], &["show", "artist"][..]] {
        let list = kinds.iter().map(|k| format!("'{k}'")).collect::<Vec<_>>().join(",");
        c.execute(
            &format!(
                "UPDATE items SET missing = 1 WHERE library_id = ?1 AND missing = 0 AND kind IN ({list})
                   AND json_extract(extra, '$.heldEntry') IS NULL
                   AND NOT EXISTS (SELECT 1 FROM items k WHERE k.parent_id = items.id AND k.missing = 0)
                   AND NOT EXISTS (SELECT 1 FROM media_files m WHERE m.item_id = items.id AND m.missing = 0)"
            ),
            [library],
        )?;
        c.execute(
            &format!(
                "UPDATE items SET missing = 0 WHERE library_id = ?1 AND missing = 1 AND kind IN ({list})
                   AND EXISTS (SELECT 1 FROM items k WHERE k.parent_id = items.id AND k.missing = 0)"
            ),
            [library],
        )?;
    }
    Ok(n)
}

/// Makes the extras of a library of commercials clips like its others, as they are found now: the same items, so what
/// a channel or a person has chosen of them stays. Gives those it changed.
pub(crate) fn extras_to_clips(c: &Connection, library: i64, now: i64) -> Result<Vec<i64>, Error> {
    let mut q = c.prepare(
        "UPDATE OR IGNORE items SET kind = 'movie', parent_id = NULL, extra = json_remove(extra, '$.extraType'),
           updated_at = ?2
         WHERE library_id = ?1 AND kind = 'extra' AND json_extract(extra, '$.heldEntry') IS NULL
         RETURNING id",
    )?;
    let changed = q.query_map(params![library, now], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(changed)
}

/// Queues every item of the library to be described again (a full rescan, LIB-003).
pub(crate) fn queue_all(c: &Connection, library: i64) -> Result<(), Error> {
    c.execute(
        "UPDATE items SET describe = 1
         WHERE library_id = ?1 AND missing = 0 AND json_extract(extra, '$.heldEntry') IS NULL",
        [library],
    )?;
    mark_queued(c, library)
}

/// The next batch of items waiting to be described, after `after`.
pub(crate) fn to_describe(c: &Connection, library: i64, after: i64, limit: usize) -> Result<Vec<i64>, Error> {
    let mut q = c.prepare_cached(
        "SELECT id FROM items WHERE library_id = ?1 AND missing = 0 AND describe = 1 AND id > ?2
         ORDER BY id LIMIT ?3",
    )?;
    let rows = q.query_map(params![library, after, limit as i64], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// How many items wait to be described.
pub(crate) fn describe_count(c: &Connection, library: i64) -> Result<u64, Error> {
    Ok(c.query_row(
        "SELECT count(*) FROM items WHERE library_id = ?1 AND missing = 0 AND describe = 1",
        [library],
        |r| r.get::<_, i64>(0),
    )? as u64)
}

/// Says a batch has been described.
pub(crate) fn described(c: &Connection, ids: &[i64]) -> Result<(), Error> {
    for chunk in ids.chunks(CHUNK) {
        let marks = vec!["?"; chunk.len()].join(",");
        c.execute(&format!("UPDATE items SET describe = 0 WHERE id IN ({marks})"), params_from_iter(chunk.iter()))?;
    }
    Ok(())
}
