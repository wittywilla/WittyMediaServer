// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The program's one outgoing HTTP and HTTPS client.
//!
//! The update check, the module store, metadata lookups, module egress, notifications and certificate ordering all go
//! through this crate, so the program carries one small client and not several. It speaks HTTP/1.1 only (one
//! connection per request, so nothing idles), trusts the computer's own certificate store, and follows the usual
//! proxy settings of the environment.

mod body;
mod client;
mod error;
mod proxy;
mod reach;
mod redirect;
/// The shared TLS setup, for the HTTP client and for other protocols that run over TLS (mail).
pub mod tls;

pub use body::Body;
pub use client::{AddressFilter, Client, Options, ProxyMode, Request, Response};
pub use error::Error;
pub use proxy::ProxyConfig;
pub use reach::{is_owner_reachable, is_public, wraps_link_local};
pub use redirect::Redirects;
