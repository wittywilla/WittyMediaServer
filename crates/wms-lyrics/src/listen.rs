// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Timing lyrics by listening.
//!
//! Timed lyrics are often timed against another release of the song, so every line is early or late by the same
//! amount. This finds the amount: one pass of FFmpeg at telephone quality gives a curve of how loud the voice is,
//! twenty points a second, and the line starts are moved (at most two seconds either way) to where the voice starts.
//! A move is used only when it clearly stands out: lines left where they were cost nothing, lines moved wrongly
//! spoil the song.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;
use wms_media::{Child, file_input, proc};

use crate::lrc::Line;

/// One step of the curve, and of the move.
pub const STEP_MS: i64 = 50;
/// How far the lines may be moved, either way.
pub const RANGE_MS: i64 = 2000;
/// The version of the way of listening: raised when it changes, so older answers are made again.
pub const VERSION: i64 = 1;
const RATE: usize = 8000;
/// The most of a song listened to.
const MAX_SECONDS: &str = "900";
const TIMEOUT: Duration = Duration::from_secs(120);
/// How much of the best fit has to be more than a typical one.
const SURE: f64 = 0.5;
/// How near any other fit may come.
const RUNNER_UP: f64 = 0.75;
/// Fewer lines than this is too little to go on.
pub const MIN_LINES: usize = 4;
const MAX_STARTS: usize = 400;

/// For each step of 16-bit stereo sound, how much of what is heard is in the middle of the mix, where a singer
/// almost always is, beyond what is at the sides.
#[derive(Debug, Default)]
pub struct Curve {
    points: Vec<f32>,
    mid: f64,
    side: f64,
    n: usize,
    carry: Vec<u8>,
}

impl Curve {
    /// Takes the next bytes of little-endian samples, left then right, at 8 kHz.
    pub fn feed(&mut self, bytes: &[u8]) {
        let per = RATE * STEP_MS as usize / 1000;
        let mut data = std::mem::take(&mut self.carry);
        data.extend_from_slice(bytes);
        let mut frames = data.chunks_exact(4);
        for f in &mut frames {
            let (l, r) = (f64::from(i16::from_le_bytes([f[0], f[1]])), f64::from(i16::from_le_bytes([f[2], f[3]])));
            self.mid += ((l + r) / 2.0).powi(2);
            self.side += ((l - r) / 2.0).powi(2);
            self.n += 1;
            if self.n == per {
                let v = (self.mid - 1.2 * self.side).max(0.0) / per as f64;
                self.points.push(v.ln_1p() as f32);
                (self.mid, self.side, self.n) = (0.0, 0.0, 0);
            }
        }
        self.carry = frames.remainder().to_vec();
    }

    /// The curve.
    pub fn points(&self) -> &[f32] {
        &self.points
    }
}

/// What listening found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    /// How far the lines should move later (negative: earlier). 0 when nothing stood out.
    pub offset_ms: i64,
    /// How far the best fit stands out from a typical one, 0 to 1.
    pub sure: f64,
}

/// The starts of the lines that have words.
pub fn line_starts(lines: &[Line]) -> Vec<i64> {
    lines.iter().filter(|l| !l.text.is_empty()).map(|l| l.at_ms).take(MAX_STARTS).collect()
}

/// Where the line starts fit the voice best.
pub fn best_offset(curve: &[f32], starts: &[i64]) -> Heard {
    let nothing = |sure| Heard { offset_ms: 0, sure };
    if curve.len() < 40 || starts.len() < MIN_LINES {
        return nothing(0.0);
    }
    // Where the voice grows: the rise across 150 ms around each point, nothing where it falls.
    let mut rise = vec![0f32; curve.len()];
    for i in 2..curve.len() - 1 {
        rise[i] = (curve[i + 1] - curve[i - 2]).max(0.0);
    }
    let steps = RANGE_MS / STEP_MS;
    // How strongly a voice starts where a line moved `k` steps starts. Whoever timed the line rounded it: the
    // strongest rise within a step either side.
    let at = |t: i64, k: i64| -> f64 {
        let at = t / STEP_MS + k;
        let near = (at - 1..=at + 1).filter_map(|g| usize::try_from(g).ok().and_then(|g| rise.get(g)));
        f64::from(near.fold(0f32, |m, &v| m.max(v)))
    };
    let scores: Vec<f64> = (-steps..=steps).map(|k| starts.iter().map(|&t| at(t, k)).sum()).collect();
    let best = scores.iter().copied().fold(0.0, f64::max);
    // A voice's start is a few steps wide, so several moves often fit equally well: the middle one is meant.
    let ties: Vec<usize> = (0..scores.len()).filter(|&i| scores[i] >= best * (1.0 - 1e-9)).collect();
    let best_at = ties[ties.len() / 2];
    if best <= 0.0 {
        return nothing(0.0);
    }
    let mut sorted = scores.clone();
    sorted.sort_by(f64::total_cmp);
    let sure = (best - sorted[sorted.len() / 2]) / best;
    // The nearest any other fit comes, more than 300 ms from the best.
    let second = scores.iter().enumerate().filter(|(i, _)| i.abs_diff(best_at) > 6).fold(0f64, |m, (_, &v)| m.max(v));
    // A couple of lines can meet a voice by chance: at least half of them have to.
    let k = best_at as i64 - steps;
    let strongest = starts.iter().map(|&t| at(t, k)).fold(0.0, f64::max);
    let met = starts.iter().filter(|&&t| at(t, k) >= strongest / 4.0).count();
    if sure < SURE || second > RUNNER_UP * best || met * 2 < starts.len() {
        return nothing(sure);
    }
    Heard { offset_ms: k * STEP_MS, sure }
}

/// Why a song couldn't be listened to. Nothing is kept then: it may be readable later.
#[derive(Debug, thiserror::Error)]
pub enum ListenError {
    /// FFmpeg couldn't be run or read.
    #[error(transparent)]
    Media(#[from] wms_media::MediaError),
    /// Reading its output failed.
    #[error("reading the sound: {0}")]
    Read(#[from] std::io::Error),
    /// It took too long, or couldn't decode the song.
    #[error("FFmpeg couldn't decode the song")]
    Failed,
}

/// Listens to a song's first sound stream, at low priority, keeping only the curve in memory.
pub async fn curve_of(ffmpeg: &Path, song: &Path) -> Result<Curve, ListenError> {
    let mut args = proc::args(["-hide_banner", "-loglevel", "error", "-nostdin", "-t", MAX_SECONDS]);
    args.extend(file_input(song));
    args.extend(proc::args(["-map", "0:a:0", "-vn", "-af", "highpass=f=180,lowpass=f=3400"]));
    args.extend(proc::args(["-ac", "2", "-ar", "8000", "-f", "s16le", "-"]));
    let mut child = Child::spawn(ffmpeg, &args, true, Stdio::piped(), Stdio::null())?;
    let mut out = child.inner_mut().stdout.take().ok_or(ListenError::Failed)?;
    let read = async {
        let mut curve = Curve::default();
        let mut buf = vec![0u8; 64 << 10];
        loop {
            let n = out.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            curve.feed(&buf[..n]);
        }
        Ok::<_, ListenError>(curve)
    };
    // Dropping the child stops FFmpeg.
    let curve = tokio::time::timeout(TIMEOUT, read).await.map_err(|_| ListenError::Failed)??;
    if !child.wait().await?.success() {
        return Err(ListenError::Failed);
    }
    Ok(curve)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A curve where a voice starts at each of these moments and lasts a second.
    fn voice(starts: &[i64], seconds: i64) -> Vec<f32> {
        (0..seconds * 1000 / STEP_MS)
            .map(|i| if starts.iter().any(|&s| (s..s + 1000).contains(&(i * STEP_MS))) { 10.0 } else { 1.0 })
            .collect()
    }

    const LINES: [i64; 6] = [3000, 7300, 12_000, 18_500, 23_100, 29_900];

    #[test]
    fn finds_the_shift_both_ways() {
        for shift in [-1500, -300, 0, 450, 1900] {
            let sung: Vec<i64> = LINES.iter().map(|t| t + shift).collect();
            let heard = best_offset(&voice(&sung, 40), &LINES);
            assert!((heard.offset_ms - shift).abs() <= 50, "{shift}: {heard:?}");
            assert!(heard.sure >= SURE);
        }
    }

    #[test]
    fn leaves_the_lines_alone_when_nothing_stands_out() {
        // Silence, a steady tone, noise-like wobble, too few lines and a shift past the range.
        assert_eq!(best_offset(&vec![0.0; 800], &LINES).offset_ms, 0);
        assert_eq!(best_offset(&vec![5.0; 800], &LINES).offset_ms, 0);
        let wobble: Vec<f32> = (0..800).map(|i| ((i * 7919 % 13) as f32) / 3.0).collect();
        assert_eq!(best_offset(&wobble, &LINES).offset_ms, 0);
        assert_eq!(best_offset(&voice(&LINES, 40), &LINES[..3]).offset_ms, 0);
        let sung: Vec<i64> = LINES.iter().map(|t| t + 3200).collect();
        assert_eq!(best_offset(&voice(&sung, 40), &LINES).offset_ms, 0);
    }

    #[test]
    fn the_curve_hears_the_middle_of_the_mix_in_any_pieces() {
        let step = 400; // samples in 50 ms
        let middle: Vec<u8> = (0..step).flat_map(|i| [(i as i16 % 100) * 100; 2]).flat_map(i16::to_le_bytes).collect();
        let sides: Vec<u8> = (0..step)
            .flat_map(|i| {
                let v = (i as i16 % 100) * 100;
                [v, -v]
            })
            .flat_map(i16::to_le_bytes)
            .collect();
        let mut curve = Curve::default();
        for piece in [middle, sides].concat().chunks(7) {
            curve.feed(piece);
        }
        assert_eq!(curve.points().len(), 2);
        assert!(curve.points()[0] > 10.0 && curve.points()[1] == 0.0, "{:?}", curve.points());
    }
}
