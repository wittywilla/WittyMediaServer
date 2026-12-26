// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The numbers a stranger's file is read within (docs/formats/container-2.md, part 5). 1 MB is 1 048 576 bytes.

const MB: u64 = 1 << 20;

/// The whole file, `saves/` not counted.
pub const MAX_FILE: u64 = 64 * MB;
/// All members together, unpacked.
pub const MAX_UNPACKED: u64 = 128 * MB;
/// Members of the archive.
pub const MAX_MEMBERS: usize = 512;
/// `manifest.json`, and a bare manifest.
pub const MAX_MANIFEST: u64 = 2 * MB;
/// One member in `images/`.
pub const MAX_IMAGE: u64 = 16 * MB;
/// A picture's width and height.
pub const MAX_SIDE: u32 = 8192;
/// A picture's pixels.
pub const MAX_PIXELS: u64 = 40_000_000;
/// One member in `clips/`.
pub const MAX_CLIP: u64 = 16 * MB;
/// A clip's length in seconds.
pub const MAX_CLIP_SECONDS: u32 = 20;
/// A clip's width and height.
pub const MAX_CLIP_SIDE: u32 = 1920;
/// One member in `subtitles/`.
pub const MAX_SUBTITLE: u64 = 4 * MB;
/// One member in `data/`.
pub const MAX_DATA: u64 = 8 * MB;
/// One member in `fingerprints/`.
pub const MAX_FINGERPRINT: u64 = MB;
/// `signature.json`.
pub const MAX_SIGNATURE: u64 = 64 << 10;
/// One member in `saves/`.
pub const MAX_SAVE: u64 = 96 * MB;
/// All of `saves/`.
pub const MAX_SAVES: u64 = 96 * MB;
/// Any other member.
pub const MAX_OTHER: u64 = 4 * MB;
/// All other members together.
pub const MAX_OTHERS: u64 = 16 * MB;
/// Unpacked size over packed size, for anything over 1 MB.
pub const MAX_RATIO: u64 = 100;
/// How deep JSON goes.
pub const MAX_DEPTH: usize = 16;
/// Entries of all lists in one JSON document.
pub const MAX_ENTRIES: usize = 50_000;
/// Lines in one `data/` member.
pub const MAX_LINES: usize = 50_000;
/// A time, in seconds: seven days.
pub const MAX_TIME: f64 = 604_800.0;
/// Problems listed.
pub const MAX_PROBLEMS: usize = 100;
