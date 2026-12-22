// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `.wittyinfo` and `.wittyaudio` files (docs/formats/wittyinfo.md): what people add by hand to a film, an episode, a
//! season, a show or a song. A file is a ZIP archive holding `manifest.json` and, if wanted, pictures and subtitles; a
//! bare manifest is read too.
//!
//! Everything in a file is untrusted: all of it is checked against the limits before any of it is used, nothing in it
//! is ever run, fetched or followed, and names inside it only ever refer to other members of the same archive.
//!
//! The manifest is kept as the JSON it is, so that fields a newer version of the format added are still there when an
//! older program saves the file again.

mod archive;
mod art;
mod check;
pub mod describe;
pub mod edit;
pub mod files;
pub mod identity;
mod info;
pub mod lang;
pub mod probe;
pub mod time;

pub use archive::{check_member, valid_member_name};
pub use art::{ImageChange, picture_ext};
pub use info::{Error, Info, Problem};

/// The newest version of the format this writes.
pub const VERSION: u64 = 1;
/// A film's, episode's, season's or show's file.
pub const EXT: &str = ".wittyinfo";
/// A song's, album's or artist's file.
pub const EXT_AUDIO: &str = ".wittyaudio";
/// The archive member that holds the manifest.
pub const MANIFEST: &str = "manifest.json";

/// The whole file.
pub const MAX_FILE: u64 = 64 << 20;
/// `manifest.json`, unpacked.
pub const MAX_MANIFEST: u64 = 1 << 20;
/// Members of the archive.
pub const MAX_MEMBERS: usize = 512;
/// One picture, unpacked.
pub const MAX_IMAGE: u64 = 16 << 20;
/// A picture's width and height.
pub const MAX_PIXELS: u32 = 8192;
/// One subtitle file, unpacked.
pub const MAX_SUBTITLE: u64 = 2 << 20;
/// Any other member, unpacked.
pub const MAX_OTHER: u64 = 4 << 20;
/// All members together, unpacked.
pub const MAX_UNPACKED: u64 = 128 << 20;
/// Unpacked size over packed size, for anything over 1 MB.
pub const MAX_RATIO: u64 = 100;
/// Skip segments.
pub const MAX_SEGMENTS: usize = 1000;
/// Scenes.
pub const MAX_SCENES: usize = 1000;
/// Content filters.
pub const MAX_FILTERS: usize = 5000;
/// Pictures for one role.
pub const MAX_PICTURES: usize = 32;

/// The segment types, in the order editors offer them.
pub const SEGMENT_TYPES: [&str; 7] = ["intro", "recap", "credits", "preview", "postcredits", "commercial", "custom"];
/// The artwork roles. The last two are for a `.wittyaudio`.
pub const ROLES: [&str; 10] =
    ["poster", "backdrop", "logo", "thumb", "banner", "clearart", "disc", "square", "back", "artist"];
