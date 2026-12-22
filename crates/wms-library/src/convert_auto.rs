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

use wms_db::rusqlite::{OptionalExtension, params};
use wms_play::convert::auto::{self, Candidate, Watch};
use wms_play::convert::engine::{Engine, Hooks, Phase};
use wms_play::convert::state::Memory;
use wms_play::convert::{Policy, RunRecord};

use crate::convert_runs::{RunAsk, cut_off, found_nothing};
use crate::{Error, Library, now};

/// What the host tells the engine about the world, and what the engine tells back about the library's files.
pub struct ConvertHooks {
    streaming: Box<dyn Fn() -> bool + Send + Sync>,
    replaced: Mutex<Vec<(PathBuf, PathBuf)>>,
    /// The files being worked on now: what is being done, and how far along (0 to 100).
    live: Mutex<HashMap<PathBuf, (Phase, f64)>>,
    /// One conversion run at a time; the others wait their turn.
    pub(crate) turn: tokio::sync::Mutex<()>,
    /// One file is tried at a time: it is real work for the processor.
    pub(crate) trying: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for ConvertHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ConvertHooks")
    }
}

impl ConvertHooks {
    /// Hooks that say people are being served when `streaming` does.
    pub fn new(streaming: impl Fn() -> bool + Send + Sync + 'static) -> ConvertHooks {
        ConvertHooks {
            streaming: Box::new(streaming),
            replaced: Mutex::new(Vec::new()),
            live: Mutex::new(HashMap::new()),
            turn: tokio::sync::Mutex::new(()),
            trying: tokio::sync::Mutex::new(()),
        }
    }

    /// What is being done to these files now, for the ones that are being worked on.
    pub(crate) fn working_on(&self, paths: &[PathBuf]) -> Vec<(usize, Phase, f64)> {
        let live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        paths.iter().enumerate().filter_map(|(i, p)| live.get(p).map(|(phase, pct)| (i, *phase, *pct))).collect()
    }

    pub(crate) fn finished_with(&self, path: &Path) {
        self.live.lock().unwrap_or_else(PoisonError::into_inner).remove(path);
    }

    pub(crate) fn take_replaced(&self) -> Vec<(PathBuf, PathBuf)> {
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
        // The hour on this server's clock; the clock is UTC when the zone can't be told.
        u32::try_from(jiff::ZonedDateTime::now().hour()).unwrap_or(0)
    }
    fn now(&self) -> i64 {
        now()
    }
    fn progress(&self, path: &Path, phase: Phase, percent: f64) {
        self.live.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_path_buf(), (phase, percent));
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
    pub(crate) async fn auto_library(&self, library: i64) -> Result<(String, bool), Error> {
        self.db
            .read(move |c| {
                let kind: String = c
                    .query_row("SELECT kind FROM libraries WHERE id = ?1", [library], |r| r.get(0))
                    .optional()?
                    .ok_or(Error::NotFound)?;
                Ok::<_, Error>((kind, crate::describe::lib_ctx(c, library, "")?.read_only))
            })
            .await
    }

    /// After a scan ended: converts the library's new files when its rule says to and nothing blocks it. The files are
    /// watched until they have stopped changing for the settle time; `stop` ends the wait. The run is a quiet task, which
    /// administrators can follow, pause and stop as any other. Answers the run, if there was one.
    pub async fn auto_convert(
        &self,
        engine: &Arc<Engine>,
        hooks: &Arc<ConvertHooks>,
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
        let ask = RunAsk {
            library,
            items: ready.iter().map(|f| f.id).collect(),
            policy: rule.policy.clone(),
            output: rule.output,
            dry: false,
            auto: true,
            by: String::new(),
        };
        let run = match self.convert_begin(ask, save_metadata).await {
            Ok(run) => run,
            // Someone is converting this library by hand: the next scan looks again.
            Err(Error::Conflict(_)) => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut started = self.convert_start(engine, hooks, run, None).await?;
        let run = loop {
            tokio::select! {
                ended = &mut started.ended => break ended.map_err(|_| cut_off())?,
                () = tokio::time::sleep(Duration::from_secs(1)) => {
                    if stop.load(Ordering::SeqCst) {
                        started.control.cancel();
                    }
                }
            }
        };
        if found_nothing(&run) {
            return Ok(None);
        }
        Ok(Some(run))
    }
}
