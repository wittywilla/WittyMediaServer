// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! OPL tunes, read and played by `opal_nrp`. Each holds one song.

use std::io::Write;

use opal_nrp::music::Player;

use crate::{Error, Info, SAMPLE_RATE, latin1, time, wav_header};

/// The longest one OPL tune plays: what comes later is left out.
const MAX_SONG_SECONDS: u32 = 10 * 60;
/// The longest title or author kept, in bytes of the file.
const MAX_TEXT: usize = 128;
/// Frames made at a time.
const CHUNK: usize = 4096;

#[derive(Debug)]
pub(crate) struct Adlib {
    name: String,
    bytes: Vec<u8>,
    frames: u32,
}

impl Adlib {
    pub(crate) fn parse(name: &str, bytes: Vec<u8>) -> Result<(Adlib, Info), Error> {
        let mut player = player(name, &bytes)?;
        // Found without making the sound.
        player.seek_frames(u64::from(MAX_SONG_SECONDS * SAMPLE_RATE));
        let frames = u32::try_from(player.position_frames()).map_err(|_| Error::Damaged)?;
        // Nothing but the quarter second a player adds after its last event.
        if frames <= SAMPLE_RATE / 2 {
            return Err(Error::Damaged);
        }
        let (title, author) = said(&bytes);
        let info = Info { title, author, year: None, duration: time(u64::from(frames)), chapters: Vec::new() };
        Ok((Adlib { name: name.to_string(), bytes, frames }, info))
    }

    pub(crate) fn write_wav(&self, to: &mut impl Write) -> Result<(), Error> {
        let mut player = player(&self.name, &self.bytes)?;
        to.write_all(&wav_header(self.frames, 2))?;
        let mut samples = [0i16; 2 * CHUNK];
        let mut bytes = [0u8; 4 * CHUNK];
        let mut left = self.frames as usize;
        while left > 0 {
            let frames = left.min(CHUNK);
            player.fill(&mut samples[..2 * frames]);
            for (to, sample) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(&samples[..2 * frames]) {
                *to = sample.to_le_bytes();
            }
            to.write_all(&bytes[..4 * frames])?;
            left -= frames;
        }
        Ok(())
    }
}

fn player(name: &str, bytes: &[u8]) -> Result<Player, Error> {
    // VGM logs belong to the game music reader, whatever they are called.
    if bytes.starts_with(b"Vgm ") {
        return Err(Error::NotATune);
    }
    let mut player = Player::new(name, bytes.to_vec(), SAMPLE_RATE).map_err(|_| Error::NotATune)?;
    player.set_max_loops(Some(0));
    Ok(player)
}

/// The title and author, in the two formats that have a place for them.
fn said(bytes: &[u8]) -> (String, String) {
    let text = |at: usize| {
        let rest = bytes.get(at..).unwrap_or_default();
        latin1(&rest[..rest.len().min(MAX_TEXT)])
    };
    let word = |at: usize| bytes.get(at..at + 2).map_or(0, |b| usize::from(u16::from_le_bytes([b[0], b[1]])));
    if bytes.starts_with(b"CTMF") {
        let at = |place: usize| Some(word(place)).filter(|&o| o > 0).map(text).unwrap_or_default();
        (at(0x0e), at(0x10))
    } else if bytes.starts_with(b"RAD by REALiTY!!") {
        let (version, flags) = (bytes.get(16).copied().unwrap_or(0), bytes.get(17).copied().unwrap_or(0));
        let title = match version {
            // 1.0: a description only where the flag says so.
            0x10 if flags & 0x80 != 0 => text(18),
            // 2.1: always there, after the tempo where the flag says there is one.
            0x21 => text(if flags & 0x20 != 0 { 20 } else { 18 }),
            _ => String::new(),
        };
        (title, String::new())
    } else {
        (String::new(), String::new())
    }
}
