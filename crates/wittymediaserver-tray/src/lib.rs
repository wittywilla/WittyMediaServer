// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The tray and menu-bar app: the icon a person opens to start and stop the server, open its pages, find its folder and
//! log, and have it start at login. It runs the server as a child process and talks to it over HTTP on this computer.
//!
//! Everything that decides something is plain data and functions, tested without a screen:
//!
//! * [`menu`]: given how the server stands, which rows, what they say, and whether they can be chosen.
//! * [`machine`]: events in (menu choice, server ended, health answer), effects out (start, stop with a reason, open).
//! * [`autostart`], [`desktop`], [`icon`], [`stop`], [`probe`], [`another`], [`output`], [`launcher`]: the pieces.
//! * [`driver`]: does the effects, and drives any window code that implements [`driver::Ui`].
//!
//! The window code itself is in the `gui` feature (`app`), which pulls in the `tray-icon` library.

#![cfg_attr(test, allow(clippy::unwrap_used))]

pub mod another;
pub mod autostart;
pub mod desktop;
pub mod driver;
pub mod icon;
pub mod launcher;
pub mod machine;
pub mod menu;
pub mod output;
pub mod probe;
pub mod single;
pub mod stop;

#[cfg(feature = "gui")]
pub mod app;

/// This app's version, shown in the About row.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
