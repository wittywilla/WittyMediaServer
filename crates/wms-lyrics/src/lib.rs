// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Song lyrics.
//!
//! * [`lrc`] reads and writes timed (LRC) and plain lyrics; [`text`] turns a file's bytes into text, whatever its
//!   encoding; [`tags`] reads the lyrics a song carries inside it, and [`beside`] the file next to it.
//! * [`online`] asks LRCLIB, the owner's mirror of it and Musixmatch, only when the owner has turned that on.
//! * [`listen`] times lyrics by listening to the song.
//! * [`service`] puts them in order (a correction, the song's `.wittyaudio`, the file beside the song, the song's own
//!   tags, online) and keeps corrections, lookups, offsets and learned timing in the database.
//!
//! Files and answers from the internet are not trusted: every reader has limits on what it reads.

#![cfg_attr(test, allow(clippy::unwrap_used))]

pub mod beside;
pub mod listen;
pub mod lrc;
pub mod online;
pub mod service;
pub mod settings;
mod store;
pub mod tags;
pub mod text;

pub use lrc::{Doc, Line, Word};
pub use service::{Answer, Companion, Lyrics, Song, Source, Timing};
pub use settings::Settings;
pub use store::area;

/// The most lyrics text worth reading or keeping. The longest real songs come nowhere near it.
pub const MAX_BYTES: usize = 256 << 10;

/// The most lines, so that a hostile file can't make a very long list.
pub const MAX_LINES: usize = 5000;

/// What can go wrong.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// What was asked isn't right.
    #[error("{0}")]
    Invalid(&'static str),
    /// Online lyrics aren't turned on, or not that source.
    #[error("{0}")]
    Off(&'static str),
    /// An online source couldn't answer.
    #[error(transparent)]
    Online(#[from] online::OnlineError),
    /// The database failed.
    #[error(transparent)]
    Database(#[from] wms_db::rusqlite::Error),
    /// The database's work was cut off.
    #[error(transparent)]
    Db(#[from] wms_db::Error),
}
