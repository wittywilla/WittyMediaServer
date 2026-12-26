// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Counting what kinds of files a folder holds, by their names alone, before it is chosen as a library.

use std::{
    collections::VecDeque,
    fs,
    path::Path,
    time::{Duration, Instant},
};

use wms_scan::names::{FileClass, LibraryKind, classify, is_converted_copy, parse_episode};

use super::Refused;

/// How many folders deep, how many entries and how long one look goes.
const DEPTH: usize = 6;
const ENTRIES: usize = 20_000;
const TIME: Duration = Duration::from_secs(3);
/// How many names are given as examples.
const SAMPLE: usize = 6;

/// Endings of game files. The names' rules leave these to the module for the console.
const GAMES: &[&str] = &[
    "3ds", "a26", "a78", "adf", "d64", "gb", "gba", "gbc", "gcm", "gg", "lnx", "n64", "nds", "nes", "ngc", "ngp", "pce",
    "rvz", "sfc", "smc", "smd", "sms", "v64", "wbfs", "ws", "wsc", "xci", "z64",
];

/// The groups files are counted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    Videos,
    Music,
    Photos,
    Books,
    Games,
    Other,
}

fn group(name: &str) -> Group {
    let ending = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    if GAMES.contains(&ending.as_str()) {
        return Group::Games;
    }
    match classify(name) {
        FileClass::Video | FileClass::DiscImage => Group::Videos,
        FileClass::Audio => Group::Music,
        FileClass::Photo => Group::Photos,
        FileClass::Book => Group::Books,
        FileClass::MaybeDiscImage | FileClass::Unnamed | FileClass::Other => Group::Other,
    }
}

/// What a folder holds.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Look {
    pub videos: i32,
    pub episodes: i32,
    pub music: i32,
    pub photos: i32,
    pub books: i32,
    pub games: i32,
    pub other: i32,
    /// Whether it stopped counting before everything was looked at.
    pub more: bool,
    pub sample: Vec<String>,
    pub suggests: Option<&'static str>,
}

/// Looks through the folder at `path`, chosen for a library of `kind`. Names that start with a dot are left out, and a
/// link to a folder is not gone into: what it leads to inside is found where it is, and outside is not looked at.
pub(crate) fn look(path: &str, kind: Option<LibraryKind>) -> Result<Look, Refused> {
    let root = super::folder(path)?;
    let start = Instant::now();
    let mut found = Look::default();
    let mut samples: [Vec<String>; 6] = Default::default();
    let mut waiting = VecDeque::from([(root.clone(), 0)]);
    let mut seen = 0;
    'walk: while let Some((folder, depth)) = waiting.pop_front() {
        let read = match fs::read_dir(&folder) {
            Ok(read) => read,
            Err(_) if depth == 0 => return Err(Refused::Unreadable),
            Err(_) => continue,
        };
        let mut here = Vec::new();
        for entry in read.flatten() {
            if seen == ENTRIES || start.elapsed() > TIME {
                found.more = true;
                break;
            }
            seen += 1;
            here.push(entry);
        }
        here.sort_by_key(fs::DirEntry::file_name);
        for entry in here {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || ["@eadir", "#recycle"].contains(&name.to_ascii_lowercase().as_str()) {
                continue;
            }
            let Ok(file_type) = entry.file_type() else { continue };
            if file_type.is_dir() {
                if depth < DEPTH {
                    waiting.push_back((entry.path(), depth + 1));
                } else {
                    found.more = true;
                }
                continue;
            }
            if is_converted_copy(&name) {
                continue;
            }
            let group = group(&name);
            // A link counts only by a name that says it is media: one without may be a folder's.
            if file_type.is_symlink() && group == Group::Other {
                continue;
            }
            let count = match group {
                Group::Videos => &mut found.videos,
                Group::Music => &mut found.music,
                Group::Photos => &mut found.photos,
                Group::Books => &mut found.books,
                Group::Games => &mut found.games,
                Group::Other => &mut found.other,
            };
            *count += 1;
            if group == Group::Videos && episode(&root, &entry.path()) {
                found.episodes += 1;
            }
            let sample = &mut samples[group as usize];
            if sample.len() < SAMPLE {
                sample.push(name);
            }
        }
        if seen == ENTRIES || start.elapsed() > TIME {
            found.more |= !waiting.is_empty();
            break 'walk;
        }
    }
    let media = [
        (found.videos, Group::Videos),
        (found.music, Group::Music),
        (found.photos, Group::Photos),
        (found.books, Group::Books),
        (found.games, Group::Games),
    ];
    // The biggest group of media, the first of equals; other files only when there is nothing else.
    let biggest = media.iter().rev().filter(|(n, _)| *n > 0).max_by_key(|(n, _)| *n).map_or(Group::Other, |g| g.1);
    found.sample = std::mem::take(&mut samples[biggest as usize]);
    found.suggests = kind.and_then(|kind| suggestion(&found, kind));
    Ok(found)
}

/// Whether the name says it is an episode. A number at the end alone doesn't, as films have those too.
fn episode(root: &Path, path: &Path) -> bool {
    parse_episode(root, path).is_some_and(|e| !e.absolute)
}

/// Another kind of library than `kind`, when nearly everything that was found belongs to it.
fn suggestion(found: &Look, kind: LibraryKind) -> Option<&'static str> {
    // Pictures beside films, music and games are their covers, unless there are far more of them.
    let beside = found.videos + found.music + found.games;
    let photos = if beside == 0 || found.photos >= beside.saturating_mul(10) { found.photos } else { 0 };
    let counts = [found.videos, found.music, photos, found.books, found.games];
    let total: i64 = counts.iter().map(|&n| i64::from(n)).sum();
    let (at, &most) = counts.iter().enumerate().max_by_key(|(_, n)| **n)?;
    if most < 3 || i64::from(most) * 5 < total * 4 {
        return None;
    }
    let video = !matches!(
        kind,
        LibraryKind::Music
            | LibraryKind::Audiobooks
            | LibraryKind::Podcasts
            | LibraryKind::Radio
            | LibraryKind::Books
            | LibraryKind::Photos
            | LibraryKind::Games
    );
    match at {
        0 => {
            let series = i64::from(found.episodes) * 2 > i64::from(found.videos);
            if series && (kind == LibraryKind::Movies || !video) {
                Some("shows")
            } else if !series && !video {
                Some("movies")
            } else if found.episodes == 0 && kind.is_episodic() {
                Some("movies")
            } else {
                None
            }
        }
        1 => (!kind.is_audio() && !matches!(kind, LibraryKind::Radio | LibraryKind::Musicvideos)).then_some("music"),
        2 => (kind != LibraryKind::Photos).then_some("photos"),
        3 => (kind != LibraryKind::Books).then_some("books"),
        _ => (kind != LibraryKind::Games).then_some("games"),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn tree(files: &[&str]) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for file in files {
            let at = root.path().join(file);
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            fs::write(at, "").unwrap();
        }
        root
    }

    fn looked(root: &tempfile::TempDir, kind: LibraryKind) -> Look {
        look(root.path().to_str().unwrap(), Some(kind)).unwrap()
    }

    #[test]
    fn files_are_counted_by_their_names() {
        let root = tree(&[
            "A Show/Season 1/A Show - S01E01.mkv",
            "A Show/Season 1/A Show - S01E02.mkv",
            "A Show/Season 1/A Show - S01E03.mkv",
            "A Show/poster.jpg",
            "A Show/tvshow.nfo",
            ".hidden/film.mkv",
            "._sidecar.mkv",
            "song.flac",
            "a book.epub",
            "a game.nes",
        ]);
        let found = looked(&root, LibraryKind::Movies);
        assert_eq!(
            (found.videos, found.episodes, found.music, found.photos, found.books, found.games, found.other),
            (3, 3, 1, 1, 1, 1, 1)
        );
        assert!(!found.more);
        assert_eq!(found.sample, ["A Show - S01E01.mkv", "A Show - S01E02.mkv", "A Show - S01E03.mkv"]);
        // Three of six are not nearly all.
        assert_eq!(found.suggests, None);
    }

    #[test]
    fn another_kind_is_suggested_only_when_it_clearly_is_one() {
        let shows = tree(&["S/S - S01E01.mkv", "S/S - S01E02.mkv", "S/S - S01E03.mkv"]);
        assert_eq!(looked(&shows, LibraryKind::Movies).suggests, Some("shows"));
        assert_eq!(looked(&shows, LibraryKind::Music).suggests, Some("shows"));
        assert_eq!(looked(&shows, LibraryKind::Shows).suggests, None);
        assert_eq!(look(shows.path().to_str().unwrap(), None).unwrap().suggests, None);

        let films = tree(&["One/One.mkv", "Two 2/Two 2.mkv", "Three (2001)/Three (2001).mkv", "One/cover.jpg"]);
        let found = looked(&films, LibraryKind::Shows);
        assert_eq!((found.episodes, found.suggests), (0, Some("movies")));
        assert_eq!(looked(&films, LibraryKind::Movies).suggests, None);
        assert_eq!(looked(&films, LibraryKind::Videos).suggests, None);

        let music = tree(&["a/1.mp3", "a/2.mp3", "a/3.mp3", "a/folder.jpg"]);
        assert_eq!(looked(&music, LibraryKind::Movies).suggests, Some("music"));
        assert_eq!(looked(&music, LibraryKind::Audiobooks).suggests, None);

        let photos = tree(&["1.jpg", "2.jpg", "3.jpg"]);
        assert_eq!(looked(&photos, LibraryKind::Movies).suggests, Some("photos"));
        let books = tree(&["1.epub", "2.cbz", "3.pdf"]);
        assert_eq!(looked(&books, LibraryKind::Movies).suggests, Some("books"));
        let games = tree(&["1.nes", "2.gba", "3.z64"]);
        assert_eq!(looked(&games, LibraryKind::Movies).suggests, Some("games"));
    }

    #[test]
    fn the_walk_stops_at_its_depth() {
        let root = tree(&["1/2/3/4/5/6/in.mkv", "1/2/3/4/5/6/7/out.mkv"]);
        let found = looked(&root, LibraryKind::Movies);
        assert_eq!((found.videos, found.more), (1, true));
    }

    #[test]
    fn the_walk_stops_at_its_number_of_entries() {
        let root = tempfile::tempdir().unwrap();
        for i in 0..ENTRIES + 3 {
            fs::write(root.path().join(format!("{i}.mp3")), "").unwrap();
        }
        let found = looked(&root, LibraryKind::Music);
        assert!(found.more);
        assert!(found.music <= i32::try_from(ENTRIES).unwrap());
        assert_eq!(found.sample.len(), SAMPLE);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_folder_outside_is_not_gone_into() {
        let outside = tree(&["far.mkv"]);
        let root = tree(&["near.mkv"]);
        std::os::unix::fs::symlink(outside.path(), root.path().join("out")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("far.mkv"), root.path().join("linked.mkv")).unwrap();
        let found = looked(&root, LibraryKind::Movies);
        assert_eq!((found.videos, found.other), (2, 0));
    }
}
