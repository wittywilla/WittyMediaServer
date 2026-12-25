// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The helper that holds the server's peer to peer node, and the same node for the desktop app.
//!
//! The server doesn't link libp2p: it starts this program, only while the owner has peer to peer on, and talks to it in
//! JSON lines on its standard input and output (`wms_p2p::control`). The helper forwards each device's stream to the
//! server's loopback port with the headers that say who the device is (`wms_p2p::SECRET_HEADER` and friends).
//!
//! - [`server`]: server mode, the control loop.
//! - [`client`]: showing an invite, client mode, and the device's side of a code.
//! - [`joiner`]: `join`, a device showing a code.
//! - [`tv`]: setting up a TV on the same network from a phone (`give`, and the TV's side of it).
//! - [`node`]: the libp2p node both use.

pub mod builtin;
pub mod client;
pub mod forward;
pub mod frame;
pub mod introducers;
pub mod joiner;
pub mod node;
pub mod pinholes;
pub mod portmap;
pub mod reach;
pub mod registrar;
pub mod selftest;
pub mod server;
pub mod shared;
mod slow;
pub mod streams;
pub mod tv;
pub mod wire;

/// The helper's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The version of the line protocol the apps speak to this program (`version` prints it). 2: `join`, and `relayReady`
/// in answers. 3: `give`, and a TV that shows a code can be set up from a phone nearby.
/// 4: `systemNearby`, for systems where the app itself has to announce and look.
pub const APP_PROTOCOL: u32 = 4;
