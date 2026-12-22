// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What happens to a song's folder when the song moves or goes.
//!
//! A folder is named after the song's number and a hash of its file's path ([`item_key`]). A backup
//! brings uploads back under the same name, so they are found at once when the library is where it was.
//! When the file is somewhere else afterwards (another computer, another mount point, a moved folder),
//! the hash no longer matches: each upload folder notes its file's size and name, and [`adopt`] takes
//! the folder over for the same number when both still fit. A renamed or re-encoded file isn't taken
//! over; its uploads stay on the disk under the old name.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::cache;
use crate::stems::{APPROX, SEPARATED, UPLOADS, item_key};

/// The note, beside a song's uploads, of the file they were made for.
pub const RECORD: &str = "for.txt";

fn record_of(media: &Path) -> Option<String> {
    let size = std::fs::metadata(media).ok().filter(|m| m.is_file())?.len();
    Some(format!("{size}\n{}", media.file_name()?.to_string_lossy()))
}

/// Notes which file the uploads in `item_dir` are for.
pub fn record(item_dir: &Path, media: &Path) -> std::io::Result<()> {
    let Some(text) = record_of(media) else { return Ok(()) };
    std::fs::create_dir_all(item_dir.join(UPLOADS))?;
    std::fs::write(item_dir.join(UPLOADS).join(RECORD), text)
}

/// Removes the note once no upload is left beside it.
pub(crate) fn tidy(item_dir: &Path) {
    if !has_uploads(item_dir) {
        let _ = std::fs::remove_file(item_dir.join(UPLOADS).join(RECORD));
    }
}

/// The song folders there are, each with its song's number.
pub fn folders(root: &Path) -> Vec<(i64, PathBuf)> {
    let Ok(read) = std::fs::read_dir(root) else { return Vec::new() };
    read.filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| Some((e.file_name().to_str()?.split_once('-')?.0.parse().ok()?, e.path())))
        .collect()
}

/// Gives the song at `media` the uploads it had when its file was at another path.
pub fn adopt(root: &Path, id: i64, media: &Path) {
    let want = root.join(item_key(id, media));
    if want.join(UPLOADS).exists() {
        return;
    }
    let Some(record) = record_of(media) else { return };
    let found = folders(root).into_iter().find(|(n, dir)| {
        *n == id && *dir != want && std::fs::read_to_string(dir.join(UPLOADS).join(RECORD)).is_ok_and(|r| r == record)
    });
    let Some((_, old)) = found else { return };
    let moved = if want.exists() {
        std::fs::rename(old.join(UPLOADS), want.join(UPLOADS))
    } else {
        std::fs::rename(&old, &want)
    };
    if let Err(e) = moved {
        tracing::warn!(cat = "extras", item = id, error = %e, "uploaded stems couldn't follow their song");
    }
}

fn has_uploads(item_dir: &Path) -> bool {
    std::fs::read_dir(item_dir.join(UPLOADS)).is_ok_and(|rd| {
        rd.filter_map(|e| e.ok()).any(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name != RECORD && !name.starts_with('.')
        })
    })
}

/// Clears the folders of songs that are gone. `listed` are the folders' numbers as they were read
/// before the library was asked which of them are `alive`. What was made goes; uploads go only for a
/// song in `known`, one the server saw in the library since it started, so that an older database
/// brought back by a restore never costs anyone their only copy.
pub fn sweep(root: &Path, listed: &HashSet<i64>, alive: &HashSet<i64>, known: &mut HashSet<i64>) {
    known.extend(listed.intersection(alive));
    for (id, dir) in folders(root) {
        if !listed.contains(&id) || alive.contains(&id) {
            continue;
        }
        if known.contains(&id) || !has_uploads(&dir) {
            let _ = std::fs::remove_dir_all(&dir);
            continue;
        }
        for made in [APPROX, SEPARATED] {
            let _ = std::fs::remove_dir_all(dir.join(made));
        }
        cache::forget(&dir);
    }
}
