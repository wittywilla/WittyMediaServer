// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Telling what a disc image or a loose video from a disc is (LIB-021 to LIB-023). The scan only needs to know what
//! kind of disc it is: reading a disc's menus and titles belongs to the disc players.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// What a disc is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscKind {
    /// A DVD.
    Dvd,
    /// A Blu-ray.
    Bluray,
    /// An audio CD.
    Cd,
}

impl DiscKind {
    /// The word kept in the item.
    pub fn word(self) -> &'static str {
        match self {
            DiscKind::Dvd => "dvd",
            DiscKind::Bluray => "bluray",
            DiscKind::Cd => "cd",
        }
    }
}

const SECTOR: u64 = 2048;
const RAW_SECTOR: u64 = 2352;
/// How much of an image is read to find its folders.
const LOOK: u64 = 8 << 20;

fn has(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))
}

fn utf16(s: &str) -> Vec<u8> {
    s.bytes().flat_map(|b| [0, b]).collect()
}

/// What an image holds: a DVD or Blu-ray when it has their folders, an audio CD when it is raw sectors with no file
/// system, and nothing for anything else (the scan refuses it, LIB-022).
pub fn image_kind(path: &Path, size: u64) -> Option<DiscKind> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut head = Vec::new();
    f.by_ref().take(LOOK + 40 * SECTOR).read_to_end(&mut head).ok()?;
    let iso = head.len() > 0x8006 && &head[0x8001..0x8006] == b"CD001";
    if iso || has(&head, b"BEA01") {
        let video = |n: &str| has(&head, n.as_bytes()) || has(&head, &utf16(n));
        if video("VIDEO_TS") {
            return Some(DiscKind::Dvd);
        }
        if video("BDMV") {
            return Some(DiscKind::Bluray);
        }
        return None;
    }
    // No file system, whole sectors: the sound of a CD (LIB-022).
    if size > 0 && size.is_multiple_of(RAW_SECTOR) && !head.is_empty() && head.iter().any(|b| *b != 0) {
        return Some(DiscKind::Cd);
    }
    let _ = f.seek(SeekFrom::Start(0));
    None
}

/// Whether a loose video came off a disc, and which: from its extension, then its name and its folder's, then the
/// shape MakeMKV gives its files (LIB-023).
pub fn disc_source_of(path: &Path, video_codec: &str, height: u32) -> Option<&'static str> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit_once('.').map_or("", |(_, e)| e);
    match ext {
        "vob" | "evo" | "vro" => return Some("dvd"),
        "m2ts" | "mts" | "m2t" => return Some("bluray"),
        _ => {}
    }
    let stem = lower.rsplit_once('.').map_or(lower.as_str(), |(s, _)| s).to_owned();
    let folder = path.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().to_ascii_lowercase());
    for n in std::iter::once(stem).chain(folder) {
        let words: Vec<&str> = n.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let at = |i: usize| words.get(i).copied().unwrap_or("");
        let mut hd_dvd = false;
        let mut bluray = false;
        let mut dvd = false;
        for (i, w) in words.iter().enumerate() {
            match *w {
                "hddvd" => hd_dvd = true,
                "hd" if at(i + 1) == "dvd" => hd_dvd = true,
                "bluray" | "bdrip" | "brrip" | "bdremux" | "bd25" | "bd50" | "bd66" | "bd100" | "bdmv" => bluray = true,
                "blu" if at(i + 1) == "ray" => bluray = true,
                "bd" | "br" if matches!(at(i + 1), "rip" | "remux") => bluray = true,
                "dvd" | "dvdrip" | "dvdremux" | "dvd5" | "dvd9" | "dvdr" => dvd = true,
                _ => {}
            }
        }
        if hd_dvd {
            return None;
        }
        if bluray {
            return Some("bluray");
        }
        if dvd {
            return Some("dvd");
        }
    }
    // MakeMKV's "title_t00.mkv".
    let digits = lower.strip_suffix(".mkv").and_then(|s| s.rsplit_once("_t")).map(|(_, d)| d);
    if digits.is_some_and(|d| d.len() == 2 && d.bytes().all(|b| b.is_ascii_digit())) {
        return Some(if video_codec == "mpeg2video" && height > 0 && height <= 576 { "dvd" } else { "bluray" });
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn videos_copied_from_a_disc() {
        let p = Path::new;
        assert_eq!(disc_source_of(p("/m/Film/VTS_01_1.VOB"), "", 0), Some("dvd"));
        assert_eq!(disc_source_of(p("/m/Film/00001.m2ts"), "", 0), Some("bluray"));
        assert_eq!(disc_source_of(p("/m/Film (2004) BluRay.mkv"), "", 0), Some("bluray"));
        assert_eq!(disc_source_of(p("/m/Film (2004) Blu-Ray Remux.mkv"), "", 0), Some("bluray"));
        assert_eq!(disc_source_of(p("/m/Film (2004) DVD-Rip.avi"), "", 0), Some("dvd"));
        assert_eq!(disc_source_of(p("/m/Film DVDRip/film.mkv"), "", 0), Some("dvd"));
        assert_eq!(disc_source_of(p("/m/Film (2004) HD DVD.mkv"), "", 0), None);
        assert_eq!(disc_source_of(p("/m/Film (2004).mkv"), "", 0), None);
        assert_eq!(disc_source_of(p("/m/Film_t01.mkv"), "mpeg2video", 480), Some("dvd"));
        assert_eq!(disc_source_of(p("/m/Film_t01.mkv"), "h264", 1080), Some("bluray"));
    }

    #[test]
    fn images_are_told_by_what_they_hold() {
        let dir = tempfile::tempdir().unwrap();
        let mut iso = vec![0u8; 0x8000];
        iso.extend_from_slice(b"\x01CD001\x01");
        iso.extend_from_slice(&[0; 3000]);
        iso.extend_from_slice(b"VIDEO_TS");
        let dvd = dir.path().join("a.iso");
        std::fs::write(&dvd, &iso).unwrap();
        assert_eq!(image_kind(&dvd, iso.len() as u64), Some(DiscKind::Dvd));
        let bd = dir.path().join("b.iso");
        let mut b = vec![0u8; 0x8000];
        b.extend_from_slice(b"\x01CD001\x01");
        b.extend_from_slice(&[0; 3000]);
        b.extend_from_slice(&utf16("BDMV"));
        std::fs::write(&bd, &b).unwrap();
        assert_eq!(image_kind(&bd, b.len() as u64), Some(DiscKind::Bluray));
        let data = dir.path().join("c.iso");
        let mut d = vec![0u8; 0x8000];
        d.extend_from_slice(b"\x01CD001\x01");
        d.extend_from_slice(&[0; 9000]);
        std::fs::write(&data, &d).unwrap();
        assert_eq!(image_kind(&data, d.len() as u64), None, "an image that is not a disc is refused");
        let cd = dir.path().join("d.img");
        let raw: Vec<u8> = (0..RAW_SECTOR * 4).map(|i| (i % 251) as u8 + 1).collect();
        std::fs::write(&cd, &raw).unwrap();
        assert_eq!(image_kind(&cd, raw.len() as u64), Some(DiscKind::Cd));
    }
}
