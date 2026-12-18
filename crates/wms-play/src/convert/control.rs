// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Telling a running conversion to stop or hold still. Cheap to clone: clones share the same flags.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::Notify;

#[derive(Default)]
struct Shared {
    cancelled: AtomicBool,
    paused: AtomicBool,
    changed: Notify,
}

/// A run's controls: cancel it, pause it. The activity panel's Cancel and Pause buttons set these.
#[derive(Clone, Default)]
pub struct RunControl {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for RunControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunControl")
            .field("cancelled", &self.is_cancelled())
            .field("paused", &self.is_paused())
            .finish()
    }
}

impl RunControl {
    /// A control with nothing asked.
    pub fn new() -> RunControl {
        RunControl::default()
    }

    /// Stops the run: a running FFmpeg is ended and its temporary files go; the old files are untouched.
    pub fn cancel(&self) {
        self.shared.cancelled.store(true, Ordering::SeqCst);
        self.shared.changed.notify_waiters();
    }

    /// Holds the run: a running FFmpeg is stopped in its tracks, and no new file starts.
    pub fn pause(&self) {
        self.shared.paused.store(true, Ordering::SeqCst);
        self.shared.changed.notify_waiters();
    }

    /// Lets a paused run go on.
    pub fn resume(&self) {
        self.shared.paused.store(false, Ordering::SeqCst);
        self.shared.changed.notify_waiters();
    }

    /// Whether the run was cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.shared.cancelled.load(Ordering::SeqCst)
    }

    /// Whether the run is paused.
    pub fn is_paused(&self) -> bool {
        self.shared.paused.load(Ordering::SeqCst)
    }

    /// Completes when the run is cancelled.
    pub async fn cancelled(&self) {
        loop {
            let notified = self.shared.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }

    /// Holds while paused; an error when the run was cancelled meanwhile.
    pub async fn wait_unpaused(&self) -> Result<(), super::Error> {
        loop {
            let notified = self.shared.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.is_cancelled() {
                return Err(super::Error::Cancelled);
            }
            if !self.is_paused() {
                return Ok(());
            }
            notified.await;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn pause_holds_and_cancel_ends() {
        let c = RunControl::new();
        c.wait_unpaused().await.unwrap();
        c.pause();
        let c2 = c.clone();
        let waiter = tokio::spawn(async move { c2.wait_unpaused().await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(!waiter.is_finished(), "it holds while paused");
        c.resume();
        waiter.await.unwrap().unwrap();
        c.pause();
        let c3 = c.clone();
        let waiter = tokio::spawn(async move { c3.wait_unpaused().await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        c.cancel();
        assert!(matches!(waiter.await.unwrap(), Err(super::super::Error::Cancelled)));
        tokio::time::timeout(Duration::from_secs(1), c.cancelled()).await.unwrap();
    }
}
