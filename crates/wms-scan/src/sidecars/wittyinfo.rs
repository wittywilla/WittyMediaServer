// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `.wittyinfo` files beside media (LIB-057): what a person added by hand to a film, an episode, a season or a show.
//! One is read from beside the media, or from the copy the server keeps when edits can't be written there. The kept
//! copy wins: it is what someone changed here last.
//!
//! ```text
//! Film or episode: <name>.wittyinfo (or <name.ext>.wittyinfo) beside the video
//! Season:          <show>/season01.wittyinfo, or <season folder>/season.wittyinfo
//! Show:            <show>/show.wittyinfo
//! Song's album:    album.wittyaudio in the song's folder
//! ```
//!
//! This module has the places, the choice between the file and the kept copy, and how a file fits a video. The file
//! itself (version 2, docs/formats/wittyinfo-2.md) is read, checked and written by `witty-format`; what the server
//! takes from it is in `witty_format::info`.

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use witty_format::Document;
use witty_format::fit::{self, Media, Medium, Outcome, Use};

/// The extension, dot included.
pub const EXT: &str = ".wittyinfo";
/// A song's file.
pub const EXT_AUDIO: &str = ".wittyaudio";

/// The largest file read.
pub const MAX_FILE: u64 = witty_format::limits::MAX_FILE;

/// What a `.wittyinfo` is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    /// One film or episode.
    Item,
    /// A whole show.
    Show,
    /// One season of a show.
    Season,
    /// A song's album.
    Album,
}

/// Whether the file for an item is a song's `.wittyaudio`.
pub fn ext_for(is_song: bool) -> &'static str {
    if is_song { EXT_AUDIO } else { EXT }
}

/// Where an item's `.wittyinfo` can be, the one to write first. `disc_folder`: a VIDEO_TS or BDMV folder, whose file
/// sits beside the folder name. None for a stream or a CD track (a path with "://").
pub fn item_paths(path: &str, is_song: bool, disc_folder: bool) -> Vec<PathBuf> {
    if path.is_empty() || path.contains("://") {
        return Vec::new();
    }
    let ext = ext_for(is_song);
    let p = Path::new(path);
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let full = format!("{path}{ext}");
    let stem = match name.rfind('.') {
        Some(i) if i > 0 => Some(&name[..i]),
        _ => None,
    };
    match stem {
        Some(stem) if !disc_folder => vec![p.with_file_name(format!("{stem}{ext}")), PathBuf::from(full)],
        _ => vec![PathBuf::from(full)],
    }
}

/// Where a show's or a season's `.wittyinfo` can be. `season`: None for the show. `season_dir`: the folder of the
/// season's episodes, if they have one of their own.
pub fn show_paths(show_path: &Path, season: Option<u32>, season_dir: Option<&Path>) -> Vec<PathBuf> {
    if show_path.as_os_str().is_empty() {
        return Vec::new();
    }
    let Some(n) = season else { return vec![show_path.join(format!("show{EXT}"))] };
    let mut out = vec![show_path.join(format!("season{n:02}{EXT}"))];
    if let Some(d) = season_dir
        && d != show_path
    {
        out.push(d.join(format!("season{EXT}")));
    }
    out
}

/// A song's album file sits in the song's folder.
pub fn album_path(song_path: &Path) -> PathBuf {
    song_path.with_file_name(format!("album{EXT_AUDIO}"))
}

/// Whether a path names a `.wittyinfo` or a `.wittyaudio`, the only files written here.
pub fn is_info_name(path: &str) -> bool {
    let low = path.to_ascii_lowercase();
    low.ends_with(EXT) || low.ends_with(EXT_AUDIO)
}

/// Whether the server writes `.wittyinfo` files beside the media: "saveWittyinfo" (default on), and never into a
/// read-only library. Off: only the server's kept copy is written.
pub fn may_write(save_wittyinfo: bool, library_read_only: bool) -> bool {
    save_wittyinfo && !library_read_only
}

/// Reads everything a reader gives, up to a limit, with one buffer when the size is known.
pub fn read_limited<R: Read>(r: R, size_hint: u64, limit: u64) -> std::io::Result<Vec<u8>> {
    let mut b = Vec::with_capacity(usize::try_from(size_hint.min(limit) + 1).unwrap_or(0));
    r.take(limit + 1).read_to_end(&mut b)?;
    Ok(b)
}

// ---------------------------------------------------------------- the file

/// Why a file can't be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a usable .wittyinfo: {0}")]
pub struct InfoError(pub String);

/// Every problem in one error: the first few, then how many more.
impl From<witty_format::Error> for InfoError {
    fn from(e: witty_format::Error) -> InfoError {
        let shown: Vec<String> = e.0.iter().take(5).map(ToString::to_string).collect();
        let more = e.0.len().saturating_sub(5);
        let tail = if more > 0 { format!("; and {more} more") } else { String::new() };
        InfoError(format!("{}{tail}", shown.join("; ")))
    }
}

/// Reads a `.wittyinfo` or `.wittyaudio`: a ZIP archive holding `manifest.json`, or a bare manifest. Only the
/// manifest is unpacked. A wrong entry is set aside (see the report); a file that can't be read at all is an error.
pub fn parse(data: &[u8]) -> Result<Document, InfoError> {
    if data.len() as u64 > MAX_FILE {
        return Err(InfoError(format!("the file is larger than {} MB", MAX_FILE >> 20)));
    }
    Ok(Document::open(Cursor::new(data))?.0)
}

/// What is wrong in a file, with where each thing is: what was set aside, or why it can't be read at all.
pub fn problems_of(data: &[u8]) -> Vec<witty_format::Problem> {
    if data.len() as u64 > MAX_FILE {
        return Vec::new();
    }
    match Document::open(Cursor::new(data)) {
        Ok((doc, _)) => doc.report.problems,
        Err(e) => e.0,
    }
}

/// The bytes of members of a `.wittyinfo` archive, in the order asked. Names the archive doesn't hold, or that can't be
/// unpacked, are left out. A bare manifest holds none.
pub fn members(data: &[u8], names: &[String]) -> Vec<(String, Vec<u8>)> {
    let Ok((_, Some(mut archive))) = Document::open(Cursor::new(data)) else { return Vec::new() };
    names.iter().filter_map(|n| Some((n.clone(), archive.read(n).ok()?))).collect()
}

// ---------------------------------------------------------------- how a file fits a video

/// The fingerprint of a media file ([`fit::HEADTAIL`]): two reads whatever its size.
pub fn fingerprint_file(path: &Path) -> std::io::Result<String> {
    Ok(fit::fingerprint(std::fs::File::open(path)?)?.0)
}

/// How a file made for one video fits another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// The fingerprint is the same: this very file.
    Exact,
    /// The length agrees: another copy of the same cut.
    SameCut,
    /// The file doesn't say, or the video's length isn't known.
    Unchecked,
    /// The length is wrong: made for another cut, not used.
    OtherCut,
    /// Made for another cut, used anyway because someone said so.
    Forced,
    /// A season or show file: no one video to compare with.
    Defaults,
}

impl Fit {
    /// The word for it.
    pub fn as_str(self) -> &'static str {
        match self {
            Fit::Exact => "exact",
            Fit::SameCut => "same-cut",
            Fit::Unchecked => "unchecked",
            Fit::OtherCut => "other-cut",
            Fit::Forced => "forced",
            Fit::Defaults => "defaults",
        }
    }
}

/// Whether a file made for one video fits another.
#[derive(Debug, Clone, PartialEq)]
pub struct Match {
    /// How it fits.
    pub result: Fit,
    /// The file's times can be used on this video.
    pub usable: bool,
    /// Said in words, for a person.
    pub message: String,
    /// The video's length less the one the file was made for.
    pub delta_sec: f64,
    /// Seconds of the video for each second of the file: not 1 after a change of frame rate.
    pub rate: f64,
    /// The cut of the file it is, by its id; none when no cut fits.
    pub cut: Option<String>,
}

/// Whether one of the file's cuts names a fingerprint, so that working out the video's is worth it.
pub fn has_fingerprint(doc: &Document) -> bool {
    doc.entries("/cuts")
        .iter()
        .filter_map(|(_, c)| c.get("fingerprints")?.as_array())
        .flatten()
        .any(|p| p.get("kind").and_then(serde_json::Value::as_str) == Some(fit::HEADTAIL))
}

/// Compares a file with the video (or song) it is about to be used on: `duration_sec` is its length (0 when not
/// known) and `fingerprint` its, if worked out. What the server loads lies beside the media or is kept for it.
pub fn match_media(doc: &Document, duration_sec: f64, fingerprint: Option<String>) -> Match {
    let media = Media {
        medium: if doc.is_audio() { Medium::Sound } else { Medium::Video },
        duration: duration_sec,
        fingerprint,
        beside: true,
        ids: Vec::new(),
    };
    let found = fit::fit(doc, &media);
    let made = found.made_for;
    let result = match found.outcome {
        Outcome::Exact => Fit::Exact,
        Outcome::SameId | Outcome::SameLength | Outcome::LengthOnly => Fit::SameCut,
        Outcome::Unchecked => Fit::Unchecked,
        Outcome::Defaults => Fit::Defaults,
        Outcome::OtherRate | Outcome::NotThis => Fit::OtherCut,
    };
    let delta = match (result, made) {
        (Fit::SameCut | Fit::OtherCut, Some(m)) if duration_sec > 0.0 => duration_sec - m,
        _ => 0.0,
    };
    let message = match (result, made) {
        (Fit::OtherCut, Some(m)) => format!(
            "Made for a {} cut; this video is {} long.",
            witty_format::time::clock(m.round()),
            witty_format::time::clock(duration_sec.round())
        ),
        (Fit::Unchecked, None) => "The file doesn't say which cut it was made for.".to_owned(),
        (Fit::Unchecked, Some(_)) => "The video's length isn't known yet, so the cut wasn't checked.".to_owned(),
        _ => String::new(),
    };
    Match {
        result,
        usable: found.usable == Use::Yes,
        message,
        delta_sec: (delta * 1000.0).round() / 1000.0,
        rate: found.rate,
        cut: found.cut,
    }
}

// ---------------------------------------------------------------- choosing the file or the kept copy

/// Where a loaded file came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The server's kept copy.
    Stored,
    /// A file beside the media.
    File,
}

/// A `.wittyinfo` as the server found it.
#[derive(Debug, Clone, Default)]
pub struct Loaded {
    /// What it says.
    pub info: Option<Document>,
    /// Where it came from.
    pub origin: Option<Origin>,
    /// The file beside the media, found or where it would go.
    pub path: Option<PathBuf>,
    /// The file beside the media can't be used, and why. A kept copy may still be.
    pub file_error: Option<InfoError>,
    /// There is a file beside the media (used or not).
    pub file_found: bool,
}

/// What looking at one place gave.
#[allow(clippy::large_enum_variant)] // one of these is made per look, and held briefly
pub enum Found {
    /// Nothing there.
    Nothing,
    /// A file, read or not.
    File(Result<Document, InfoError>),
}

/// Finds a target's `.wittyinfo`: the first place that has a file, then the kept copy over it when that reads.
pub fn load(paths: &[PathBuf], mut look: impl FnMut(&Path) -> Found, stored: Option<&[u8]>) -> Loaded {
    let mut out = Loaded { path: paths.first().cloned(), ..Loaded::default() };
    for p in paths {
        let Found::File(r) = look(p) else { continue };
        out.path = Some(p.clone());
        out.file_found = true;
        match r {
            Ok(info) => {
                out.info = Some(info);
                out.origin = Some(Origin::File);
            }
            Err(e) => out.file_error = Some(e),
        }
        break;
    }
    if let Some(body) = stored.filter(|b| !b.is_empty())
        && let Ok(info) = parse(body)
    {
        out.info = Some(info);
        out.origin = Some(Origin::Stored);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct OneByte<R>(R);
    impl<R: Read> Read for OneByte<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = buf.len().min(1);
            self.0.read(&mut buf[..n])
        }
    }

    #[test]
    fn read_limited_reads_everything_with_room_for_all_some_or_none() {
        let data = b"wittyinfo ".repeat(1000);
        for hint in [0u64, 1, 10, data.len() as u64, data.len() as u64 + 1, 3 * data.len() as u64] {
            assert_eq!(read_limited(&data[..], hint, 1 << 20).unwrap(), data, "hint {hint}");
            assert_eq!(read_limited(OneByte(&data[..]), hint, 1 << 20).unwrap(), data);
        }
        assert_eq!(read_limited(&data[..], 0, 10).unwrap().len(), 11);
        struct Fails;
        impl Read for Fails {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("the disk went away"))
            }
        }
        assert!(read_limited(Fails, 0, 10).is_err());
    }

    #[test]
    fn places() {
        assert_eq!(
            item_paths("/m/Film (2001).mkv", false, false),
            vec![PathBuf::from("/m/Film (2001).wittyinfo"), PathBuf::from("/m/Film (2001).mkv.wittyinfo")]
        );
        assert_eq!(item_paths("/m/song.flac", true, false)[0], PathBuf::from("/m/song.wittyaudio"));
        assert_eq!(item_paths("/m/VIDEO_TS", false, true), vec![PathBuf::from("/m/VIDEO_TS.wittyinfo")]);
        assert!(item_paths("http://x/stream", false, false).is_empty());
        assert_eq!(show_paths(Path::new("/s/Show"), None, None), vec![PathBuf::from("/s/Show/show.wittyinfo")]);
        assert_eq!(
            show_paths(Path::new("/s/Show"), Some(1), Some(Path::new("/s/Show/Season 1"))),
            vec![PathBuf::from("/s/Show/season01.wittyinfo"), PathBuf::from("/s/Show/Season 1/season.wittyinfo")]
        );
        assert_eq!(show_paths(Path::new("/s/Show"), Some(2), Some(Path::new("/s/Show"))).len(), 1);
        assert_eq!(album_path(Path::new("/m/a/s.flac")), PathBuf::from("/m/a/album.wittyaudio"));
        assert!(is_info_name("/x/a.WITTYINFO") && is_info_name("a.wittyaudio") && !is_info_name("a.nfo"));
        assert!(may_write(true, false) && !may_write(false, false) && !may_write(true, true));
    }

    #[test]
    fn a_manifest_reads_and_an_old_one_is_refused() {
        let doc =
            parse(br#"{"format":"wittyinfo","version":2,"segments":[{"type":"intro","start":1,"end":2}]}"#).unwrap();
        assert_eq!(witty_format::info::segments(&doc).len(), 1);
        let old = parse(br#"{"format":"wittyinfo","version":1}"#).unwrap_err();
        assert!(old.0.contains("older test version"), "{old}");
        assert!(parse(b"PK\x03\x04junk").is_err());
        // A wrong entry is set aside and said, the rest is used.
        let wrong = br#"{"format":"wittyinfo","version":2,"segments":[{"type":"intro","start":9,"end":3}]}"#;
        assert!(witty_format::info::segments(&parse(wrong).unwrap()).is_empty());
        assert_eq!(problems_of(wrong)[0].place, "/segments/0");
    }

    #[test]
    fn a_file_fits_its_own_cut() {
        let doc = parse(br#"{"format":"wittyinfo","version":2,"cuts":[{"id":"c","duration":3000}]}"#).unwrap();
        let same = match_media(&doc, 3001.0, None);
        assert_eq!((same.result, same.usable), (Fit::SameCut, true));
        let other = match_media(&doc, 3600.0, None);
        assert_eq!((other.result, other.usable, other.delta_sec), (Fit::OtherCut, false, 600.0));
        assert!(other.message.contains("50:00") && other.message.contains("1:00:00"), "{}", other.message);
        assert_eq!(match_media(&doc, 0.0, None).result, Fit::Unchecked);
    }

    #[test]
    fn the_kept_copy_wins_over_the_file() {
        let file = br#"{"format":"wittyinfo","version":2,"details":{"title":"From file"}}"#;
        let kept = br#"{"format":"wittyinfo","version":2,"details":{"title":"Kept"}}"#;
        let paths = vec![PathBuf::from("/m/a.wittyinfo"), PathBuf::from("/m/a.mkv.wittyinfo")];
        let look = |p: &Path| if p.ends_with("a.mkv.wittyinfo") { Found::File(parse(file)) } else { Found::Nothing };
        let l = load(&paths, look, None);
        assert_eq!((l.origin, l.path.as_deref()), (Some(Origin::File), Some(Path::new("/m/a.mkv.wittyinfo"))));
        let l = load(&paths, look, Some(kept));
        assert_eq!(l.origin, Some(Origin::Stored));
        assert_eq!(witty_format::info::details(&l.info.unwrap()).title.as_deref(), Some("Kept"));
        let broken = |_: &Path| Found::File(parse(b"{"));
        let l = load(&paths, broken, Some(b"not usable"));
        assert!(l.file_found && l.file_error.is_some() && l.info.is_none() && l.origin.is_none());
        let l = load(&paths, |_| Found::Nothing, None);
        assert_eq!((l.file_found, l.path), (false, Some(PathBuf::from("/m/a.wittyinfo"))));
    }
}
