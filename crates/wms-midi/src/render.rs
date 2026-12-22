// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A song as a stream of sound, made only as fast as it is read.

use std::io::{self, Read, Write};
use std::sync::Arc;

use crate::SAMPLE_RATE;
use crate::song::{Event, Song};
use crate::synth::{BLOCK, Synth};

/// Sound after the last event, for notes to die away in.
const TAIL: u32 = SAMPLE_RATE * 2;
/// Bytes in one frame: two 16-bit samples.
const FRAME_BYTES: usize = 4;

/// A song playing: 16-bit stereo at [`SAMPLE_RATE`], read as frames or as little-endian bytes.
/// Its memory doesn't grow with the song, and dropping it stops the work.
pub struct Renderer {
    events: Arc<[Event]>,
    next: usize,
    frame: u32,
    end: u32,
    total: u32,
    synth: Synth,
    /// Sound is made a block at a time, so it is the same however it is read.
    block: [[i16; 2]; BLOCK],
    filled: usize,
    taken: usize,
    /// A frame a byte read took only part of.
    part: [u8; FRAME_BYTES],
    part_from: usize,
}

impl Song {
    /// The song from its start.
    #[must_use]
    pub fn render(&self) -> Renderer {
        Renderer {
            events: Arc::clone(&self.events),
            next: 0,
            frame: 0,
            end: self.end,
            total: self.end + TAIL,
            synth: Synth::new(),
            block: [[0; 2]; BLOCK],
            filled: 0,
            taken: 0,
            part: [0; FRAME_BYTES],
            part_from: FRAME_BYTES,
        }
    }

    /// Writes the song as a WAV file. It stops at the first write that fails.
    pub fn write_wav(&self, mut to: impl Write) -> io::Result<()> {
        let mut sound = self.render();
        to.write_all(&sound.wav_header())?;
        io::copy(&mut sound, &mut to)?;
        to.flush()
    }
}

impl Renderer {
    /// How many frames the whole song is, known before any is made.
    #[must_use]
    pub fn total_frames(&self) -> u32 {
        self.total
    }

    /// The header that makes the bytes read from the start a WAV file.
    #[must_use]
    pub fn wav_header(&self) -> [u8; 44] {
        let data = self.total * FRAME_BYTES as u32;
        let mut h = [0; 44];
        h[..4].copy_from_slice(b"RIFF");
        h[4..8].copy_from_slice(&(data + 36).to_le_bytes());
        h[8..16].copy_from_slice(b"WAVEfmt ");
        h[16..20].copy_from_slice(&16u32.to_le_bytes());
        h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
        h[22..24].copy_from_slice(&2u16.to_le_bytes()); // channels
        h[24..28].copy_from_slice(&SAMPLE_RATE.to_le_bytes());
        h[28..32].copy_from_slice(&(SAMPLE_RATE * FRAME_BYTES as u32).to_le_bytes());
        h[32..34].copy_from_slice(&(FRAME_BYTES as u16).to_le_bytes());
        h[34..36].copy_from_slice(&16u16.to_le_bytes()); // bits
        h[36..40].copy_from_slice(b"data");
        h[40..44].copy_from_slice(&data.to_le_bytes());
        h
    }

    /// Fills `out` with the next frames, left and right. Returns how many; 0 once the song is over.
    pub fn frames(&mut self, out: &mut [[i16; 2]]) -> usize {
        let mut done = 0;
        while done < out.len() {
            if self.taken == self.filled && !self.make_block() {
                break;
            }
            let n = (self.filled - self.taken).min(out.len() - done);
            out[done..done + n].copy_from_slice(&self.block[self.taken..self.taken + n]);
            self.taken += n;
            done += n;
        }
        done
    }

    /// Plays the events that are due and makes the frames up to the next one. False at the end.
    fn make_block(&mut self) -> bool {
        if self.frame >= self.total {
            return false;
        }
        while let Some(e) = self.events.get(self.next).filter(|e| e.frame <= self.frame) {
            self.synth.apply(e.channel, e.action);
            self.next += 1;
        }
        // A key or pedal still down when the song ends is let go.
        if self.frame == self.end {
            self.synth.release_all();
        }
        let mut until = self.events.get(self.next).map_or(self.total, |e| e.frame.min(self.total));
        if self.frame < self.end {
            until = until.min(self.end);
        }
        let n = ((until - self.frame) as usize).min(BLOCK);
        self.synth.render(&mut self.block[..n]);
        (self.filled, self.taken) = (n, 0);
        self.frame += n as u32;
        true
    }
}

impl Read for Renderer {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut written = 0;
        while written < buf.len() {
            if self.part_from == FRAME_BYTES {
                let mut frame = [[0; 2]];
                if self.frames(&mut frame) == 0 {
                    break;
                }
                (self.part, self.part_from) = (bytes_of(frame[0]), 0);
            }
            let n = (FRAME_BYTES - self.part_from).min(buf.len() - written);
            buf[written..written + n].copy_from_slice(&self.part[self.part_from..self.part_from + n]);
            self.part_from += n;
            written += n;
        }
        Ok(written)
    }
}

fn bytes_of([l, r]: [i16; 2]) -> [u8; FRAME_BYTES] {
    let (l, r) = (l.to_le_bytes(), r.to_le_bytes());
    [l[0], l[1], r[0], r[1]]
}
