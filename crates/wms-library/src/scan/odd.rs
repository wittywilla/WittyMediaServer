// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files a name alone doesn't settle: the endings the server's FFmpeg reads, and what is inside a file whose name
//! says nothing (LIB-020).

use std::path::PathBuf;
use std::time::Duration;

use wms_db::rusqlite::{self, OptionalExtension, params};
use wms_media::{MediaInfo, StreamKind, Tools};
use wms_scan::names::endings;

use super::index::Cand;
use super::job::{R, Runner};
use crate::Error;

/// How many files a scan hands to ffprobe to find out what they are. The rest wait for the next scan.
pub(crate) const MAX_PROBES_PER_SCAN: usize = 200;
/// Smaller than this, a file with an unknown name is not worth a start of ffprobe.
const PROBE_FROM: u64 = 32 << 10;
/// The longest one such file is looked at.
const PROBE_TIME: Duration = Duration::from_secs(20);
/// A file changed this lately may still be being written, so a "no" about it isn't kept.
const SETTLED_NS: i64 = 10 * 60 * 1_000_000_000;

/// What a file turned out to hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Holds {
    /// Moving pictures.
    pub video: bool,
    /// Sound.
    pub sound: bool,
}

/// Pictures aren't video, though FFmpeg reads them as a picture stream.
pub(crate) fn holds(info: &MediaInfo) -> Holds {
    let picture =
        info.container.split(',').any(|c| c.ends_with("_pipe") || ["image2", "gif", "apng", "ico"].contains(&c));
    let has =
        |kind: StreamKind| info.streams.iter().any(|s| s.kind == kind && !s.video.as_ref().is_some_and(|v| v.still));
    Holds { video: !picture && has(StreamKind::Video), sound: has(StreamKind::Audio) }
}

/// The endings FFmpeg named when it was last asked, taken in without asking again.
pub(crate) fn learn_kept(c: &rusqlite::Connection) -> Result<(), Error> {
    let kept: Option<String> = c.query_row("SELECT answer FROM ffmpeg_endings LIMIT 1", [], |r| r.get(0)).optional()?;
    if let Some(readers) = kept.and_then(|k| serde_json::from_str::<Vec<(String, Vec<String>)>>(&k).ok()) {
        endings::learn(&readers);
    }
    Ok(())
}

/// The FFmpeg that was asked in this run of the server, so that a scan doesn't ask it again.
static ASKED: tokio::sync::Mutex<Option<(PathBuf, Option<String>)>> = tokio::sync::Mutex::const_new(None);

impl Runner {
    /// Takes in the endings the server's FFmpeg reads, asking it once for each build. Without an answer the fixed
    /// lists stand.
    pub(crate) async fn learn_endings(&self, tools: Option<Tools>) -> R<()> {
        let Some(tools) = tools else {
            return self.read(learn_kept).await;
        };
        let mut asked = ASKED.lock().await;
        let this = (tools.ffmpeg.clone(), tools.version.clone());
        if asked.as_ref() == Some(&this) {
            // Another library's database may be a different one, in a test: what it kept stands.
            return Ok(());
        }
        let Some(build) = tools.build().await else { return self.read(learn_kept).await };
        let key = build.clone();
        let kept: Option<String> = self
            .read(move |c| {
                Ok(c.query_row("SELECT answer FROM ffmpeg_endings WHERE build = ?1", [key], |r| r.get(0)).optional()?)
            })
            .await?;
        let readers = match kept.and_then(|k| serde_json::from_str::<Vec<(String, Vec<String>)>>(&k).ok()) {
            Some(readers) => Some(readers),
            None => {
                let fresh = tools.reader_endings().await;
                if let Some(readers) = &fresh
                    && let Ok(answer) = serde_json::to_string(readers)
                {
                    self.write(move |tx| {
                        tx.execute("DELETE FROM ffmpeg_endings", [])?;
                        tx.execute(
                            "INSERT INTO ffmpeg_endings (build, answer) VALUES (?1, ?2)",
                            params![build, answer],
                        )?;
                        Ok(())
                    })
                    .await?;
                }
                fresh
            }
        };
        if let Some(readers) = readers {
            endings::learn(&readers);
            *asked = Some(this);
        }
        Ok(())
    }

    /// What ffprobe says a file whose name says nothing holds. The answer is kept until the file changes. `None` when
    /// it wasn't looked at: no FFmpeg, a file too small, or this scan has looked at enough.
    pub(crate) async fn probe_odd(&mut self, c: &Cand) -> R<Option<Holds>> {
        let Some(tools) = self.inner.cfg.tools.clone() else { return Ok(None) };
        if c.size < PROBE_FROM || self.probes >= MAX_PROBES_PER_SCAN {
            return Ok(None);
        }
        self.probes += 1;
        let path = c.path.clone();
        let info = tokio::time::timeout(PROBE_TIME, tools.probe(&path)).await.ok().and_then(Result::ok);
        self.ctl().moved();
        let found = info.as_ref().map_or(Holds { video: false, sound: false }, holds);
        let now = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX));
        if found.video || found.sound || now.saturating_sub(c.mtime_ns) > SETTLED_NS {
            let (key, size, modified) = (c.key(), c.size as i64, c.mtime_ns);
            self.write(move |tx| {
                tx.execute(
                    "INSERT INTO odd_files (path, size, modified, video, sound) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT (path) DO UPDATE SET size = ?2, modified = ?3, video = ?4, sound = ?5",
                    params![key, size, modified, found.video, found.sound],
                )?;
                Ok(())
            })
            .await?;
        }
        Ok(Some(found))
    }

    /// The answer kept for a file, while it is as it was.
    pub(crate) async fn odd_answer(&self, c: &Cand) -> R<Option<Holds>> {
        let (key, size, modified) = (c.key(), c.size as i64, c.mtime_ns);
        self.read(move |db| {
            Ok(db
                .query_row(
                    "SELECT video, sound FROM odd_files WHERE path = ?1 AND size = ?2 AND modified = ?3",
                    params![key, size, modified],
                    |r| Ok(Holds { video: r.get(0)?, sound: r.get(1)? }),
                )
                .optional()?)
        })
        .await
    }
}
