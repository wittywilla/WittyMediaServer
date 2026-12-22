// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How much each account was sent, by day, and the most streams there have been at once.

use std::sync::atomic::Ordering;

use wms_db::rusqlite::{OptionalExtension, params};

use super::{Diag, Error};

/// How many days are kept.
pub const SENT_DAYS: i64 = 30;

/// How much an account was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sent {
    /// The account.
    pub account: i64,
    /// Over the last [`SENT_DAYS`] days.
    pub bytes: u64,
}

/// The most streams there have been at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Peak {
    /// How many.
    pub streams: u32,
    /// When, in seconds since 1970.
    pub at: i64,
}

fn today() -> i64 {
    jiff::Timestamp::now().as_second() / 86_400
}

impl Diag {
    /// Adds to what an account was sent today. What can't be written is only missing from the statistics.
    pub async fn add_sent(&self, account: i64, bytes: u64) {
        let (day, bytes) = (today(), i64::try_from(bytes).unwrap_or(i64::MAX));
        let wrote = self.inner().setup.db.write(move |tx| {
            tx.execute("DELETE FROM stream_bytes WHERE day <= ?1", [day - SENT_DAYS])?;
            // The account may have been removed since.
            tx.execute(
                "INSERT INTO stream_bytes (day, account_id, bytes)
                 SELECT ?1, id, ?3 FROM accounts WHERE id = ?2
                 ON CONFLICT (day, account_id) DO UPDATE SET bytes = bytes + excluded.bytes",
                params![day, account, bytes],
            )?;
            Ok::<_, Error>(())
        });
        if let Err(error) = wrote.await {
            tracing::debug!(target: "playback", %error, "how much was sent couldn't be written down");
        }
    }

    /// What each account was sent over the last [`SENT_DAYS`] days, the most first.
    pub async fn sent(&self) -> Result<Vec<Sent>, Error> {
        let from = today() - SENT_DAYS;
        let read = self.inner().setup.db.read(move |c| {
            let mut q = c.prepare_cached(
                "SELECT account_id, sum(bytes) FROM stream_bytes WHERE day > ?1 GROUP BY 1 ORDER BY 2 DESC, 1",
            )?;
            let rows = q.query_map([from], |r| {
                Ok(Sent { account: r.get(0)?, bytes: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0) })
            })?;
            Ok::<_, Error>(rows.collect::<Result<_, _>>()?)
        });
        read.await
    }

    /// So many streams are going on: kept when it's the most there have been.
    pub async fn at_once(&self, streams: usize) {
        if self.inner().most.fetch_max(streams, Ordering::Relaxed) >= streams {
            return;
        }
        let (streams, at) = (i64::try_from(streams).unwrap_or(i64::MAX), jiff::Timestamp::now().as_second());
        let wrote = self.inner().setup.db.write(move |tx| {
            tx.execute(
                "INSERT INTO stream_peak (id, streams, at) VALUES (1, ?1, ?2)
                 ON CONFLICT (id) DO UPDATE SET streams = excluded.streams, at = excluded.at
                 WHERE excluded.streams > streams",
                params![streams, at],
            )?;
            Ok::<_, Error>(())
        });
        if let Err(error) = wrote.await {
            tracing::debug!(target: "playback", %error, "the most streams at once couldn't be written down");
        }
    }

    /// The most streams there have been at once, once there has been one.
    pub async fn peak(&self) -> Result<Option<Peak>, Error> {
        let read = self.inner().setup.db.read(|c| {
            let mut q = c.prepare_cached("SELECT streams, at FROM stream_peak")?;
            Ok::<_, Error>(q.query_row([], |r| Ok(Peak { streams: r.get(0)?, at: r.get(1)? })).optional()?)
        });
        read.await
    }
}
