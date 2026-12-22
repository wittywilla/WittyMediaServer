// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Automatic conversion of new files after a scan (LIB2-108 to LIB2-110): the files found since the rule was turned on
//! are watched until they have stopped changing, then converted one run at a time, and what came of each is
//! remembered so it is never tried again until it changes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use wms_db::rusqlite::params;
use wms_play::convert::auto::{self, Candidate, Watch};
use wms_play::convert::engine::{Engine, Hooks, RunRequest};
use wms_play::convert::state::Memory;
use wms_play::convert::{FileState, Policy, RunControl, RunRecord, RunState, Summary};

use crate::{Error, Library, now};

/// What the host tells the engine about the world, and what the engine tells back about the library's files.
pub struct ConvertHooks {
    streaming: Box<dyn Fn() -> bool + Send + Sync>,
    replaced: Mutex<Vec<(PathBuf, PathBuf)>>,
}

impl std::fmt::Debug for ConvertHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ConvertHooks")
    }
}

impl ConvertHooks {
    /// Hooks that say people are being served when `streaming` does.
    pub fn new(streaming: impl Fn() -> bool + Send + Sync + 'static) -> ConvertHooks {
        ConvertHooks { streaming: Box::new(streaming), replaced: Mutex::new(Vec::new()) }
    }

    fn take_replaced(&self) -> Vec<(PathBuf, PathBuf)> {
        std::mem::take(&mut *self.replaced.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Hooks for ConvertHooks {
    /// Nothing tells which file someone is watching, so anyone being served holds every file back: never a swap under a
    /// viewer.
    fn is_playing(&self, _path: &Path) -> bool {
        (self.streaming)()
    }
    fn anyone_streaming(&self) -> bool {
        (self.streaming)()
    }
    fn file_replaced(&self, old: &Path, new: &Path) {
        self.replaced.lock().unwrap_or_else(PoisonError::into_inner).push((old.to_path_buf(), new.to_path_buf()));
    }
    fn hour_now(&self) -> u32 {
        use std::time::{SystemTime, UNIX_EPOCH};
        // The hour on this server's clock; the clock is UTC when the zone can't be told.
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        u32::try_from(secs / 3600 % 24).unwrap_or(0)
    }
    fn now(&self) -> i64 {
        now()
    }
}

/// What the memory knew about the files of a run, read once.
struct Recalled(HashMap<String, (String, i64, i64, String)>);

impl Memory for Recalled {
    fn recall(&self, path: &Path, policy: &Policy, size: i64, mtime: i64) -> Option<String> {
        let (hash, s, m, outcome) = self.0.get(path.to_string_lossy().as_ref())?;
        (*hash == policy.hash() && *s == size && *m == mtime).then(|| outcome.clone())
    }
    fn remember(&self, _path: &Path, _policy: &Policy, _size: i64, _mtime: i64, _outcome: &str) {}
}

/// A file the library has, as automatic conversion sees it.
struct Found {
    id: i64,
    paths: Vec<PathBuf>,
}

impl Library {
    /// The files of a library found since automatic conversion was turned on.
    async fn auto_found(&self, library: i64, since: i64) -> Result<Vec<Found>, Error> {
        self.db
            .read(move |c| {
                let mut st = c.prepare_cached(
                    "SELECT i.id, f.path FROM items i JOIN media_files f ON f.item_id = i.id
                     WHERE i.library_id = ?1 AND i.missing = 0
                       AND f.missing = 0 AND i.added_at >= ?2 ORDER BY i.id, f.part",
                )?;
                let rows =
                    st.query_map(params![library, since], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
                let mut out: Vec<Found> = Vec::new();
                for row in rows {
                    let (id, path) = row?;
                    match out.last_mut() {
                        Some(f) if f.id == id => f.paths.push(PathBuf::from(path)),
                        _ => out.push(Found { id, paths: vec![PathBuf::from(path)] }),
                    }
                }
                Ok::<_, Error>(out)
            })
            .await
    }

    async fn auto_recalled(&self, paths: Vec<String>) -> Result<Recalled, Error> {
        self.db
            .read(move |c| {
                let mut st =
                    c.prepare_cached("SELECT policy, size, mtime, outcome FROM convert_memo WHERE path = ?1")?;
                let mut known = HashMap::new();
                for p in paths {
                    let row = st.query_row([&p], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?))
                    });
                    if let Ok(row) = row {
                        known.insert(p, row);
                    }
                }
                Ok::<_, Error>(Recalled(known))
            })
            .await
    }

    /// A library's kind word, and whether it is set to be read only.
    async fn auto_library(&self, library: i64) -> Result<(String, bool), Error> {
        self.db
            .read(move |c| {
                let kind: String = c.query_row("SELECT kind FROM libraries WHERE id = ?1", [library], |r| r.get(0))?;
                Ok::<_, Error>((kind, crate::describe::lib_ctx(c, library, "")?.read_only))
            })
            .await
    }

    /// After a scan ended: converts the library's new files when its rule says to and nothing blocks it. The files are
    /// watched until they have stopped changing for the settle time; `stop` ends the wait. Answers the run, if there was one.
    pub async fn auto_convert(
        &self,
        engine: &Arc<Engine>,
        hooks: &ConvertHooks,
        library: i64,
        save_metadata: bool,
        stop: &AtomicBool,
    ) -> Result<Option<RunRecord>, Error> {
        let settings = self.convert_settings().await?;
        let rule = self.convert_rule(library).await?;
        let (kind, read_only) = self.auto_library(library).await?;
        if !auto::may_act(&kind, read_only, &settings, &rule, save_metadata) {
            return Ok(None);
        }
        engine.set_settings(settings.clone());
        let settle = Duration::from_secs(u64::from(settings.settle_seconds));
        let (tick, started) = (auto::tick(settle), Instant::now());
        let mut watch = Watch::new();
        let mut ready: Vec<Found> = Vec::new();
        loop {
            if stop.load(Ordering::SeqCst) {
                return Ok(None);
            }
            let found = self.auto_found(library, rule.auto_since).await?;
            let memory = self
                .auto_recalled(
                    found.iter().filter_map(|f| f.paths.first()).map(|p| p.to_string_lossy().into_owned()).collect(),
                )
                .await?;
            let cands = auto::candidates(
                found.iter().map(|f| Candidate { id: f.id, paths: f.paths.clone() }).collect(),
                &rule,
                &memory,
            );
            let looked: Vec<(i64, Option<auto::Signature>)> = tokio::task::spawn_blocking(move || {
                cands.into_iter().map(|c| (c.id, auto::signature(&c.paths))).collect()
            })
            .await
            .map_err(|_| Error::invalid("convert", "It was cut off."))?;
            let look = watch.look(&looked, started.elapsed(), settle);
            watch.started(&look.ready);
            for id in &look.ready {
                if let Some(pos) = found.iter().position(|f| f.id == *id) {
                    ready.push(Found { id: *id, paths: found[pos].paths.clone() });
                }
            }
            if look.changing.is_empty() {
                break;
            }
            tokio::time::sleep(tick).await;
        }
        if ready.is_empty() {
            return Ok(None);
        }
        let files: Vec<PathBuf> = ready.iter().flat_map(|f| f.paths.clone()).collect();
        let mut record = RunRecord {
            id: 0,
            library_id: library,
            dry: false,
            auto: true,
            policy: rule.policy.clone(),
            output: rule.output,
            state: RunState::Running,
            by: String::new(),
            created_at: now(),
            finished_at: None,
            summary: Summary { files: u32::try_from(files.len()).unwrap_or(u32::MAX), ..Summary::default() },
        };
        record.id = self.transcode_run_keep(&record).await?;
        let control = RunControl::new();
        let request = RunRequest {
            files,
            policy: rule.policy.clone(),
            output: rule.output,
            dry: false,
            auto: true,
            sidecars: save_metadata || rule.allow_writes,
        };
        let run = engine.run(request, control).await;
        // The library's records follow the files that were swapped, and what came of each is remembered.
        for (old, new) in hooks.take_replaced() {
            self.convert_follow(&old, &new).await?;
        }
        for outcome in &run.files {
            if let Some((size, mtime)) = outcome.seen {
                let states = [(outcome.state, outcome.no_room)];
                if let Some(word) = auto::outcome_to_remember(&states, run.state == RunState::Cancelled) {
                    self.convert_memo_remember(&outcome.path, &rule.policy, size, mtime, word).await?;
                }
            }
            // The file that took its place is the recipe's own work: it isn't looked at again.
            if let (FileState::Done, Some(made)) = (outcome.state, outcome.made.as_ref())
                && let Ok(meta) = std::fs::metadata(made)
            {
                let size = i64::try_from(meta.len()).unwrap_or(i64::MAX);
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
                self.convert_memo_remember(made, &rule.policy, size, mtime, "done").await?;
            }
        }
        record.summary = run.summary.clone();
        record.state = run.state;
        record.finished_at = Some(now());
        self.transcode_run_set(&record).await?;
        Ok(Some(record))
    }

    /// The library's record of a file follows it to its new name.
    async fn convert_follow(&self, old: &Path, new: &Path) -> Result<(), Error> {
        let (old, new) = (old.to_string_lossy().into_owned(), new.to_string_lossy().into_owned());
        let size = std::fs::metadata(&new).map(|m| i64::try_from(m.len()).unwrap_or(0)).unwrap_or(0);
        self.db
            .write(move |tx| {
                tx.execute("UPDATE media_files SET path = ?2, size = ?3 WHERE path = ?1", params![old, new, size])?;
                Ok::<_, Error>(())
            })
            .await
    }
}
