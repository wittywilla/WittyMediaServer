// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server made (separated parts and quick versions) can always be made again, so it is kept
//! under a size cap, and the song sung least recently goes first. Uploads, and anything beside the
//! media, are never counted and never removed.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::stems::{APPROX, APPROX_STRONG, SEPARATED};

/// The file, in a song's folder, whose time is when its karaoke was last used.
const USED: &str = ".karaoke-used";
/// The most songs' folders one pass looks at.
const MAX_ITEMS: usize = 20_000;

/// Notes that a song's karaoke was used now, at most once an hour.
pub fn touch(item_dir: &Path) {
    let mark = item_dir.join(USED);
    let now = SystemTime::now();
    if let Ok(m) = std::fs::symlink_metadata(&mark) {
        let fresh = m.modified().is_ok_and(|t| now.duration_since(t).is_ok_and(|d| d < Duration::from_secs(3600)));
        if m.is_file() && !fresh {
            let _ = File::options().write(true).open(&mark).and_then(|f| f.set_modified(now));
        }
    } else if item_dir.is_dir() {
        let _ = File::create_new(&mark);
    }
}

struct Made {
    dir: PathBuf,
    files: Vec<PathBuf>,
    bytes: u64,
    used: SystemTime,
}

/// The files the server made in one song's folder.
fn made(dir: PathBuf) -> Made {
    let mut out = Made { files: Vec::new(), bytes: 0, used: SystemTime::UNIX_EPOCH, dir };
    for sub in [APPROX, APPROX_STRONG, SEPARATED] {
        let Ok(rd) = std::fs::read_dir(out.dir.join(sub)) else { continue };
        for e in rd.filter_map(|e| e.ok()) {
            let Ok(m) = e.metadata() else { continue };
            if m.is_file() && !e.file_name().to_string_lossy().starts_with('.') {
                out.files.push(e.path());
                out.bytes += m.len();
                out.used = out.used.max(m.modified().unwrap_or(SystemTime::UNIX_EPOCH));
            }
        }
    }
    if let Ok(t) = std::fs::symlink_metadata(out.dir.join(USED)).and_then(|m| m.modified()) {
        out.used = out.used.max(t);
    }
    out
}

/// Removes the note of when a song's karaoke was used.
pub(crate) fn forget(item_dir: &Path) {
    let _ = std::fs::remove_file(item_dir.join(USED));
}

fn all(root: &Path) -> Vec<Made> {
    let Ok(rd) = std::fs::read_dir(root) else { return Vec::new() };
    rd.take(MAX_ITEMS)
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| made(e.path()))
        .filter(|m| m.bytes > 0)
        .collect()
}

/// How many bytes of karaoke the server has made and kept, and for how many songs.
pub fn usage(root: &Path) -> (u64, usize) {
    let all = all(root);
    (all.iter().map(|m| m.bytes).sum(), all.len())
}

/// Removes what was made for the songs sung least recently until at most `limit` bytes are left.
/// `keep` is a song's folder name that stays whatever its age: the one just made. Answers how many
/// songs were cleared and the bytes freed.
pub fn evict(root: &Path, limit: u64, keep: &str) -> (usize, u64) {
    let mut all = all(root);
    let mut total: u64 = all.iter().map(|m| m.bytes).sum();
    all.sort_by_key(|m| m.used);
    let (mut songs, mut freed) = (0, 0);
    for m in all.into_iter().filter(|m| m.dir.file_name().is_none_or(|n| n != keep)) {
        if total <= limit {
            break;
        }
        for f in &m.files {
            let _ = std::fs::remove_file(f);
        }
        let _ = std::fs::remove_file(m.dir.join(USED));
        // The folders go if that left them empty; one with uploads in it stays.
        for d in [m.dir.join(APPROX), m.dir.join(APPROX_STRONG), m.dir.join(SEPARATED), m.dir.clone()] {
            let _ = std::fs::remove_dir(d);
        }
        total -= m.bytes;
        freed += m.bytes;
        songs += 1;
    }
    (songs, freed)
}
