// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Library health (LIB-125, LIB-149): what in the libraries needs a look, each with the fix that exists for it. It reads
//! what is stored, not the media. The one check that reads files (the NFO check) runs only when someone asks, as a
//! background job, and keeps what it found until the next time. Forgetting is only for what is gone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use wms_db::rusqlite::{Connection, OptionalExtension, params};
use wms_media::MediaInfo;
use wms_scan::names::LibraryKind;
use wms_scan::sidecars::health::{
    self, HealthInput, ItemIn, LibraryIn, Options, Report, ShowIn, SidecarItem, SidecarLimits, UnmatchedIn,
};
use wms_scan::sidecars::json::SidecarJson;
use wms_scan::sidecars::nfo::Nfo;

use crate::matching::QueueQuery;
use crate::{Error, Library, now};

/// What to look at.
#[derive(Debug, Clone, Default)]
pub struct HealthQuery {
    /// One library, or every one.
    pub library: Option<i64>,
    /// Rows a section, at most (default 25, up to 500).
    pub limit: usize,
    /// One section (see [`SECTIONS`]), or every one.
    pub only: Option<String>,
    /// Libraries being scanned right now, whose numbers are moving.
    pub scanning: Vec<i64>,
    /// Libraries whose module isn't installed or is off, each with the module's name when the module host knows it.
    pub unscanned: Vec<(i64, Option<String>)>,
    /// No key for The Movie Database is saved, which is said where films go without a poster for want of it.
    pub no_film_key: bool,
}

/// A row for each film library with films whose poster is missing or one this server made.
fn key_rows(c: &Connection) -> Result<Vec<health::Row>, Error> {
    let mut q = c.prepare(
        "SELECT l.id, l.name, count(*) FROM libraries l JOIN items i ON i.library_id = l.id
         WHERE l.kind = 'movies' AND i.kind = 'movie' AND i.missing = 0 AND i.hidden = 0
           AND NOT EXISTS (SELECT 1 FROM item_pictures p WHERE p.item_id = i.id AND p.role = 'poster'
                           AND p.source NOT IN ('frame', 'made'))
         GROUP BY l.id ORDER BY l.id",
    )?;
    let rows = q.query_map([], |r| Ok(health::key_row(r.get(0)?, &r.get::<_, String>(1)?, r.get(2)?)))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// A row for each title whose age rating isn't known, but not for what is in a show that is listed itself.
fn rating_rows(c: &Connection) -> Result<Vec<health::Row>, Error> {
    let mut q = c.prepare(
        "SELECT i.id, i.kind, i.library_id, i.title, i.year, i.content_rating FROM items i
         LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items g ON g.id = p.parent_id
         WHERE i.min_age = ?1 AND i.missing = 0 AND i.hidden = 0 AND i.content_rating <> ''
           AND IFNULL(p.min_age, 0) <> ?1 AND IFNULL(g.min_age, 0) <> ?1
         ORDER BY i.sort_title, i.id",
    )?;
    let rows = q.query_map([wms_core::UNKNOWN_AGE], |r| {
        let (title, rating): (String, String) = (r.get(3)?, r.get(5)?);
        Ok(health::rating_row(r.get(0)?, &r.get::<_, String>(1)?, r.get(2)?, &title, r.get(4)?, &rating))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// A row for each of these libraries, naming the module: the one given, or else the one that made most of its titles.
fn module_rows(c: &Connection, unscanned: &[(i64, Option<String>)]) -> Result<Vec<health::Row>, Error> {
    let mut library = c.prepare("SELECT name FROM libraries WHERE id = ?1")?;
    let mut made = c.prepare(
        "SELECT identified_by FROM items WHERE library_id = ?1 AND identified_by IS NOT NULL
         GROUP BY identified_by ORDER BY count(*) DESC, identified_by LIMIT 1",
    )?;
    let mut rows = Vec::new();
    for (id, module) in unscanned {
        let Some(name) = library.query_row([id], |r| r.get::<_, String>(0)).optional()? else { continue };
        let module = match module {
            Some(m) => Some(m.clone()),
            None => made.query_row([id], |r| r.get(0)).optional()?,
        };
        rows.push(health::module_row(*id, &name, module.as_deref()));
    }
    Ok(rows)
}

/// The kinds of problem the page lists, in the order it shows them.
pub fn problem_kinds() -> &'static [&'static str] {
    &health::SECTIONS
}

fn read_input(c: &Connection, q: &HealthQuery) -> Result<HealthInput, Error> {
    let mut input = HealthInput::default();
    {
        let mut stmt = c.prepare("SELECT id, kind FROM libraries ORDER BY id")?;
        for r in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
            let (id, kind) = r?;
            let kind = LibraryKind::parse(&kind).unwrap_or(LibraryKind::Movies);
            input.libraries.push(LibraryIn { id, kind, scanning: q.scanning.contains(&id) });
        }
    }
    // Every title with a file.
    let mut stmt = c.prepare(
        "SELECT i.id, i.library_id, i.kind, i.title, i.year, p.kind, p.number, g.id, i.number, i.released,
           i.missing, coalesce(m.provider, ''), coalesce(m.provider_id, ''), i.hidden,
           (SELECT location FROM item_pictures x WHERE x.item_id = i.id AND x.role IN ('poster', 'thumbnail') LIMIT 1),
           f.path, f.size, f.probe, f.probed_by, f.missing, json_extract(i.extra, '$.endsEarly'),
           EXISTS (SELECT 1 FROM item_links v WHERE v.item_id = i.id)
         FROM items i
           LEFT JOIN item_meta m ON m.item_id = i.id
           LEFT JOIN items p ON p.id = i.parent_id
           LEFT JOIN items g ON g.id = CASE WHEN p.kind = 'season' THEN p.parent_id WHEN p.kind = 'show' THEN p.id END
           LEFT JOIN media_files f ON f.item_id = i.id AND f.part = 0
         WHERE i.kind IN ('movie', 'video', 'episode', 'extra')",
    )?;
    let rows = stmt.query_map([], |r| {
        let kind: String = r.get(2)?;
        let parent_kind: Option<String> = r.get(5)?;
        let season_no: Option<i64> = r.get(6)?;
        let probe: Option<String> = r.get(17)?;
        let probed_by: Option<String> = r.get(18)?;
        let info = probe.as_deref().and_then(|p| serde_json::from_str::<MediaInfo>(p).ok());
        let container = match (&info, &probed_by) {
            (Some(i), _) => i.container.clone(),
            (None, Some(_)) => String::new(), // it was probed and nothing came back
            (None, None) => "pending".into(), // not probed yet, which isn't a fault
        };
        let height =
            info.as_ref().and_then(|i| i.video()).and_then(|v| v.video.as_ref()).map_or(0, |v| i64::from(v.height));
        let file_missing = r.get::<_, Option<i64>>(19)?.is_some_and(|m| m != 0);
        let ends: Option<String> = r.get(20)?;
        let ends_early = ends.and_then(|e| serde_json::from_str::<(i64, i64)>(&e).ok()).filter(|(a, b)| a < b);
        let episode = kind == "episode";
        Ok(ItemIn {
            id: r.get(0)?,
            library_id: r.get(1)?,
            kind: "video".into(),
            path: r.get::<_, Option<String>>(15)?.unwrap_or_default(),
            title: r.get(3)?,
            year: r.get::<_, Option<i64>>(4)?.map(|y| y as i32),
            show_id: if episode { r.get(7)? } else { None },
            season: if episode && parent_kind.as_deref() == Some("season") {
                season_no.map(|n| n as i32)
            } else {
                None
            },
            episode: if episode { r.get::<_, Option<i64>>(8)?.map(|n| n as i32) } else { None },
            has_aired: r.get::<_, Option<String>>(9)?.is_some(),
            missing: r.get::<_, i64>(10)? != 0 || file_missing,
            provider: r.get(11)?,
            provider_id: r.get(12)?,
            height,
            size: r.get::<_, Option<i64>>(16)?.unwrap_or(0),
            poster: r.get::<_, Option<String>>(14)?.unwrap_or_default(),
            container,
            // Extras and other copies of a film are attached to a title, not titles of their own.
            linked: kind == "extra" || r.get::<_, i64>(21)? != 0,
            removed: r.get::<_, i64>(13)? != 0,
            ends_early,
        })
    })?;
    for r in rows {
        let i = r?;
        // Only titles with a file say anything about files.
        if !i.path.is_empty() {
            input.items.push(i);
        }
    }
    // Shows.
    let mut stmt = c.prepare(
        "SELECT i.id, i.library_id, i.title, i.key, i.year, i.missing, coalesce(m.provider, ''), i.hidden,
           coalesce((SELECT location FROM item_pictures x WHERE x.item_id = i.id AND x.role = 'poster'), '')
         FROM items i LEFT JOIN item_meta m ON m.item_id = i.id WHERE i.kind = 'show'",
    )?;
    for r in stmt.query_map([], |r| {
        Ok(ShowIn {
            id: r.get(0)?,
            library_id: r.get(1)?,
            title: r.get(2)?,
            path: r.get(3)?,
            year: r.get::<_, Option<i64>>(4)?.map(|y| y as i32),
            missing: r.get::<_, i64>(5)? != 0,
            provider: r.get(6)?,
            removed: r.get::<_, i64>(7)? != 0,
            poster: r.get(8)?,
        })
    })? {
        input.shows.push(r?);
    }
    Ok(input)
}

fn problem_of(path: &std::path::Path, bytes: &[u8]) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if name.ends_with(".nfo") {
        match Nfo::parse(bytes, None) {
            Ok(_) => String::new(),
            Err(e) => e.to_string(),
        }
    } else {
        match SidecarJson::parse(bytes) {
            Ok(_) => String::new(),
            Err((line, msg)) => format!("line {line}: {msg}"),
        }
    }
}

impl Library {
    /// How many of the titles Library health lists for their rating these limits hide for that reason alone: ones the
    /// person would see if the title had no rating to know.
    pub async fn hidden_for_unknown_rating(&self, limits: &wms_core::Limits) -> Result<i64, Error> {
        if limits.ages.is_none() && limits.kinds.is_none() {
            return Ok(0);
        }
        let apart_from_ages = wms_core::Limits { ages: None, kinds: Default::default(), ..limits.clone() };
        let (otherwise, mut args) = crate::items::limits_of(&apart_from_ages);
        let (seen, more) = crate::items::limits_of(limits);
        args.extend(more);
        let sql = format!(
            "SELECT count(*) FROM {} WHERE i.min_age = {} AND i.missing = 0 AND i.hidden = 0 AND i.content_rating <> ''
               AND IFNULL(p.min_age, 0) <> i.min_age AND IFNULL(g.min_age, 0) <> i.min_age
               AND ({otherwise}) AND NOT IFNULL(({seen}), 0)",
            crate::items::FROM,
            wms_core::UNKNOWN_AGE
        );
        self.db
            .read(move |c| Ok::<_, Error>(c.query_row(&sql, wms_db::rusqlite::params_from_iter(&args), |r| r.get(0))?))
            .await
    }

    /// What needs a look (LIB-125): a list of kinds of problem, each with its count, its first rows and the fixes that
    /// exist for it. Reads what is stored, not the media.
    pub async fn health(&self, q: HealthQuery) -> Result<Report, Error> {
        let unmatched =
            self.match_queue(QueueQuery { library: q.library, limit: Some(200), ..QueueQuery::default() }).await?;
        let sidecars = self.state.sidecars.lock().ok().and_then(|m| m.get(&q.library.unwrap_or(0)).cloned());
        self.db
            .read(move |c| {
                let mut input = read_input(c, &q)?;
                input.unmatched = unmatched
                    .rows
                    .iter()
                    .map(|r| UnmatchedIn {
                        target: if r.kind == "show" { "show" } else { "item" }.into(),
                        id: r.id,
                        library_id: r.library_id,
                        title: r.title.clone(),
                        year: r.year,
                        file: r.file_name.clone(),
                        suggestions: r.suggestions.len(),
                    })
                    .collect();
                input.unmatched_more = unmatched.total.saturating_sub(unmatched.rows.len());
                let aside: BTreeSet<String> = c
                    .prepare("SELECT key FROM health_aside")?
                    .query_map([], |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                let o = Options {
                    library: q.library,
                    limit: q.limit,
                    only: q.only.clone(),
                    set_aside: aside,
                    sidecars,
                    modules: module_rows(c, &q.unscanned)?,
                    ratings: rating_rows(c)?,
                    artwork_notes: if q.no_film_key { key_rows(c)? } else { Vec::new() },
                };
                health::health(&input, &o).map_err(|e| Error::invalid("library", e.to_string()))
            })
            .await
    }

    /// Says a row is fine, so the page stops showing it; or shows it again.
    pub async fn health_set_aside(&self, key: &str, aside: bool) -> Result<(), Error> {
        let key = key.to_string();
        self.db
            .write(move |tx| {
                if aside {
                    tx.execute("INSERT OR IGNORE INTO health_aside (key, at) VALUES (?1, ?2)", params![key, now()])?;
                } else {
                    tx.execute("DELETE FROM health_aside WHERE key = ?1", [key])?;
                }
                Ok::<_, Error>(())
            })
            .await
    }

    /// Reads the NFO and JSON files beside the titles and keeps a row for each that can't be used (the one check that
    /// reads files, run only when someone asks). It stops at `max_files` files or `max_time`. Returns the rows found.
    pub async fn health_check_sidecars(
        &self,
        library: Option<i64>,
        max_files: usize,
        max_time: Duration,
    ) -> Result<usize, Error> {
        type Prep = (Vec<SidecarItem>, BTreeMap<i64, Vec<PathBuf>>);
        let (items, roots): Prep = self
            .db
            .read(move |c| {
                let mut roots: BTreeMap<i64, Vec<PathBuf>> = BTreeMap::new();
                let mut stmt = c.prepare("SELECT library_id, path FROM library_folders ORDER BY library_id, position")?;
                for r in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
                    let (l, p) = r?;
                    if library.is_none_or(|x| x == l) {
                        roots.entry(l).or_default().push(PathBuf::from(p));
                    }
                }
                let mut stmt = c.prepare(
                    "SELECT i.id, i.library_id, i.title, f.path, g.id, coalesce(g.title, '')
                     FROM items i JOIN media_files f ON f.item_id = i.id AND f.part = 0
                       LEFT JOIN items p ON p.id = i.parent_id
                       LEFT JOIN items g ON g.id = CASE WHEN p.kind = 'season' THEN p.parent_id WHEN p.kind = 'show' THEN p.id END
                     WHERE i.kind IN ('movie', 'video', 'episode') AND i.missing = 0 AND f.missing = 0
                       AND (?1 IS NULL OR i.library_id = ?1) ORDER BY i.id",
                )?;
                let items = stmt
                    .query_map([library], |r| {
                        Ok(SidecarItem {
                            id: r.get(0)?,
                            library_id: r.get(1)?,
                            kind: "video".into(),
                            title: r.get(2)?,
                            path: r.get(3)?,
                            show_id: r.get(4)?,
                            show_title: r.get(5)?,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok::<_, Error>((items, roots))
            })
            .await?;
        let at = now();
        let check = tokio::task::spawn_blocking(move || {
            let lim = SidecarLimits { files: max_files, deadline: Some(Instant::now() + max_time) };
            health::check_sidecars(&items, &roots, lim, &problem_of, at)
        })
        .await
        .map_err(|_| Error::invalid("library", "The check was cut off."))?;
        let n = check.rows.len();
        if let Ok(mut m) = self.state.sidecars.lock() {
            m.insert(library.unwrap_or(0), check);
        }
        Ok(n)
    }
}
