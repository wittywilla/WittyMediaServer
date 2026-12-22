// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! MIDI songs, which no probe reads, say their own title and length.
//!
//! The sound formats of titles scanned before they were kept (LIB-015). A scan fills a bounded number of them, from
//! what the file's probe says already or by reading the file again; the rest wait for the next scan.

use wms_media::MediaInfo;

use super::job::{R, Runner};
use super::store::Draft;
use super::types::Phase;

/// Reads a MIDI file for the scan. The error is what is said about a file left out.
pub(crate) fn read_midi(path: &std::path::Path) -> Result<wms_midi::Info, String> {
    wms_midi::Song::read(path).map(|song| song.info().clone()).map_err(|e| format!("This file was left out: {e}."))
}

/// Puts what a MIDI song says of itself into its draft.
pub(crate) fn apply_midi(d: &mut Draft, info: &wms_midi::Info) {
    d.runtime_ms = i64::try_from(info.duration.as_millis()).ok().filter(|ms| *ms > 0);
    d.extra.insert("container".into(), "midi".into());
    d.extra.insert("audioFormat".into(), "MIDI".into());
}

/// How many titles one scan looks at: more than this wait for a later scan.
pub const MAX_FILLS: usize = 200;

impl Runner {
    /// Gives titles that have no sound format one, at most [`MAX_FILLS`] a scan.
    pub(crate) async fn fill_sounds(&mut self) -> R<()> {
        let library = self.library;
        let todo = Box::pin(self.read(move |c| wanting(c, library, MAX_FILLS))).await?;
        if todo.is_empty() {
            return Ok(());
        }
        self.phase(Phase::Sound);
        self.progress(|p| p.total = todo.len() as u64);
        for (n, (item, path, stored)) in todo.into_iter().enumerate() {
            self.point().await?;
            let info = match stored.and_then(|s| serde_json::from_str::<MediaInfo>(&s).ok()) {
                Some(info) => Some(info),
                None => match self.inner.cfg.tools.clone() {
                    Some(tools) => tokio::time::timeout(self.inner.cfg.probe_timeout, tools.probe(path.as_ref()))
                        .await
                        .ok()
                        .and_then(Result::ok),
                    None => None,
                },
            };
            // What has no sound at all is marked, so it is not looked at again.
            let format =
                info.as_ref().and_then(|i| i.audio().next().map(wms_media::audio_format_name)).unwrap_or_default();
            Box::pin(self.write(move |tx| {
                tx.execute(
                    "UPDATE items SET extra = json_set(extra, '$.audioFormat', ?2) WHERE id = ?1",
                    wms_db::rusqlite::params![item, format],
                )?;
                Ok(())
            }))
            .await?;
            self.progress(|p| p.done = n as u64 + 1);
        }
        Ok(())
    }
}

/// The titles of a library with a file and no sound format: id, path and what its probe said.
pub(crate) fn wanting(
    c: &wms_db::rusqlite::Connection,
    library: i64,
    limit: usize,
) -> Result<Vec<(i64, String, Option<String>)>, crate::Error> {
    let mut q = c.prepare(
        "SELECT i.id, m.path, m.probe FROM items i JOIN media_files m ON m.item_id = i.id AND m.part = 0
         WHERE i.library_id = ?1 AND i.missing = 0 AND json_extract(i.extra, '$.audioFormat') IS NULL
           AND json_extract(i.extra, '$.container') IS NOT NULL
         LIMIT ?2",
    )?;
    let rows = q.query_map(wms_db::rusqlite::params![library, i64::try_from(limit).unwrap_or(i64::MAX)], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}
