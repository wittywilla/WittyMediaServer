// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The periodic rescan (LIB-007): every six hours after the server starts each library gets a changes scan. The
//! server owns the timer and calls [`Scanner::tick`]; this decides what to start.

use std::time::Duration;

use super::job::Scanner;
use super::types::{ScanMode, Started};
use crate::Error;

/// How often every library is scanned for changes.
pub const RESCAN_EVERY: Duration = Duration::from_secs(6 * 3600);

/// Whether a library last scanned at `last` (Unix seconds, none when never) is due at `now`.
pub fn rescan_due(last: Option<i64>, now: i64) -> bool {
    last.is_none_or(|l| now.saturating_sub(l) >= RESCAN_EVERY.as_secs() as i64)
}

impl Scanner {
    /// Starts a changes scan of every library; the slot lets them go one after another. Gives the ids started.
    pub async fn tick(&self) -> Result<Vec<i64>, Error> {
        let libraries = self
            .inner
            .library
            .core
            .libraries_for_server()
            .await
            .map_err(|e| Error::invalid("library", e.to_string()))?;
        let mut started = Vec::new();
        for l in libraries {
            if self.start(l.id, ScanMode::Changes).await? == Started::Started {
                started.push(l.id);
            }
        }
        Ok(started)
    }

    /// Carries on the scans a restart cut short, then scans every library for changes every `every` (a few hours),
    /// until the returned task is aborted. Between two scans it sleeps: nothing runs when nothing is due.
    pub fn keep_going(&self, every: Duration) -> tokio::task::JoinHandle<()> {
        let scanner = self.clone();
        tokio::spawn(async move {
            if let Err(error) = scanner.resume_unfinished().await {
                tracing::warn!(%error, "scans a restart cut short couldn't be carried on");
            }
            let mut timer = tokio::time::interval(every);
            timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // The first tick is now: the libraries were scanned, or carried on, just before.
            timer.tick().await;
            loop {
                timer.tick().await;
                if let Err(error) = scanner.tick().await {
                    tracing::warn!(%error, "the scan of the libraries couldn't be started");
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_every_six_hours() {
        assert!(rescan_due(None, 0));
        assert!(!rescan_due(Some(1000), 1000 + 6 * 3600 - 1));
        assert!(rescan_due(Some(1000), 1000 + 6 * 3600));
    }
}
