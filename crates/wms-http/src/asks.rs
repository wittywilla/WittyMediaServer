// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How often one address may ask the server to prove who it is. Anyone may ask, so each address gets a few a minute,
//! and the memory of who asked is bounded.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

/// Asks allowed from one address in a minute.
const PER_MINUTE: u32 = 30;
/// How long one count lasts.
const WINDOW: Duration = Duration::from_secs(60);
/// The most addresses remembered at once.
const ROOM: usize = 4096;

/// The addresses that asked lately, and how often.
#[derive(Debug, Default)]
pub(crate) struct Asks {
    seen: Mutex<HashMap<IpAddr, (Instant, u32)>>,
}

impl Asks {
    /// Counts an ask, and says whether it's allowed.
    pub(crate) fn allow(&self, who: IpAddr) -> bool {
        self.allow_at(who, Instant::now())
    }

    fn allow_at(&self, who: IpAddr, now: Instant) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if seen.len() >= ROOM && !seen.contains_key(&who) {
            seen.retain(|_, (start, _)| now.duration_since(*start) < WINDOW);
            if seen.len() >= ROOM {
                // Full of recent askers: make room by forgetting the oldest, never by letting everyone in.
                let oldest = seen.iter().min_by_key(|(_, (start, _))| *start).map(|(who, _)| *who);
                oldest.map(|o| seen.remove(&o));
            }
        }
        let (start, count) = seen.entry(who).or_insert((now, 0));
        if now.duration_since(*start) >= WINDOW {
            (*start, *count) = (now, 0);
        }
        *count += 1;
        *count <= PER_MINUTE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_gets_thirty_a_minute_and_then_more_the_next() {
        let asks = Asks::default();
        let (a, b) = ("192.0.2.1".parse().expect("a"), "192.0.2.2".parse().expect("b"));
        let now = Instant::now();
        assert!((0..PER_MINUTE).all(|_| asks.allow_at(a, now)));
        assert!(!asks.allow_at(a, now), "the thirty-first is refused");
        assert!(asks.allow_at(b, now), "another address is counted apart");
        assert!(asks.allow_at(a, now + WINDOW), "a minute later it may ask again");
    }

    #[test]
    fn the_memory_of_askers_is_bounded() {
        let asks = Asks::default();
        let now = Instant::now();
        for i in 0..(ROOM as u32 + 10) {
            asks.allow_at(IpAddr::from(i.to_be_bytes()), now);
        }
        assert!(asks.seen.lock().expect("lock").len() <= ROOM);
    }
}
