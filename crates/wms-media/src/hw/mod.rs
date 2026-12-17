// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the machine can do for video: its size, its graphics chips, the hardware encoders and how to talk to each.
//!
//! The machine's class ([`machine`]) decides how much background work runs at once. The graphics devices ([`devices`]) and
//! what `vainfo` says ([`vainfo`]) are read once; each hardware encoder is test-encoded once at the start with a tiny real job
//! ([`probe`]) and the result is kept, with nothing polling afterwards. The options each encoder is given ([`encoders`]) are
//! pure. Everything that depends on the platform is behind `cfg` with pure parsers tested on fixture text.

pub mod decoders;
pub mod devices;
pub mod encoders;
pub mod graphics;
pub mod machine;
pub mod probe;
pub mod vainfo;

pub use decoders::{parse_decoders, parse_demuxers, parse_filters, NameList};
pub use devices::{find_gpus, in_container, pick_render, Devices, GpuDevice, DEFAULT_VAAPI_DEVICE};
pub use encoders::{
    check_expert_args, encoder_cap, hardware_family, hw_encoder, library_encoder, parse_rate, plan_for, split_args, valid_preset, valid_rate, with_cap,
    video_toolbox_quality, Capped, EncoderPlan, ExpertError, HwEncoder, LibraryEncoder, Profile, HEVC_HW_ENCODERS, HW_ENCODERS,
};
pub use graphics::{graphics_status, Graphics, GraphicsCheck};
pub use machine::{classify, Class, Kind, Machine};
pub use probe::{probe_hardware, HwStatus, Probe, ProbeOptions};
pub use vainfo::{parse_va_info, VaInfo};
