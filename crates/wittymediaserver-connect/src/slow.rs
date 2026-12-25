// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
//! When the straight way to the server is much slower than what is asked of it, the relay is tried for a while: some
//! providers slow down connections between homes, and some lines between two providers are full in the evening. If the
//! relay isn't clearly faster, the straight way is taken again and left in peace for longer.

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use tokio::time::Instant;

/// How long one look takes.
pub const WINDOW: Duration = Duration::from_secs(3);
/// A silence counts as waiting for this long at most: a page's open request may be quiet for hours.
const WAIT_COUNTS: Duration = Duration::from_millis(500);
/// Megabits a second that are enough for nearly every film: above this nothing is tried.
const ENOUGH: f64 = 20.0;
/// How much faster the relay has to be to be kept.
const BETTER: f64 = 1.3;
/// How long the relay is used before the straight way is tried again, at first and at most.
const STAY: (Duration, Duration) = (Duration::from_secs(300), Duration::from_secs(1800));
/// How long nothing is tried after a relay that was no faster, at first and at most.
const REST: (Duration, Duration) = (Duration::from_secs(600), Duration::from_secs(3600));

/// What came from the server lately, and how long it was waited for.
#[derive(Debug, Default)]
pub struct Meter {
    bytes: AtomicU64,
    waited: AtomicU64,
}

/// What a meter showed in one window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub mbit: f64,
    /// Nearly all of the time somebody waited for more: the way, or the server, is what is slow.
    pub hungry: bool,
}

impl Meter {
    pub fn came(&self, bytes: usize, waited: Duration) {
        self.bytes.fetch_add(bytes as u64, Ordering::Relaxed);
        self.waited.fetch_add(waited.min(WAIT_COUNTS).as_micros() as u64, Ordering::Relaxed);
    }

    /// What it showed since the last time, `over` ago.
    pub fn take(&self, over: Duration) -> Seen {
        let bytes = self.bytes.swap(0, Ordering::Relaxed) as f64;
        let waited = self.waited.swap(0, Ordering::Relaxed) as f64 / 1e6;
        let secs = over.as_secs_f64().max(0.001);
        Seen { mbit: bytes * 8.0 / 1e6 / secs, hungry: bytes >= 65536.0 && waited >= 0.8 * secs }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    ToRelay,
    ToStraight,
}

/// Decides, one window after the other.
#[derive(Debug)]
pub struct Judge {
    /// The windows in a row that were slow, and the fastest of them.
    slow: (u32, f64),
    /// Since when the relay is used.
    relay: Option<Instant>,
    /// The straight way's speed when it was left.
    before: f64,
    quiet_until: Option<Instant>,
    stay: Duration,
    rest: Duration,
}

impl Default for Judge {
    fn default() -> Self {
        Judge { slow: (0, 0.0), relay: None, before: 0.0, quiet_until: None, stay: STAY.0, rest: REST.0 }
    }
}

impl Judge {
    pub fn on_relay(&self) -> bool {
        self.relay.is_some()
    }

    /// The straight way's speed when it was left, in megabits a second.
    pub fn before(&self) -> f64 {
        self.before
    }

    /// The relay couldn't be used, or was no faster.
    pub fn in_vain(&mut self, now: Instant) {
        (self.relay, self.slow) = (None, (0, 0.0));
        self.quiet_until = Some(now + self.rest);
        self.rest = (self.rest * 2).min(REST.1);
    }

    /// The connection through the relay went by itself.
    pub fn relay_gone(&mut self) {
        (self.relay, self.slow) = (None, (0, 0.0));
    }

    pub fn window(&mut self, now: Instant, seen: Seen) -> Option<Turn> {
        let Some(since) = self.relay else {
            if !seen.hungry || seen.mbit >= ENOUGH || self.quiet_until.is_some_and(|until| now < until) {
                self.slow = (0, 0.0);
                return None;
            }
            self.slow = (self.slow.0 + 1, self.slow.1.max(seen.mbit));
            if self.slow.0 < 2 {
                return None;
            }
            (self.before, self.relay, self.slow) = (self.slow.1, Some(now), (0, 0.0));
            return Some(Turn::ToRelay);
        };
        // At first what was asked for on the straight way still comes in.
        if now < since + WINDOW * 3 {
            return None;
        }
        if seen.hungry && seen.mbit < ENOUGH && seen.mbit < self.before * BETTER {
            self.in_vain(now);
            return Some(Turn::ToStraight);
        }
        if now >= since + self.stay {
            self.relay_gone();
            self.stay = (self.stay * 2).min(STAY.1);
            return Some(Turn::ToStraight);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CRAWLS: Seen = Seen { mbit: 2.0, hungry: true };
    const FED: Seen = Seen { mbit: 8.0, hungry: false };

    /// Shows it the same window until it turns, or gives up after so many.
    fn until(judge: &mut Judge, now: &mut Instant, seen: Seen, most: u32) -> Option<(Turn, u32)> {
        (1..=most).find_map(|n| {
            *now += WINDOW;
            judge.window(*now, seen).map(|turn| (turn, n))
        })
    }

    #[test]
    fn a_crawl_goes_to_the_relay_and_a_faster_relay_is_kept_for_a_while() {
        let (mut judge, mut now) = (Judge::default(), Instant::now());
        assert_eq!(until(&mut judge, &mut now, FED, 100), None);
        assert_eq!(until(&mut judge, &mut now, Seen { mbit: 33.0, hungry: true }, 100), None);
        assert_eq!(until(&mut judge, &mut now, CRAWLS, 9), Some((Turn::ToRelay, 2)));
        assert_eq!(until(&mut judge, &mut now, FED, 1000), Some((Turn::ToStraight, 100)));
        // Still slow: the relay again at once, and for longer.
        assert_eq!(until(&mut judge, &mut now, CRAWLS, 9), Some((Turn::ToRelay, 2)));
        assert_eq!(until(&mut judge, &mut now, FED, 1000), Some((Turn::ToStraight, 200)));
    }

    #[test]
    fn a_relay_that_is_no_faster_is_left_and_not_tried_again_soon() {
        let (mut judge, mut now) = (Judge::default(), Instant::now());
        assert_eq!(until(&mut judge, &mut now, CRAWLS, 9), Some((Turn::ToRelay, 2)));
        assert_eq!(until(&mut judge, &mut now, CRAWLS, 9), Some((Turn::ToStraight, 3)));
        assert_eq!(until(&mut judge, &mut now, CRAWLS, 1000), Some((Turn::ToRelay, 201)));
    }

    #[test]
    fn a_quiet_request_is_not_hunger() {
        let meter = Meter::default();
        meter.came(70_000, Duration::from_secs(60));
        assert!(!meter.take(WINDOW).hungry);
        for _ in 0..30 {
            meter.came(10_000, Duration::from_millis(90));
        }
        assert!(meter.take(WINDOW).hungry);
        assert_eq!(meter.take(WINDOW), Seen { mbit: 0.0, hungry: false });
    }
}
