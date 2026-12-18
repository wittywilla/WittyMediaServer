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
//! This module has the places, the cache, the choice between the file and the kept copy, and a reader of the part of
//! the manifest the library uses (identity, skip segments, absent kinds, metadata). A `.wittyinfo` is a ZIP archive
//! holding `manifest.json`, or a bare manifest. Nothing in one is ever run, fetched or followed, and every part is
//! checked against limits before any of it is used.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use flate2::read::DeflateDecoder;
use serde::Deserialize;

/// The extension, dot included.
pub const EXT: &str = ".wittyinfo";
/// A song's file.
pub const EXT_AUDIO: &str = ".wittyaudio";

/// Limits on a file, checked before any of it is used.
pub const MAX_FILE: u64 = 64 << 20;
/// `manifest.json`, unpacked.
pub const MAX_MANIFEST: u64 = 1 << 20;
/// Members of the archive.
pub const MAX_MEMBERS: usize = 512;
/// Unpacked size over packed size, for anything over 1 MB.
pub const MAX_RATIO: u64 = 100;
/// Skip segments kept.
pub const MAX_SEGMENTS: usize = 1000;
/// What the cache keeps of pictures and subtitles.
pub const CACHE_BYTES: u64 = 16 << 20;
/// Files the cache keeps at most.
pub const CACHE_FILES: usize = 2000;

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

// ---------------------------------------------------------------- the manifest

/// Seconds as a file gives them: a number, or a clock string ("1:05", "1:02:03.5", "85.5").
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seconds(pub f64);

/// Reads 85.5, 1:05, 1:02:03 or 1:02:03.250.
pub fn parse_clock(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    let mut total = 0.0;
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() || p.contains(['+', '-', 'e', 'E']) {
            return None;
        }
        let v: f64 = p.parse().ok()?;
        if !v.is_finite() || v < 0.0 || (i > 0 && v >= 60.0) || (i < parts.len() - 1 && p.contains('.')) {
            return None;
        }
        total = total * 60.0 + v;
    }
    Some(total)
}

impl<'de> Deserialize<'de> for Seconds {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Seconds, D::Error> {
        use serde::de::Error;
        match serde_json::Value::deserialize(d)? {
            serde_json::Value::Number(n) => {
                n.as_f64().map(Seconds).ok_or_else(|| D::Error::custom("a time has to be a number of seconds"))
            }
            serde_json::Value::String(s) => parse_clock(&s)
                .map(Seconds)
                .ok_or_else(|| D::Error::custom(format!("{s:?} is not a time: use seconds or h:mm:ss"))),
            _ => Err(D::Error::custom("a time has to be a number of seconds")),
        }
    }
}

/// A stretch of the video to skip, or to know about.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Segment {
    /// intro, recap, credits, preview, postcredits, commercial or custom.
    #[serde(rename = "type")]
    pub kind: String,
    /// Start.
    pub start: Seconds,
    /// End; none runs to the end of the video.
    #[serde(default)]
    pub end: Option<Seconds>,
    /// A label.
    #[serde(default)]
    pub label: String,
    /// button, auto or mark; empty is the default for the type.
    #[serde(default)]
    pub action: String,
}

/// Which cut of the video a file was made for.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    /// Its length.
    pub duration_sec: Option<Seconds>,
    /// How far the length may differ and still be the same cut.
    pub tolerance_sec: Option<f64>,
    /// The file's name when it was made.
    #[serde(default)]
    pub file_name: String,
    /// The file's size.
    #[serde(default)]
    pub file_size: i64,
    /// The edition.
    #[serde(default)]
    pub edition: String,
}

/// What a person replaced about a title.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Metadata {
    /// Title.
    pub title: String,
    /// Sort title.
    pub sort_title: String,
    /// Year.
    pub year: Option<i32>,
    /// Overview.
    pub overview: String,
    /// Tagline.
    pub tagline: String,
    /// Genres.
    pub genres: Vec<String>,
    /// Content rating.
    pub content_rating: String,
    /// Studios.
    pub studios: Vec<String>,
}

/// The part of a `.wittyinfo` manifest the library reads.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Info {
    /// "wittyinfo".
    pub format: String,
    /// The version of the format; a higher one is read for what is known.
    pub version: u32,
    /// item, season or show.
    pub scope: String,
    /// The season a season file is for.
    pub season: Option<i64>,
    /// Which cut it was made for.
    pub identity: Option<Identity>,
    /// Skip segments.
    pub segments: Vec<Segment>,
    /// Segment types this video has none of.
    pub absent: Vec<String>,
    /// What it says about the title.
    pub metadata: Option<Metadata>,
    /// The pictures it holds for each role: the names of members of the archive, the first shown.
    #[serde(deserialize_with = "artwork_roles")]
    pub artwork: std::collections::BTreeMap<String, Vec<String>>,
    /// The bytes held by its other members, for the cache.
    #[serde(skip)]
    pub member_bytes: u64,
}

/// A role holds one picture's name or a list of them (at most 32, each once).
fn artwork_roles<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<std::collections::BTreeMap<String, Vec<String>>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum One {
        One(String),
        Many(Vec<String>),
    }
    let raw = std::collections::BTreeMap::<String, One>::deserialize(d)?;
    Ok(raw
        .into_iter()
        .map(|(role, v)| {
            let mut names = match v {
                One::One(n) => vec![n],
                One::Many(l) => l,
            };
            let mut seen = std::collections::BTreeSet::new();
            names.retain(|n| !n.is_empty() && seen.insert(n.clone()));
            names.truncate(32);
            (role, names)
        })
        .collect())
}

/// The bytes of members of a `.wittyinfo` archive, in the order asked, at most 20 MB each. Names the archive doesn't
/// hold, or that can't be unpacked, are left out. A bare manifest holds none.
pub fn members(data: &[u8], names: &[String]) -> Vec<(String, Vec<u8>)> {
    const MAX_MEMBER: u64 = 20 << 20;
    let mut out = Vec::new();
    if !data.starts_with(b"PK\x03\x04") || names.is_empty() {
        return out;
    }
    let tail_from = data.len().saturating_sub(22 + 65_535);
    let Some(eocd) = (tail_from..data.len().saturating_sub(21)).rev().find(|&i| data[i..].starts_with(b"PK\x05\x06"))
    else {
        return out;
    };
    let (Some(count), Some(start)) = (le16(data, eocd + 10), le32(data, eocd + 16)) else { return out };
    let Ok(mut at) = usize::try_from(start) else { return out };
    for _ in 0..count.min(MAX_MEMBERS) {
        let Some(h) = data.get(at..at + 46).filter(|h| h.starts_with(b"PK\x01\x02")) else { break };
        let method = le16(h, 10).unwrap_or(99);
        let packed = le32(h, 20).unwrap_or(0);
        let unpacked = le32(h, 24).unwrap_or(0);
        let (nlen, xlen, clen) = (le16(h, 28).unwrap_or(0), le16(h, 30).unwrap_or(0), le16(h, 32).unwrap_or(0));
        let local = usize::try_from(le32(h, 42).unwrap_or(0)).unwrap_or(usize::MAX);
        let Some(name) = data.get(at + 46..at + 46 + nlen) else { break };
        let name = String::from_utf8_lossy(name).into_owned();
        at += 46 + nlen + xlen + clen;
        if !names.contains(&name) || unpacked > MAX_MEMBER {
            continue;
        }
        let Some(lh) = data.get(local..local.saturating_add(30)).filter(|h| h.starts_with(b"PK\x03\x04")) else {
            continue;
        };
        let begin = local + 30 + le16(lh, 26).unwrap_or(0) + le16(lh, 28).unwrap_or(0);
        let Some(raw) = data.get(begin..begin.saturating_add(usize::try_from(packed).unwrap_or(usize::MAX))) else {
            continue;
        };
        let mut bytes = Vec::new();
        let ok = match method {
            0 => {
                bytes.extend_from_slice(raw);
                true
            }
            8 => DeflateDecoder::new(raw).take(MAX_MEMBER + 1).read_to_end(&mut bytes).is_ok(),
            _ => false,
        };
        if ok && bytes.len() as u64 <= MAX_MEMBER {
            out.push((name, bytes));
        }
    }
    // In the order the file lists its pictures.
    out.sort_by_key(|(n, _)| names.iter().position(|x| x == n));
    out
}

/// The newest version of the format this reader knows.
pub const VERSION: u32 = 1;

impl Info {
    /// Whether the file follows a later version of the format than this knows.
    pub fn newer(&self) -> bool {
        self.version > VERSION
    }
}

/// Why a file can't be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a usable .wittyinfo: {0}")]
pub struct InfoError(pub String);

fn bad(s: impl Into<String>) -> InfoError {
    InfoError(s.into())
}

fn le16(b: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?)))
}
fn le32(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?)))
}

/// The manifest's bytes out of a ZIP archive, within the limits.
fn zip_manifest(data: &[u8]) -> Result<(Vec<u8>, u64), InfoError> {
    let tail_from = data.len().saturating_sub(22 + 65_535);
    let eocd = (tail_from..data.len().saturating_sub(21))
        .rev()
        .find(|&i| data[i..].starts_with(b"PK\x05\x06"))
        .ok_or_else(|| bad("the archive has no directory"))?;
    let count = le16(data, eocd + 10).ok_or_else(|| bad("the archive is cut short"))?;
    let mut at = usize::try_from(le32(data, eocd + 16).ok_or_else(|| bad("the archive is cut short"))?)
        .map_err(|_| bad("the archive is too large"))?;
    if count > MAX_MEMBERS {
        return Err(bad(format!("more than {MAX_MEMBERS} members")));
    }
    let mut manifest = None;
    let mut unpacked_total = 0u64;
    for _ in 0..count {
        let h = data
            .get(at..at + 46)
            .filter(|h| h.starts_with(b"PK\x01\x02"))
            .ok_or_else(|| bad("the archive's directory is damaged"))?;
        let method = le16(h, 10).unwrap_or(99);
        let packed = le32(h, 20).unwrap_or(0);
        let unpacked = le32(h, 24).unwrap_or(0);
        let (nlen, xlen, clen) = (le16(h, 28).unwrap_or(0), le16(h, 30).unwrap_or(0), le16(h, 32).unwrap_or(0));
        let local = usize::try_from(le32(h, 42).unwrap_or(0)).unwrap_or(usize::MAX);
        let name = String::from_utf8_lossy(
            data.get(at + 46..at + 46 + nlen).ok_or_else(|| bad("the archive's directory is damaged"))?,
        )
        .into_owned();
        at += 46 + nlen + xlen + clen;
        if name.starts_with('/') || name.contains("..") || name.contains('\\') {
            return Err(bad(format!("a member's name leaves the archive: {name}")));
        }
        unpacked_total += unpacked;
        if unpacked_total > 128 << 20 {
            return Err(bad("it unpacks to more than 128 MB"));
        }
        if unpacked > 1 << 20 && unpacked > packed.max(1) * MAX_RATIO {
            return Err(bad(format!("{name} unpacks far larger than it is packed")));
        }
        if name != "manifest.json" {
            continue;
        }
        if unpacked > MAX_MANIFEST {
            return Err(bad(format!("the manifest is larger than {} KB", MAX_MANIFEST >> 10)));
        }
        let lh = data
            .get(local..local + 30)
            .filter(|h| h.starts_with(b"PK\x03\x04"))
            .ok_or_else(|| bad("the manifest's place is damaged"))?;
        let start = local + 30 + le16(lh, 26).unwrap_or(0) + le16(lh, 28).unwrap_or(0);
        let raw = data
            .get(start..start + usize::try_from(packed).unwrap_or(usize::MAX))
            .ok_or_else(|| bad("the manifest is cut short"))?;
        let mut out = Vec::new();
        match method {
            0 => out.extend_from_slice(raw),
            8 => {
                DeflateDecoder::new(raw)
                    .take(MAX_MANIFEST + 1)
                    .read_to_end(&mut out)
                    .map_err(|e| bad(format!("the manifest can't be unpacked: {e}")))?;
            }
            m => return Err(bad(format!("the manifest is packed in a way this doesn't read ({m})"))),
        }
        if out.len() as u64 > MAX_MANIFEST {
            return Err(bad(format!("the manifest is larger than {} KB", MAX_MANIFEST >> 10)));
        }
        manifest = Some(out);
    }
    let m = manifest.ok_or_else(|| bad("the archive has no manifest.json"))?;
    let len = m.len() as u64;
    Ok((m, unpacked_total.saturating_sub(len)))
}

/// Reads a `.wittyinfo`: a ZIP archive holding `manifest.json`, or a bare manifest.
pub fn parse(data: &[u8]) -> Result<Info, InfoError> {
    if data.len() as u64 > MAX_FILE {
        return Err(bad(format!("the file is larger than {} MB", MAX_FILE >> 20)));
    }
    let (manifest, members) = if data.starts_with(b"PK\x03\x04") {
        zip_manifest(data)?
    } else {
        if data.len() as u64 > MAX_MANIFEST {
            return Err(bad(format!("the manifest is larger than {} KB", MAX_MANIFEST >> 10)));
        }
        (data.to_vec(), 0)
    };
    let manifest = manifest.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&manifest);
    let mut info: Info = serde_json::from_slice(manifest).map_err(|e| bad(format!("line {}: {}", e.line(), e)))?;
    if info.format != "wittyinfo" {
        return Err(bad("its format is not \"wittyinfo\""));
    }
    info.segments.truncate(MAX_SEGMENTS);
    for s in &info.segments {
        let end_ok = s.end.is_none_or(|e| e.0 > s.start.0);
        if !s.start.0.is_finite() || s.start.0 < 0.0 || s.start.0 > 7.0 * 86400.0 || !end_ok {
            return Err(bad(format!("a {} segment has times that don't make sense", s.kind)));
        }
    }
    info.member_bytes = members;
    Ok(info)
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
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Loaded {
    /// What it says.
    pub info: Option<Info>,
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
    File(Result<Info, InfoError>),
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

// ---------------------------------------------------------------- the cache

/// What the cache keeps of one file: what it read as, until it changes on disk.
#[derive(Debug, Clone)]
pub struct CacheEntry {
    /// Modified time as seconds and nanoseconds.
    pub modified: (i64, u32),
    /// Size on disk.
    pub size: u64,
    /// What it read as.
    pub info: Result<Info, InfoError>,
}

/// Keeps what each file read as, until it changes on disk: a player asks for the markers often, and an archive with
/// pictures is worth reading once. It holds at most [`CACHE_BYTES`] of pictures and subtitles: a scan reads every
/// archive in a library, and kept whole they were tens of MB on a small library, held until the server stopped.
#[derive(Debug, Default)]
pub struct InfoCache {
    entries: HashMap<PathBuf, CacheEntry>,
    bytes: u64,
}

fn weight(e: &CacheEntry) -> u64 {
    e.info.as_ref().map_or(0, |i| i.member_bytes)
}

impl InfoCache {
    /// What the file read as last time, if it hasn't changed.
    pub fn get(&self, path: &Path, modified: (i64, u32), size: u64) -> Option<&Result<Info, InfoError>> {
        self.entries.get(path).filter(|e| e.modified == modified && e.size == size).map(|e| &e.info)
    }

    /// Keeps what a file read as. Past [`CACHE_FILES`] files or [`CACHE_BYTES`] it starts again, and an archive larger
    /// than that alone is read again each time.
    pub fn keep(&mut self, path: &Path, e: CacheEntry) {
        self.forget(path);
        let w = weight(&e);
        if w > CACHE_BYTES {
            return;
        }
        if self.entries.len() > CACHE_FILES || self.bytes + w > CACHE_BYTES {
            self.entries.clear();
            self.bytes = 0;
        }
        self.entries.insert(path.to_path_buf(), e);
        self.bytes += w;
    }

    /// Drops what a file read as, after it was written.
    pub fn forget(&mut self, path: &Path) {
        if let Some(old) = self.entries.remove(path) {
            self.bytes -= weight(&old);
        }
    }

    /// How many files and how many bytes of pictures and subtitles are held.
    pub fn held(&self) -> (usize, u64) {
        (self.entries.len(), self.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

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
    fn a_bare_manifest_reads() {
        let m = br#"{"format":"wittyinfo","version":1,"scope":"item","identity":{"durationSec":"1:00:00","toleranceSec":2},
            "segments":[{"type":"intro","start":"0:30","end":90.5},{"type":"credits","start":3300}],"absent":["recap"],"metadata":{"title":"X","year":2001}}"#;
        let i = parse(m).unwrap();
        assert_eq!(i.segments.len(), 2);
        assert_eq!(i.segments[0].start, Seconds(30.0));
        assert_eq!(i.segments[1].end, None);
        assert_eq!(i.identity.unwrap().duration_sec, Some(Seconds(3600.0)));
        assert_eq!(i.metadata.unwrap().year, Some(2001));
        assert!(parse(b"{\"format\":\"other\"}").is_err());
        assert!(parse(br#"{"format":"wittyinfo","segments":[{"type":"intro","start":10,"end":5}]}"#).is_err());
        assert!(parse(br#"{"format":"wittyinfo","segments":[{"type":"intro","start":"x"}]}"#).is_err());
        assert!(parse(br#"{"format":"wittyinfo","version":9}"#).unwrap().newer());
    }

    fn zip_of(manifest: &[u8], deflate: bool) -> Vec<u8> {
        let (method, body) = if deflate {
            let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(manifest).unwrap();
            (8u16, e.finish().unwrap())
        } else {
            (0u16, manifest.to_vec())
        };
        let name = b"manifest.json";
        let mut z = Vec::new();
        z.extend_from_slice(b"PK\x03\x04");
        z.extend_from_slice(&[20, 0, 0, 0]);
        z.extend_from_slice(&method.to_le_bytes());
        z.extend_from_slice(&[0; 4]);
        z.extend_from_slice(&[0; 4]); // crc not checked here
        z.extend_from_slice(&(body.len() as u32).to_le_bytes());
        z.extend_from_slice(&(manifest.len() as u32).to_le_bytes());
        z.extend_from_slice(&(name.len() as u16).to_le_bytes());
        z.extend_from_slice(&[0, 0]);
        z.extend_from_slice(name);
        z.extend_from_slice(&body);
        let cd = z.len();
        z.extend_from_slice(b"PK\x01\x02");
        z.extend_from_slice(&[20, 0, 20, 0, 0, 0]);
        z.extend_from_slice(&method.to_le_bytes());
        z.extend_from_slice(&[0; 4]);
        z.extend_from_slice(&[0; 4]);
        z.extend_from_slice(&(body.len() as u32).to_le_bytes());
        z.extend_from_slice(&(manifest.len() as u32).to_le_bytes());
        z.extend_from_slice(&(name.len() as u16).to_le_bytes());
        z.extend_from_slice(&[0; 12]);
        z.extend_from_slice(&0u32.to_le_bytes());
        z.extend_from_slice(name);
        let cd_len = z.len() - cd;
        z.extend_from_slice(b"PK\x05\x06");
        z.extend_from_slice(&[0; 4]);
        z.extend_from_slice(&1u16.to_le_bytes());
        z.extend_from_slice(&1u16.to_le_bytes());
        z.extend_from_slice(&(cd_len as u32).to_le_bytes());
        z.extend_from_slice(&(cd as u32).to_le_bytes());
        z.extend_from_slice(&[0, 0]);
        z
    }

    #[test]
    fn an_archive_reads_and_its_limits_hold() {
        let m = br#"{"format":"wittyinfo","version":1,"segments":[{"type":"intro","start":1,"end":2}]}"#;
        for deflate in [false, true] {
            assert_eq!(parse(&zip_of(m, deflate)).unwrap().segments.len(), 1, "deflate {deflate}");
        }
        assert!(parse(&zip_of(b"not json", true)).is_err());
        assert!(parse(b"PK\x03\x04junk").is_err());
        let huge = vec![b' '; (MAX_MANIFEST + 10) as usize];
        assert!(parse(&huge).unwrap_err().0.contains("manifest"));
    }

    #[test]
    fn the_kept_copy_wins_over_the_file() {
        let file = br#"{"format":"wittyinfo","metadata":{"title":"From file"}}"#;
        let kept = br#"{"format":"wittyinfo","metadata":{"title":"Kept"}}"#;
        let paths = vec![PathBuf::from("/m/a.wittyinfo"), PathBuf::from("/m/a.mkv.wittyinfo")];
        let look = |p: &Path| if p.ends_with("a.mkv.wittyinfo") { Found::File(parse(file)) } else { Found::Nothing };
        let l = load(&paths, look, None);
        assert_eq!((l.origin, l.path.as_deref()), (Some(Origin::File), Some(Path::new("/m/a.mkv.wittyinfo"))));
        let l = load(&paths, look, Some(kept));
        assert_eq!(l.origin, Some(Origin::Stored));
        assert_eq!(l.info.unwrap().metadata.unwrap().title, "Kept");
        let broken = |_: &Path| Found::File(parse(b"{"));
        let l = load(&paths, broken, Some(b"not usable"));
        assert!(l.file_found && l.file_error.is_some() && l.info.is_none() && l.origin.is_none());
        let l = load(&paths, |_| Found::Nothing, None);
        assert_eq!((l.file_found, l.path), (false, Some(PathBuf::from("/m/a.wittyinfo"))));
    }

    fn info_with(bytes: u64) -> CacheEntry {
        CacheEntry { modified: (1, 0), size: 1, info: Ok(Info { member_bytes: bytes, ..Info::default() }) }
    }

    #[test]
    fn the_cache_keeps_to_its_bytes() {
        let mut c = InfoCache::default();
        let six = 6 << 20;
        c.keep(Path::new("a"), info_with(six));
        c.keep(Path::new("b"), info_with(six));
        assert_eq!(c.held(), (2, 2 * six));
        // A third would pass the limit: the cache starts again with it.
        c.keep(Path::new("c"), info_with(six));
        assert_eq!(c.held(), (1, six));
        // The same file read again replaces itself, not counted twice.
        c.keep(Path::new("c"), info_with(1 << 20));
        assert_eq!(c.held(), (1, 1 << 20));
        // One larger than the whole limit isn't kept, and doesn't push the others out.
        c.keep(Path::new("huge"), info_with(CACHE_BYTES + 1));
        assert_eq!(c.held().0, 1);
        assert!(c.get(Path::new("c"), (1, 0), 1).is_some());
        assert!(c.get(Path::new("c"), (2, 0), 1).is_none());
        c.forget(Path::new("c"));
        assert_eq!(c.held(), (0, 0));
        c.keep(Path::new("plain"), info_with(0));
        assert_eq!(c.held(), (1, 0));
    }
}
