// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The lyrics file beside a song: `<song>.lrc` or `.elrc`, then `<song>.txt`, whatever their capitals.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::lrc::{self, Doc};
use crate::{MAX_BYTES, text};

/// The most names looked at in the song's folder.
const MAX_ENTRIES: usize = 20_000;

/// The files beside `song` that could be its lyrics, best first. Only plain files: a link could lead anywhere.
pub fn candidates(song: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (song.parent(), song.file_stem()) else { return Vec::new() };
    let stem = stem.to_string_lossy().to_lowercase();
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<(usize, PathBuf)> = entries
        .take(MAX_ENTRIES)
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let path = e.path();
            if path.file_stem()?.to_string_lossy().to_lowercase() != stem {
                return None;
            }
            let kind = path.extension()?.to_string_lossy().to_ascii_lowercase();
            let rank = ["lrc", "elrc", "txt"].iter().position(|k| *k == kind)?;
            Some((rank, path))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, p)| p).collect()
}

/// The lyrics beside a song; empty when there is no file with words in it. A file over the size limit is left alone.
pub fn read(song: &Path) -> Doc {
    for path in candidates(song) {
        let Ok(file) = fs::File::open(&path) else { continue };
        let mut bytes = Vec::new();
        if file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes).is_err() || bytes.len() > MAX_BYTES {
            continue;
        }
        let doc = lrc::parse(&text::decode(&bytes));
        if !doc.is_empty() {
            return doc;
        }
    }
    Doc::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timed_file_before_text_in_any_capitals() {
        let dir = tempfile::tempdir().unwrap();
        let song = dir.path().join("Quiet Harbour.mp3");
        assert!(read(&song).is_empty());
        fs::write(dir.path().join("quiet harbour.TXT"), "just words").unwrap();
        assert_eq!(read(&song).plain, "just words");
        fs::write(dir.path().join("Quiet Harbour.LRC"), "[00:01.00]timed words").unwrap();
        fs::write(dir.path().join("Other.lrc"), "[00:01.00]another song").unwrap();
        assert_eq!(read(&song).lines[0].text, "timed words");
        // An empty or oversized timed file falls back to the text.
        fs::write(dir.path().join("Quiet Harbour.LRC"), "[ar:x]").unwrap();
        assert_eq!(read(&song).plain, "just words");
        fs::write(dir.path().join("Quiet Harbour.LRC"), vec![b'x'; MAX_BYTES + 1]).unwrap();
        assert_eq!(read(&song).plain, "just words");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_not_followed() {
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret"), "not for you").unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret"), dir.path().join("s.lrc")).unwrap();
        assert!(read(&dir.path().join("s.flac")).is_empty());
    }
}
