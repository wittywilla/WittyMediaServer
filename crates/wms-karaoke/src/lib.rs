// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Karaoke: the music of a song without its voice.
//!
//! There are two ways to make it. A stem separator (Demucs, Spleeter, audio-separator, or a command
//! the owner wrote) really takes a song apart; it is found on the machine ([`find`]) or, when an
//! administrator asks, installed into the server's own folder ([`install`]). Without one, FFmpeg
//! alone takes one channel from the other ([`approx`]), which is quick enough for a small machine and
//! is always labelled as approximate. What the server makes is a cache with a size cap ([`cache`]);
//! the owner's own stems, beside the song or uploaded, are never counted or removed ([`stems`]).
//!
//! [`Karaoke`] is the whole feature as the server uses it. Nothing runs while there is nothing to do:
//! the queue's runner ends when the queue is empty, and the separator kept running between songs is
//! stopped after an idle time.

pub mod accel;
pub mod approx;
pub mod cache;
pub mod command;
pub mod download;
mod error;
pub mod find;
pub mod install;
pub mod keep;
pub mod packages;
pub mod pins;
mod queue;
mod run;
pub mod separate;
pub mod service;
pub mod stems;
pub mod worker;

pub use accel::Accel;
pub use command::CommandLine;
pub use error::{Error, Result};
pub use find::{Found, Origin, Search};
pub use service::{
    Ask, Config, InstallAnswer, Karaoke, Progress, SeparatorState, SettingError, Settings, Song, State, Status,
    check_setting,
};
pub use stems::{Source, Stem};
