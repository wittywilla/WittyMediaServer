// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! FFmpeg and ffprobe as child processes, Rust header readers, encoders and hardware checks.
//!
//! FFmpeg is never linked in: a hostile file or a driver crash ends one child process, not the server.

mod info;

pub use info::{AudioFacts, Chapter, Hdr, MediaInfo, Stereo3d, StreamInfo, StreamKind, VideoFacts};
