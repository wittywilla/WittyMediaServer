// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Deciding whether a stream goes behind the gate, or can't be played at all.

use url::Url;

use crate::error::GateError;

/// What the gate needs to know of a stream a tuner opened.
#[derive(Debug, Clone, Copy)]
pub struct StreamInput<'a> {
    /// FFmpeg's input options.
    pub input: &'a [String],
    /// The stream is read by the server itself rather than by FFmpeg.
    pub has_reader: bool,
    /// The stream was checked when it opened.
    pub verified: bool,
    /// The stream is looked at again as it plays.
    pub has_recheck: bool,
}

/// Finds the address in FFmpeg's options for a stream worth putting behind the gate: an HTTP stream
/// that isn't a DASH manifest, which has its own way of being checked on opening and which FFmpeg
/// resolves in ways a playlist rewrite can't follow.
pub fn gate_input(stream: &StreamInput<'_>) -> Option<String> {
    if stream.has_reader || (stream.verified && !stream.has_recheck) {
        return None;
    }
    let i = stream.input.iter().position(|a| a == "-i").filter(|i| i + 1 < stream.input.len())?;
    let addr = &stream.input[i + 1];
    let url = Url::parse(addr).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| addr.clone())
}

/// What FFmpeg would read by itself, a DASH manifest being the one kind left, could lead it
/// anywhere. From a list on the internet, that isn't on offer: `home` says where the list is,
/// `gated` whether [`gate_input`] found the stream a place behind the gate.
pub fn check_playable(home: bool, gated: bool, has_reader: bool) -> Result<(), GateError> {
    if !home && !gated && !has_reader {
        return Err(GateError::NotFromTheInternet);
    }
    Ok(())
}
