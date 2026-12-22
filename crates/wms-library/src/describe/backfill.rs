// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Credits for titles matched before credits were kept (LIB-122): after a scan, a bounded batch of them is asked
//! about, and a title a service had nothing for is not asked again for a month.

use wms_db::rusqlite::params;

use super::{DescribeReport, Sources};
use crate::{Error, Library};

/// How many titles a service is asked about in one go.
pub const BACKFILL_TITLES: usize = 25;

/// How long a title that was asked about is left alone.
const ASKED_FOR: i64 = 30 * 24 * 3600;

impl Library {
    /// Asks the services for the credits of up to [`BACKFILL_TITLES`] matched titles that have none, and keeps what
    /// they say. Gives how many titles were asked about; a later call takes the next ones.
    pub async fn backfill_credits(&self, library: i64, s: &Sources) -> Result<usize, Error> {
        let now = crate::now();
        let ids: Vec<i64> = self
            .db
            .write(move |tx| {
                let mut q = tx.prepare(
                    "SELECT i.id FROM items i
                     WHERE i.library_id = ?1 AND i.kind IN ('movie', 'show', 'episode') AND i.missing = 0
                       AND i.match_state = 'matched'
                       AND (json_extract(i.ids, '$.tmdb') IS NOT NULL OR json_extract(i.ids, '$.tvdb') IS NOT NULL
                            OR json_extract(i.ids, '$.tvmaze') IS NOT NULL)
                       AND NOT EXISTS (SELECT 1 FROM credits c WHERE c.item_id = i.id)
                       AND COALESCE(json_extract(i.extra, '$.creditsAsked'), 0) < ?2
                     ORDER BY i.id LIMIT ?3",
                )?;
                let ids = q
                    .query_map(params![library, now - ASKED_FOR, i64::try_from(BACKFILL_TITLES).unwrap_or(25)], |r| {
                        r.get(0)
                    })?
                    .collect::<Result<Vec<i64>, _>>()?;
                for id in &ids {
                    tx.execute(
                        "UPDATE items SET extra = json_set(extra, '$.creditsAsked', ?2) WHERE id = ?1",
                        params![id, now],
                    )?;
                }
                Ok::<_, Error>(ids)
            })
            .await?;
        if ids.is_empty() {
            return Ok(0);
        }
        let _: DescribeReport = self.describe_items(library, &ids, false, s).await?;
        Ok(ids.len())
    }
}
