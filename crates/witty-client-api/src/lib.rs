// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The client API of WittyMediaServer, for apps.
//!
//! [`types`] and the methods of [`Client`] are generated from the contract in `api/client`. A [`Transport`] carries
//! the requests, so the same calls work over HTTPS and over a peer-to-peer connection.

mod calls;
pub mod check;
mod client;
mod secret;
/// Every type of the contract.
#[rustfmt::skip]
#[path = "types.generated.rs"]
pub mod types;

pub use check::{Invalid, Validate};
pub use client::{Client, Error, Transport};
pub use secret::Secret;

/// Where the API is on every server.
pub const BASE_PATH: &str = "/api/v2";
