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
            .libraries(&self.inner.viewer)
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
