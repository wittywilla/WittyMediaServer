// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Voice removal, the quick way: plain signal processing, on stereo sound, in pieces.
//!
//! The sound is cut into short overlapping pieces and each is split into its frequencies. From a
//! frequency is taken only what is the same in both channels, only where voices are (about 120 Hz to
//! 10 kHz, softly at both edges), and only as far as it holds its pitch for a while: a sudden hit, as
//! of a drum, is spread over many frequencies and gone again, and stays. What differs between the
//! channels is untouched, so the result is stereo still. It is approximate: an instrument in the
//! middle and in that range goes with the voice, and reverb spread to the sides stays.
//!
//! Nothing here knows about files or programs: samples go in, samples come out. The server, the
//! browser and the apps all run this one code, so a song sounds the same wherever it is made. Once a
//! [`VoiceRemover`] is made, pushing allocates nothing (when `out` has room): an audio thread can't wait.

use std::collections::VecDeque;
use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

/// The length of one piece, in samples.
const SIZE: usize = 4096;
/// How far one piece starts after the one before.
const HOP: usize = SIZE / 4;
/// The frequencies of one piece.
const BINS: usize = SIZE / 2 + 1;
/// The pieces on each side of one that say whether a frequency holds (about a fifth of a second).
const AROUND: usize = 8;
/// The frequencies on each side of one that say whether a sound is spread wide.
const BESIDE: usize = 8;
/// How much of the pieces before is remembered when the channels are compared.
const MEMORY: f32 = 0.4;
/// Below this share of the whole, the difference between the channels is nothing: the song is mono.
const ONE_CHANNEL: f64 = 1e-5;
/// The pieces held at once, at most.
const HELD: usize = 2 * AROUND + 2;
/// How far behind [`VoiceRemover`] can run, in sample pairs: after this many, every further pair pushed
/// has had one given back.
pub const DELAY: usize = SIZE + AROUND * HOP;

/// How hard it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Strength {
    /// Takes what is clearly in the middle.
    #[default]
    Normal,
    /// Takes more of what is near the middle; may thin the music.
    Strong,
}

impl Strength {
    /// The frequencies it works on, in Hz: none below the first, all from the second to the third,
    /// none above the fourth.
    fn band(self) -> [f32; 4] {
        match self {
            Strength::Normal => [100.0, 160.0, 8_000.0, 12_000.0],
            Strength::Strong => [90.0, 140.0, 10_000.0, 14_000.0],
        }
    }

    /// How sharply what isn't quite in the middle is spared.
    fn sharpness(self) -> i32 {
        match self {
            Strength::Normal => 8,
            Strength::Strong => 3,
        }
    }
}

/// How much of a frequency may be taken, from 0 to 1, with soft edges.
fn weight(hz: f32, [low, full_from, full_to, high]: [f32; 4]) -> f32 {
    let ramp = |x: f32| 0.5 - 0.5 * (std::f32::consts::PI * x.clamp(0.0, 1.0)).cos();
    ramp((hz - low) / (full_from - low)) * ramp((high - hz) / (high - full_to))
}

fn median(values: &mut [f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let middle = values.len() / 2;
    *values.select_nth_unstable_by(middle, f32::total_cmp).1
}

/// One piece, as frequencies.
struct Frame {
    left: Vec<Complex<f32>>,
    right: Vec<Complex<f32>>,
    /// How strong the middle is at each.
    middle: Vec<f32>,
}

impl Frame {
    fn new() -> Frame {
        let empty = || vec![Complex::default(); BINS];
        Frame { left: empty(), right: empty(), middle: vec![0.0; BINS] }
    }
}

/// Takes the voice out of stereo sound given to it a piece at a time. It holds well under a second of
/// sound, however long the song is, and gives back exactly as many samples as it was given, lined up
/// with them.
pub struct VoiceRemover {
    amount: f32,
    strength: Strength,
    forward: Arc<dyn RealToComplex<f32>>,
    back: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
    weight: Vec<f32>,
    input: [Vec<f32>; 2],
    frames: VecDeque<Frame>,
    /// The place in `frames` of the next one to give back.
    next: usize,
    /// The channels compared, over the last few pieces: what they share, and what they hold.
    shared: Vec<f32>,
    held: Vec<f32>,
    overlap: [Vec<f32>; 2],
    /// Samples of the silence put before the song that are still to be dropped.
    skip: usize,
    taken: usize,
    given: usize,
    difference: f64,
    total: f64,
    /// Buffers used again for every piece, so that pushing allocates nothing.
    spare: Vec<Frame>,
    mask: Vec<f32>,
    spectrum: Vec<Complex<f32>>,
    samples: Vec<f32>,
    forward_scratch: Vec<Complex<f32>>,
    back_scratch: Vec<Complex<f32>>,
}

impl std::fmt::Debug for VoiceRemover {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceRemover").field("amount", &self.amount).field("strength", &self.strength).finish()
    }
}

impl VoiceRemover {
    /// For sound at `rate` samples a second. `amount` is how much of what is found is taken, from 0
    /// (nothing) to 1 (all of it).
    #[must_use]
    pub fn new(rate: u32, amount: f32, strength: Strength) -> VoiceRemover {
        let mut planner = RealFftPlanner::<f32>::new();
        // The square root of a Hann window, used going in and coming out.
        let window = (0..SIZE).map(|n| (std::f32::consts::PI * n as f32 / SIZE as f32).sin()).collect();
        let band = strength.band();
        let forward = planner.plan_fft_forward(SIZE);
        let back = planner.plan_fft_inverse(SIZE);
        let forward_scratch = forward.make_scratch_vec();
        let back_scratch = back.make_scratch_vec();
        // Room for what waits and for a generous piece pushed at once.
        let waiting = || {
            let mut channel = Vec::with_capacity(4 * SIZE);
            channel.resize(SIZE - HOP, 0.0);
            channel
        };
        VoiceRemover {
            amount: amount.clamp(0.0, 1.0),
            strength,
            forward,
            back,
            window,
            weight: (0..BINS).map(|k| weight(k as f32 * rate as f32 / SIZE as f32, band)).collect(),
            input: [waiting(), waiting()],
            frames: VecDeque::with_capacity(HELD),
            next: 0,
            shared: vec![0.0; BINS],
            held: vec![0.0; BINS],
            overlap: [vec![0.0; SIZE], vec![0.0; SIZE]],
            skip: SIZE - HOP,
            taken: 0,
            given: 0,
            difference: 0.0,
            total: 0.0,
            spare: (0..HELD).map(|_| Frame::new()).collect(),
            mask: vec![0.0; BINS],
            spectrum: vec![Complex::default(); BINS],
            samples: vec![0.0; SIZE],
            forward_scratch,
            back_scratch,
        }
    }

    /// Changes how much is taken, from 0 to 1, from the next piece on. The pieces overlap, so it moves
    /// smoothly while a song plays. A value that isn't a number is ignored.
    pub fn set_amount(&mut self, amount: f32) {
        if amount.is_finite() {
            self.amount = amount.clamp(0.0, 1.0);
        }
    }

    /// Forgets the sound so far, as after a seek. The amount and strength stay.
    pub fn reset(&mut self) {
        for channel in &mut self.input {
            channel.clear();
            channel.resize(SIZE - HOP, 0.0);
        }
        while let Some(frame) = self.frames.pop_front() {
            self.spare.push(frame);
        }
        self.shared.fill(0.0);
        self.held.fill(0.0);
        for channel in &mut self.overlap {
            channel.fill(0.0);
        }
        (self.next, self.taken, self.given, self.skip) = (0, 0, 0, SIZE - HOP);
        (self.difference, self.total) = (0.0, 0.0);
    }

    /// Takes interleaved stereo samples and adds to `out` what is ready, interleaved too. It runs a
    /// little behind; [`VoiceRemover::finish`] gives the rest.
    pub fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        for pair in samples.as_chunks::<2>().0 {
            let (l, r) = (f64::from(pair[0]), f64::from(pair[1]));
            self.difference += (l - r) * (l - r);
            self.total += l * l + r * r;
            self.input[0].push(pair[0]);
            self.input[1].push(pair[1]);
        }
        self.taken += samples.len() / 2;
        self.work(out);
    }

    /// The end of the song: adds what is left to `out`.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        for channel in &mut self.input {
            channel.resize(channel.len() + SIZE, 0.0);
        }
        self.work(out);
        while self.next < self.frames.len() {
            self.give(out);
        }
    }

    /// Whether both channels have carried the same sound so far, as a mono song does: there is then
    /// no telling the voice from the music.
    #[must_use]
    pub fn is_one_channel(&self) -> bool {
        self.total > 0.0 && self.difference <= self.total * ONE_CHANNEL
    }

    fn work(&mut self, out: &mut Vec<f32>) {
        let mut at = 0;
        while self.input[0].len() >= at + SIZE {
            let mut frame = self.spare.pop().unwrap_or_else(Frame::new);
            self.spectrum_of(0, at, &mut frame.left);
            self.spectrum_of(1, at, &mut frame.right);
            for ((middle, l), r) in frame.middle.iter_mut().zip(&frame.left).zip(&frame.right) {
                *middle = (l + r).norm() * 0.5;
            }
            self.frames.push_back(frame);
            at += HOP;
            if self.frames.len() > self.next + AROUND {
                self.give(out);
            }
        }
        for channel in &mut self.input {
            channel.drain(..at);
        }
    }

    fn spectrum_of(&mut self, channel: usize, at: usize, into: &mut [Complex<f32>]) {
        for ((sample, s), w) in self.samples.iter_mut().zip(&self.input[channel][at..at + SIZE]).zip(&self.window) {
            *sample = s * w;
        }
        // The lengths are the plan's own, so this can't fail.
        let _ = self.forward.process_with_scratch(&mut self.samples, into, &mut self.forward_scratch);
    }

    /// How much to take from each frequency of the next piece.
    fn find_mask(&mut self) {
        let frame = &self.frames[self.next];
        let first = self.next.saturating_sub(AROUND);
        let last = (self.next + AROUND + 1).min(self.frames.len());
        self.mask.fill(0.0);
        let (mut over_time, mut over_bins) = ([0.0; 2 * AROUND + 1], [0.0; 2 * BESIDE + 1]);
        for k in 0..BINS {
            let (l, r) = (frame.left[k], frame.right[k]);
            self.shared[k] = MEMORY * self.shared[k] + (1.0 - MEMORY) * (l * r.conj()).re;
            self.held[k] = MEMORY * self.held[k] + (1.0 - MEMORY) * (l.norm_sqr() + r.norm_sqr());
            if self.weight[k] <= 0.0 || self.held[k] <= f32::MIN_POSITIVE {
                continue;
            }
            // 1 when both channels are the same, 0 when the sound is on one side only.
            let same = (2.0 * self.shared[k] / self.held[k]).clamp(0.0, 1.0);
            let take = self.amount * self.weight[k] * same.powi(self.strength.sharpness());
            // Too little to hear: the two medians aren't worth their time.
            if take < 0.01 {
                continue;
            }
            let count = last - first;
            for (slot, other) in over_time.iter_mut().zip(self.frames.range(first..last)) {
                *slot = other.middle[k];
            }
            let holds = median(&mut over_time[..count]);
            let (low, high) = (k.saturating_sub(BESIDE), (k + BESIDE + 1).min(BINS));
            over_bins[..high - low].copy_from_slice(&frame.middle[low..high]);
            let spread = median(&mut over_bins[..high - low]);
            let both = holds * holds + spread * spread;
            let mut steady = if both > 0.0 { holds * holds / both } else { 0.0 };
            if self.strength == Strength::Strong {
                steady = steady.sqrt();
            }
            self.mask[k] = take * steady;
        }
    }

    /// Takes the voice out of the next piece and adds what is then complete to `out`.
    fn give(&mut self, out: &mut Vec<f32>) {
        self.find_mask();
        // Two for the windows' overlap, SIZE for the transform.
        let scale = 1.0 / (2.0 * SIZE as f32);
        for channel in 0..2 {
            let frame = &self.frames[self.next];
            let sides = frame.left.iter().zip(&frame.right).zip(&self.mask);
            for (bin, ((l, r), m)) in self.spectrum.iter_mut().zip(sides) {
                let taken = (*l + *r) * (0.5 * m);
                *bin = if channel == 0 { *l - taken } else { *r - taken };
            }
            let _ = self.back.process_with_scratch(&mut self.spectrum, &mut self.samples, &mut self.back_scratch);
            for ((sum, s), w) in self.overlap[channel].iter_mut().zip(&self.samples).zip(&self.window) {
                *sum += s * w * scale;
            }
        }
        for n in 0..HOP {
            if self.skip > 0 {
                self.skip -= 1;
            } else if self.given < self.taken {
                out.push(self.overlap[0][n]);
                out.push(self.overlap[1][n]);
                self.given += 1;
            }
        }
        for channel in &mut self.overlap {
            channel.copy_within(HOP.., 0);
            channel[SIZE - HOP..].fill(0.0);
        }
        self.next += 1;
        while self.next > AROUND {
            if let Some(frame) = self.frames.pop_front() {
                self.spare.push(frame);
            }
            self.next -= 1;
        }
    }
}

/// The whole of a short piece of interleaved stereo sound with the voice taken out.
#[must_use]
pub fn remove_voice(samples: &[f32], rate: u32, amount: f32, strength: Strength) -> Vec<f32> {
    let mut remover = VoiceRemover::new(rate, amount, strength);
    let mut out = Vec::with_capacity(samples.len());
    remover.push(samples, &mut out);
    remover.finish(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;
    const BOTH: [Strength; 2] = [Strength::Normal, Strength::Strong];

    fn tone(hz: f32, n: usize) -> f32 {
        0.4 * (std::f32::consts::TAU * hz * n as f32 / RATE as f32).sin()
    }

    /// Two seconds of stereo, each channel by its own rule.
    fn sound(left: impl Fn(usize) -> f32, right: impl Fn(usize) -> f32) -> Vec<f32> {
        (0..2 * RATE as usize).flat_map(|n| [left(n), right(n)]).collect()
    }

    /// The strength of one tone in one channel, in dB, leaving out the first and last half second.
    fn level(samples: &[f32], channel: usize, hz: f32) -> f32 {
        let (from, to) = (RATE as usize / 2, RATE as usize * 3 / 2);
        let (mut sin, mut cos) = (0.0f64, 0.0f64);
        for n in from..to {
            let angle = std::f64::consts::TAU * f64::from(hz) * n as f64 / f64::from(RATE);
            sin += f64::from(samples[2 * n + channel]) * angle.sin();
            cos += f64::from(samples[2 * n + channel]) * angle.cos();
        }
        (20.0 * ((sin.hypot(cos) * 2.0 / (to - from) as f64).max(1e-9)).log10()) as f32
    }

    fn furthest(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn a_tone_in_the_middle_and_in_the_voice_range_goes_down_by_twenty_decibels() {
        let song = sound(|n| tone(1_000.0, n), |n| tone(1_000.0, n));
        for strength in BOTH {
            let out = remove_voice(&song, RATE, 1.0, strength);
            assert_eq!(out.len(), song.len());
            let down = level(&song, 0, 1_000.0) - level(&out, 0, 1_000.0);
            assert!(down > 20.0, "{strength:?}: {down} dB");
        }
    }

    #[test]
    fn a_tone_on_one_side_stays_and_stereo_stays_stereo() {
        let song = sound(|n| tone(700.0, n), |n| tone(2_500.0, n));
        for strength in BOTH {
            let out = remove_voice(&song, RATE, 1.0, strength);
            for (channel, hz, other) in [(0, 700.0, 2_500.0), (1, 2_500.0, 700.0)] {
                let moved = level(&out, channel, hz) - level(&song, channel, hz);
                assert!(moved.abs() < 0.5, "{strength:?} {hz}: {moved} dB");
                assert!(level(&out, channel, other) < -50.0, "{strength:?}: {other} came across");
            }
        }
    }

    #[test]
    fn what_is_beside_the_middle_stays_while_the_middle_goes() {
        let song = sound(|n| tone(1_000.0, n) + tone(3_000.0, n), |n| tone(1_000.0, n));
        let out = remove_voice(&song, RATE, 1.0, Strength::Normal);
        assert!(level(&song, 0, 1_000.0) - level(&out, 0, 1_000.0) > 20.0);
        assert!((level(&out, 0, 3_000.0) - level(&song, 0, 3_000.0)).abs() < 0.5);
    }

    #[test]
    fn bass_in_the_middle_stays() {
        let song = sound(|n| tone(60.0, n), |n| tone(60.0, n));
        for strength in BOTH {
            let out = remove_voice(&song, RATE, 1.0, strength);
            let moved = level(&out, 0, 60.0) - level(&song, 0, 60.0);
            assert!(moved.abs() < 1.0, "{strength:?}: {moved} dB");
        }
    }

    #[test]
    fn a_sudden_hit_in_the_middle_stays() {
        let hit = |n: usize| if n == RATE as usize { 0.9 } else { 0.0 };
        let song = sound(hit, hit);
        for strength in BOTH {
            let out = remove_voice(&song, RATE, 1.0, strength);
            let left = out[2 * RATE as usize];
            assert!(left > 0.8, "{strength:?}: {left}");
        }
    }

    #[test]
    fn silence_stays_silence_and_nothing_taken_is_the_song_itself() {
        let quiet = sound(|_| 0.0, |_| 0.0);
        assert!(remove_voice(&quiet, RATE, 1.0, Strength::Strong).iter().all(|s| *s == 0.0));
        let song = sound(|n| tone(1_000.0, n), |n| tone(1_000.0, n) + tone(300.0, n));
        let same = remove_voice(&song, RATE, 0.0, Strength::Normal);
        assert_eq!(same.len(), song.len());
        assert!(furthest(&same, &song) < 1e-4);
    }

    #[test]
    fn pieces_of_any_size_give_what_the_whole_gives() {
        let song = sound(|n| tone(1_000.0, n), |n| tone(440.0, n));
        let whole = remove_voice(&song, RATE, 1.0, Strength::Normal);
        let mut remover = VoiceRemover::new(RATE, 1.0, Strength::Normal);
        let mut out = Vec::new();
        for piece in song.chunks(2 * 777) {
            remover.push(piece, &mut out);
        }
        remover.finish(&mut out);
        assert_eq!(out, whole);
        assert!(!remover.is_one_channel());
    }

    #[test]
    fn after_a_reset_it_is_as_new() {
        let song = sound(|n| tone(1_000.0, n), |n| tone(440.0, n));
        let mut remover = VoiceRemover::new(RATE, 1.0, Strength::Normal);
        remover.push(&song[..30_000], &mut Vec::new());
        remover.reset();
        let mut out = Vec::new();
        remover.push(&song, &mut out);
        remover.finish(&mut out);
        assert_eq!(out, remove_voice(&song, RATE, 1.0, Strength::Normal));
    }

    #[test]
    fn the_same_sound_in_both_channels_is_seen_to_be_mono() {
        let mut remover = VoiceRemover::new(RATE, 1.0, Strength::Normal);
        remover.push(&sound(|n| tone(440.0, n), |n| tone(440.0, n)), &mut Vec::new());
        assert!(remover.is_one_channel());
    }
}
