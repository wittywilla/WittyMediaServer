// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Recognising video files with an unusual name or none, by their first bytes (LIB-020).
//!
//! Only used when the name says no kind, and within a budget per scan: a folder of unknown files must not cost much.
//! Reading is bounded by [`MAX_SNIFF`], and nothing here allocates by what a file says or looks past what was read.

use std::io::Read;
use std::path::Path;

/// The most of a file's start that is ever read to recognise it.
pub const MAX_SNIFF: usize = 64 << 10;

/// What a folder of unknown files can cost one scan.
pub const MAX_SNIFFS_PER_SCAN: usize = 2000;

/// Smaller than this is never media.
const MIN_SIZE: u64 = 512;

/// Names that say the file is unfinished, or plainly isn't media: not worth a read, and a half-downloaded film
/// shouldn't be listed. With the dot.
const NEVER_SNIFFED: &[&str] = &[
    ".part",
    ".partial",
    ".tmp",
    ".temp",
    ".crdownload",
    ".download",
    ".aria2",
    ".!qb",
    ".!ut",
    ".bak",
    ".nfo",
    ".wittyplay",
    ".wittyinfo",
    ".wittyaudio",
    ".txt",
    ".xml",
    ".json",
    ".log",
    ".db",
    ".ini",
    ".url",
    ".lnk",
    ".sfv",
    ".md5",
    ".sha1",
    ".sha256",
    ".torrent",
    ".exe",
    ".dll",
    ".so",
    ".dylib",
    ".msi",
    ".bat",
    ".cmd",
    ".sh",
    ".ps1",
    ".js",
    ".css",
    ".py",
    ".go",
    ".html",
    ".htm",
    ".pdf",
    ".doc",
    ".docx",
    ".xls",
    ".xlsx",
    ".ppt",
    ".pptx",
    ".zip",
    ".rar",
    ".7z",
    ".tar",
    ".gz",
    ".bz2",
    ".xz",
    ".apk",
    ".deb",
    ".rpm",
    ".dmg",
    ".jar",
    ".sqlite",
    ".m3u",
    ".m3u8",
    ".pls",
    ".xspf",
    ".asx",
    ".ffconcat",
    ".sdp",
    ".mpd",
];

/// How many files may still be read during one scan.
#[derive(Debug, Clone)]
pub struct Budget {
    left: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Budget::new(MAX_SNIFFS_PER_SCAN)
    }
}

impl Budget {
    /// A budget of this many reads.
    pub fn new(reads: usize) -> Budget {
        Budget { left: reads }
    }

    /// Reads left.
    pub fn left(&self) -> usize {
        self.left
    }

    /// Whether a file with this name and size is worth a read, and if so, spends one. Only a name that gives no kind
    /// (`name_has_known_kind` false, which the caller knows from its table of extensions), not one that says it's
    /// unfinished or plainly not media, not a hidden file, not a tiny one.
    pub fn allow(&mut self, name: &str, size: u64, name_has_known_kind: bool) -> bool {
        let ext = extension_with_dot(name);
        if (name_has_known_kind && !ext.is_empty())
            || NEVER_SNIFFED.contains(&ext.as_str())
            || name.starts_with('.')
            || size < MIN_SIZE
            || self.left == 0
        {
            return false;
        }
        self.left -= 1;
        true
    }

    /// Reads the start of a file and says whether it's a video, if the budget allows it. `None` when the budget said
    /// no; `Some(false)` for a file that isn't one or can't be read.
    pub fn sniff_file(&mut self, path: &Path, name: &str, size: u64, name_has_known_kind: bool) -> Option<bool> {
        self.allow(name, size, name_has_known_kind).then(|| sniff_video_file(path))
    }
}

fn extension_with_dot(name: &str) -> String {
    match name.rfind('.') {
        Some(i) if i > 0 => name[i..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// Whether the file at `path` starts like a video. Reads at most [`MAX_SNIFF`] bytes of a regular file.
pub fn sniff_video_file(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else { return false };
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return false;
    }
    let mut head = Vec::with_capacity(4096);
    if file.take(MAX_SNIFF as u64).read_to_end(&mut head).is_err() {
        return false;
    }
    sniff_video(&head)
}

/// Whether the first bytes of a file (give it up to [`MAX_SNIFF`]) are those of a video container or stream.
/// Sound, pictures, archives and programs are not.
pub fn sniff_video(b: &[u8]) -> bool {
    if b.len() < 4 {
        return false;
    }
    let has = |sig: &[u8]| b.starts_with(sig);
    let at = |off: usize, sig: &[u8]| b.len() >= off + sig.len() && &b[off..off + sig.len()] == sig;
    if has(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return true; // Matroska and WebM
    }
    if b.len() >= 12 && at(4, b"ftyp") {
        return ftyp_is_video(b);
    }
    if [&b"moov"[..], b"mdat", b"free", b"wide", b"skip", b"pnot"].iter().any(|s| at(4, s)) {
        return true; // QuickTime without a brand
    }
    if has(b"RIFF") && b.len() >= 12 {
        return matches!(&b[8..12], b"AVI " | b"AMV " | b"CDXA");
    }
    if has(b"OggS") {
        return ogg_is_video(b);
    }
    if has(&[0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C]) {
        // ASF: a video stream's type marks it Windows Media Video, else it's sound.
        const VIDEO_TYPE: [u8; 16] =
            [0xC0, 0xEF, 0x19, 0xBC, 0x4D, 0x5B, 0xCF, 0x11, 0xA8, 0xFD, 0x00, 0x80, 0x5F, 0x5C, 0x44, 0x2B];
        return b.windows(16).any(|w| w == VIDEO_TYPE);
    }
    if has(&[0xB7, 0xD8, 0x00, 0x20, 0x37, 0x49, 0xDA, 0x11, 0xA6, 0x4E, 0x00, 0x07, 0xE9, 0x5E, 0xAD, 0x8D]) {
        return true; // WTV
    }
    if has(b".RMF")
        || has(b"FLV\x01")
        || has(&[0x06, 0x0E, 0x2B, 0x34, 0x02, 0x05, 0x01, 0x01])
        || has(b"nut/multimedia container")
    {
        return true; // RealMedia, Flash video, MXF, NUT
    }
    if has(b"YUV4MPEG2") || has(&[0, 0, 0, 0, 1, 0xBC]) || has(b"DKIF") || has(b"BIKb") || has(b"BIKi") || has(b"KB2") {
        return true; // y4m, GXF, IVF, Bink
    }
    if has(b"SMK2") || has(b"SMK4") || has(b"NSVf") || has(b"NSVs") || has(&[0x1F, 0x07, 0x00]) {
        return true; // Smacker, NSV, DV
    }
    if has(&[0xF5, 0x46, 0x7A, 0xBD]) || has(b"THP\0") || has(b"CRID") || has(b"DHAV") || has(b"LEITCH") {
        return true; // TiVo, GameCube video, CRI video, Dahua recorders, LXF
    }
    if has(&[0x84, 0x10, 0xFF, 0xFF, 0xFF, 0xFF]) || at(4, &[0x11, 0xAF]) || at(4, &[0x12, 0xAF]) {
        return true; // RoQ, FLIC
    }
    if has(&[0, 0, 1, 0xBA]) || has(&[0, 0, 1, 0xB3]) {
        return true; // MPEG program stream, MPEG video
    }
    raw_h26x(b) || transport_stream(b)
}

/// QuickTime and MP4 are video unless the brand says sound or a still picture.
fn ftyp_is_video(b: &[u8]) -> bool {
    let size = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize;
    let end = size.max(12).min(b.len()).min(256);
    let mut brands: Vec<&[u8]> = vec![&b[8..12]];
    let mut i = 16;
    while i + 4 <= end {
        brands.push(&b[i..i + 4]);
        i += 4;
    }
    let major = brands[0];
    let any = |want: &[&[u8]]| brands.iter().any(|br| want.contains(br));
    // Pictures (HEIC, AVIF, camera raw) and sound (M4A, M4B, M4P, JPEG 2000).
    if major == b"crx " || major == b"avif" || major == b"avis" || major == b"jp2 " {
        return false;
    }
    if (major == b"mif1" && any(&[b"avif"])) || (major == b"msf1" && any(&[b"avis", b"avif"])) {
        return false;
    }
    if any(&[b"heic", b"heix", b"hevc", b"hevx", b"heim", b"heis", b"hevm", b"hevs", b"mif1", b"msf1"]) {
        return false;
    }
    !(major == b"M4A " || major == b"M4B " || major == b"M4P ")
}

fn ogg_is_video(b: &[u8]) -> bool {
    if b.len() < 28 {
        return false;
    }
    let first = 27 + b[26] as usize;
    if first >= b.len() {
        return false;
    }
    let pkt = &b[first..b.len().min(first + 16)];
    if pkt.starts_with(b"\x80theora")
        || pkt.starts_with(b"fishead")
        || pkt.starts_with(b"\x01video")
        || pkt.starts_with(b"OVP80")
    {
        return true;
    }
    if pkt.starts_with(b"OpusHead") || pkt.starts_with(b"Speex   ") {
        return false;
    }
    // Other streams may lead: look for a picture's header further in.
    b.windows(7).any(|w| w == b"\x80theora") || b.windows(5).any(|w| w == b"OVP80")
}

/// Parameter sets at the start of a raw H.264 or HEVC stream.
fn raw_h26x(b: &[u8]) -> bool {
    if b.len() < 6 {
        return false;
    }
    let nal = if b[..4] == [0, 0, 0, 1] {
        4
    } else if b[..3] == [0, 0, 1] {
        3
    } else {
        return false;
    };
    let h = b[nal];
    if (h & 0x1F == 7 || h & 0x1F == 9) && h & 0x80 == 0 {
        return true;
    }
    let t = (h >> 1) & 0x3F;
    h & 0x80 == 0 && (t == 32 || t == 35) && b[nal + 1] == 1
}

/// The sync byte at each packet's start, for packets of 188 bytes and for 192 (Blu-ray) and 204 (broadcast).
fn transport_stream(b: &[u8]) -> bool {
    [(0usize, 188usize), (4, 192), (0, 204)].iter().any(|&(first, size)| {
        let mut hits = 0;
        let mut off = first;
        while off < b.len() && hits < 5 {
            if b[off] != 0x47 {
                return false;
            }
            hits += 1;
            off += size;
        }
        hits >= 5
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn padded(start: &[u8]) -> Vec<u8> {
        let mut v = start.to_vec();
        v.resize(600, 0);
        v
    }

    #[test]
    fn video_starts_are_recognised() {
        assert!(sniff_video(&padded(&[0x1A, 0x45, 0xDF, 0xA3])));
        assert!(sniff_video(&padded(b"\0\0\0\x18ftypisom")));
        assert!(sniff_video(&padded(b"\0\0\0\x14ftypqt  ")));
        assert!(sniff_video(&padded(b"\0\0\0\x08moov")));
        assert!(sniff_video(&padded(b"RIFF\0\0\0\0AVI ")));
        assert!(sniff_video(&padded(b"FLV\x01")));
        assert!(sniff_video(&padded(&[0, 0, 1, 0xBA])));
        assert!(sniff_video(&padded(&[0, 0, 0, 1, 0x67, 0x42])));
        let mut ts = vec![0u8; 188 * 6];
        for i in 0..6 {
            ts[i * 188] = 0x47;
        }
        assert!(sniff_video(&ts));
    }

    #[test]
    fn sound_pictures_and_programs_are_not_video() {
        assert!(!sniff_video(&padded(b"\0\0\0\x18ftypM4A ")));
        assert!(!sniff_video(&padded(b"\0\0\0\x18ftypheic")));
        assert!(!sniff_video(&padded(b"\0\0\0\x18ftypavif")));
        assert!(!sniff_video(&padded(b"RIFF\0\0\0\0WAVE")));
        assert!(!sniff_video(&padded(b"fLaC\0\0\0")));
        assert!(!sniff_video(&padded(b"\x89PNG\r\n\x1a\n")));
        assert!(!sniff_video(&padded(b"\x7FELF")));
        assert!(!sniff_video(&padded(b"PK\x03\x04")));
        assert!(!sniff_video(b"abc"));
        assert!(!sniff_video(b""));
        // Opus in Ogg is sound; Theora is video.
        let mut ogg = padded(b"OggS");
        ogg[26] = 1;
        ogg[27] = 19;
        ogg[28..36].copy_from_slice(b"OpusHead");
        assert!(!sniff_video(&ogg));
        ogg[28..35].copy_from_slice(b"\x80theora");
        assert!(sniff_video(&ogg));
    }

    #[test]
    fn the_budget_limits_reads_and_skips_the_obvious() {
        let mut b = Budget::new(2);
        assert!(!b.allow("movie.mkv", 1 << 20, true), "the name already says");
        assert!(!b.allow("movie.part", 1 << 20, false), "unfinished");
        assert!(!b.allow(".hidden", 1 << 20, false));
        assert!(!b.allow("tiny", 100, false));
        assert_eq!(b.left(), 2);
        assert!(b.allow("movie", 1 << 20, false));
        assert!(b.allow("movie.weird", 1 << 20, false));
        assert!(!b.allow("another", 1 << 20, false), "the budget is spent");
        assert_eq!(b.left(), 0);
    }

    /// A huge file is recognised by reading next to nothing of it.
    #[test]
    fn a_file_is_read_only_at_its_start() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big");
        let f = std::fs::File::create(&p).unwrap();
        // Sparse on Unix, so reading it all would never end. Windows files are not sparse unless asked, so
        // there a smaller file still shows that only the start is read.
        let len: u64 = if cfg!(windows) { 64 << 20 } else { 1 << 40 };
        f.set_len(len).unwrap();
        {
            use std::io::Write;
            let mut f = &f;
            f.write_all(&[0x1A, 0x45, 0xDF, 0xA3]).unwrap();
        }
        assert!(sniff_video_file(&p));
        assert!(!sniff_video_file(dir.path()), "a folder isn't media");
        assert!(!sniff_video_file(&dir.path().join("missing")));
        let mut b = Budget::new(1);
        assert_eq!(b.sniff_file(&p, "big", 1 << 40, false), Some(true));
        assert_eq!(b.sniff_file(&p, "big", 1 << 40, false), None);
    }
}
