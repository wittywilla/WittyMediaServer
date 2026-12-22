// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Counting tries, so that none of them can be made without limit.

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

/// So many tries per key in a stretch of time, for a bounded number of keys. When the table is full, new keys are
/// refused, so filling it buys a stranger nothing.
#[derive(Debug)]
pub struct TryLimit {
    limit: usize,
    span: Duration,
    keys: usize,
    tries: Mutex<HashMap<String, Vec<Instant>>>,
}

impl TryLimit {
    /// Allows `limit` tries per key in each `span`, for at most `keys` keys at once.
    pub fn new(limit: usize, span: Duration, keys: usize) -> TryLimit {
        TryLimit { limit, span, keys, tries: Mutex::new(HashMap::new()) }
    }

    /// Counts a try and says whether it may go ahead.
    pub fn allow(&self, key: &str) -> bool {
        self.allow_at(key, Instant::now())
    }

    fn allow_at(&self, key: &str, now: Instant) -> bool {
        let mut tries = self.tries.lock().unwrap_or_else(PoisonError::into_inner);
        let recent = |t: &Instant| now.saturating_duration_since(*t) < self.span;
        if tries.len() >= self.keys {
            tries.retain(|_, list| list.last().is_some_and(recent));
        }
        if !tries.contains_key(key) && tries.len() >= self.keys {
            return false;
        }
        let list = tries.entry(key.to_owned()).or_default();
        list.retain(recent);
        if list.len() >= self.limit {
            return false;
        }
        list.push(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_many_tries_a_span_and_then_none() {
        let tries = TryLimit::new(3, Duration::from_secs(60), 10);
        let start = Instant::now();
        assert!((0..3).all(|_| tries.allow_at("a", start)));
        assert!(!tries.allow_at("a", start));
        assert!(tries.allow_at("b", start), "another key has its own tries");
        assert!(tries.allow_at("a", start + Duration::from_secs(61)), "and they come back");
    }

    #[test]
    fn a_full_table_takes_no_new_keys_until_old_ones_age_out() {
        let tries = TryLimit::new(1, Duration::from_secs(60), 2);
        let start = Instant::now();
        assert!(tries.allow_at("a", start) && tries.allow_at("b", start));
        assert!(!tries.allow_at("c", start), "filling the table buys nothing");
        assert!(tries.allow_at("c", start + Duration::from_secs(61)));
    }
}
