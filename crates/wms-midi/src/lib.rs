// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! MIDI files read and played: no sound font, no other program, no download.
//!
//! [`Song::parse`] reads a Standard MIDI File (`.mid`, `.midi`, `.kar`) or one wrapped in RIFF (`.rmi`) and
//! places every event on its sample, following tempo changes. [`Song::render`] gives a
//! [`Renderer`], which makes 16-bit stereo sound at [`SAMPLE_RATE`] as it is read: it holds a few
//! dozen voices and no more, and nothing runs while nobody reads. [`Song::write_wav`] writes the
//! whole song as a WAV file.
//!
//! Files are hostile: their size, tracks, events and length are all bounded.

#![cfg_attr(test, allow(clippy::unwrap_used))]

mod render;
mod song;
mod synth;

pub use render::Renderer;
pub use song::{Error, Info, MAX_EVENTS, MAX_FILE_BYTES, MAX_SECONDS, MAX_TRACKS, Song};
pub use synth::MAX_VOICES;

/// Frames a second in the rendered sound.
pub const SAMPLE_RATE: u32 = 44_100;

/// Whether a file's name says it is a MIDI file.
#[must_use]
pub fn is_midi_name(path: &std::path::Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str());
    ext.is_some_and(|e| ["mid", "midi", "kar", "rmi"].iter().any(|m| e.eq_ignore_ascii_case(m)))
}

#[cfg(test)]
mod tests;
