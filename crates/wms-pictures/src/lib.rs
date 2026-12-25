// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Artwork, thumbnails, the image cache, and checking pictures from outside.
//!
//! Nothing here starts a process or opens a socket. FFmpeg is asked through argument lists and a runner the caller
//! passes in; pictures from the web arrive as bytes, already fetched. Resizing is in-process, with limits on what a
//! stranger's picture may ask of memory, and at most as many at once as the machine class allows.

#![cfg_attr(test, allow(clippy::unwrap_used))]

mod bestframe;
mod cache;
mod decode;
mod error;
mod failures;
mod fetch;
mod flight;
mod frames;
pub mod logos;
mod photo;
mod shared;
pub use photo::photo_copy;
mod slate;
mod sniff;
mod stale;
mod svg;
mod thumbs;
mod titleposter;
mod widths;

pub use bestframe::{Frames, best_frame, crop_bars, frame_poster, judge, poster_crop, wide_poster};
pub use cache::{CacheLimits, ImageCache, TrimReport, TrimSchedule, cache_reference, trim_dir, write_atomic};
pub use decode::{
    Header, MAX_ART_PIXELS, MAX_PICTURE_BYTES, MAX_THUMB_SOURCE_PIXELS, clean_picture, decode, read_header,
};
pub use error::PictureError;
pub use failures::{FailureLog, FailurePolicy};
pub use fetch::{FetchedPicture, store_fetched, web_address};
pub use flight::Slots;
pub use frames::{
    FrameRunner, SCAN_STILL_CAP_SEC, grab_frame, image_thumb_args, jpeg_shrink, keyframe_args, poster_frame_time,
    scan_still_time, still_args,
};
pub use shared::{
    MAX_SHARED_SOURCE_PIXELS, SHARED_MAX_WIDTH, foreign_reads, shared_copy, shared_copy_from, shared_width, turned_copy,
};
pub use slate::{SLATE_SIZE, Slate, render_slate};
pub use sniff::{PictureKind, is_picture, picture_ext, sniff};
pub use stale::{ARTWORK_EXTS, FileState, StaleArt, decide_stale_art, find_art, is_local_art, local_artwork};
pub use svg::{SVG_CSP, SvgError, sanitize_svg, svg_size};
pub use thumbs::{SmallCopy, Thumbnailer, fit_width, small_copy, small_copy_name, thumb_key};
pub use titleposter::{
    NoPoster, PosterFallback, TitlePoster, has_painted_title, hue_of, is_made_poster, made_poster_name,
    render_title_poster,
};
pub use widths::{MAX_WIDTH, Rounding, THUMB_WIDTHS, snap_width};
