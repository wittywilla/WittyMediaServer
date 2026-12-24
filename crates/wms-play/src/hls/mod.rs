// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The on-demand HLS engine: converts a title to HLS segments as the player asks for them.
//!
//! [`Sessions`] holds the running conversions. The command line ([`command_line`]), the playlists ([`playlist`]), the filter
//! chains ([`filters`]), the pacing rules ([`pace`]) and the choice of encoder ([`encoder`]) are pure, so most of it is
//! tested without FFmpeg. A conversion takes only a [`Input`] made from a `wms_guard::Checked`, so FFmpeg never opens what
//! the encryption guard has not looked at. Segments are always fragmented MP4 (what the plan decided).

mod command;
pub mod disc;
mod encoder;
mod error;
pub mod filters;
mod limit;
mod mix;
mod names;
pub mod pace;
pub mod playlist;
mod session;
mod spec;

pub use command::{
    CommandLine, CommandParams, GROWING_NAME, GROWING_TARGET, INIT_NAME, SEGMENT_EXT, command_line, segment_path,
};
pub use encoder::{
    ChoiceRequest, EncoderChoice, EncoderSelector, EncoderStatus, GpuPipe, HARDWARE_ENCODERS, HardwareReport, HwChoice,
    HwSource, Level, PipeFamily, PipeHints, SoftwareSelector, Work, is_hardware, out_of_room, step_down,
    stream_threads, why_processor,
};
pub use error::{HlsError, Meaning};
pub use limit::{Load, places};
pub use mix::{Move, Second, SecondPicture, SecondSound, Timed};
pub use names::{clean_root, is_session_dir, session_dir_name, valid_id};
pub use pace::Pace;
pub use playlist::{LadderEntry, rewrite_growing};
pub use session::{
    Config, DEFAULT_MAX_TRANSCODES, MAX_GROWING, MAX_SESSIONS, News, Session, Sessions, Slot, StillAllowed, Timings,
    max_transcodes, readrate_burst_supported,
};
pub use spec::{AudioCodec, AudioSpec, Burn, HdrRange, Hole, Input, InputKind, Quality, Rendition, Spec, Variant};
