// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! "Check local artwork again": a scan skips files that haven't changed, so when its rules for pictures change, titles
//! it has seen keep what was chosen before. This makes the scan's choice again for every poster and backdrop that
//! came from a file beside the media. A picture a person chose, or one listed under another name, is left alone.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use wms_db::rusqlite::params;
use wms_scan::names::disc_folder_name;
use wms_scan::sidecars::pictures::{FolderPictures, Role, names_for};

use crate::{Error, Library};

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
    if !names_for(role, &base).contains(&stem) && !names_for(role, "").contains(&stem) {
        return None;
    }
    let folder = folders.entry(dir.to_path_buf()).or_insert_with(|| FolderPictures::read(dir));
    // The scan's own choice (LIB-059): an upright poster, a wide backdrop.
    let found = if role == Role::Poster { folder.poster(&base) } else { folder.backdrop(&base) };
    Some(found.map(Path::to_path_buf))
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
        let rows: Vec<Row> = self
            .db
            .read(move |c| {
                let mut stmt = c.prepare(
                    "SELECT p.item_id, p.role, p.location, i.kind,
                        coalesce((SELECT path FROM media_files m WHERE m.item_id = p.item_id AND m.missing = 0
                                  ORDER BY part LIMIT 1), '')
                     FROM item_pictures p JOIN items i ON i.id = p.item_id
                     WHERE i.library_id = ?1 AND i.missing = 0 AND p.source = 'beside'
                        AND p.role IN ('poster', 'backdrop') AND i.kind IN ('movie', 'video', 'show', 'extra')",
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
            for (at, (item, role, stored, kind, media)) in rows.into_iter().enumerate() {
                if !told(at, total) {
                    break;
                }
                let of = (role.as_str(), Path::new(&stored), kind.as_str(), Path::new(&media));
                let Some(found) = choose(&mut folders, of) else { continue };
                let next = found.map(|p| p.to_string_lossy().into_owned());
                if next.as_deref() != Some(stored.as_str()) {
                    todo.push((item, role, stored, next));
                }
            }
            todo
        });
        let todo = looked.await.map_err(|e| Error::invalid("library", e.to_string()))?;
        if todo.is_empty() {
            return Ok(0);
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
                        None => tx.execute(
                            "DELETE FROM item_pictures WHERE item_id = ?1 AND role = ?2 AND location = ?3",
                            params![item, role, stored],
                        )?,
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
        Ok(n)
    }
}
