// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Karaoke: the music of a song without its voice.
//!
//! The quick way ([`voice`], run by [`approx`]) is signal processing of our own, cheap enough for a
//! small machine and always labelled as approximate. Whoever runs the server may instead name a program
//! of their own that takes a song apart ([`command`]). What the server makes is a cache with a size cap
//! ([`cache`]); the owner's own stems, beside the song or uploaded, are never counted or removed
//! ([`stems`]).
//!
//! [`Karaoke`] is the whole feature as the server uses it. Nothing runs while there is nothing to do:
//! the queue's runner ends when the queue is empty.

pub mod approx;
pub mod cache;
pub mod command;
mod error;
pub mod keep;
mod queue;
mod run;
pub mod separate;
pub mod service;
pub mod stems;
pub mod voice;

pub use command::CommandLine;
pub use error::{Error, Result};
pub use service::{Ask, Config, Karaoke, Pick, SettingError, Settings, Song, State, Status, Way, check_setting};
pub use stems::{Source, Stem};
