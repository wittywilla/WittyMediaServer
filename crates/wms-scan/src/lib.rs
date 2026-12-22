// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading a library's folders: names, sidecar files, NFO, subtitles, music tags, metadata folder. No database.

#![cfg_attr(test, allow(clippy::unwrap_used))]

pub mod markers;
pub mod metafolder;
pub mod music;
pub mod names;
pub mod sidecars;
pub mod subtitles;
pub mod walk;
