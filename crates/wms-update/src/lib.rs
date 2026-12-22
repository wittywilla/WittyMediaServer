// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Updating the server, and taking it off a computer.
//!
//! **Updating** finds new releases on the project's GitHub releases, checks their signature and checksums, and either
//! replaces the program's own files or downloads the installer for the copy's kind. Nothing is installed unless a
//! built-in key signed the release's checksum list. **Uninstalling** works from a plan of everything of ours that it
//! finds, and removes only what is on the plan.
//!
//! The crate holds the rules and never serves HTTP: the server's routes call [`Updater`].

pub mod apply;
pub mod before_update;
mod error;
pub mod extract;
pub mod fetch;
pub mod installer;
pub mod layout;
mod notes;
mod paths;
mod platform;
pub mod post_update;
pub mod release;
pub mod uninstall;
pub mod updater;
pub mod verify;
pub mod version;
pub mod withdrawn;

#[cfg(test)]
mod tests;

pub use error::{Error, RateLimited};
pub use fetch::Fetcher;
pub use notes::Change;
pub use paths::STAGE_DIR;
pub use updater::{EXIT_RESTART, Info, Method, Phase, Progress, Status, Updater};
