// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! An album's cover picture: a picture in the album's folder, found by its usual name or, failing that, by the way
//! release groups name them; else the picture embedded in a song (see [`super::native::embedded_picture`]).

use std::path::{Path, PathBuf};

/// A file in a listing: its name and size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoverCandidate {
    /// File name.
    pub name: String,
    /// Size in bytes.
    pub size: u64,
}

fn ext_lower(name: &str) -> String {
    name.rfind('.').map(|i| name[i + 1..].to_lowercase()).unwrap_or_default()
}

/// A usual cover name: cover, folder, front, album, albumart*, poster, artwork, in a picture type.
pub fn is_usual_cover_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    let Some(dot) = lower.rfind('.') else { return false };
    let (stem, ext) = (&lower[..dot], &lower[dot + 1..]);
    matches!(ext, "jpg" | "jpeg" | "jfif" | "png" | "webp" | "gif" | "avif" | "bmp" | "tbn")
        && (matches!(stem, "cover" | "folder" | "front" | "album" | "poster" | "artwork")
            || stem.starts_with("albumart"))
}

fn words(stem: &str) -> Vec<String> {
    stem.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// A release group's name for the front picture: a leading run of zeros that sorts it first ("000-artist-album.jpg"),
/// or "cover" or "front" in a longer name ("Album (Front).jpg"). Never a picture of the back, the disc or the booklet.
pub fn is_loose_cover_name(name: &str) -> bool {
    if name.starts_with("._") || !matches!(ext_lower(name).as_str(), "jpg" | "jpeg" | "jfif" | "png" | "webp") {
        return false;
    }
    let stem = &name[..name.rfind('.').unwrap_or(name.len())];
    let spaced: String =
        stem.chars().map(|c| if matches!(c, '_' | '.' | '-' | '(' | ')' | '[' | ']') { ' ' } else { c }).collect();
    let ws = words(&spaced);
    let zeros = spaced.trim_start_matches('0');
    let leading_zeros = spaced.len() > zeros.len() && zeros.starts_with(' ');
    let wanted = leading_zeros || ws.iter().any(|w| w == "cover" || w == "front");
    let unwanted = ws.iter().any(|w| {
        let digits_after = |p: &str| w.strip_prefix(p).is_some_and(|r| r.bytes().all(|c| c.is_ascii_digit()));
        matches!(
            w.as_str(),
            "back" | "rear" | "inlay" | "inside" | "inner" | "tray" | "booklet" | "label" | "matrix" | "obi" | "spine"
        ) || digits_after("cd")
            || digits_after("disc")
            || digits_after("disk")
    });
    wanted && !unwanted
}

/// Whether picture bytes are whole: a JPEG that ends with its end marker, a PNG that ends with its end chunk, a GIF
/// with its trailer, a WebP whose size agrees. Other types are taken as they are. A release's picture is taken only
/// when whole: some are cut short (a broken download), and the art inside the songs is better than half a picture.
pub fn picture_is_whole(b: &[u8]) -> bool {
    if b.starts_with(&[0xFF, 0xD8]) {
        let end = b.iter().rposition(|&c| c != 0).map_or(0, |i| i + 1);
        return end >= 4 && b[end - 2..end] == [0xFF, 0xD9];
    }
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return b.len() >= 12 && b[b.len() - 8..b.len() - 4] == *b"IEND";
    }
    if b.starts_with(b"GIF8") {
        return b.last() == Some(&0x3B);
    }
    if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        let size = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
        return b.len() >= size + 8;
    }
    true
}

/// Picks the cover from a folder's files: the largest picture with a usual name (some players leave a 200 px
/// Folder.jpg beside a bigger AlbumArt_..._Large.jpg), else the largest release-named picture that `is_whole` accepts.
/// Folders are not passed in.
pub fn pick_cover(files: &[CoverCandidate], is_whole: impl Fn(&str) -> bool) -> Option<String> {
    let mut best: Option<&CoverCandidate> = None;
    let mut loose: Vec<&CoverCandidate> = Vec::new();
    for f in files {
        if is_usual_cover_name(&f.name) {
            if best.is_none_or(|b| f.size > b.size) {
                best = Some(f);
            }
        } else if is_loose_cover_name(&f.name) {
            loose.push(f);
        }
    }
    if let Some(b) = best {
        return Some(b.name.clone());
    }
    loose.sort_by_key(|f| std::cmp::Reverse(f.size));
    loose.into_iter().find(|f| is_whole(&f.name)).map(|f| f.name.clone())
}

/// The cover of an album folder on disk, or None. Pictures are read only to check a release's picture is whole.
pub fn album_cover(dir: &Path) -> Option<PathBuf> {
    let files: Vec<CoverCandidate> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let m = std::fs::symlink_metadata(e.path()).ok()?;
            m.is_file().then(|| CoverCandidate { name: e.file_name().to_string_lossy().into_owned(), size: m.len() })
        })
        .collect();
    let name = pick_cover(&files, |n| {
        let Ok(f) = std::fs::File::open(dir.join(n)) else { return false };
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(f, 64 << 20), &mut data).is_ok() && picture_is_whole(&data)
    })?;
    Some(dir.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(n: usize, cut: bool) -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8, 0xFF, 0xE0];
        v.extend(vec![7u8; n]);
        if !cut {
            v.extend([0xFF, 0xD9]);
        }
        v
    }

    #[test]
    fn album_cover_takes_release_names() {
        let dir = tempfile::tempdir().expect("tmp");
        let w = |n: &str, d: &[u8]| std::fs::write(dir.path().join(n), d).expect("write");
        w("000-artist_one-the_record-(2725296)-2cd-flac-2009-.jpg", &jpeg(60, false));
        w("00-artist_one-the_record-back.jpg", &jpeg(90, false));
        w("._000-artist_one-the_record.jpg", &jpeg(200, false));
        w("000-artist_one-the_record.nfo", &[0u8; 5000]);
        w("00-artist_one-the_record-scan.jpg", &jpeg(400, true)); // larger, but cut short
        let name = |p: Option<PathBuf>| p.map(|p| p.file_name().expect("name").to_string_lossy().into_owned());
        assert_eq!(
            name(album_cover(dir.path())).as_deref(),
            Some("000-artist_one-the_record-(2725296)-2cd-flac-2009-.jpg")
        );
        // A usual name wins over a release's name, however small.
        w("folder.jpg", &[0u8; 10]);
        assert_eq!(name(album_cover(dir.path())).as_deref(), Some("folder.jpg"));

        let other = tempfile::tempdir().expect("tmp");
        for n in ["Album (Front).jpg", "Album (Back).jpg", "scan-cd1.jpg"] {
            std::fs::write(other.path().join(n), jpeg(20, false)).expect("write");
        }
        assert_eq!(name(album_cover(other.path())).as_deref(), Some("Album (Front).jpg"));
        assert_eq!(album_cover(tempfile::tempdir().expect("tmp").path()), None);
        let broken = tempfile::tempdir().expect("tmp");
        std::fs::write(broken.path().join("00-artist-album.jpg"), jpeg(400, true)).expect("write");
        assert_eq!(album_cover(broken.path()), None, "a cut-short picture is not the cover");
    }

    #[test]
    fn the_largest_usual_picture_wins() {
        let f = |n: &str, s| CoverCandidate { name: n.into(), size: s };
        assert_eq!(
            pick_cover(&[f("Folder.jpg", 200), f("AlbumArt_{X}_Large.jpg", 9000), f("cover.txt", 99999)], |_| true)
                .as_deref(),
            Some("AlbumArt_{X}_Large.jpg")
        );
    }

    #[test]
    fn pictures_are_checked_whole() {
        assert!(picture_is_whole(&jpeg(10, false)) && !picture_is_whole(&jpeg(10, true)));
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        assert!(!picture_is_whole(&png));
        png.extend(b"\0\0\0\0IEND\xAE\x42\x60\x82");
        assert!(picture_is_whole(&png));
    }
}
