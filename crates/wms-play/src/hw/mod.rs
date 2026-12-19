// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Hardware encoding for the HLS engine: which encoder and how much of the graphics chip each start of FFmpeg uses.
//!
//! [`HardwareSelector`] implements the engine's [`EncoderSelector`](crate::hls::EncoderSelector). The server builds it from the
//! FFmpeg it found, starts its tests in the background, and hands it to the engine with [`configure`]:
//!
//! ```ignore
//! let selector = wms_play::hw::HardwareSelector::from_tools(&tools);
//! let mut cfg = wms_play::hls::Config::new(tools.ffmpeg.clone(), transcode_root);
//! wms_play::hw::configure(&mut cfg, &selector, &wms_media::hw::Machine::current());
//! if hardware_encoding_is_on { selector.start(tools.ffmpeg.clone(), wms_media::hw::ProbeOptions::default()); }
//! ```

mod paths;
mod selector;

pub use paths::{
    GpuPath, PathKind, TONEMAP_ID, hints, path_list, pipeline_test_args, probe_paths, record_test, tonemap_test_args,
};
pub use selector::{HardwareSelector, configure, encoder_label};

#[cfg(test)]
mod tests;
