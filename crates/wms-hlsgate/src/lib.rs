// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The gate a live stream over HTTP is read through.
//!
//! FFmpeg is pointed at a small server on this machine's loopback address instead of the stream.
//! Every playlist it reads has been read here first and written out again, naming only addresses of
//! the gate: a key is refused before FFmpeg sees it, a playlist dressed as a segment is refused,
//! scrambled segments are refused, and the stream's own address and login stay off FFmpeg's command
//! line. A stream from the internet stays on the internet; a stream at home can reach the home network.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod addr;
mod error;
mod gate;
mod guard;
mod hls;
mod names;
mod open;
mod picture;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod testutil;
mod upstream;

pub use addr::{MachineNets, Prefix, Reach, SystemNets, internet_addr, nets_of_cards, on_this_network};
pub use error::GateError;
pub use gate::{GATE_SNIFF, GateOptions, HlsGate, MAX_GATE_PLAYLIST, Refuse, Rewrite, parse_ffmpeg_headers};
pub use guard::{SCRAMBLED_REASON, head_is_scrambled};
pub use hls::{HlsAttr, hls_key_protection, keeps_tag, looks_like_hls, looks_like_manifest, parse_hls_attrs};
pub use names::MAX_GATE_NAMES;
pub use open::{StreamInput, check_playable, gate_input};
pub use upstream::{Body, BoxFuture, NetClient, Upstream, UpstreamError, UpstreamRequest, UpstreamResponse};
