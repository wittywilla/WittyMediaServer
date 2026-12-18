// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A library health check runs in the background when asked, one at a time (LIB-149).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Lets one piece of work run at once.
#[derive(Debug, Clone, Default)]
pub struct OneAtATime {
    busy: Arc<AtomicBool>,
}

/// Held while the work runs; letting go lets the next one start.
#[derive(Debug)]
pub struct HealthGuard {
    busy: Arc<AtomicBool>,
}

impl OneAtATime {
    /// Takes the turn, or `None` when a run is under way.
    pub fn begin(&self) -> Option<HealthGuard> {
        self.busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| HealthGuard { busy: Arc::clone(&self.busy) })
    }

    /// Whether a run is under way.
    pub fn running(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }
}

impl Drop for HealthGuard {
    fn drop(&mut self) {
        self.busy.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn one_run_at_a_time() {
        let h = OneAtATime::default();
        let first = h.begin().unwrap();
        assert!(h.begin().is_none());
        assert!(h.running());
        drop(first);
        assert!(h.begin().is_some());
    }
}
