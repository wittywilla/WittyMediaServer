// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Remote access: who a request really comes from, HTTPS certificates, the
//! router's port forwarding, and being found on the home network.
//!
//! This crate holds rules and sockets, never HTTP routes. The HTTP layer asks
//! [`Policy::resolve`] who sent a request, wraps response bodies with
//! [`throttle::ThrottledBody`], counts connections with [`connlimit::ConnLimit`], and hands
//! accepted encrypted connections to its own server through [`https::Https`].
//!
//! Nothing here runs until it is asked to, and nothing wakes up while idle: every wait is a
//! socket or a timer that is due at a known time.

#![cfg_attr(test, allow(clippy::unwrap_used))]

pub mod connlimit;
pub mod discovery;
pub mod https;
pub mod ifaces;
pub mod net;
pub mod p2p;
pub mod portmap;
pub mod service;
pub mod settings;
pub mod throttle;
pub mod words;

pub mod acme;
pub mod certs;

pub use service::{AREA, STEPS};

/// This crate's area of the database. A backup is only restored into a server that lists it.
pub fn area() -> wms_db::Area {
    wms_db::Area::new(AREA, STEPS)
}

