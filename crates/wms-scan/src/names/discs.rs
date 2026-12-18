// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Disc folders (LIB-018, LIB-100): a folder that holds VIDEO_TS, BDMV or BDAV is one disc.
//! Copied discs arrive with those names in any case. A library can also be one of those folders
//! itself, when someone points it at the disc's own structure rather than the folder around it.
//! Everything here works on names and listings, so it needs no disk; the walker feeds it.

use super::kinds::LibraryKind;
use std::path::{Path, PathBuf};

/// What a disc folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiscFolder {
    /// A DVD (VIDEO_TS).
    Dvd,
    /// A Blu-ray (BDMV), or a BDAV recording, which plays as a Blu-ray with no menus.
    Bluray,
}

impl DiscFolder {
    /// The item kind: `dvd-folder` or `bluray-folder`.
    pub fn as_str(self) -> &'static str {
        match self {
            DiscFolder::Dvd => "dvd-folder",
            DiscFolder::Bluray => "bluray-folder",
        }
    }
}

/// An entry of a folder listing. `is_file` is true for a plain file (or a link to one), `is_dir`
/// for a folder; neither for a pipe, device or link out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The entry's name.
    pub name: String,
    /// A folder.
    pub is_dir: bool,
    /// A plain file.
    pub is_file: bool,
}

/// Whether `name` is what a disc's own structure folder is called, in any case.
pub fn is_structure_name(name: &str) -> bool {
    matches!(name.to_ascii_uppercase().as_str(), "VIDEO_TS" | "BDMV" | "BDAV")
}

/// Whether an item kind is a disc kind (`dvd-…` or `bluray-…`).
pub fn is_disc_kind(kind: &str) -> bool {
    kind.starts_with("dvd-") || kind.starts_with("bluray-")
}

/// What a folder is the structure of, when its name is VIDEO_TS, BDMV or BDAV (any case) and its
/// listing holds the files that make it one: `VIDEO_TS.IFO`, `index.bdmv` (or `INDEX.BDM`), or for
/// a BDAV recording a `CLIPINF` folder or `info.bdav`. Only files count as the disc's files and
/// only a folder as its folder: a pipe by such a name would hold the scan.
pub fn disc_structure(dir_name: &str, entries: &[Entry]) -> Option<DiscFolder> {
    let has = |folder: bool, names: &[&str]| {
        entries.iter().any(|e| {
            (if folder { e.is_dir } else { e.is_file }) && names.iter().any(|n| e.name.eq_ignore_ascii_case(n))
        })
    };
    match dir_name.to_ascii_uppercase().as_str() {
        "VIDEO_TS" if has(false, &["VIDEO_TS.IFO"]) => Some(DiscFolder::Dvd),
        "BDMV" if has(false, &["index.bdmv", "INDEX.BDM"]) => Some(DiscFolder::Bluray),
        "BDAV" if has(true, &["CLIPINF"]) || has(false, &["info.bdav"]) => Some(DiscFolder::Bluray),
        _ => None,
    }
}

/// What a folder holds, in a structure folder of its own in any case, given its listing and a way
/// to list a child folder.
pub fn disc_inside(entries: &[Entry], list_child: impl Fn(&str) -> Vec<Entry>) -> Option<DiscFolder> {
    entries
        .iter()
        .filter(|e| e.is_dir && is_structure_name(&e.name))
        .find_map(|e| disc_structure(&e.name, &list_child(&e.name)))
}

/// The disc whose structure folder is at `p`: the folder around it, or `p` itself when the
/// library starts there. A camcorder card keeps it under PRIVATE/AVCHD or AVCHD, so the card is
/// the folder above those.
pub fn disc_around(p: &Path, root: &Path) -> PathBuf {
    if p == root {
        return p.to_path_buf();
    }
    let mut disc = p.parent().unwrap_or(p).to_path_buf();
    while disc != root {
        let up = disc.file_name().map(|n| n.to_string_lossy().to_ascii_uppercase()).unwrap_or_default();
        if matches!(up.as_str(), "AVCHD" | "SONY" | "PRIVATE") {
            match disc.parent() {
                Some(parent) => disc = parent.to_path_buf(),
                None => break,
            }
            continue;
        }
        break;
    }
    disc
}

/// What a disc folder is called, for its title and artwork: its own name, or the name of the
/// folder it is in when it is the disc's VIDEO_TS, BDMV or BDAV itself.
pub fn disc_folder_name(path: &Path) -> String {
    let own = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if is_structure_name(&own)
        && let Some(up) = path.parent().and_then(Path::file_name)
    {
        return up.to_string_lossy().into_owned();
    }
    own
}

/// Leaves out what was found inside a disc folder: a walk that comes to a disc's structure under
/// a name in another case has already passed the files beside it.
pub fn drop_inside_discs<T>(found: Vec<T>, path: impl Fn(&T) -> &Path, is_disc: impl Fn(&T) -> bool) -> Vec<T> {
    let discs: Vec<PathBuf> = found.iter().filter(|c| is_disc(c)).map(|c| path(c).to_path_buf()).collect();
    if discs.is_empty() {
        return found;
    }
    found.into_iter().filter(|c| is_disc(c) || !discs.iter().any(|d| path(c).starts_with(d) && path(c) != d)).collect()
}

/// Whether a disc found in a library of this kind is an episode disc, indexed as a disc with its
/// own menus instead of read into episodes (LIB-100): a disc structure in a shows or anime library.
pub fn is_episode_disc(kind: LibraryKind, is_disc: bool) -> bool {
    is_disc && kind.is_episodic()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn file(n: &str) -> Entry {
        Entry { name: n.into(), is_dir: false, is_file: true }
    }
    fn dir(n: &str) -> Entry {
        Entry { name: n.into(), is_dir: true, is_file: false }
    }

    #[test]
    fn structures_in_any_case() {
        assert_eq!(disc_structure("VIDEO_TS", &[file("VIDEO_TS.IFO")]), Some(DiscFolder::Dvd));
        assert_eq!(disc_structure("video_ts", &[file("video_ts.ifo")]), Some(DiscFolder::Dvd));
        assert_eq!(disc_structure("Video_TS", &[file("Video_TS.ifo")]), Some(DiscFolder::Dvd));
        assert_eq!(disc_structure("BDMV", &[file("index.bdmv")]), Some(DiscFolder::Bluray));
        assert_eq!(disc_structure("bdmv", &[file("INDEX.BDMV")]), Some(DiscFolder::Bluray));
        assert_eq!(disc_structure("BDMV", &[file("INDEX.BDM")]), Some(DiscFolder::Bluray));
        assert_eq!(disc_structure("BDAV", &[dir("CLIPINF")]), Some(DiscFolder::Bluray));
        assert_eq!(disc_structure("BDAV", &[file("info.bdav")]), Some(DiscFolder::Bluray));
        assert_eq!(disc_structure("VIDEO_TS", &[file("notes.txt")]), None, "no IFO");
        assert_eq!(disc_structure("BDAV", &[file("film.mkv")]), None, "not a recording");
        assert_eq!(disc_structure("BDAV", &[file("CLIPINF")]), None, "only a folder counts as the folder");
        assert_eq!(disc_structure("VIDEO_TS", &[dir("VIDEO_TS.IFO")]), None, "only a file counts as the file");
        assert_eq!(disc_structure("Other", &[file("VIDEO_TS.IFO")]), None);
    }

    #[test]
    fn what_a_folder_adopted_holds() {
        let cases: [(&str, Entry, Option<DiscFolder>); 4] = [
            ("VIDEO_TS", file("VIDEO_TS.IFO"), Some(DiscFolder::Dvd)),
            ("Bdmv", file("Index.Bdmv"), Some(DiscFolder::Bluray)),
            ("VIDEO_TS", file("readme.txt"), None),
            ("Extras", file("x"), None),
        ];
        for (child, inner, want) in cases {
            let top = [dir(child)];
            let got = disc_inside(&top, |_| vec![inner.clone()]);
            assert_eq!(got, want, "{child}");
        }
        assert_eq!(disc_inside(&[file("film.mkv")], |_| vec![]), None);
    }

    #[test]
    fn the_disc_around_a_structure() {
        let root = Path::new("/lib");
        assert_eq!(disc_around(Path::new("/lib/Film/VIDEO_TS"), root), Path::new("/lib/Film"));
        assert_eq!(disc_around(Path::new("/lib/Card/PRIVATE/AVCHD/BDMV"), root), Path::new("/lib/Card"));
        assert_eq!(disc_around(Path::new("/lib/VIDEO_TS"), Path::new("/lib/VIDEO_TS")), Path::new("/lib/VIDEO_TS"));
        assert_eq!(disc_around(Path::new("/lib/VIDEO_TS"), root), Path::new("/lib"));
    }

    #[test]
    fn disc_names() {
        assert_eq!(disc_folder_name(Path::new("/m/Film (1999)/VIDEO_TS")), "Film (1999)");
        assert_eq!(disc_folder_name(Path::new("/m/Other (2010)/bdmv")), "Other (2010)");
        assert_eq!(disc_folder_name(Path::new("/m/Film (1999)")), "Film (1999)");
    }

    #[test]
    fn what_is_inside_a_disc_is_dropped() {
        let found = vec![
            ("/lib/Lower/Lower.mkv", false),
            ("/lib/Lower", true),
            ("/lib/Other.mkv", false),
            ("/lib/Lowerer.mkv", false),
        ];
        let kept = drop_inside_discs(found, |c| Path::new(c.0), |c| c.1);
        assert_eq!(kept.iter().map(|c| c.0).collect::<Vec<_>>(), ["/lib/Lower", "/lib/Other.mkv", "/lib/Lowerer.mkv"]);
    }

    #[test]
    fn discs_in_show_libraries_are_episode_discs() {
        assert!(is_episode_disc(LibraryKind::Shows, true) && is_episode_disc(LibraryKind::Anime, true));
        assert!(!is_episode_disc(LibraryKind::Movies, true) && !is_episode_disc(LibraryKind::Shows, false));
        assert!(is_disc_kind("dvd-iso") && is_disc_kind("bluray-folder") && !is_disc_kind("video"));
    }
}
