// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Discs: what kind of disc a path is, and the seam through which installed modules check them.
//!
//! The server never reads a disc itself. It only tells a disc folder by the names in it (`VIDEO_TS`, `BDMV`) and a
//! disc image by its extension, and asks [`DiscCheckers`] which installed module claims that kind. The module checks
//! it and reports back into the diagnoser's job.

use std::{
    fmt,
    path::{Path, PathBuf},
};

use crate::storage::JobCtx;

/// A disc image, told by its extension. Whether it holds a DVD, a Blu-ray or an audio CD is for the module to find
/// out: the server doesn't read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageFormat {
    /// `.iso`
    Iso,
    /// `.udf`
    Udf,
    /// `.img`
    Img,
    /// `.bin`, read through the `.cue` beside it.
    Bin,
    /// `.cue`
    Cue,
    /// `.nrg`
    Nrg,
    /// `.mdf`
    Mdf,
    /// `.ccd`
    Ccd,
    /// `.toc`
    Toc,
    /// `.chd`
    Chd,
}

impl ImageFormat {
    /// Every format, in the order they are told apart.
    pub const ALL: [ImageFormat; 10] = [
        ImageFormat::Iso,
        ImageFormat::Udf,
        ImageFormat::Img,
        ImageFormat::Bin,
        ImageFormat::Cue,
        ImageFormat::Nrg,
        ImageFormat::Mdf,
        ImageFormat::Ccd,
        ImageFormat::Toc,
        ImageFormat::Chd,
    ];

    /// Its extension, lower case, without the dot.
    pub fn ext(self) -> &'static str {
        match self {
            ImageFormat::Iso => "iso",
            ImageFormat::Udf => "udf",
            ImageFormat::Img => "img",
            ImageFormat::Bin => "bin",
            ImageFormat::Cue => "cue",
            ImageFormat::Nrg => "nrg",
            ImageFormat::Mdf => "mdf",
            ImageFormat::Ccd => "ccd",
            ImageFormat::Toc => "toc",
            ImageFormat::Chd => "chd",
        }
    }

    /// The format of a file, by the extension of its name. Case doesn't matter.
    pub fn of_name(name: &str) -> Option<ImageFormat> {
        let (stem, ext) = name.rsplit_once('.')?;
        if stem.is_empty() {
            return None;
        }
        let ext = ext.to_ascii_lowercase();
        ImageFormat::ALL.into_iter().find(|f| f.ext() == ext)
    }
}

/// What kind of disc a path is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiscKind {
    /// A `VIDEO_TS` folder, or a folder holding one.
    DvdFolder,
    /// A `BDMV` folder, or a folder holding one.
    BlurayFolder,
    /// A disc image.
    Image(ImageFormat),
}

impl DiscKind {
    /// In a few words, as a report says what was checked.
    pub fn words(self) -> String {
        match self {
            DiscKind::DvdFolder => "DVD folder".into(),
            DiscKind::BlurayFolder => "Blu-ray folder".into(),
            DiscKind::Image(f) => format!("Disc image (.{})", f.ext()),
        }
    }

    /// What no installed module checks, as a sentence ends.
    fn unclaimed(self) -> String {
        match self {
            DiscKind::DvdFolder => "DVD discs".into(),
            DiscKind::BlurayFolder => "Blu-ray discs".into(),
            DiscKind::Image(f) => format!(".{} disc images", f.ext()),
        }
    }

    /// Says that no installed module checks this kind, in words fit to show.
    pub fn no_checker(self) -> String {
        format!("No installed module checks {}.", self.unclaimed())
    }
}

impl fmt::Display for DiscKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.words())
    }
}

/// A disc to check: where it is, and what kind it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscPath {
    /// The path as it was picked, made whole.
    pub path: PathBuf,
    /// What kind of disc it is.
    pub kind: DiscKind,
}

impl DiscPath {
    /// What the disc is called: an image's file name, or the disc folder's name. A `VIDEO_TS` or `BDMV` folder is called
    /// by the folder it's in.
    pub fn name(&self) -> String {
        let named = match self.kind {
            DiscKind::DvdFolder | DiscKind::BlurayFolder if disc_root_name(&self.path).is_some() => self.path.parent(),
            _ => Some(self.path.as_path()),
        };
        named.and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

/// Whether a name is that of the folder at the root of a disc.
fn disc_root_name(path: &Path) -> Option<DiscKind> {
    let name = path.file_name()?.to_str()?;
    if name.eq_ignore_ascii_case("VIDEO_TS") {
        Some(DiscKind::DvdFolder)
    } else if name.eq_ignore_ascii_case("BDMV") {
        Some(DiscKind::BlurayFolder)
    } else {
        None
    }
}

/// Whether a folder is a disc: it is called `VIDEO_TS` or `BDMV`, or holds a folder of that name. Only whether those
/// names are there is looked at; nothing is read.
pub fn folder_kind(folder: &Path) -> Option<DiscKind> {
    if let Some(kind) = disc_root_name(folder) {
        return Some(kind);
    }
    let holds = |names: [&str; 2]| names.iter().any(|n| folder.join(n).is_dir());
    if holds(["VIDEO_TS", "video_ts"]) {
        Some(DiscKind::DvdFolder)
    } else if holds(["BDMV", "bdmv"]) {
        Some(DiscKind::BlurayFolder)
    } else {
        None
    }
}

/// What kind of disc a path is, if any: a disc folder, or a file with a disc image's extension.
pub fn identify(path: &Path) -> Option<DiscPath> {
    let kind = if path.is_dir() {
        folder_kind(path)?
    } else if path.is_file() {
        DiscKind::Image(ImageFormat::of_name(path.file_name()?.to_str()?)?)
    } else {
        return None;
    };
    Some(DiscPath { path: path.to_path_buf(), kind })
}

/// The parts of a disc check a person chose.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiscOptions {
    /// Follow every title and menu, not only the main ones.
    pub crawl: bool,
    /// Read every sector, to find damage.
    pub damage: bool,
}

/// An installed module that checks a kind of disc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    /// The module's id.
    pub module: String,
    /// What to call it, such as "WittyDVD".
    pub name: String,
    /// The command it answers, such as `wittydvd:diagnose`.
    pub command: String,
}

/// Why a module's check didn't give a report.
#[derive(Debug, thiserror::Error)]
pub enum DiscFailure {
    /// The module looked and it isn't a disc it reads, such as an audio CD image given to a DVD module. The next module
    /// that claims the kind is asked.
    #[error("That isn't a disc this module reads.")]
    NotMine,
    /// The module couldn't be reached, or failed. The words are fit to show.
    #[error("{0}")]
    Failed(String),
}

/// The installed modules that check discs. The module host implements it; the server only asks it.
///
/// [`check`](DiscCheckers::check) runs on the diagnoser's own thread, which exists only while there is a check to do,
/// and may block until the module has answered. While it runs it says how far along it is with
/// [`JobCtx::step`] and [`JobCtx::progress`], records what it finds with [`JobCtx::add`] and the disc's own label with
/// [`JobCtx::set_label`], and looks at [`JobCtx::cancelled`] often: once that says yes it tells the module to stop and
/// returns soon. Whatever it added before then is kept as the report.
pub trait DiscCheckers: Send + Sync {
    /// The installed and turned-on modules that say they check this kind of disc, the likeliest first. Empty when none
    /// does.
    fn claims(&self, kind: DiscKind) -> Vec<Claim>;

    /// Has one module check a disc, and reports what it finds into `job`.
    fn check(&self, claim: &Claim, disc: &DiscPath, options: DiscOptions, job: &JobCtx) -> Result<(), DiscFailure>;
}

/// No module that checks discs is installed.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoCheckers;

impl DiscCheckers for NoCheckers {
    fn claims(&self, _: DiscKind) -> Vec<Claim> {
        Vec::new()
    }

    fn check(&self, _: &Claim, _: &DiscPath, _: DiscOptions, _: &JobCtx) -> Result<(), DiscFailure> {
        Err(DiscFailure::NotMine)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn images_are_told_by_their_extension() {
        assert_eq!(ImageFormat::of_name("Disc.ISO"), Some(ImageFormat::Iso));
        assert_eq!(ImageFormat::of_name("a.b.cue"), Some(ImageFormat::Cue));
        assert_eq!(ImageFormat::of_name("x.mdf"), Some(ImageFormat::Mdf));
        assert_eq!(ImageFormat::of_name("x.mds"), None);
        assert_eq!(ImageFormat::of_name(".iso"), None);
        assert_eq!(ImageFormat::of_name("iso"), None);
        assert_eq!(ImageFormat::of_name("film.mkv"), None);
    }

    #[test]
    fn disc_folders_are_told_by_the_names_in_them() {
        let root = tempfile::tempdir().unwrap();
        let dvd = root.path().join("dvd");
        fs::create_dir_all(dvd.join("VIDEO_TS")).unwrap();
        let bd = root.path().join("bd");
        fs::create_dir_all(bd.join("BDMV")).unwrap();
        let plain = root.path().join("plain");
        fs::create_dir_all(&plain).unwrap();
        // A file of that name is not a disc.
        fs::write(plain.join("BDMV"), "x").unwrap();
        assert_eq!(folder_kind(&dvd), Some(DiscKind::DvdFolder));
        assert_eq!(folder_kind(&dvd.join("VIDEO_TS")), Some(DiscKind::DvdFolder));
        assert_eq!(folder_kind(&bd), Some(DiscKind::BlurayFolder));
        assert_eq!(folder_kind(&plain), None);
        let found = identify(&dvd.join("VIDEO_TS")).unwrap();
        assert_eq!(found.name(), "dvd");
        assert_eq!(identify(&bd).unwrap().name(), "bd");
        let image = root.path().join("disc.iso");
        fs::write(&image, "x").unwrap();
        assert_eq!(identify(&image).unwrap().kind, DiscKind::Image(ImageFormat::Iso));
        assert_eq!(identify(&image).unwrap().name(), "disc.iso");
        assert_eq!(identify(&root.path().join("nothing.iso")), None);
        assert_eq!(identify(&plain), None);
    }

    #[test]
    fn unclaimed_kinds_are_said_plainly() {
        assert_eq!(DiscKind::DvdFolder.no_checker(), "No installed module checks DVD discs.");
        assert_eq!(DiscKind::Image(ImageFormat::Cue).no_checker(), "No installed module checks .cue disc images.");
    }
}
