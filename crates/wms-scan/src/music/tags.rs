// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A song's tags in the server's words: from `MediaInfo.tags` (ffprobe's lower-case keys) or the native readers, with
//! the file's and folder's names filling the gaps. Also the explicit/clean advisory (LIB-132).

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use wms_media::MediaInfo;

/// What a song is called and where it sits, as the library keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackTags {
    /// The song's title (the file name when the tags have none).
    pub title: String,
    /// Its artist (the album artist when the tags have none).
    pub artist: String,
    /// The album (the folder's name when the tags have none).
    pub album: String,
    /// The album artist (the artist, else the folder above the album's).
    pub album_artist: String,
    /// Track number, from the tag or the file name.
    pub track: Option<u32>,
    /// Disc number, from the tag, the file name or a "CD2" folder.
    pub disc: Option<u32>,
    /// Year.
    pub year: Option<i32>,
    /// First genre.
    pub genre: Option<String>,
    /// Comment or description.
    pub comment: String,
    /// ISRC, cleaned (see [`clean_isrc`]).
    pub isrc: String,
    /// MusicBrainz recording id, cleaned (see [`clean_mbid`]).
    pub mbid: String,
    /// Explicit or clean, when the file says.
    pub advisory: Option<Advisory>,
}

/// A song's parental advisory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Advisory {
    /// Explicit: age 17.
    Explicit,
    /// Clean: age 0.
    Clean,
}

impl Advisory {
    /// The content rating word parental controls know.
    pub fn rating(self) -> &'static str {
        match self {
            Self::Explicit => "Explicit",
            Self::Clean => "Clean",
        }
    }

    /// The age this rating stands for: Explicit is 17, Clean is 0.
    pub fn age(self) -> u32 {
        match self {
            Self::Explicit => 17,
            Self::Clean => 0,
        }
    }
}

/// The age of a rating word "Explicit" / "Clean" (case-insensitive).
pub fn advisory_age(rating: &str) -> Option<u32> {
    match rating.trim().to_lowercase().as_str() {
        "explicit" => Some(17),
        "clean" => Some(0),
        _ => None,
    }
}

fn first<'a>(tags: &'a BTreeMap<String, String>, keys: &[&str]) -> &'a str {
    for want in keys {
        for (k, v) in tags {
            if k.eq_ignore_ascii_case(want) && !v.trim().is_empty() {
                return v.trim();
            }
        }
    }
    ""
}

/// Reads a song's advisory as a content rating: ITUNESADVISORY (1 explicit, 2 clean; also "explicit"), an MP4's `rtng`
/// atom (ffprobe: "rating", 1 or 4 explicit, 2 clean) and CONTENTRATING. "rating" is read only for MP4-family files,
/// where elsewhere it is often a star rating.
pub fn advisory_tag(tags: &BTreeMap<String, String>, path: &Path) -> Option<Advisory> {
    let mut v = first(tags, &["itunesadvisory", "itunes_advisory", "explicit"]);
    if v.is_empty() {
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if matches!(ext.as_str(), "m4a" | "m4b" | "mp4" | "m4p" | "aac" | "alac") {
            v = first(tags, &["rating"]);
        }
    }
    if v.is_empty() {
        v = first(tags, &["contentrating", "content_rating"]);
    }
    match v.to_lowercase().as_str() {
        "1" | "4" | "explicit" | "e" | "true" | "yes" => Some(Advisory::Explicit),
        "2" | "clean" | "c" => Some(Advisory::Clean),
        _ => None,
    }
}

/// An ISRC as twelve letters and digits, or "" when it is not one.
pub fn clean_isrc(s: &str) -> String {
    let s: String = s.trim().chars().filter(|c| !matches!(c, '-' | ' ' | '_')).collect::<String>().to_uppercase();
    let ok = s.len() == 12
        && s.bytes().enumerate().all(|(i, c)| match i {
            0..=1 => c.is_ascii_uppercase(),
            2..=4 => c.is_ascii_uppercase() || c.is_ascii_digit(),
            _ => c.is_ascii_digit(),
        });
    if ok { s } else { String::new() }
}

/// A MusicBrainz identifier in its usual form, or "" when it is not one.
pub fn clean_mbid(s: &str) -> String {
    let s = s.trim().to_lowercase();
    let ok = s.len() == 36
        && s.bytes().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) { c == b'-' } else { c.is_ascii_digit() || (b'a'..=b'f').contains(&c) }
        });
    if ok { s } else { String::new() }
}

/// Parses "3", "03" or "3/12": positive numbers only.
pub fn parse_number(v: &str) -> Option<u32> {
    let v = v.split('/').next().unwrap_or("").trim();
    v.parse::<u32>().ok().filter(|n| *n > 0)
}

/// A disc number in a folder name: "CD1", "Disc 2", "disk_3", "(CD 1)".
pub fn disc_in_folder_name(name: &str) -> Option<u32> {
    let s = format!(" {} ", name.to_lowercase());
    let b = s.as_bytes();
    for (i, _) in s.char_indices() {
        let prev_ok = i == 0 || matches!(b[i - 1], b' ' | b'\t' | b'_' | b'-' | b'(' | b'[');
        if !prev_ok {
            continue;
        }
        let word = ["disc", "disk", "cd"].iter().find(|w| s[i..].starts_with(**w));
        let Some(word) = word else { continue };
        let mut j = i + word.len();
        while j < b.len() && matches!(b[j], b' ' | b'\t' | b'_' | b'-') {
            j += 1;
        }
        let d = b[j..].iter().take_while(|c| c.is_ascii_digit()).count();
        if !(1..=2).contains(&d) {
            continue;
        }
        let k = j + d;
        if k >= b.len() || matches!(b[k], b' ' | b'\t' | b'_' | b'-' | b')' | b']') {
            return s[j..k].parse().ok();
        }
    }
    None
}

/// A disc and track from a name: "201-artist-title" (disc 2, track 1, when the track tag agrees), "2-01 Title",
/// "2.01 Title", or the folder ("CD2"). Returns the disc (None when unknown) and the track (possibly corrected).
pub fn disc_from_name(base: &str, dir_name: &str, track: Option<u32>) -> (Option<u32>, Option<u32>) {
    let b = base.as_bytes();
    if b.len() >= 3 && (b'1'..=b'9').contains(&b[0]) {
        let disc = u32::from(b[0] - b'0');
        let (digits_at, dashed) = if b[1].is_ascii_digit() {
            (1, false)
        } else if matches!(b[1], b'-' | b'.') {
            (2, true)
        } else {
            (0, false)
        };
        if digits_at > 0
            && b.len() >= digits_at + 2
            && b[digits_at].is_ascii_digit()
            && b[digits_at + 1].is_ascii_digit()
            && b.get(digits_at + 2).is_none_or(|c| matches!(c, b' ' | b'.' | b'_' | b'-'))
        {
            let t: u32 = base[digits_at..digits_at + 2].parse().unwrap_or(0);
            // "1-01" is always a disc and a track; "201" only when the track tag agrees, so "101 Dalmatians" stays.
            if t > 0 && (dashed || track.is_some_and(|x| x == t || x == disc * 100 + t)) {
                return (Some(disc), Some(t));
            }
        }
    }
    match disc_in_folder_name(dir_name) {
        Some(d) if d > 0 => (Some(d), track),
        _ => (None, track),
    }
}

/// "01 - Title", "1. Title", "01 Title" to (track 1, "Title").
pub fn split_track_prefix(base: &str) -> Option<(u32, &str)> {
    let digits = base.bytes().take_while(u8::is_ascii_digit).count();
    if !(1..=3).contains(&digits) {
        return None;
    }
    let rest = &base[digits..];
    let seps = rest.bytes().take_while(|c| matches!(c, b' ' | b'.' | b'_' | b'-')).count();
    if seps == 0 {
        return None;
    }
    let after = rest[seps..].trim_start_matches(char::is_whitespace);
    let title = if after.is_empty() { rest[seps - 1..].trim() } else { after };
    (!title.is_empty()).then(|| (base[..digits].parse().unwrap_or(0), title))
}

/// A path without `.` and `..`, without touching the disk.
pub fn clean_path(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() && !p.has_root() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() { PathBuf::from(".") } else { out }
}

/// Whether two folders are the same, without regard to case.
pub fn same_path(a: &Path, b: &Path) -> bool {
    clean_path(a).to_string_lossy().to_lowercase() == clean_path(b).to_string_lossy().to_lowercase()
}

/// The tags of a song from a raw tag map (lower-case keys as ffprobe gives them, or from [`super::native`]).
pub fn tags_from_map(raw: &BTreeMap<String, String>, path: &Path) -> TrackTags {
    let year = {
        let y = first(raw, &["date", "year", "originaldate"]);
        y.get(..4).and_then(|s| s.parse::<i32>().ok()).filter(|n| *n > 1000)
    };
    TrackTags {
        title: first(raw, &["title"]).to_owned(),
        artist: first(raw, &["artist", "author"]).to_owned(),
        album: first(raw, &["album"]).to_owned(),
        album_artist: first(raw, &["album_artist", "album artist", "albumartist"]).to_owned(),
        track: parse_number(first(raw, &["track", "tracknumber"])),
        disc: parse_number(first(raw, &["disc", "discnumber"])),
        year,
        genre: Some(first(raw, &["genre"]).to_owned()).filter(|g| !g.is_empty()),
        comment: first(raw, &["comment", "description", "synopsis"]).to_owned(),
        isrc: clean_isrc(first(raw, &["isrc", "tsrc"])),
        mbid: clean_mbid(first(
            raw,
            &["musicbrainz_trackid", "musicbrainz track id", "musicbrainz_recordingid", "musicbrainz recording id"],
        )),
        advisory: advisory_tag(raw, path),
    }
}

/// The tags of a song from what the probe found.
pub fn tags_from_info(info: &MediaInfo, path: &Path) -> TrackTags {
    tags_from_map(&info.tags, path)
}

/// Fills what the tags leave out from the names: the title from the file name (and its track number), the disc from
/// the name or a "CD2" folder, the album from the folder, the album artist from the artist or the folder above the
/// album's, the artist from the album artist. `roots` are the library's folders: a song directly in one gets no
/// album from it.
pub fn fill_from_names(mut t: TrackTags, path: &Path, roots: &[PathBuf]) -> TrackTags {
    let dir = path.parent().unwrap_or(Path::new(""));
    let base = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let dir_name = dir.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if t.title.is_empty() {
        t.title = base.clone();
        if let Some((n, title)) = split_track_prefix(&base) {
            t.title = title.trim().to_owned();
            t.track = t.track.or(Some(n).filter(|n| *n > 0));
        }
    }
    if t.disc.is_none() {
        let (d, tr) = disc_from_name(&base, &dir_name, t.track);
        t.disc = d;
        t.track = tr;
    }
    let in_root = |p: &Path| roots.iter().any(|r| same_path(p, r));
    if t.album.is_empty() && !in_root(dir) {
        t.album = dir_name;
    }
    if t.album_artist.is_empty() {
        if !t.artist.is_empty() {
            t.album_artist = t.artist.clone();
        } else if let Some(parent) = dir.parent()
            && !in_root(parent)
            && !in_root(dir)
        {
            t.album_artist = parent.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        }
    }
    if t.artist.is_empty() {
        t.artist = t.album_artist.clone();
    }
    t
}

/// A song's tags from the probe and the names together.
pub fn resolve_tags(info: Option<&MediaInfo>, path: &Path, roots: &[PathBuf]) -> TrackTags {
    let t = info.map_or_else(TrackTags::default, |i| tags_from_info(i, path));
    fill_from_names(t, path, roots)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    #[test]
    fn advisory_is_read() {
        #[allow(clippy::type_complexity)]
        let cases: [(&[(&str, &str)], &str, Option<Advisory>); 9] = [
            (&[("ITUNESADVISORY", "1")], "/m/a.flac", Some(Advisory::Explicit)),
            (&[("iTunesAdvisory", "2")], "/m/a.mp3", Some(Advisory::Clean)),
            (&[("rating", "1")], "/m/a.m4a", Some(Advisory::Explicit)),
            (&[("rating", "4")], "/m/a.m4a", Some(Advisory::Explicit)),
            (&[("rating", "2")], "/m/a.m4a", Some(Advisory::Clean)),
            (&[("RATING", "1")], "/m/a.flac", None),
            (&[("rating", "0")], "/m/a.m4a", None),
            (&[("CONTENTRATING", "Explicit")], "/m/a.ogg", Some(Advisory::Explicit)),
            (&[], "/m/a.mp3", None),
        ];
        for (tags, path, want) in cases {
            assert_eq!(advisory_tag(&map(tags), Path::new(path)), want, "{tags:?} {path}");
        }
        assert_eq!(Advisory::Explicit.age(), 17);
        assert_eq!(Advisory::Clean.age(), 0);
        assert_eq!(advisory_age("Explicit"), Some(17));
        assert_eq!(advisory_age("Clean"), Some(0));
        assert_eq!(advisory_age("PG"), None);
    }

    #[test]
    fn codes_are_cleaned() {
        assert_eq!(clean_isrc("us-rc1-76-07839"), "USRC17607839");
        assert_eq!(clean_isrc("nope"), "");
        assert_eq!(clean_isrc("12RC17607839"), "");
        assert_eq!(clean_mbid("1A2B3C4D-1111-2222-3333-444455556666"), "1a2b3c4d-1111-2222-3333-444455556666");
        assert_eq!(clean_mbid("zzzzzzzz-1111-2222-3333-444455556666"), "");
    }

    #[test]
    fn tags_are_read_from_the_probe() {
        let raw = map(&[
            ("title", "Dawn"),
            ("artist", "Mira Vale"),
            ("album_artist", "Mira Vale"),
            ("album", "Low Tide"),
            ("track", "3/12"),
            ("disc", "1/2"),
            ("date", "2011-05-01"),
            ("genre", "Folk"),
            ("isrc", "US-RC1-76-07839"),
        ]);
        let t = tags_from_map(&raw, Path::new("/m/x.flac"));
        assert_eq!(
            (t.title.as_str(), t.track, t.disc, t.year, t.genre.as_deref()),
            ("Dawn", Some(3), Some(1), Some(2011), Some("Folk"))
        );
        assert_eq!(t.isrc, "USRC17607839");
    }

    #[test]
    fn names_fill_the_gaps() {
        let roots = [PathBuf::from("/music")];
        let t = resolve_tags(None, Path::new("/music/Mira Vale/Low Tide/03 - Dawn Chorus.flac"), &roots);
        assert_eq!(
            (t.title.as_str(), t.track, t.album.as_str(), t.album_artist.as_str(), t.artist.as_str()),
            ("Dawn Chorus", Some(3), "Low Tide", "Mira Vale", "Mira Vale")
        );
        let t = resolve_tags(None, Path::new("/music/loose.mp3"), &roots);
        assert_eq!((t.title.as_str(), t.album.as_str(), t.album_artist.as_str()), ("loose", "", ""));
        // The artist tag stands in for a missing album artist.
        let info = MediaInfo { tags: map(&[("artist", "Solo")]), ..MediaInfo::default() };
        let t = resolve_tags(Some(&info), Path::new("/music/Other/Album/1. Song.mp3"), &roots);
        assert_eq!((t.album_artist.as_str(), t.title.as_str()), ("Solo", "Song"));
        // Books: Author/Book/01 Chapter.
        let t = resolve_tags(
            None,
            Path::new("/books/An Author/The Long Road/01 Chapter One.mp3"),
            &[PathBuf::from("/books")],
        );
        assert_eq!((t.album.as_str(), t.album_artist.as_str(), t.track), ("The Long Road", "An Author", Some(1)));
    }

    #[test]
    fn discs_come_from_names_and_folders() {
        assert_eq!(disc_from_name("201-artist-title", "Album", Some(1)), (Some(2), Some(1)));
        assert_eq!(disc_from_name("101 Dalmatians", "Album", None), (None, None));
        assert_eq!(disc_from_name("2-01 Title", "Album", None), (Some(2), Some(1)));
        assert_eq!(disc_from_name("05 Song", "CD2", Some(5)), (Some(2), Some(5)));
        for (n, want) in
            [("CD1", Some(1)), ("Disc 2", Some(2)), ("Album (disk_3)", Some(3)), ("Discography", None), ("CD123", None)]
        {
            assert_eq!(disc_in_folder_name(n), want, "{n}");
        }
        assert_eq!(split_track_prefix("1917 Song"), None);
        assert_eq!(split_track_prefix("12.Song"), Some((12, "Song")));
    }

    #[test]
    fn paths_are_cleaned() {
        assert_eq!(clean_path(Path::new("/a/b/../c/./d")), PathBuf::from("/a/c/d"));
        assert!(same_path(Path::new("/Music/A/"), Path::new("/music/a")));
    }
}
