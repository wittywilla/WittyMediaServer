// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What can go wrong making karaoke.

/// Why something karaoke was asked to do didn't happen.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The owner's separator command can't be used.
    #[error("the stem separator's command needs both {{input}} and {{output}}")]
    Command,
    /// There is no difference between the channels of a mono song.
    #[error("this song is mono, so there are no two channels to take from each other")]
    Mono,
    /// There is no FFmpeg.
    #[error("FFmpeg isn't available")]
    NoFfmpeg,
    /// The separator ran and couldn't do this song.
    #[error("the separator couldn't do this song: {0}")]
    Song(String),
    /// The separator itself stopped or couldn't be started.
    #[error("the separator stopped: {0}")]
    Separator(String),
    /// An upload over the limit.
    #[error("that file is too big")]
    TooBig,
    /// An upload that isn't audio.
    #[error("that isn't a kind of file this takes")]
    BadType,
    /// A stem name that isn't one.
    #[error("that name isn't one this takes")]
    BadName,
    /// FFmpeg, ffprobe or another program.
    #[error(transparent)]
    Media(#[from] wms_media::MediaError),
    /// The disk.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// A result with this crate's error.
pub type Result<T> = std::result::Result<T, Error>;
