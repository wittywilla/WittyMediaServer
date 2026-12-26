// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Version 2 of `.wittyinfo`, `.wittyaudio` and `.wittyplay` (docs/formats/container-2.md): the companion files of
//! films, shows, discs, music and games. No web server, database or FFmpeg in here.
//!
//! Everything in a file is untrusted. It is read within the limits of [`limits`], nothing in it is run, fetched or
//! followed, and a name inside it only ever refers to another member of the same archive.
//!
//! The manifest stays the JSON map it was, in its order; the typed views of [`info`] and [`audio`] read from it. So
//! what this crate doesn't know is kept.

pub mod archive;
pub mod audio;
pub mod check;
pub mod clip;
pub mod convert;
pub mod cut;
pub mod edit;
pub mod file;
pub mod fit;
pub mod info;
pub mod json;
pub mod lang;
pub mod limits;
pub mod names;
pub mod picture;
pub mod record;
mod schema;
pub mod share;
pub mod time;

use std::fmt;

pub use file::{Document, Package};

/// The version of the formats this reads and writes.
pub const VERSION: u64 = 2;
/// The member that holds the manifest.
pub const MANIFEST: &str = "manifest.json";

/// What one format is: the container reads this and nothing else about it.
#[derive(Debug, PartialEq, Eq)]
pub struct Format {
    /// The word in `format`.
    pub name: &'static str,
    /// The file name ending, with its dot.
    pub extension: &'static str,
    /// The media type of the archive.
    pub media_type: &'static str,
    /// The media type of a bare manifest.
    pub media_type_bare: &'static str,
    /// The list that says which media the file is for: the version hook. `.wittyinfo` and `.wittyaudio` have `cuts`.
    pub version_list: &'static str,
    /// Whether tools may add members of their own.
    pub other_members: bool,
    /// Whether there is a `saves/` folder.
    pub saves: bool,
    /// The JSON Schema of the manifest, which is also the table [`check`] goes by.
    pub schema: &'static str,
}

/// Films, shows, seasons and discs.
pub static WITTYINFO: Format = Format {
    name: "wittyinfo",
    extension: ".wittyinfo",
    media_type: "application/vnd.witty.info+zip",
    media_type_bare: "application/vnd.witty.info+json",
    version_list: "cuts",
    other_members: true,
    saves: false,
    schema: include_str!("../../../docs/formats/wittyinfo-2.schema.json"),
};

/// Songs, albums, artists, books, podcasts and stations.
pub static WITTYAUDIO: Format = Format {
    name: "wittyaudio",
    extension: ".wittyaudio",
    media_type: "application/vnd.witty.audio+zip",
    media_type_bare: "application/vnd.witty.audio+json",
    version_list: "cuts",
    other_members: true,
    saves: false,
    schema: include_str!("../../../docs/formats/wittyaudio-2.schema.json"),
};

/// Games, and the looks of a console or a library.
pub static WITTYPLAY: Format = Format {
    name: "wittyplay",
    extension: ".wittyplay",
    media_type: "application/vnd.witty.play+zip",
    media_type_bare: "application/vnd.witty.play+json",
    version_list: "versions",
    other_members: false,
    saves: true,
    schema: include_str!("../../../docs/formats/wittyplay-2.schema.json"),
};

/// The formats this crate reads.
pub static FORMATS: [&Format; 3] = [&WITTYINFO, &WITTYAUDIO, &WITTYPLAY];

/// Something wrong, or worth saying, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// A JSON Pointer into the manifest, a member's name, or nothing for the whole file.
    pub place: String,
    /// What it is, in words.
    pub what: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.place.is_empty() { f.write_str(&self.what) } else { write!(f, "{}: {}", self.place, self.what) }
    }
}

/// Why a file was refused, or couldn't be written: every problem found, at most [`limits::MAX_PROBLEMS`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub Vec<Problem>);

impl Error {
    pub(crate) fn one(place: impl Into<String>, what: impl Into<String>) -> Error {
        Error(vec![Problem { place: place.into(), what: what.into() }])
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, p) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str("; ")?;
            }
            write!(f, "{p}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}
