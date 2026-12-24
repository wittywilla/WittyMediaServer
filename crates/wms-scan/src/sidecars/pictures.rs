// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pictures beside media, found by name (LIB-059): poster, folder art, fanart, backdrop and thumbnail names. A picture
//! is trusted by its bytes, not its name. Only jpg, jpeg, png, webp and gif; a link is not followed; a picture over
//! 20 MB is not read.
//!
//! A film's or a show's poster has to be upright and its backdrop wide, whatever the file is called: contact sheets
//! and frames are often saved under a poster's name. Only the picture's header is read to measure it. A picture that
//! would be chosen is then looked at, and left out when it is a grid of scenes ([`grid`](super::grid)). Music covers
//! and other pictures found with [`FolderPictures::find`] are not judged so.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::grid::is_scene_grid;
use super::{MAX_PICTURE, size_words};
use crate::names::kinds::{FileClass, classify};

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

/// The width over the height a poster may have. The usual one is 2:3.
pub const POSTER_SHAPE: std::ops::RangeInclusive<f64> = 0.60..=0.75;

/// The narrowest a backdrop may be, as width over height.
pub const BACKDROP_SHAPE: f64 = 1.6;

/// Folders whose pictures are frames of the video, never its artwork.
const SHEET_FOLDERS: &[&str] = &[
    "screens",
    "screenshot",
    "screenshots",
    "contact",
    "contact sheets",
    "sample",
    "samples",
    "thumb",
    "thumbs",
    "preview",
    "previews",
];

/// What the name of a picture that is something else than a poster has in it.
const NOT_POSTERS: &[&str] = &[
    "screens",
    "screenshot",
    "contact",
    "sample",
    "thumb",
    "preview",
    "logo",
    "fanart",
    "backdrop",
    "background",
    "landscape",
    "banner",
    "clearart",
    "disc",
];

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
            format!("{b}-landscape"),
            "landscape".into(),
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

/// A picture's width over its height, from its header. None when it can't be told.
fn shape(path: &Path) -> Option<f64> {
    let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let (width, height) = reader.into_dimensions().ok()?;
    (height > 0).then(|| f64::from(width) / f64::from(height))
}

/// Whether nothing says this picture isn't a poster. One whose size can't be read isn't measured to be wrong.
fn upright(path: &Path) -> bool {
    shape(path).is_none_or(|s| POSTER_SHAPE.contains(&s)) && !is_scene_grid(path)
}

/// The pictures in one folder, read once, by lower-cased name.
#[derive(Debug, Clone, Default)]
pub struct FolderPictures {
    by_name: HashMap<String, PathBuf>,
    /// How many videos and disc images are beside them.
    videos: usize,
    /// The folder is one of [`SHEET_FOLDERS`].
    sheets: bool,
}

impl FolderPictures {
    /// Lists the folder. Links, folders, hidden files (with them what macOS leaves as "._") and anything that isn't a
    /// picture name are left out.
    pub fn read(dir: &Path) -> FolderPictures {
        let mut by_name = HashMap::new();
        let mut videos = 0;
        let sheets =
            dir.file_name().is_some_and(|n| SHEET_FOLDERS.contains(&n.to_string_lossy().to_lowercase().as_str()));
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                if name.starts_with('.') {
                    continue;
                }
                if matches!(classify(&name), FileClass::Video | FileClass::DiscImage) {
                    videos += 1;
                }
                let Some((stem, ext)) = name.rsplit_once('.') else { continue };
                if !PICTURE_EXTS.contains(&ext) || !e.file_type().is_ok_and(|t| t.is_file()) {
                    continue; // file_type does not follow a link, so a link isn't a file here
                }
                by_name.entry(stem.to_owned()).or_insert_with(|| e.path());
            }
        }
        FolderPictures { by_name, videos, sheets }
    }

    /// The picture with exactly this name (no extension, any case).
    pub fn find_exact(&self, name: &str) -> Option<&Path> {
        self.by_name.get(&name.to_lowercase()).map(PathBuf::as_path)
    }

    /// The picture for a role beside a title whose file is called `base` (no extension).
    pub fn find(&self, role: Role, base: &str) -> Option<&Path> {
        names_for(role, base).iter().find_map(|n| self.by_name.get(n)).map(PathBuf::as_path)
    }

    /// A film's or a show's poster: an upright picture, whatever its name. `poster`, `folder`, `cover` and `movie`
    /// come first, then one named after `base`; where several videos share the folder, a video's own comes before the
    /// shared ones. In a folder with one video, an upright picture of another name will do.
    pub fn poster(&self, base: &str) -> Option<&Path> {
        if self.sheets {
            return None;
        }
        let b = base.to_lowercase();
        let shared = ["poster", "folder", "cover", "movie"].map(str::to_owned);
        let own = [format!("{b}-poster"), b.clone()];
        let names: Vec<String> = if self.videos > 1 {
            own.into_iter().chain(shared).collect()
        } else {
            shared.into_iter().chain(own).collect()
        };
        self.poster_named(&names).or_else(|| self.stand_in(&b))
    }

    /// The first of these names that is an upright picture.
    pub fn poster_named(&self, names: &[String]) -> Option<&Path> {
        if self.sheets {
            return None;
        }
        names.iter().filter_map(|n| self.by_name.get(&n.to_lowercase())).find(|p| upright(p)).map(PathBuf::as_path)
    }

    /// An upright picture of any other name, for the folder of one video. It has to be measured: nothing else says
    /// it is a poster.
    fn stand_in(&self, base: &str) -> Option<&Path> {
        if self.videos != 1 {
            return None;
        }
        let mut names: Vec<&String> = self
            .by_name
            .keys()
            .filter(|name| {
                // The title's own words don't count: a film may well be called "Contact".
                let rest = name.strip_prefix(base).unwrap_or(name);
                !name.starts_with("season") && !NOT_POSTERS.iter().any(|w| rest.contains(w))
            })
            .collect();
        names.sort();
        let poster = |p: &&PathBuf| shape(p).is_some_and(|s| POSTER_SHAPE.contains(&s)) && !is_scene_grid(p);
        names.into_iter().filter_map(|n| self.by_name.get(n)).find(poster).map(PathBuf::as_path)
    }

    /// A film's or a show's backdrop: a wide picture by a backdrop's name, or a wide `folder` picture.
    pub fn backdrop(&self, base: &str) -> Option<&Path> {
        if self.sheets {
            return None;
        }
        let wide = |p: &&PathBuf| shape(p).is_none_or(|s| s >= BACKDROP_SHAPE) && !is_scene_grid(p);
        let folder = || {
            let wide = |p: &&PathBuf| shape(p).is_some_and(|s| s >= BACKDROP_SHAPE) && !is_scene_grid(p);
            self.by_name.get("folder").filter(wide)
        };
        names_for(Role::Backdrop, base)
            .iter()
            .filter_map(|n| self.by_name.get(n))
            .find(wide)
            .or_else(folder)
            .map(PathBuf::as_path)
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

    /// Writes a real picture of this size under this name, whatever the name's ending says.
    fn sized(dir: &Path, name: &str, width: u32, height: u32) {
        image::GrayImage::new(width, height).save_with_format(dir.join(name), image::ImageFormat::Png).unwrap();
    }

    fn folder_of(pictures: &[(&str, u32, u32)], videos: &[&str]) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for (name, width, height) in pictures {
            sized(d.path(), name, *width, *height);
        }
        for name in videos {
            std::fs::write(d.path().join(name), b"v").unwrap();
        }
        d
    }

    fn named(found: Option<&Path>) -> Option<String> {
        found.and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned())
    }

    #[test]
    fn only_an_upright_picture_is_a_poster() {
        let posters = |pictures: &[(&str, u32, u32)]| {
            let d = folder_of(pictures, &["Film.mkv"]);
            let found = FolderPictures::read(d.path());
            (named(found.poster("Film")), named(found.backdrop("Film")))
        };
        let some = |s: &str| Some(s.to_owned());
        // A wide folder picture is the backdrop, never the poster.
        assert_eq!(posters(&[("folder.jpg", 1920, 1080)]), (None, some("folder.jpg")));
        // Nearly square sheets are used for nothing.
        let sheets = [("poster.jpg", 850, 805), ("Film.jpg", 850, 615)];
        assert_eq!(posters(&sheets), (None, None));
        assert_eq!(posters(&[("Film.jpg", 850, 805)]), (None, None));
        assert_eq!(posters(&[("Film.jpg", 2000, 3000), ("poster.jpg", 850, 805)]), (some("Film.jpg"), None));
        assert_eq!(posters(&[("folder.jpg", 2000, 3000), ("Film.jpg", 2000, 3000)]), (some("folder.jpg"), None));
        assert_eq!(posters(&[("folder.jpg", 1000, 1500)]), (some("folder.jpg"), None));
        assert_eq!(posters(&[("logo.png", 1000, 1500)]), (None, None));
        assert_eq!(posters(&[("screens.jpg", 1000, 1500), ("Film preview.jpg", 1000, 1500)]), (None, None));
        assert_eq!(posters(&[("art.jpg", 1000, 1500)]), (some("art.jpg"), None));
        assert_eq!(posters(&[("fanart.jpg", 850, 805), ("landscape.jpg", 1920, 1080)]).1, some("landscape.jpg"));
    }

    #[test]
    fn a_title_called_like_a_sheet_keeps_its_poster() {
        let d = folder_of(&[("Contact art.jpg", 1000, 1500)], &["Contact.mkv"]);
        assert!(FolderPictures::read(d.path()).poster("Contact").is_some());
    }

    #[test]
    fn films_sharing_a_folder_keep_their_own_posters() {
        let pictures = [("poster.jpg", 1000, 1500), ("B.jpg", 1000, 1500), ("other.jpg", 1000, 1500)];
        let d = folder_of(&pictures, &["A.mkv", "B.mkv"]);
        let found = FolderPictures::read(d.path());
        assert_eq!(named(found.poster("B")), Some("B.jpg".into()));
        assert_eq!(named(found.poster("A")), Some("poster.jpg".into()));
        std::fs::remove_file(d.path().join("poster.jpg")).unwrap();
        assert_eq!(FolderPictures::read(d.path()).poster("A"), None);
    }

    #[test]
    fn hidden_files_and_sheet_folders_give_nothing() {
        let d = folder_of(&[("._poster.jpg", 1000, 1500), (".folder.jpg", 1000, 1500)], &["Film.mkv"]);
        let found = FolderPictures::read(d.path());
        assert_eq!((found.poster("Film"), found.find_exact("._poster")), (None, None));
        let sheets = d.path().join("Screens");
        std::fs::create_dir(&sheets).unwrap();
        sized(&sheets, "poster.jpg", 1000, 1500);
        assert_eq!(FolderPictures::read(&sheets).poster(""), None);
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
