// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! "Check local artwork again": a scan skips files that haven't changed, so when its rules for pictures change, titles
//! it has seen keep what was chosen before. This makes the scan's choice again for every poster and backdrop that
//! came from a file beside the media. A picture a person chose is left alone, and so is one listed under another name,
//! unless it is a grid of scenes. A title left without a picture is described again, so that it gets the service's.
//! A single frame taken as a poster by older rules is let go too, and when a key for The Movie Database has been added,
//! titles with no real poster are asked about again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use wms_db::rusqlite::{OptionalExtension, params};
use wms_scan::names::disc_folder_name;
use wms_scan::sidecars::grid::is_scene_grid;
use wms_scan::sidecars::pictures::{FolderPictures, Role, names_for};

use crate::{Error, Library};

/// The scan's rules for local pictures. Raised when they change: every library's next scan then looks again.
const ARTWORK_RULES: i64 = 3;

/// Noted in a title's `extra` while it has no real poster because something couldn't be reached: how often it was
/// tried, and when it is due again.
const TRIES: &str = "posterTries";
const DUE: &str = "posterDue";

/// How long after each failed try the next one is: soon at first, then once a month.
const WAITS: [i64; 5] = [6 * 3600, 24 * 3600, 3 * 24 * 3600, 7 * 24 * 3600, 30 * 24 * 3600];

pub(crate) fn note_try(extra: &mut serde_json::Map<String, serde_json::Value>, again: bool, now: i64) {
    if !again {
        extra.remove(TRIES);
        extra.remove(DUE);
        return;
    }
    let tries = extra.get(TRIES).and_then(serde_json::Value::as_u64).map_or(0, |n| n as usize);
    extra.insert(TRIES.into(), (tries + 1).into());
    extra.insert(DUE.into(), (now + WAITS[tries.min(WAITS.len() - 1)]).into());
}

/// A stored picture: the title, its role, where the picture is, the title's kind and its first file.
type Row = (i64, String, String, String, String);

/// What the scan would pick now: nothing inside means no picture. `None` when the stored one is to be left as it is.
fn choose(
    folders: &mut HashMap<PathBuf, FolderPictures>,
    (role, stored, kind, media): (&str, &Path, &str, &Path),
) -> Option<Option<PathBuf>> {
    // What is on a drive that is away stays.
    if !stored.is_file() || (kind != "show" && !media.exists()) {
        return None;
    }
    let dir = stored.parent()?;
    let name = |p: Option<&std::ffi::OsStr>| p.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let base = match kind {
        "show" => name(dir.file_name()),
        _ if media.is_dir() => disc_folder_name(media),
        _ => name(media.file_stem()),
    };
    let role = if role == "poster" { Role::Poster } else { Role::Backdrop };
    let stem = name(stored.file_stem()).to_lowercase();
    if !names_for(role, &base).contains(&stem) && !names_for(role, "").contains(&stem) && !is_scene_grid(stored) {
        return None;
    }
    let folder = folders.entry(dir.to_path_buf()).or_insert_with(|| FolderPictures::read(dir));
    // The scan's own choice (LIB-059): an upright poster, a wide backdrop.
    let found = if role == Role::Poster { folder.poster(&base) } else { folder.backdrop(&base) };
    Some(found.map(Path::to_path_buf))
}

/// Queues a title that lost its poster or backdrop to be described, and notes which, so that the service it is
/// matched with is asked for that picture even when nothing else is missing.
fn ask_again(tx: &wms_db::rusqlite::Connection, item: i64, role: &str) -> Result<(), Error> {
    tx.execute(
        "UPDATE items SET describe = 1, sources = json_remove(sources, '$.' || ?2),
           extra = json_set(extra, '$.artRefill', json('true'))
         WHERE id = ?1 AND kind IN ('movie', 'video', 'show')",
        params![item, role],
    )?;
    Ok(())
}

impl Library {
    /// Makes the scan's choice of poster and backdrop again for every film, show and extra of a library whose picture
    /// came from beside its media. `told` hears how far it is, and stops it by answering `false`. Returns how many
    /// pictures changed.
    pub async fn recheck_local_art(
        &self,
        library: i64,
        told: impl Fn(usize, usize) -> bool + Send + 'static,
    ) -> Result<usize, Error> {
        Ok(self.recheck_art(library, told).await?.0)
    }

    /// The same once for each version of the rules, for a scan to run: nothing when this library has had it. It is
    /// noted as done only when every picture could be looked at, so one stopped part way, or with a drive away, is
    /// done again by the next scan.
    pub(crate) async fn recheck_art_for_new_rules(
        &self,
        library: i64,
        go_on: impl Fn() -> bool + Send + 'static,
    ) -> Result<usize, Error> {
        let done: Option<i64> = self
            .db
            .read(move |c| {
                let sql = "SELECT rules FROM library_artwork_rules WHERE library_id = ?1";
                Ok::<_, Error>(c.query_row(sql, [library], |r| r.get(0)).optional()?)
            })
            .await?;
        if done.is_some_and(|rules| rules >= ARTWORK_RULES) {
            return Ok(0);
        }
        let (changed, all) = self.recheck_art(library, move |_, _| go_on()).await?;
        let changed = changed + self.drop_old_frames(library).await?;
        if all {
            self.db
                .write(move |tx| {
                    tx.execute(
                        "INSERT INTO library_artwork_rules (library_id, rules) VALUES (?1, ?2)
                         ON CONFLICT (library_id) DO UPDATE SET rules = excluded.rules",
                        params![library, ARTWORK_RULES],
                    )?;
                    Ok::<_, Error>(())
                })
                .await?;
        }
        Ok(changed)
    }

    /// Takes away the posters that were one frame of the film, taken without looking at it, so that a real one is
    /// asked for and a better one made. A poster a person chose or locked stays.
    async fn drop_old_frames(&self, library: i64) -> Result<usize, Error> {
        let items = self
            .db
            .write(move |tx| {
                let sql = "SELECT p.item_id FROM item_pictures p JOIN items i ON i.id = p.item_id
                           WHERE i.library_id = ?1 AND i.missing = 0 AND p.role = 'poster' AND p.source = 'frame' AND p.location NOT LIKE 'cache:thumb-f1-%'
                             AND i.kind IN ('movie', 'video')
                             AND NOT EXISTS (SELECT 1 FROM json_each(i.locks) WHERE value = 'poster')";
                let items: Vec<i64> = tx.prepare(sql)?.query_map([library], |r| r.get(0))?.collect::<Result<_, _>>()?;
                for &item in &items {
                    tx.execute("DELETE FROM item_pictures WHERE item_id = ?1 AND role = 'poster'", [item])?;
                    ask_again(tx, item, "poster")?;
                }
                Ok::<_, Error>(items)
            })
            .await?;
        if !items.is_empty() {
            self.items_changed(library, &items).await;
        }
        Ok(items.len())
    }

    /// Forgets that a new key was acted on, so that a key just saved, a corrected one too, is used by the next scan.
    /// Gives the libraries of films and shows, for them to be scanned.
    pub async fn ask_posters_again(&self) -> Result<Vec<i64>, Error> {
        self.db
            .write(|tx| {
                tx.execute("DELETE FROM describe_kv WHERE key LIKE 'postersAsked:%'", [])?;
                let sql = "SELECT id FROM libraries WHERE kind IN ('movies', 'shows', 'anime') ORDER BY id";
                let ids = tx.prepare(sql)?.query_map([], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
                Ok::<_, Error>(ids)
            })
            .await
    }

    /// Once after a key for The Movie Database is there, queues the films and shows with no real poster to be described
    /// again. Without a key that is forgotten, so that adding one again asks again. Titles whose last try failed are
    /// queued too once they are due.
    pub(crate) async fn ask_with_new_key(&self, library: i64) -> Result<(), Error> {
        let keyed = self.core.settings().await.map_err(|e| Error::invalid("library", e.to_string()))?.tmdb_key_set;
        let now = crate::now();
        self.db
            .write(move |tx| {
                tx.execute(
                    "UPDATE items SET describe = 1, extra = json_set(extra, '$.artRefill', json('true'))
                     WHERE library_id = ?1 AND missing = 0 AND json_extract(extra, '$.posterDue') <= ?2",
                    params![library, now],
                )?;
                let mark = format!("postersAsked:{library}");
                if !keyed {
                    tx.execute("DELETE FROM describe_kv WHERE key = ?1", [mark])?;
                    return Ok(());
                }
                let first = tx.execute("INSERT OR IGNORE INTO describe_kv (key, value) VALUES (?1, '1')", [&mark])? > 0;
                if first {
                    tx.execute(
                        "UPDATE items SET describe = 1, extra = json_set(extra, '$.artRefill', json('true'))
                         WHERE library_id = ?1 AND missing = 0 AND kind IN ('movie', 'show')
                           AND NOT EXISTS (SELECT 1 FROM item_pictures p WHERE p.item_id = items.id
                                           AND p.role = 'poster' AND p.source NOT IN ('frame', 'made'))",
                        [library],
                    )?;
                }
                Ok::<_, Error>(())
            })
            .await
    }

    /// How many pictures changed, and whether every one was looked at.
    async fn recheck_art(
        &self,
        library: i64,
        told: impl Fn(usize, usize) -> bool + Send + 'static,
    ) -> Result<(usize, bool), Error> {
        let rows: Vec<Row> = self
            .db
            .read(move |c| {
                let mut stmt = c.prepare(
                    "SELECT p.item_id, p.role, p.location, i.kind,
                        coalesce((SELECT path FROM media_files m WHERE m.item_id = p.item_id AND m.missing = 0
                                  ORDER BY part LIMIT 1), '')
                     FROM item_pictures p JOIN items i ON i.id = p.item_id
                     WHERE i.library_id = ?1 AND i.missing = 0 AND p.source IN ('beside', 'local')
                        AND p.role IN ('poster', 'backdrop') AND i.kind IN ('movie', 'video', 'show', 'extra')
                        AND NOT EXISTS (SELECT 1 FROM json_each(i.locks) WHERE value = p.role)",
                )?;
                let rows = stmt
                    .query_map([library], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
                    .collect::<Result<Vec<Row>, _>>()?;
                Ok::<_, Error>(rows)
            })
            .await?;
        // Reading folders is the disk's work, not the async runtime's.
        let looked = tokio::task::spawn_blocking(move || {
            let mut folders = HashMap::new();
            let total = rows.len();
            let mut todo = Vec::new();
            let mut all = true;
            for (at, (item, role, stored, kind, media)) in rows.into_iter().enumerate() {
                if !told(at, total) {
                    all = false;
                    break;
                }
                // A folder that isn't there is a drive that is away: to be looked at another time.
                if Path::new(&stored).parent().is_some_and(|dir| !dir.is_dir())
                    || (kind != "show" && !media.is_empty() && !Path::new(&media).exists())
                {
                    all = false;
                }
                let of = (role.as_str(), Path::new(&stored), kind.as_str(), Path::new(&media));
                let Some(found) = choose(&mut folders, of) else { continue };
                let next = found.map(|p| p.to_string_lossy().into_owned());
                if next.as_deref() != Some(stored.as_str()) {
                    todo.push((item, role, stored, next));
                }
            }
            (todo, all)
        });
        let (todo, all) = looked.await.map_err(|e| Error::invalid("library", e.to_string()))?;
        if todo.is_empty() {
            return Ok((0, all));
        }
        let mut touched: Vec<i64> = todo.iter().map(|t| t.0).collect();
        touched.sort_unstable();
        touched.dedup();
        let n = self
            .db
            .write(move |tx| {
                let mut n = 0;
                for (item, role, stored, next) in todo {
                    // A scan or an edit may have changed it since: only what still holds the old picture is changed.
                    n += match next {
                        None => {
                            let gone = tx.execute(
                                "DELETE FROM item_pictures WHERE item_id = ?1 AND role = ?2 AND location = ?3",
                                params![item, role, stored],
                            )?;
                            if gone > 0 {
                                ask_again(tx, item, &role)?;
                            }
                            gone
                        }
                        Some(next) => tx.execute(
                            "UPDATE item_pictures SET location = ?4, width = NULL, height = NULL
                             WHERE item_id = ?1 AND role = ?2 AND location = ?3",
                            params![item, role, stored, next],
                        )?,
                    };
                }
                Ok::<_, Error>(n)
            })
            .await?;
        if n > 0 {
            self.items_changed(library, &touched).await;
        }
        Ok((n, all))
    }
}
