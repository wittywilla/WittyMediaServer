// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How failures are remembered.
#[derive(Clone, Copy, Debug)]
pub struct FailurePolicy {
    /// A file that failed this many times is given up. Fewer, and it is tried again at the next request: one
    /// failure may be a full disk or a timeout, not the file.
    pub tries: u32,
    /// How long a file given up stays given up. The key holds the file's date and size, so a replaced file is
    /// tried at once whatever this is.
    pub memory: Duration,
    /// The most files remembered. When the list is full the oldest half goes, which at worst costs those files
    /// one more try.
    pub max_entries: usize,
}

impl Default for FailurePolicy {
    fn default() -> Self {
        Self { tries: 3, memory: Duration::from_secs(3600), max_entries: 4096 }
    }
}

#[derive(Debug)]
struct Entry {
    reason: String,
    tries: u32,
    at: Instant,
}

/// What failed, kept so that a broken file does not keep an FFmpeg busy at full speed on every visit, in the turns
/// everyone else's pictures wait for.
#[derive(Debug, Default)]
pub struct FailureLog {
    policy: FailurePolicy,
    entries: Mutex<HashMap<String, Entry>>,
}

impl FailureLog {
    /// A log with this policy.
    pub fn new(policy: FailurePolicy) -> Self {
        Self { policy, entries: Mutex::default() }
    }

    /// `Some(reason)` when `key` is given up at `now` and must not be tried. A given-up entry whose memory has run
    /// out is forgotten, so the file gets a fresh set of tries.
    pub fn given_up(&self, key: &str, now: Instant) -> Option<String> {
        let mut map = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let e = map.get(key)?;
        if e.tries < self.policy.tries {
            return None;
        }
        if now.saturating_duration_since(e.at) < self.policy.memory {
            return Some(e.reason.clone());
        }
        map.remove(key);
        None
    }

    /// Notes one more failure of `key` at `now`.
    pub fn note(&self, key: &str, reason: &str, now: Instant) {
        let mut map = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if !map.contains_key(key) && map.len() >= self.policy.max_entries {
            let mut times: Vec<Instant> = map.values().map(|e| e.at).collect();
            times.sort_unstable();
            let cut = times[times.len() / 2];
            map.retain(|_, e| e.at > cut);
        }
        let e = map.entry(key.to_string()).or_insert(Entry { reason: String::new(), tries: 0, at: now });
        e.tries += 1;
        e.reason = reason.to_string();
        e.at = now;
    }

    /// Forgets `key`: it worked after all.
    pub fn clear(&self, key: &str) {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner).remove(key);
    }

    /// How many files are remembered.
    pub fn len(&self) -> usize {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    /// Nothing is remembered.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_given_up_after_a_few_tries_and_tried_again_later() {
        let log = FailureLog::default();
        let t0 = Instant::now();
        for i in 0..3 {
            assert_eq!(log.given_up("f", t0), None, "try {i}");
            log.note("f", "can't", t0);
        }
        assert_eq!(log.given_up("f", t0).as_deref(), Some("can't"));
        assert_eq!(log.given_up("f", t0 + Duration::from_secs(3599)).as_deref(), Some("can't"));
        assert_eq!(log.given_up("f", t0 + Duration::from_secs(3601)), None);
        assert!(log.is_empty(), "a fresh set of tries");
    }

    #[test]
    fn a_success_clears_it() {
        let log = FailureLog::default();
        let t = Instant::now();
        log.note("f", "x", t);
        log.clear("f");
        assert!(log.is_empty());
    }

    // Ported from the Go test: a failure stays remembered, and the list of them can't grow without limit.
    #[test]
    fn failures_have_a_limit() {
        let policy = FailurePolicy { tries: 1, ..FailurePolicy::default() };
        let log = FailureLog::new(policy);
        let t0 = Instant::now();
        let n = policy.max_entries + 100;
        for i in 0..n {
            log.note(&i.to_string(), "can't", t0 + Duration::from_nanos(i as u64));
        }
        assert!(log.len() <= policy.max_entries, "{} remembered", log.len());
        let now = t0 + Duration::from_secs(1);
        assert!(log.given_up(&(n - 1).to_string(), now).is_some(), "the newest was forgotten");
        assert!(log.given_up("0", now).is_none(), "the oldest stayed");
    }
}
