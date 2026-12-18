// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Outgoing calls to other places (lyrics, metadata, logos, updates, modules): each is noted when it is slow, and the
//! ones still waiting can be listed for a hang's report. Only the host and the path are ever written: a query can hold a
//! key, and what was asked for is in the caller's own lines.

use std::{
    collections::BTreeMap,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// An answer slower than this is worth a line at info.
pub const SLOW: Duration = Duration::from_secs(2);
/// An answer slower than this, or a failure, is worth a line at warn.
pub const VERY_SLOW: Duration = Duration::from_secs(10);
const MAX_TRACKED: usize = 4096;

static NEXT: AtomicU64 = AtomicU64::new(1);
static INFLIGHT: Mutex<BTreeMap<u64, (String, String, Instant)>> = Mutex::new(BTreeMap::new());

/// A call that is under way. Dropping it (or calling [`Call::done`]) says it is over and logs it if it was slow.
#[derive(Debug)]
#[must_use = "the call is over when this is dropped"]
pub struct Call {
    id: u64,
    kind: String,
    what: String,
    started: Instant,
    failed: bool,
}

/// Notes that something slow has started: an outgoing call or a child process. `what` should be a host and a path.
pub fn begin(kind: &str, what: &str) -> Call {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let started = Instant::now();
    let mut m = INFLIGHT.lock().unwrap_or_else(PoisonError::into_inner);
    if m.len() < MAX_TRACKED {
        m.insert(id, (kind.into(), what.into(), started));
    }
    Call { id, kind: kind.into(), what: what.into(), started, failed: false }
}

impl Call {
    /// Says the call failed, so it is written at warn however quick it was.
    pub fn fail(&mut self) {
        self.failed = true;
    }

    /// Ends the call.
    pub fn done(self) {}
}

/// What a call's time deserves: `None` for nothing, otherwise the level to write it at.
pub fn judge(took: Duration, failed: bool) -> Option<crate::Level> {
    if failed || took >= VERY_SLOW {
        Some(crate::Level::Warn)
    } else if took >= SLOW {
        Some(crate::Level::Info)
    } else {
        None
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        INFLIGHT.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.id);
        let took = self.started.elapsed();
        match judge(took, self.failed) {
            Some(crate::Level::Warn) => {
                tracing::warn!(target: "server", kind = %self.kind, what = %self.what, took = ?took, failed = self.failed, "a call to another place was slow or failed");
            }
            Some(_) => {
                tracing::info!(target: "server", kind = %self.kind, what = %self.what, took = ?took, "a call to another place was slow")
            }
            None => {}
        }
    }
}

/// How many calls are waiting.
pub fn in_flight_count() -> usize {
    INFLIGHT.lock().unwrap_or_else(PoisonError::into_inner).len()
}

/// Lists what is being waited for, longest first, as text for a report.
pub fn in_flight() -> String {
    let mut list: Vec<_> = INFLIGHT.lock().unwrap_or_else(PoisonError::into_inner).values().cloned().collect();
    if list.is_empty() {
        return "Waiting on nothing outside the server.\n".into();
    }
    list.sort_by_key(|c| c.2);
    let mut s = format!("Waiting on {} things outside the server, longest first:\n", list.len());
    for (i, (kind, what, at)) in list.iter().enumerate() {
        if i == 100 {
            s.push_str(&format!("  ...and {} more\n", list.len() - i));
            break;
        }
        s.push_str(&format!("  {kind} {what}, for {:?}\n", at.elapsed()));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_calls_are_judged() {
        assert_eq!(judge(Duration::from_secs(1), false), None);
        assert_eq!(judge(Duration::from_secs(3), false), Some(crate::Level::Info));
        assert_eq!(judge(Duration::from_secs(11), false), Some(crate::Level::Warn));
        assert_eq!(judge(Duration::from_millis(5), true), Some(crate::Level::Warn));
    }

    #[test]
    fn what_is_waiting_is_listed_until_it_ends() {
        let c = begin("GET", "example.test/lyrics");
        assert!(in_flight().contains("example.test/lyrics"));
        c.done();
        assert!(!in_flight().contains("example.test/lyrics"));
    }
}
