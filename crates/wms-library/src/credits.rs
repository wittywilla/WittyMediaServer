// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Finding intros and credits nothing marks (LIB-123, LIB-124): the episodes of a season are listened to and what
//! neighbours share is kept as a "detected" marker, trusted less than anything a person or the file says. A show's
//! episodes count as listened to once, whatever was found, so a scan does not listen again.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use wms_db::rusqlite::params;
use wms_scan::markers::detect::{self, Episode, Found, HEAD_SEC, MAX_PCM_BYTES, TAIL_SEC};

use crate::{Error, Library};

/// What a listening run is told: when to stop, and when to wait for people being served.
#[derive(Clone)]
pub struct Listening {
    /// Whether to end the run: the server is stopping, or someone cancelled it. What was found so far is kept.
    pub stop: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Whether people are being served; the run waits between episodes while they are.
    pub busy: Arc<dyn Fn() -> bool + Send + Sync>,
}

/// What a run found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Heard {
    /// Episodes looked at.
    pub episodes: u64,
    /// Episodes given an intro.
    pub intros: u64,
    /// Episodes given credits.
    pub credits: u64,
}

struct Ep {
    id: i64,
    path: PathBuf,
    runtime_ms: Option<i64>,
}

impl Library {
    /// The shows of a library with an episode that was never listened to and has no credits from a person or a file,
    /// in the order they were added.
    pub async fn shows_to_listen(&self, library: i64) -> Result<Vec<i64>, Error> {
        self.db
            .read(move |c| {
                let mut q = c.prepare(
                    "SELECT s.parent_id FROM items e JOIN items s ON s.id = e.parent_id AND s.kind = 'season'
                     WHERE e.library_id = ?1 AND e.kind = 'episode' AND e.missing = 0
                       AND json_extract(e.extra, '$.listened') IS NULL
                       AND NOT EXISTS (SELECT 1 FROM markers m WHERE m.item_id = e.id AND m.kind = 'credits'
                                       AND m.source != 'detected')
                     GROUP BY s.parent_id ORDER BY MIN(e.added_at), s.parent_id",
                )?;
                Ok::<_, Error>(q.query_map([library], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?)
            })
            .await
    }

    /// Listens to the seasons of a show (or one season) and keeps what the episodes share as detected markers. A
    /// season needs two episodes that are files. `ffmpeg` listens; `on_episode` is told as each is done.
    pub async fn find_intros(
        &self,
        show: i64,
        season: Option<i64>,
        ffmpeg: PathBuf,
        run: &Listening,
        on_episode: &(dyn Fn() + Send + Sync),
    ) -> Result<Heard, Error> {
        let seasons = self.episodes_by_season(show, season).await?;
        let mut heard = Heard::default();
        for (_, eps) in seasons {
            let mut listened = Vec::with_capacity(eps.len());
            for ep in &eps {
                if (run.stop)() {
                    return Ok(heard);
                }
                while (run.busy)() && !(run.stop)() {
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                }
                let (program, path, runtime) = (ffmpeg.clone(), ep.path.clone(), ep.runtime_ms);
                let id = ep.id;
                let listen = tokio::task::spawn_blocking(move || {
                    let runner = |args: &[String]| detect::run_program(&program, args, MAX_PCM_BYTES);
                    let mut e = detect::episode_of(&runner, id, &path, runtime);
                    // Credits only where the episode is long enough that its end isn't its start.
                    if runtime.is_none_or(|r| r < i64::from(HEAD_SEC + TAIL_SEC) * 1000) {
                        e.tail.clear();
                    }
                    e
                })
                .await
                .map_err(|_| Error::invalid("show", "listening was cut off"))?;
                heard.episodes += 1;
                on_episode();
                listened.push(listen);
            }
            let stop = Arc::clone(&run.stop);
            let (found, _) = detect::season::<()>(&listened, &mut || {
                if stop() { Err(()) } else { Ok(()) }
            });
            let ids: Vec<i64> = listened.iter().map(|e: &Episode| e.id).collect();
            for f in found.values() {
                heard.intros += u64::from(f.intro.is_some());
                heard.credits += u64::from(f.credits.is_some());
            }
            self.keep_detected(ids, found).await?;
        }
        // A run that was cut short has not heard them all: another one may.
        if !(run.stop)() {
            self.mark_listened(show).await?;
        }
        Ok(heard)
    }

    /// How many episodes and seasons a run for this show would listen to. `NotFound` when it is no show here.
    pub async fn listenable(&self, show: i64, season: Option<i64>) -> Result<(usize, usize), Error> {
        let known: bool = self
            .db
            .read(move |c| {
                Ok::<_, Error>(c.query_row(
                    "SELECT EXISTS (SELECT 1 FROM items WHERE id = ?1 AND kind = 'show')",
                    [show],
                    |r| r.get(0),
                )?)
            })
            .await?;
        if !known {
            return Err(Error::NotFound);
        }
        let seasons = self.episodes_by_season(show, season).await?;
        Ok((seasons.values().map(Vec::len).sum(), seasons.len()))
    }

    async fn episodes_by_season(&self, show: i64, season: Option<i64>) -> Result<BTreeMap<i64, Vec<Ep>>, Error> {
        self.db
            .read(move |c| {
                let mut q = c.prepare(
                    "SELECT s.number, e.id, m.path, e.runtime_ms FROM items e
                     JOIN items s ON s.id = e.parent_id AND s.kind = 'season'
                     JOIN media_files m ON m.item_id = e.id AND m.part = 0
                     WHERE s.parent_id = ?1 AND e.kind = 'episode' AND e.missing = 0 AND s.number IS NOT NULL
                       AND (?2 IS NULL OR s.number = ?2)
                     ORDER BY s.number, e.number, e.id",
                )?;
                let mut out: BTreeMap<i64, Vec<Ep>> = BTreeMap::new();
                for row in q.query_map(params![show, season], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        Ep { id: r.get(1)?, path: PathBuf::from(r.get::<_, String>(2)?), runtime_ms: r.get(3)? },
                    ))
                })? {
                    let (number, ep) = row?;
                    out.entry(number).or_default().push(ep);
                }
                // One episode has nothing to be compared with; a season is cut to what can be compared.
                out.retain(|_, eps| eps.len() >= 2);
                for eps in out.values_mut() {
                    eps.truncate(detect::MAX_EPISODES);
                }
                Ok::<_, Error>(out)
            })
            .await
    }

    /// Keeps what was found for some episodes, replacing what an earlier run found; an episode nothing was found for
    /// loses what it had (the file may have been replaced).
    async fn keep_detected(&self, ids: Vec<i64>, found: BTreeMap<i64, Found>) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                for id in ids {
                    tx.execute("DELETE FROM markers WHERE item_id = ?1 AND source = 'detected'", [id])?;
                    if let Some(f) = found.get(&id) {
                        for m in f.markers() {
                            tx.execute(
                                "INSERT OR REPLACE INTO markers (item_id, kind, source, start_ms, end_ms) VALUES (?1, ?2, 'detected', ?3, ?4)",
                                params![id, m.kind.as_str(), m.start_ms, m.end_ms],
                            )?;
                        }
                    }
                }
                Ok::<_, Error>(())
            })
            .await
    }

    /// Notes that every episode of a show was listened for, whatever was found, so it isn't tried again.
    async fn mark_listened(&self, show: i64) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                tx.execute(
                    "UPDATE items SET extra = json_set(extra, '$.listened', 1)
                     WHERE kind = 'episode' AND parent_id IN (SELECT id FROM items WHERE parent_id = ?1 AND kind = 'season')",
                    [show],
                )?;
                Ok::<_, Error>(())
            })
            .await
    }
}
