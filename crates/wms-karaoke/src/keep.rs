// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What happens to a song's folder when the song moves or goes.
//!
//! A folder is named after the song's number and a hash of its file's path ([`item_key`]). The library
//! gives a song a new number when it is added again, and its file another path when it moves or a
//! backup is restored elsewhere. Each upload folder notes its file's size and name, and [`adopt`]
//! takes over, for a song with the same size and name, a folder that no song in the library owns any
//! more. A renamed or re-encoded file isn't taken over; its uploads stay on the disk.
//!
//! Uploads may be the only copy, so only a person forgetting that one title removes them ([`forget`]).
//! Deleting a library, a drive that is away or an older database brought back never does.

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

/// The places in `songs` of those that uploads elsewhere could be for, reading each folder's note only
/// once: for work that goes through the whole library.
pub fn waiting(root: &Path, songs: &[(i64, PathBuf)]) -> Vec<usize> {
    let notes: HashSet<String> = folders(root)
        .into_iter()
        .filter_map(|(_, dir)| std::fs::read_to_string(dir.join(UPLOADS).join(RECORD)).ok())
        .collect();
    if notes.is_empty() {
        return Vec::new();
    }
    let could = |(id, media): &(i64, PathBuf)| {
        !root.join(item_key(*id, media)).join(UPLOADS).exists() && record_of(media).is_some_and(|r| notes.contains(&r))
    };
    songs.iter().enumerate().filter(|(_, s)| could(s)).map(|(n, _)| n).collect()
}

/// Whether a song in the library has this folder; `songs` are its numbers and paths.
fn owned(id: i64, dir: &Path, songs: &[(i64, PathBuf)]) -> bool {
    songs.iter().any(|(n, path)| *n == id && dir.file_name().is_some_and(|name| *name == *item_key(id, path)))
}

/// The folders whose uploads were made for a file like `media`, other than the song's own. None when
/// the song already has a place for uploads.
pub fn like(root: &Path, id: i64, media: &Path) -> Vec<(i64, PathBuf)> {
    let want = root.join(item_key(id, media));
    if want.join(UPLOADS).exists() {
        return Vec::new();
    }
    let Some(record) = record_of(media) else { return Vec::new() };
    folders(root)
        .into_iter()
        .filter(|(_, dir)| {
            *dir != want && std::fs::read_to_string(dir.join(UPLOADS).join(RECORD)).is_ok_and(|r| r == record)
        })
        .collect()
}

/// Gives the song at `media` the uploads made for it under another number or path. `songs` are the
/// library's paths for the numbers [`like`] found: a folder one of them still owns is left alone.
pub fn adopt(root: &Path, id: i64, media: &Path, songs: &[(i64, PathBuf)]) {
    let found = like(root, id, media).into_iter().find(|(n, dir)| !owned(*n, dir, songs));
    let Some((_, old)) = found else { return };
    let want = root.join(item_key(id, media));
    let moved = if want.exists() {
        std::fs::rename(old.join(UPLOADS), want.join(UPLOADS))
    } else {
        std::fs::rename(&old, &want)
    };
    if let Err(e) = moved {
        tracing::warn!(cat = "extras", item = id, error = %e, "uploaded stems couldn't follow their song");
    }
}

/// Removes everything kept for a song a person has forgotten, its uploads too.
pub fn forget(root: &Path, songs: &[(i64, PathBuf)]) {
    for (id, path) in songs {
        let _ = std::fs::remove_dir_all(root.join(item_key(*id, path)));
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

/// Removes what was made in folders no song owns any more, and the folders that hold no upload.
/// `listed` are the folders' numbers as read before the library was asked for their `songs`.
pub fn sweep(root: &Path, listed: &HashSet<i64>, songs: &[(i64, PathBuf)]) {
    for (id, dir) in folders(root) {
        if !listed.contains(&id) || owned(id, &dir, songs) {
            continue;
        }
        if !has_uploads(&dir) {
            let _ = std::fs::remove_dir_all(&dir);
            continue;
        }
        for made in [APPROX, SEPARATED] {
            let _ = std::fs::remove_dir_all(dir.join(made));
        }
        cache::forget(&dir);
    }
}
