// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Creator channels, shorts and music videos (LIB-098): `Library/Creator/[Playlist/]video.mp4`.
//! The creator is the first folder under the library, the playlist the folder the video is in.
//! (A creator in a video's sidecar wins over the folder; that is read elsewhere.)

use super::title::{fixed, strip_ext};
use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

static BRACKET_ID: LazyLock<Regex> = LazyLock::new(|| fixed(r"\s*\[[A-Za-z0-9_-]{6,}\]$"));
static DAY: LazyLock<Regex> = LazyLock::new(|| fixed(r"^(\d{4})-?(\d{2})-?(\d{2})"));
static DAY_INSIDE: LazyLock<Regex> =
    LazyLock::new(|| fixed(r"(?:^|\D)((?:19|20)\d{2}[-_.]?(?:0[1-9]|1[0-2])[-_.]?(?:0[1-9]|[12]\d|3[01]))(?:\D|$)"));
static ARTIST_TITLE: LazyLock<Regex> = LazyLock::new(|| fixed(r"^(.+?)\s+[-\u{2013}\u{2014}]\s+(.+)$"));

/// Where a creator's video sits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatorPath {
    /// The first folder under the library.
    pub creator: String,
    /// The folder holding the video when that is deeper than the creator's own.
    pub playlist: Option<String>,
    /// The creator's folder, in full.
    pub dir: PathBuf,
}

/// Reads the creator and playlist from a video's path. A file straight in the library has none.
pub fn creator_from_path(roots: &[PathBuf], path: &Path) -> Option<CreatorPath> {
    let dir = path.parent()?;
    for root in roots {
        let Ok(rel) = dir.strip_prefix(root) else { continue };
        let parts: Vec<String> = rel
            .components()
            .filter_map(|c| if let Component::Normal(n) = c { Some(n.to_string_lossy().into_owned()) } else { None })
            .collect();
        let Some(first) = parts.first() else { continue };
        let playlist = (parts.len() > 1).then(|| parts[parts.len() - 1].clone());
        return Some(CreatorPath { creator: first.clone(), playlist, dir: root.join(first) });
    }
    None
}

/// A video's title from its file name: a trailing id in brackets (as video archivers write,
/// "Title [dQw4w9WgXcQ]") is dropped, and dots and underscores become spaces when the name has
/// no spaces.
pub fn clean_title(base: &str) -> String {
    let t = BRACKET_ID.replace(base, "").trim().to_string();
    let t = if t.contains(' ') { t } else { t.replace(['_', '.'], " ") };
    if t.is_empty() { base.to_string() } else { t }
}

/// A music video's artist and title from "Artist - Title.mp4" (a hyphen, en dash or em dash with
/// spaces round it). `None` when the name doesn't say, and the folder's creator stands.
pub fn music_video_names(file_name: &str) -> Option<(String, String)> {
    let cleaned = clean_title(strip_ext(file_name));
    let m = ARTIST_TITLE.captures(&cleaned)?;
    Some((m.get(1)?.as_str().trim().to_string(), m.get(2)?.as_str().trim().to_string()))
}

/// A day as a video's source writes it, "20240531" or "2024-05-31" with or without a time, as `YYYY-MM-DD`. `None` when
/// it isn't a day.
pub fn upload_date(text: &str) -> Option<String> {
    let m = DAY.captures(text.trim())?;
    let (year, month, day) = (m.get(1)?.as_str(), m.get(2)?.as_str(), m.get(3)?.as_str());
    let within = |part: &str, most: u32| part.parse::<u32>().is_ok_and(|n| (1..=most).contains(&n));
    (within(month, 12) && within(day, 31)).then(|| format!("{year}-{month}-{day}"))
}

/// The day in a file's name, as `YYYY-MM-DD`.
pub fn date_in_name(stem: &str) -> Option<String> {
    let found = DAY_INSIDE.captures(stem)?.get(1)?.as_str();
    upload_date(&found.chars().filter(char::is_ascii_digit).collect::<String>())
}

/// Where a video came from, by the name people know it by: an archiver writes "SiteTab" or "Site:playlist" for "Site",
/// and "generic" when it doesn't know.
pub fn platform_name(archiver: &str) -> String {
    let name = archiver.split(':').next().unwrap_or("").trim();
    if name.eq_ignore_ascii_case("generic") {
        return String::new();
    }
    let short = name.strip_suffix("Tab").unwrap_or(name);
    let short = short.strip_suffix("Video").unwrap_or(short);
    if short.is_empty() { name.to_owned() } else { short.to_owned() }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn creator_and_playlist_from_the_path() {
        let roots = vec![PathBuf::from("/lib/a")];
        let got = creator_from_path(&roots, Path::new("/lib/a/Maker/Series/v.mp4")).unwrap();
        assert_eq!(
            (got.creator.as_str(), got.playlist.as_deref(), got.dir.as_path()),
            ("Maker", Some("Series"), Path::new("/lib/a/Maker"))
        );
        let got = creator_from_path(&roots, Path::new("/lib/a/Maker/v.mp4")).unwrap();
        assert_eq!((got.creator.as_str(), got.playlist), ("Maker", None));
        let deep = creator_from_path(&roots, Path::new("/lib/a/Maker/Series/Sub/v.mp4")).unwrap();
        assert_eq!(deep.playlist.as_deref(), Some("Sub"));
        assert!(creator_from_path(&roots, Path::new("/lib/a/v.mp4")).is_none(), "a file at the top has no creator");
        assert!(creator_from_path(&roots, Path::new("/elsewhere/Maker/v.mp4")).is_none());
        let two = vec![PathBuf::from("/x"), PathBuf::from("/lib/a")];
        assert_eq!(creator_from_path(&two, Path::new("/lib/a/M/v.mp4")).unwrap().creator, "M");
    }

    #[test]
    fn titles_lose_archiver_ids() {
        assert_eq!(clean_title("A Day Out [abc123XYZ_-]"), "A Day Out");
        assert_eq!(clean_title("a_day_out"), "a day out");
        assert_eq!(clean_title("A Day Out"), "A Day Out");
        assert_eq!(clean_title("[abcdef12]"), "[abcdef12]", "an id alone has nothing else to be called");
    }

    #[test]
    fn days_and_places_are_read_as_archivers_write_them() {
        assert_eq!(upload_date("20240531").as_deref(), Some("2024-05-31"));
        assert_eq!(upload_date("2024-05-31T10:00:00Z").as_deref(), Some("2024-05-31"));
        assert!(["", "2024", "2024-00-10", "2024-13-10", "soon"].iter().all(|t| upload_date(t).is_none()));
        assert_eq!(date_in_name("clip 2023-07-04 evening").as_deref(), Some("2023-07-04"));
        assert_eq!(date_in_name("VID_20230704_101500").as_deref(), Some("2023-07-04"));
        assert_eq!(date_in_name("part 123456789012"), None);
        assert_eq!(platform_name("ExampleTab"), "Example");
        assert_eq!(platform_name("example:playlist"), "example");
        assert_eq!((platform_name("generic"), platform_name("Video")), (String::new(), "Video".into()));
    }

    #[test]
    fn music_videos_name_artist_and_title() {
        assert_eq!(
            music_video_names("Harbour Band - Slow Tide.mp4"),
            Some(("Harbour Band".into(), "Slow Tide".into()))
        );
        assert_eq!(music_video_names("Harbour Band \u{2013} Slow Tide.mp4").map(|x| x.1), Some("Slow Tide".into()));
        assert_eq!(music_video_names("Just A Name.mp4"), None);
        assert_eq!(music_video_names("Well-known.mp4"), None, "a hyphen with no spaces isn't a separator");
    }
}
