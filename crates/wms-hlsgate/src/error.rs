// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What goes wrong, said without the addresses or folders involved.

/// Why a stream can't be put behind the gate, or what its playlist named.
#[derive(Debug, thiserror::Error)]
pub enum GateError {
    /// The gate's loopback listener could not start.
    #[error("the stream can't be checked as it plays: {0}")]
    Listen(#[source] std::io::Error),
    /// A playlist line is not an address at all.
    #[error("a playlist names something that isn't an address")]
    NotAnAddress,
    /// A playlist line is an address, but not a web address.
    #[error("a playlist names something that isn't a web address")]
    NotAWebAddress,
    /// A kind of stream FFmpeg would read past the gate, from a playlist on the internet.
    #[error(
        "this channel is a kind of stream that can't be played from a playlist on the internet. To use it, keep the playlist on your home network, or add it as a single stream"
    )]
    NotFromTheInternet,
}
