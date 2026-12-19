// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The arithmetic every player does to keep in step, written once so there is something to test and to point at.

/// A player this close to the room (in seconds) is left alone.
pub const DRIFT_STILL: f64 = 0.12;
/// Once nudging, a player carries on until it is this close.
pub const DRIFT_SETTLED: f64 = 0.04;
/// This far off, or more: jump.
pub const DRIFT_SEEK: f64 = 3.0;
/// Play this much faster or slower to catch up or fall back.
pub const DRIFT_RATE: f64 = 0.03;

/// NTP's sum for one ping. `t0`: the client's clock when it sent; `t1`: the server's when that arrived; `t2`: the
/// server's when it answered; `t3`: the client's when the answer arrived. All in milliseconds. Returns how far the
/// server's clock is ahead of the client's, and the time spent on the wire there and back.
pub fn clock_offset(t0: f64, t1: f64, t2: f64, t3: f64) -> (f64, f64) {
    (((t1 - t0) + (t2 - t3)) / 2.0, (t3 - t0) - (t2 - t1))
}

/// One ping's four times.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// The client's clock when it sent.
    pub t0: f64,
    /// The server's clock when it arrived.
    pub t1: f64,
    /// The server's clock when it answered.
    pub t2: f64,
    /// The client's clock when the answer arrived.
    pub t3: f64,
}

/// The offset of the ping with the shortest round trip, with that round trip. It was held up least on the way, so its
/// two halves are most nearly equal, which is what the sum assumes. A ping that came back before it left (a clock that
/// jumped) is ignored. `None` when nothing is usable.
pub fn best_offset(samples: &[Sample]) -> Option<(f64, f64)> {
    let mut best: Option<(f64, f64)> = None;
    for s in samples {
        let (offset, rtt) = clock_offset(s.t0, s.t1, s.t2, s.t3);
        if rtt < 0.0 || rtt.is_nan() || offset.is_nan() {
            continue;
        }
        if best.is_none_or(|(_, r)| rtt < r) {
            best = Some((offset, rtt));
        }
    }
    best
}

/// What a player should do about being out of step: play at `rate`, or jump by `seek_by` seconds (and then play at 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    /// The speed to play at.
    pub rate: f64,
    /// Seconds to jump by; 0 for no jump.
    pub seek_by: f64,
}

/// The drift rule. `behind`: seconds this player is behind the room (negative: ahead). `nudging`: whether it is already
/// playing faster or slower, which carries on until it is settled rather than stopping the moment it is merely close.
pub fn correct(behind: f64, nudging: bool) -> Step {
    let off = behind.abs();
    if off >= DRIFT_SEEK {
        return Step { rate: 1.0, seek_by: behind };
    }
    let limit = if nudging { DRIFT_SETTLED } else { DRIFT_STILL };
    if off < limit {
        return Step { rate: 1.0, seek_by: 0.0 };
    }
    let rate = if behind > 0.0 { 1.0 + DRIFT_RATE } else { 1.0 - DRIFT_RATE };
    Step { rate, seek_by: 0.0 }
}
