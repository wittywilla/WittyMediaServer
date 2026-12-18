// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Disc playback on the host: a disc module names a title as byte ranges of the item's files, and the host turns it
//! into HLS.
//!
//! The host never parses a disc. It checks the ranges against the files' real sizes ([`Media::resolve`]), reads them
//! itself through the encryption guard's reader, which looks at every pack and stops at the first scrambled one
//! ([`wms_guard::GuardedReader`]), and writes the bytes to FFmpeg's standard input. FFmpeg is never given a file, a
//! concat list or the disc. The conversion's plan is the one the HLS engine uses ([`crate::hls::command_line`]), with
//! the stream choices, deinterlacing, size, aspect and tone mapping the module asked for ([`plan`]).

mod media;
mod plan;
mod run;

pub use media::{DiscError, ListedFile, Media, Resolved, Segment, Start};
pub use plan::{Settings, hls_args, still_args};
pub use run::{PROBE_BYTES, Runner, Running};
