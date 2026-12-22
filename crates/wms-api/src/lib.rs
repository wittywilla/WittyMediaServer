// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's side of the client API, generated from the contract in `api/client`.
//!
//! [`server`] has a trait for each area and the router. An operation that's in the contract and isn't implemented
//! doesn't compile, unless the contract says it's planned. The router checks who's calling, the size of the body and
//! every limit in the contract before a handler runs.

pub mod rt;
/// The generated traits, router and table of operations.
#[rustfmt::skip]
#[path = "server.generated.rs"]
pub mod server;

pub use rt::{Auth, Host, Operation, Outcome, Problem, Reply, Written};
pub use server::{OPERATIONS, router};

/// The contract, as one OpenAPI 3.1 document.
pub const CONTRACT: &str = include_str!("contract.generated.json");
