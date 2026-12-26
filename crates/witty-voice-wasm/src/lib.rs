// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! [`witty_voice`] as WebAssembly with a plain C-like interface, so that an `AudioWorklet` can call it
//! with no generated glue. It needs nothing imported.
//!
//! Make a remover with [`voice_create`], write up to [`CAPACITY`] sample pairs into its input buffer,
//! call [`voice_push`], and read as many from its output buffer. Both buffers are 32-bit floats, one
//! channel after the other: the left at the start, the right [`CAPACITY`] values further on. What comes
//! out is the song [`voice_latency`] sample pairs late, with silence first. Nothing is allocated after
//! [`voice_create`], so the buffers stay where they are until another remover is made (which may move
//! the memory: make the views again then).

// The exported names only (see Cargo.toml); there is no unsafe block.
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::collections::VecDeque;

use witty_voice::{DELAY, Strength, VoiceRemover};

/// The most sample pairs one push takes; also where the right channel starts in a buffer.
pub const CAPACITY: usize = 4096;

struct Player {
    remover: VoiceRemover,
    input: Vec<f32>,
    output: Vec<f32>,
    /// The input, interleaved, and what the remover gave back for it.
    mixed: Vec<f32>,
    made: Vec<f32>,
    /// What is waiting to be heard, interleaved.
    waiting: VecDeque<f32>,
}

impl Player {
    fn new(rate: u32, strength: Strength) -> Player {
        // Room for the delay, one full push, and what a push can set free beyond it.
        let room = 2 * (DELAY + 2 * CAPACITY);
        let mut waiting = VecDeque::with_capacity(room);
        waiting.resize(2 * DELAY, 0.0);
        Player {
            remover: VoiceRemover::new(rate, 1.0, strength),
            input: vec![0.0; 2 * CAPACITY],
            output: vec![0.0; 2 * CAPACITY],
            mixed: Vec::with_capacity(2 * CAPACITY),
            made: Vec::with_capacity(room),
            waiting,
        }
    }

    fn push(&mut self, frames: usize) -> usize {
        let frames = frames.min(CAPACITY);
        let (left, right) = self.input.split_at(CAPACITY);
        self.mixed.clear();
        self.mixed.extend(left[..frames].iter().zip(&right[..frames]).flat_map(|(l, r)| [*l, *r]));
        self.made.clear();
        self.remover.push(&self.mixed, &mut self.made);
        self.waiting.extend(self.made.iter().copied());
        let (left, right) = self.output.split_at_mut(CAPACITY);
        for (l, r) in left[..frames].iter_mut().zip(&mut right[..frames]) {
            *l = self.waiting.pop_front().unwrap_or(0.0);
            *r = self.waiting.pop_front().unwrap_or(0.0);
        }
        frames
    }

    fn reset(&mut self) {
        self.remover.reset();
        self.waiting.clear();
        self.waiting.resize(2 * DELAY, 0.0);
        self.output.fill(0.0);
    }
}

thread_local! {
    /// The removers there are; a handle is one more than the place.
    static PLAYERS: RefCell<Vec<Option<Player>>> = const { RefCell::new(Vec::new()) };
}

/// Runs `f` on the remover of a handle; `missing` when there is none.
fn with<T>(handle: u32, missing: T, f: impl FnOnce(&mut Player) -> T) -> T {
    PLAYERS.with_borrow_mut(|players| {
        let place = (handle as usize).checked_sub(1);
        place.and_then(|i| players.get_mut(i)).and_then(Option::as_mut).map_or(missing, f)
    })
}

/// A new remover for sound at `rate` sample pairs a second, taking all it finds; `strong` other than 0
/// takes more. Answers its handle, never 0.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn voice_create(rate: u32, strong: u32) -> u32 {
    let strength = if strong == 0 { Strength::Normal } else { Strength::Strong };
    let player = Player::new(rate.clamp(8_000, 384_000), strength);
    PLAYERS.with_borrow_mut(|players| {
        let place = players.iter().position(Option::is_none).unwrap_or_else(|| {
            players.push(None);
            players.len() - 1
        });
        players[place] = Some(player);
        place as u32 + 1
    })
}

/// Where to write the next sound; null for a handle that isn't one.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn voice_input(handle: u32) -> *mut f32 {
    with(handle, std::ptr::null_mut(), |p| p.input.as_mut_ptr())
}

/// Where what [`voice_push`] made is; null for a handle that isn't one.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn voice_output(handle: u32) -> *const f32 {
    with(handle, std::ptr::null(), |p| p.output.as_ptr())
}

/// Takes `frames` sample pairs from the input buffer and puts as many into the output buffer. Answers
/// how many: `frames`, at most [`CAPACITY`], or 0 for a handle that isn't one.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn voice_push(handle: u32, frames: u32) -> u32 {
    with(handle, 0, |p| p.push(frames as usize) as u32)
}

/// Changes how much of the voice is taken, from 0 to 1, smoothly.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn voice_set_amount(handle: u32, amount: f32) {
    with(handle, (), |p| p.remover.set_amount(amount));
}

/// How late what comes out is, in sample pairs.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn voice_latency(handle: u32) -> u32 {
    with(handle, 0, |_| DELAY as u32)
}

/// 1 when both channels have carried the same sound since the start or the last reset, as a mono
/// song does: there is then nothing to tell the voice by.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn voice_is_mono(handle: u32) -> u32 {
    with(handle, 0, |p| u32::from(p.remover.is_one_channel()))
}

/// Forgets the sound so far, as for a seek.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn voice_reset(handle: u32) {
    with(handle, (), Player::reset);
}

/// Lets a remover go; its handle may be given out again.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn voice_free(handle: u32) {
    PLAYERS.with_borrow_mut(|players| {
        if let Some(place) = (handle as usize).checked_sub(1).and_then(|i| players.get_mut(i)) {
            *place = None;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(pairs: usize) -> Vec<f32> {
        let tone = |hz: f32, n: usize| 0.4 * (std::f32::consts::TAU * hz * n as f32 / 44_100.0).sin();
        (0..pairs).flat_map(|n| [tone(1_000.0, n) + tone(3_000.0, n), tone(1_000.0, n)]).collect()
    }

    /// Plays a song through in pieces of 128, and gives back what came out, interleaved.
    fn play(handle: u32, song: &[f32]) -> Vec<f32> {
        let mut heard = Vec::new();
        for piece in song.as_chunks::<{ 2 * 128 }>().0 {
            with(handle, (), |p| {
                for (i, pair) in piece.as_chunks::<2>().0.iter().enumerate() {
                    (p.input[i], p.input[CAPACITY + i]) = (pair[0], pair[1]);
                }
            });
            assert_eq!(voice_push(handle, 128), 128);
            with(handle, (), |p| {
                heard.extend((0..128).flat_map(|i| [p.output[i], p.output[CAPACITY + i]]));
            });
        }
        heard
    }

    #[test]
    fn pieces_of_128_give_what_the_whole_gives_only_later() {
        let song = song(400 * 128);
        let handle = voice_create(44_100, 0);
        let heard = play(handle, &song);
        let late = 2 * voice_latency(handle) as usize;
        let whole = witty_voice::remove_voice(&song, 44_100, 1.0, Strength::Normal);
        assert!(heard[..late].iter().all(|s| *s == 0.0));
        assert_eq!(heard[late..], whole[..heard.len() - late]);
        voice_reset(handle);
        assert_eq!(play(handle, &song), heard);
        voice_free(handle);
        assert_eq!(voice_push(handle, 128), 0);
    }

    #[test]
    fn nothing_taken_gives_the_input_back() {
        let song = song(200 * 128);
        let handle = voice_create(44_100, 1);
        voice_set_amount(handle, 0.0);
        voice_set_amount(handle, f32::NAN);
        let heard = play(handle, &song);
        let late = 2 * voice_latency(handle) as usize;
        assert!(heard[late..].iter().zip(&song).all(|(a, b)| (a - b).abs() < 1e-4));
        voice_free(handle);
    }
}
