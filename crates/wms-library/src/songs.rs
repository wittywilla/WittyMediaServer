// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Every song's file, a page at a time, for the server's own work on the whole library. It looks at no viewer's
//! limits, so what it gives is never an answer to a person.

use crate::{Error, Library};

impl Library {
    /// Up to `limit` songs with a number above `after`, in that order, each with its first file that is there.
    pub async fn song_files(&self, after: i64, limit: u32) -> Result<Vec<(i64, String)>, Error> {
        self.db
            .read(move |c| {
                let mut q = c.prepare_cached(
                    "SELECT i.id, f.path FROM items i JOIN media_files f ON f.item_id = i.id
                     WHERE i.kind = 'track' AND i.id > ?1 AND f.missing = 0 AND f.part =
                       (SELECT min(part) FROM media_files WHERE item_id = i.id AND missing = 0)
                     ORDER BY i.id LIMIT ?2",
                )?;
                let rows = q.query_map(wms_db::rusqlite::params![after, limit], |r| Ok((r.get(0)?, r.get(1)?)))?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// Every path the library has for these titles, there or missing.
    pub async fn song_paths(&self, ids: Vec<i64>) -> Result<Vec<(i64, std::path::PathBuf)>, Error> {
        self.db
            .read(move |c| {
                let mut q = c.prepare_cached("SELECT path FROM media_files WHERE item_id = ?1")?;
                let mut out = Vec::new();
                for id in ids {
                    for path in q.query_map([id], |r| r.get::<_, String>(0))? {
                        out.push((id, path?.into()));
                    }
                }
                Ok::<_, Error>(out)
            })
            .await
    }
}
