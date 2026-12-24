// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! FFmpeg and ffprobe as child processes, Rust header readers, encoders and hardware checks.
//!
//! FFmpeg is never linked in: a hostile file or a driver crash ends one child process, not the server.

pub mod catalogue;
mod describe;
mod error;
pub mod formats;
pub mod headers;
pub mod hw;
mod info;
pub mod mpegts;
pub mod places;
mod probe;
pub mod proc;
mod redact;
pub mod sniff;
mod tail;
mod tools;

pub mod boxed;
pub mod demuxers;
pub mod unreadable;
pub mod webm;
pub use describe::{
    PictureRange, audio_format_from, audio_format_name, bit_depth_from_pixel_format, dynamic_range_name,
    flatten_filter, is_interlaced, language_base, language_from_name, language_name, normalize_language, picture_range,
    stereo_from_file_name, stereo_from_mode,
};
pub use error::{MediaError, Result};
pub use formats::{
    DISC_FORMATS, LIBRARY_FORMATS, concat_input, file_input, library_formats_for, parts_input, served_input,
    short_formats,
};
pub use headers::{H264Picture, h264_picture, read_headers, read_headers_sync};
pub use info::{AudioFacts, Chapter, Hdr, MediaInfo, Stereo3d, StreamInfo, StreamKind, VideoFacts};
pub use probe::{
    content_light, last_packet_from, mastering_display, measured_seconds_from, open_gop_from, parse_ffprobe,
};
pub use proc::{Child, Output, RunOptions, child_shim};
pub use redact::redact_args;
pub use sniff::{Budget, MAX_SNIFF, sniff_video, sniff_video_file};
pub use tail::Tail;
pub use tools::{Locate, Tools, parse_encoders, program_dirs};
