// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A small bounded cache of converted subtitles, so the first request for a track is quick when it was warmed in the
//! background. When to warm (on a playback request) and on what thread is the library's business; this only holds the
//! text and says what to evict.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

/// Converted WebVTT by key (the library picks the key: file path, size and modified time, and the shift).
#[derive(Debug)]
pub struct SubtitleCache {
    max_entries: usize,
    max_bytes: usize,
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    map: HashMap<String, Arc<str>>,
    /// Oldest use first.
    order: VecDeque<String>,
    bytes: usize,
}

impl SubtitleCache {
    /// A cache of at most `max_entries` tracks and `max_bytes` of text in all.
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self { max_entries: max_entries.max(1), max_bytes, inner: Mutex::default() }
    }

    /// The cached text, marking it as just used.
    pub fn get(&self, key: &str) -> Option<Arc<str>> {
        let mut g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let v = g.map.get(key).cloned()?;
        if let Some(pos) = g.order.iter().position(|k| k == key)
            && let Some(k) = g.order.remove(pos)
        {
            g.order.push_back(k);
        }
        Some(v)
    }

    /// Keeps a conversion. One bigger than the whole budget is not kept.
    pub fn put(&self, key: &str, text: String) -> Arc<str> {
        let value: Arc<str> = Arc::from(text);
        if value.len() > self.max_bytes {
            return value;
        }
        let mut g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(old) = g.map.insert(key.to_owned(), value.clone()) {
            g.bytes -= old.len();
            g.order.retain(|k| k != key);
        }
        g.order.push_back(key.to_owned());
        g.bytes += value.len();
        while g.map.len() > self.max_entries || g.bytes > self.max_bytes {
            let Some(oldest) = g.order.pop_front() else { break };
            if let Some(v) = g.map.remove(&oldest) {
                g.bytes -= v.len();
            }
        }
        value
    }

    /// Warms one entry: when `key` is not cached, runs `convert` (reading and converting the file) and keeps what it
    /// returns. Returns true when it did the work. Meant to be called from a background task.
    pub fn warm(&self, key: &str, convert: impl FnOnce() -> Option<String>) -> bool {
        if self.get(key).is_some() {
            return false;
        }
        match convert() {
            Some(text) => {
                self.put(key, text);
                true
            }
            None => false,
        }
    }

    /// How many tracks are held.
    pub fn len(&self) -> usize {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner).map.len()
    }

    /// Whether nothing is held.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_fills_once_and_evicts_the_oldest() {
        let c = SubtitleCache::new(2, 100);
        assert!(c.warm("a", || Some("one".into())));
        assert!(!c.warm("a", || panic!("already warm")));
        assert!(c.warm("b", || Some("two".into())));
        assert!(c.get("a").is_some());
        c.put("c", "three".into());
        assert!(c.get("b").is_none(), "b was the least recently used");
        assert!(c.get("a").is_some() && c.get("c").is_some());
        c.put("huge", "x".repeat(101));
        assert!(c.get("huge").is_none());
        assert!(!c.warm("d", || None));
        assert_eq!(c.len(), 2);
    }

    #[test]
    fn the_byte_budget_holds() {
        let c = SubtitleCache::new(10, 10);
        c.put("a", "123456".into());
        c.put("b", "123456".into());
        assert!(c.get("a").is_none() && c.get("b").is_some());
    }
}
