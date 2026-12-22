// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Token buckets: a burst is allowed, a flood is not, and it recovers.

use std::collections::HashMap;

/// A bucket that refills one token every `every_ms`, up to `burst`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Bucket {
    tokens: f64,
    at: Option<i64>,
}

impl Bucket {
    /// Spends one token at `now` (milliseconds), and says whether there was one.
    pub fn take(&mut self, now: i64, every_ms: i64, burst: u32) -> bool {
        match self.at {
            None => self.tokens = f64::from(burst),
            Some(at) if every_ms > 0 => {
                self.tokens = f64::from(burst).min(self.tokens + (now - at) as f64 / every_ms as f64);
            }
            Some(_) => {}
        }
        self.at = Some(now);
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }

    /// When the bucket was last used.
    pub fn last_used(&self) -> Option<i64> {
        self.at
    }
}

/// Buckets by name, with the idle ones forgotten so the map can't grow without end.
#[derive(Debug, Default)]
pub struct Buckets(HashMap<String, Bucket>);

impl Buckets {
    /// Spends a token from the bucket called `key`.
    pub fn take(&mut self, key: &str, now: i64, every_ms: i64, burst: u32) -> bool {
        if let Some(b) = self.0.get_mut(key) {
            return b.take(now, every_ms, burst);
        }
        if self.0.len() > 4096 {
            self.0.retain(|_, b| b.last_used().is_some_and(|at| now - at < 60_000));
        }
        self.0.entry(key.to_owned()).or_default().take(now, every_ms, burst)
    }

    /// Forgets the bucket called `key`.
    pub fn forget(&mut self, key: &str) {
        self.0.remove(key);
    }
}
