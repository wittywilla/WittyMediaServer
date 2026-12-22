// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pictures beside media, found by name (LIB-059): poster, folder art, fanart, backdrop and thumbnail names. A picture
//! is trusted by its bytes, not its name. Only jpg, jpeg, png, webp and gif; a link is not followed; a picture over
//! 20 MB is not read.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::{MAX_PICTURE, size_words};

/// What a picture beside media is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// The poster or cover.
    Poster,
    /// The backdrop, background or fanart.
    Backdrop,
    /// An episode's thumbnail.
    Thumb,
}

/// The extensions that say a file is meant as a picture.
pub const PICTURE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif"];

/// The names tried for a role, most specific first, for a title whose file is called `base`.
pub fn names_for(role: Role, base: &str) -> Vec<String> {
    let b = base.to_lowercase();
    match role {
        Role::Poster => {
            vec![format!("{b}-poster"), b, "poster".into(), "folder".into(), "cover".into(), "movie".into()]
        }
        Role::Backdrop => vec![
            format!("{b}-fanart"),
            format!("{b}-backdrop"),
            "fanart".into(),
            "backdrop".into(),
            "background".into(),
        ],
        Role::Thumb => vec![format!("{b}-thumb"), format!("{b}-thumbnail"), "thumb".into(), "thumbnail".into()],
    }
}

/// What a picture is from its first bytes, whatever its name says: ".jpg", ".png", ".webp" or ".gif", or "" for anything
/// else. SVG is text that can hold scripts, so it's never one.
pub fn picture_ext(b: &[u8]) -> &'static str {
    if b.len() >= 3 && b[0] == 0xFF && b[1] == 0xD8 && b[2] == 0xFF {
        ".jpg"
    } else if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        ".png"
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        ".webp"
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        ".gif"
    } else {
        ""
    }
}

/// Why a picture wasn't used.
#[derive(Debug, thiserror::Error)]
pub enum PictureError {
    /// A link, a junction or a device that could lead somewhere else.
    #[error("it's a link or a special file, which isn't followed")]
    Link,
    /// Over the limit.
    #[error("it's too big: the limit is {0}")]
    TooBig(String),
    /// SVG.
    #[error("SVG pictures aren't accepted, because they can hold scripts. Use a JPEG, PNG, WebP or GIF")]
    Svg,
    /// Not a picture by its bytes.
    #[error("it isn't a picture, whatever its name says. Use a JPEG, PNG, WebP or GIF")]
    NotAPicture,
    /// Anything else.
    #[error("{0}")]
    Io(String),
}

/// Whether something on disk is an ordinary file, and not a link or a device that could lead somewhere else.
pub fn plain_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
}

/// Reads an ordinary file of at most `max` bytes. Links aren't followed.
pub fn read_plain(path: &Path, max: u64) -> Result<Vec<u8>, PictureError> {
    let before = std::fs::symlink_metadata(path).map_err(|e| PictureError::Io(e.to_string()))?;
    if !before.file_type().is_file() {
        return Err(PictureError::Link);
    }
    if before.len() > max {
        return Err(PictureError::TooBig(size_words(max)));
    }
    let f = std::fs::File::open(path).map_err(|e| PictureError::Io(e.to_string()))?;
    let mut b = Vec::new();
    f.take(max + 1).read_to_end(&mut b).map_err(|e| PictureError::Io(e.to_string()))?;
    if b.len() as u64 > max {
        return Err(PictureError::TooBig(size_words(max)));
    }
    Ok(b)
}

/// Reads a picture and proves it is one, by its bytes and not its name. Gives the picture and the extension it should
/// have.
pub fn read_picture(path: &Path) -> Result<(Vec<u8>, &'static str), PictureError> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        return Err(PictureError::Svg);
    }
    let b = read_plain(path, MAX_PICTURE)?;
    match picture_ext(&b) {
        "" => Err(PictureError::NotAPicture),
        ext => Ok((b, ext)),
    }
}

/// The pictures in one folder, read once, by lower-cased name.
#[derive(Debug, Clone, Default)]
pub struct FolderPictures {
    by_name: HashMap<String, PathBuf>,
}

impl FolderPictures {
    /// Lists the folder. Links, folders and anything that isn't a picture name are left out.
    pub fn read(dir: &Path) -> FolderPictures {
        let mut by_name = HashMap::new();
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                let Some((stem, ext)) = name.rsplit_once('.') else { continue };
                if !PICTURE_EXTS.contains(&ext) || !e.file_type().is_ok_and(|t| t.is_file()) {
                    continue; // file_type does not follow a link, so a link isn't a file here
                }
                by_name.entry(stem.to_owned()).or_insert_with(|| e.path());
            }
        }
        FolderPictures { by_name }
    }

    /// The picture with exactly this name (no extension, any case).
    pub fn find_exact(&self, name: &str) -> Option<&Path> {
        self.by_name.get(&name.to_lowercase()).map(PathBuf::as_path)
    }

    /// The picture for a role beside a title whose file is called `base` (no extension).
    pub fn find(&self, role: Role, base: &str) -> Option<&Path> {
        names_for(role, base).iter().find_map(|n| self.by_name.get(n)).map(PathBuf::as_path)
    }
}

/// Finds a title's poster and backdrop beside the media.
pub fn local_artwork(dir: &Path, base: &str) -> (Option<PathBuf>, Option<PathBuf>) {
    let f = FolderPictures::read(dir);
    (f.find(Role::Poster, base).map(Path::to_path_buf), f.find(Role::Backdrop, base).map(Path::to_path_buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

    #[test]
    fn pictures_are_found_by_name() {
        let d = tempfile::tempdir().unwrap();
        for n in ["Film-poster.JPG", "folder.png", "fanart.webp", "Film-thumb.gif", "cover.bmp", "poster.svg"] {
            std::fs::write(d.path().join(n), PNG).unwrap();
        }
        let (p, b) = local_artwork(d.path(), "Film");
        assert!(p.unwrap().ends_with("Film-poster.JPG"));
        assert!(b.unwrap().ends_with("fanart.webp"));
        let f = FolderPictures::read(d.path());
        assert!(f.find(Role::Thumb, "Film").unwrap().ends_with("Film-thumb.gif"));
        assert!(f.find(Role::Poster, "Other").unwrap().ends_with("folder.png"));
        // bmp and svg aren't pictures here
        std::fs::remove_file(d.path().join("folder.png")).unwrap();
        assert!(FolderPictures::read(d.path()).find(Role::Poster, "Other").is_none());
    }

    #[test]
    fn a_picture_is_trusted_by_its_bytes() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.jpg"), PNG).unwrap();
        std::fs::write(d.path().join("b.jpg"), b"<svg onload=alert(1)></svg>").unwrap();
        std::fs::write(d.path().join("c.svg"), b"x").unwrap();
        assert_eq!(read_picture(&d.path().join("a.jpg")).unwrap().1, ".png");
        assert!(matches!(read_picture(&d.path().join("b.jpg")), Err(PictureError::NotAPicture)));
        assert!(matches!(read_picture(&d.path().join("c.svg")), Err(PictureError::Svg)));
        for (bytes, ext) in [
            (&b"\xff\xd8\xff\xe0"[..], ".jpg"),
            (b"RIFFxxxxWEBPVP8 ", ".webp"),
            (b"GIF89a..", ".gif"),
            (b"GIF87a..", ".gif"),
        ] {
            assert_eq!(picture_ext(bytes), ext);
        }
        assert_eq!(picture_ext(b"BM...."), "");
    }

    #[test]
    fn big_pictures_and_links_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let big = d.path().join("big.jpg");
        std::fs::File::create(&big).unwrap().set_len(MAX_PICTURE + 1).unwrap();
        assert!(matches!(read_picture(&big), Err(PictureError::TooBig(_))));
        #[cfg(unix)]
        {
            let real = d.path().join("real.png");
            std::fs::write(&real, PNG).unwrap();
            std::os::unix::fs::symlink(&real, d.path().join("poster.png")).unwrap();
            assert!(matches!(read_picture(&d.path().join("poster.png")), Err(PictureError::Link)));
            assert!(FolderPictures::read(d.path()).find(Role::Poster, "x").is_none());
            assert!(!plain_file(&d.path().join("poster.png")) && plain_file(&real));
        }
    }
}
