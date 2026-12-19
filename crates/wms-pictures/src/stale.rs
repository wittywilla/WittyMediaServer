// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pictures kept beside the media (`poster.jpg`, `Film-fanart.png`) that were renamed or removed: the rule that
//! says what a poster or backdrop should point at instead. It is pure: the caller looks at the disk (or passes
//! these functions a way to), reads the item, and writes what this decides.

use std::path::{Path, PathBuf};

/// The kinds of picture looked for beside media, by extension (with the dot).
pub const ARTWORK_EXTS: [&str; 9] = [".jpg", ".jpeg", ".jfif", ".png", ".webp", ".avif", ".gif", ".bmp", ".tbn"];

/// A stored picture that is the path of a file beside the media: not a cached picture (`cache:`), a picture from
/// the web, or a frame still to be made (`lazy:`).
pub fn is_local_art(v: &str) -> bool {
    !v.is_empty()
        && !v.starts_with("cache:")
        && !v.starts_with("lazy:")
        && !v.starts_with("http://")
        && !v.starts_with("https://")
}

/// What the disk says about a file. A drive that is away is [`FileState::Unknown`], not [`FileState::Missing`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    /// It is there.
    Present,
    /// The disk answered that it is not there.
    Missing,
    /// The disk could not say (a drive that is away, no permission).
    Unknown,
}

impl FileState {
    /// Looks at `path`.
    pub fn of(path: &Path) -> Self {
        match std::fs::metadata(path) {
            Ok(_) => Self::Present,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::Missing,
            Err(_) => Self::Unknown,
        }
    }
}

/// The first existing picture named `NAME.EXT` in `dir`, trying the names in order and, for each, every extension
/// in [`ARTWORK_EXTS`]. `is_file` says whether a path is a file (not a folder).
pub fn find_art(dir: &Path, names: &[&str], is_file: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    names.iter().find_map(|n| ARTWORK_EXTS.iter().map(|e| dir.join(format!("{n}{e}"))).find(|p| is_file(p)))
}

/// The poster and backdrop beside a film `base` (its file name without the extension) in `dir`, best name first.
pub fn local_artwork(dir: &Path, base: &str, is_file: &dyn Fn(&Path) -> bool) -> (Option<PathBuf>, Option<PathBuf>) {
    let poster = find_art(dir, &[&format!("{base}-poster"), base, "poster", "folder", "cover", "movie"], is_file);
    let backdrop = find_art(
        dir,
        &[&format!("{base}-fanart"), &format!("{base}-backdrop"), "fanart", "backdrop", "background"],
        is_file,
    );
    (poster, backdrop)
}

/// What to do about one stored poster or backdrop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StaleArt {
    /// Leave it: it is not a file path, it is there, the disk cannot tell, or the media itself cannot be reached.
    Keep,
    /// Store this instead. An empty string forgets it: the next scan makes a poster (a frame or a title poster, by
    /// the noPoster setting); a backdrop that is gone is forgotten and the poster stands in. The caller writes it
    /// only if the field still holds `stored`, since a scan or an edit may have changed it meanwhile.
    Replace(String),
}

/// Decides what a poster or backdrop should point at.
///
/// - `stored`: what the item says now.
/// - `stored_state`: whether that file is there.
/// - `media_state`: whether the media file (or disc folder) is there: a picture missing while its media is too is a
///   drive that is away, not a picture that was renamed, and what is stored stays for when the drive is back.
/// - `found`: the next best picture beside the media as a scan would find it (empty for none): the film's own
///   [`local_artwork`], or for an episode its own `NAME-thumb` and not the season's poster beside it.
pub fn decide_stale_art(stored: &str, stored_state: FileState, media_state: FileState, found: &str) -> StaleArt {
    if !is_local_art(stored) || stored_state != FileState::Missing || media_state != FileState::Present {
        return StaleArt::Keep;
    }
    // The same picture again would only repeat the failure.
    if found == stored { StaleArt::Replace(String::new()) } else { StaleArt::Replace(found.to_string()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn is_file(p: &Path) -> bool {
        p.is_file()
    }

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"x").unwrap();
    }

    #[test]
    fn only_a_path_is_local_art() {
        assert!(is_local_art("/m/A/poster.jpg"));
        for v in ["", "cache:abc.jpg", "lazy:", "http://x/y.jpg", "https://x/y.jpg"] {
            assert!(!is_local_art(v), "{v}");
        }
    }

    // Ported from the Go test: renamed, gone, away, there, and not a path.
    #[test]
    fn stale_art_is_looked_for_again() {
        let root = tempfile::tempdir().unwrap();
        let a = root.path().join("A (2001)");
        touch(&a.join("A.mkv"));
        touch(&a.join("folder.jpg"));
        touch(&a.join("backdrop.jpg"));
        let (poster, backdrop) = local_artwork(&a, "A", &is_file);
        let (poster, backdrop) = (poster.unwrap(), backdrop.unwrap());
        let old_poster = a.join("A-poster.jpg");
        let old_back = a.join("A-fanart.jpg");
        let media = FileState::of(&a.join("A.mkv"));
        // Renamed: the next best picture.
        let s = |p: &Path| p.to_string_lossy().into_owned();
        assert_eq!(
            decide_stale_art(&s(&old_poster), FileState::of(&old_poster), media, &s(&poster)),
            StaleArt::Replace(s(&a.join("folder.jpg")))
        );
        assert_eq!(
            decide_stale_art(&s(&old_back), FileState::of(&old_back), media, &s(&backdrop)),
            StaleArt::Replace(s(&a.join("backdrop.jpg")))
        );
        // Gone with nothing beside it: forgotten, for the next scan.
        let b = root.path().join("B");
        touch(&b.join("B.mkv"));
        let none = local_artwork(&b, "B", &is_file);
        assert_eq!(none, (None, None));
        let gone = b.join("B-poster.jpg");
        assert_eq!(
            decide_stale_art(&s(&gone), FileState::of(&gone), FileState::of(&b.join("B.mkv")), ""),
            StaleArt::Replace(String::new())
        );
        // The media's drive is away: keep what is stored.
        let away = root.path().join("Unplugged").join("C-poster.jpg");
        let away_media = root.path().join("Unplugged").join("C.mkv");
        assert_eq!(decide_stale_art(&s(&away), FileState::of(&away), FileState::of(&away_media), ""), StaleArt::Keep);
        assert_eq!(decide_stale_art(&s(&away), FileState::Missing, FileState::Unknown, ""), StaleArt::Keep);
        // There, or in the cache, or from the web, or the disk cannot say: unchanged.
        let there = a.join("folder.jpg");
        assert_eq!(decide_stale_art(&s(&there), FileState::of(&there), media, &s(&poster)), StaleArt::Keep);
        assert_eq!(decide_stale_art("cache:abc.jpg", FileState::Missing, media, "x"), StaleArt::Keep);
        assert_eq!(decide_stale_art("https://x/y.jpg", FileState::Missing, media, "x"), StaleArt::Keep);
        assert_eq!(decide_stale_art(&s(&gone), FileState::Unknown, media, "x"), StaleArt::Keep);
    }

    #[test]
    fn the_found_picture_is_never_the_one_that_is_gone() {
        assert_eq!(
            decide_stale_art("/m/p.jpg", FileState::Missing, FileState::Present, "/m/p.jpg"),
            StaleArt::Replace(String::new())
        );
    }

    #[test]
    fn best_name_first_and_best_extension_first() {
        let d = tempfile::tempdir().unwrap();
        touch(&d.path().join("folder.png"));
        touch(&d.path().join("poster.webp"));
        touch(&d.path().join("A-poster.jpeg"));
        let (p, _) = local_artwork(d.path(), "A", &is_file);
        assert_eq!(p.unwrap(), d.path().join("A-poster.jpeg"));
        fs::remove_file(d.path().join("A-poster.jpeg")).unwrap();
        let (p, _) = local_artwork(d.path(), "A", &is_file);
        assert_eq!(p.unwrap(), d.path().join("poster.webp"));
        // A folder named like a picture is not one.
        fs::create_dir(d.path().join("cover.jpg")).unwrap();
        assert_eq!(find_art(d.path(), &["cover"], &is_file), None);
    }

    #[test]
    fn an_episode_takes_its_own_picture_not_the_seasons_poster() {
        let d = tempfile::tempdir().unwrap();
        touch(&d.path().join("poster.jpg"));
        touch(&d.path().join("Show S01E01-thumb.jpg"));
        let own = find_art(d.path(), &["Show S01E01-thumb", "Show S01E01"], &is_file);
        assert_eq!(own.unwrap(), d.path().join("Show S01E01-thumb.jpg"));
    }
}
