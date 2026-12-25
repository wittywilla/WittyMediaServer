// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looks whether another program keeps its information files and pictures in a folder of media, before anything is
//! written there. It only looks, and not for long: a folder of any size on a slow disk is answered for in seconds.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::nfo::is_ours;
use super::{MAX_NFO, read_sidecar};

/// The most folders looked into, and the most names read in them.
const MOST_FOLDERS: usize = 2_000;
const MOST_NAMES: usize = 40_000;
/// The most information files opened.
const MOST_OPENED: usize = 200;
/// How deep below a library's folder is looked.
const DEEPEST: usize = 6;

/// What another program left beside the media.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OthersFiles {
    /// Information files (NFO) this server didn't write.
    pub nfo: usize,
    /// Posters and the like beside them, or in folders without an information file of this server's.
    pub pictures: usize,
    /// One of them.
    pub example: Option<PathBuf>,
}

impl OthersFiles {
    /// Whether anything was found.
    pub fn any(&self) -> bool {
        self.nfo + self.pictures > 0
    }
}

/// Whether an NFO's text describes media. Releases come with NFO files that only hold a text.
fn describes(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    ["<movie", "<tvshow", "<episodedetails", "<musicvideo", "<artist", "<album"].iter().any(|root| text.contains(root))
}

/// Artwork as programs name it. A `folder.jpg` or `cover.jpg` comes with music from anywhere, so it says nothing.
fn is_artwork(name: &str) -> bool {
    let Some((stem, ending)) = name.rsplit_once('.') else { return false };
    let words = ["poster", "fanart", "backdrop", "banner", "clearlogo", "clearart", "landscape"];
    let after = ["-poster", "-fanart", "-thumb", "-banner", "-backdrop", "-clearlogo", "-landscape"];
    matches!(ending, "jpg" | "jpeg" | "png" | "webp")
        && (words.contains(&stem) || after.iter().any(|end| stem.ends_with(end)))
}

/// Looks into these folders for at most `time`. Links are not followed, and what can't be read is passed over.
pub fn others_files(folders: &[PathBuf], time: Duration) -> OthersFiles {
    let end = Instant::now() + time;
    let mut found = OthersFiles::default();
    let mut waiting: VecDeque<(PathBuf, usize)> = folders.iter().map(|f| (f.clone(), 0)).collect();
    let (mut looked, mut names, mut opened) = (0, 0, 0);
    while let Some((folder, depth)) = waiting.pop_front() {
        looked += 1;
        if looked > MOST_FOLDERS || names > MOST_NAMES || Instant::now() > end {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        let (mut artwork, mut ours) = (Vec::new(), false);
        for entry in entries.flatten() {
            names += 1;
            if names > MOST_NAMES || Instant::now() > end {
                break;
            }
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let Ok(kind) = entry.file_type() else { continue };
            if name.starts_with('.') {
                continue;
            }
            if kind.is_dir() {
                if depth < DEEPEST {
                    waiting.push_back((entry.path(), depth + 1));
                }
            } else if kind.is_file() && name.ends_with(".nfo") && opened < MOST_OPENED {
                opened += 1;
                match nfo_of(&entry.path()) {
                    Some(true) => ours = true,
                    Some(false) => {
                        found.nfo += 1;
                        found.example.get_or_insert_with(|| entry.path());
                    }
                    None => {}
                }
            } else if kind.is_file() && is_artwork(&name) {
                artwork.push(entry.path());
            }
        }
        // Pictures say nothing about who wrote them. Beside an information file of this server's they are its own.
        if !ours {
            found.pictures += artwork.len();
            if let Some(first) = artwork.into_iter().next() {
                found.example.get_or_insert(first);
            }
        }
    }
    found
}

/// `Some(true)`: this server wrote it. `Some(false)`: another program did. `None`: it describes nothing.
fn nfo_of(path: &Path) -> Option<bool> {
    let bytes = read_sidecar(path, MAX_NFO).ok()?;
    if is_ours(&bytes) { Some(true) } else { describes(&bytes).then_some(false) }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const TIME: Duration = Duration::from_secs(10);

    fn put(root: &Path, name: &str, text: &str) {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn another_programs_files_are_found() {
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "Paper Boats (2020)/Paper Boats.mkv", "");
        put(dir.path(), "Paper Boats (2020)/release.nfo", "greetings to all");
        put(dir.path(), "An Album/cover.jpg", "");
        assert!(!others_files(&[dir.path().into()], TIME).any());
        put(
            dir.path(),
            "Paper Boats (2020)/movie.nfo",
            "<?xml version=\"1.0\"?><movie><title>Paper Boats</title></movie>",
        );
        put(dir.path(), "Paper Boats (2020)/poster.jpg", "");
        let found = others_files(&[dir.path().into()], TIME);
        assert_eq!((found.nfo, found.pictures), (1, 1));
        assert!(found.example.is_some());
    }

    #[test]
    fn this_servers_own_are_not() {
        let dir = tempfile::tempdir().unwrap();
        let ours = format!("<movie><!-- {} --><title>Paper Boats</title></movie>", super::super::nfo::MARKER);
        put(dir.path(), "Paper Boats (2020)/movie.nfo", &ours);
        put(dir.path(), "Paper Boats (2020)/poster.jpg", "");
        assert!(!others_files(&[dir.path().into()], TIME).any());
        assert!(!others_files(&[dir.path().join("nothing here")], TIME).any());
    }
}
