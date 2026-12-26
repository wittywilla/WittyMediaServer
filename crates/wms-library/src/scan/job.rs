// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The scan job: turns for listing, reading and describing across the server, pause, resume and cancel, carrying on after a restart, giving up
//! on a scan that stalls, and yielding to people being served (LIB-001 to LIB-009).

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::{Notify, mpsc};
use wms_core::{Change, Core, Pauses, TaskSpec, Unfinished};
use wms_media::Budget;
use wms_scan::names::LibraryKind as Kind;
use wms_scan::names::{RuleSet, ScanProfile};
use wms_scan::walk::{FileEntry, FileStamp, WalkItem, WalkOptions, Walker};

use super::hooks::ScanHooks;
use super::store::{self, Options, Run};
use super::turns::{Ask, Held, Lane, Turn, Turns};
use super::types::{Ending, Phase, Problem, Progress, ScanConfig, ScanMode, Scope, Started, State, Status};
use crate::{Error, ItemChange, Library, LibraryEvent, now};

/// A scan of part of a library that is over sooner than this says nothing in the list of tasks, and leaves no history.
const SHORT_LOOK: Duration = Duration::from_secs(5);

type Boxed<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// [`ScanHooks`] with its futures boxed, so a scan can hold any hooks.
trait DynHooks: Send + Sync {
    fn describe(&self, library: i64, items: Vec<i64>, full: bool) -> Boxed<()>;
    fn pictures(&self, library: i64, items: Vec<i64>) -> Boxed<()>;
    fn grown(&self, library: i64, after: i64) -> Boxed<()>;
    fn finished(&self, library: i64) -> Boxed<()>;
}

struct Adapter<H>(Arc<H>);

impl<H: ScanHooks> DynHooks for Adapter<H> {
    fn describe(&self, library: i64, items: Vec<i64>, full: bool) -> Boxed<()> {
        let h = Arc::clone(&self.0);
        Box::pin(async move { h.describe(library, items, full).await })
    }
    fn pictures(&self, library: i64, items: Vec<i64>) -> Boxed<()> {
        let h = Arc::clone(&self.0);
        Box::pin(async move { h.pictures(library, items).await })
    }
    fn grown(&self, library: i64, after: i64) -> Boxed<()> {
        let h = Arc::clone(&self.0);
        Box::pin(async move { h.grown(library, after).await })
    }
    fn finished(&self, library: i64) -> Boxed<()> {
        let h = Arc::clone(&self.0);
        Box::pin(async move { h.finished(library).await })
    }
}

/// Why a scan stopped before its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stop {
    Cancelled,
    Stuck(String),
    Stopping,
}

/// What ends a scan early: a stop, or an error.
#[derive(Debug)]
pub(crate) enum Fail {
    Stop(Stop),
    Error(Error),
}

impl From<Stop> for Fail {
    fn from(s: Stop) -> Fail {
        Fail::Stop(s)
    }
}

impl<E: Into<Error>> From<E> for Fail {
    fn from(e: E) -> Fail {
        Fail::Error(e.into())
    }
}

pub(crate) type R<T> = Result<T, Fail>;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What one scan is told from outside, and what it says it is doing.
pub(crate) struct Control {
    stop: Mutex<Option<Stop>>,
    paused: AtomicBool,
    notify: Notify,
    last: Mutex<Instant>,
    waiting: AtomicUsize,
    what: Mutex<String>,
}

impl Control {
    fn new() -> Control {
        Control {
            stop: Mutex::new(None),
            paused: AtomicBool::new(false),
            notify: Notify::new(),
            last: Mutex::new(Instant::now()),
            waiting: AtomicUsize::new(0),
            what: Mutex::new(String::new()),
        }
    }

    /// Something moved: the scan isn't stuck.
    pub(crate) fn moved(&self) {
        *lock(&self.last) = Instant::now();
    }

    fn doing(&self, what: String) {
        *lock(&self.what) = what;
        self.moved();
    }

    fn stop_with(&self, why: Stop) {
        let mut s = lock(&self.stop);
        if s.is_none() {
            *s = Some(why);
        }
        drop(s);
        self.notify.notify_waiters();
    }

    fn stopped(&self) -> Option<Stop> {
        lock(&self.stop).clone()
    }

    /// Waits while `f` is true (not counted as stuck), until something changes or `d` passes.
    async fn nap(&self, d: Duration) {
        self.waiting.fetch_add(1, Ordering::SeqCst);
        let n = self.notify.notified();
        tokio::select! {
            () = tokio::time::sleep(d) => {}
            () = n => {}
        }
        self.waiting.fetch_sub(1, Ordering::SeqCst);
        self.moved();
    }
}

/// A scan under way, as the others see it.
pub(crate) struct Handle {
    pub(crate) ctl: Control,
    status: Mutex<Status>,
    /// Its line in the list of tasks, once it has one.
    task: OnceLock<wms_core::Progress>,
    /// The number of that line.
    number: OnceLock<i64>,
}

impl Handle {
    /// Holds the scan at its next file or folder, or lets it go on.
    fn hold(&self, paused: bool) {
        self.ctl.paused.store(paused, Ordering::SeqCst);
        self.ctl.notify.notify_waiters();
    }

    /// The list of tasks says how it is, whichever way it was paused.
    fn tell_paused(&self, paused: bool) {
        if let Some(task) = self.task.get() {
            task.tell_paused(paused);
        }
    }
}

pub(crate) struct Inner {
    pub(crate) library: Library,
    hooks: Arc<dyn DynHooks>,
    pub(crate) cfg: ScanConfig,
    turns: Arc<Turns>,
    runs: Mutex<HashMap<i64, Arc<Handle>>>,
    last: Mutex<HashMap<i64, Status>>,
    stopping: AtomicBool,
}

impl Inner {
    /// The module that scans a kind of library. A kind the server walks itself is never handed over whole.
    async fn scan_module(&self, word: &str) -> Result<Option<super::modules::ModuleInfo>, Error> {
        match &self.cfg.modules {
            Some(m) if !super::modules::own_scan(word) => {
                m.scan_module(word).await.map_err(|e| Error::invalid("module", e))
            }
            _ => Ok(None),
        }
    }
}

/// The scan job. Cloning it is cheap.
#[derive(Clone)]
pub struct Scanner {
    pub(crate) inner: Arc<Inner>,
}

impl Scanner {
    /// Whether this kind of library waits for a module: none that looks through it is installed and turned on.
    pub async fn waits_for_module(&self, kind: wms_core::LibraryKind) -> bool {
        let word = kind.word();
        !super::modules::own_scan(word) && !matches!(self.inner.scan_module(word).await, Ok(Some(m)) if m.on)
    }
}

impl std::fmt::Debug for Scanner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scanner").finish_non_exhaustive()
    }
}

/// Who asked for a scan. Neither: the server itself.
#[derive(Default)]
struct Asker {
    /// The account of the person who did.
    by: Option<i64>,
    /// The name of the module that did.
    module: Option<String>,
}

fn core_error(e: wms_core::Error) -> Error {
    match e {
        wms_core::Error::NotFound => Error::NotFound,
        other => Error::invalid("library", other.to_string()),
    }
}

impl Scanner {
    /// A scan job over the library. It reads the libraries and their folders as the server's own work.
    pub fn new(library: Library, hooks: impl ScanHooks, cfg: ScanConfig) -> Scanner {
        Scanner {
            inner: Arc::new(Inner {
                library,
                hooks: Arc::new(Adapter(Arc::new(hooks))),
                cfg,
                turns: Arc::default(),
                runs: Mutex::new(HashMap::new()),
                last: Mutex::new(HashMap::new()),
                stopping: AtomicBool::new(false),
            }),
        }
    }

    /// Starts a scan of a library in the background (LIB-001). The mode says how much is read again (LIB-002). A scan
    /// a restart cut short carries on instead of starting over, unless a full rescan is asked for over a changes one.
    pub async fn start(&self, library: i64, mode: ScanMode) -> Result<Started, Error> {
        Ok(self.begin(library, mode, None, Asker::default()).await?.0)
    }

    /// As [`Scanner::start`], for a person: the task it runs as says that this account started it. Gives the number of
    /// that task too, when a scan started or was under way already.
    pub async fn start_by(&self, library: i64, mode: ScanMode, account: i64) -> Result<(Started, Option<i64>), Error> {
        self.begin(library, mode, None, Asker { by: Some(account), module: None }).await
    }

    /// As [`Scanner::start_by`], for a module, by its name: its task says that the module asked, and for whom when it did
    /// so for a person.
    pub async fn start_for_module(
        &self,
        library: i64,
        mode: ScanMode,
        module: String,
        person: Option<i64>,
    ) -> Result<(Started, Option<i64>), Error> {
        self.begin(library, mode, None, Asker { by: person, module: Some(module) }).await
    }

    /// Starts a changes scan kept to part of a library: what a watched folder said changed (LIB-008). It waits for the
    /// same one-at-a-time slot as every scan. A library a module scans is scanned whole, as the module reads it whole.
    pub async fn start_in(&self, library: i64, scope: Vec<Scope>) -> Result<Started, Error> {
        Ok(self.begin(library, ScanMode::Changes, Some(scope), Asker::default()).await?.0)
    }

    /// Which of these paths are as the library has them: a file with the size and the time it was last read with,
    /// or a folder, whose own time says nothing of the files in it. A path that is gone is not.
    pub(crate) async fn as_known(&self, paths: Vec<PathBuf>) -> Result<HashSet<PathBuf>, Error> {
        let on_disk = tokio::task::spawn_blocking(move || {
            let mut folders = Vec::new();
            let mut files = Vec::new();
            for path in paths {
                match std::fs::metadata(&path) {
                    Ok(m) if m.is_dir() => folders.push(path),
                    Ok(m) => files.push((path, FileStamp::of(&m))),
                    Err(_) => {}
                }
            }
            (folders, files)
        });
        let (folders, files) = on_disk.await.map_err(|e| Error::invalid("path", e.to_string()))?;
        let keys: Vec<String> = files.iter().map(|(path, _)| path.to_string_lossy().into_owned()).collect();
        let (known, gone) = self
            .inner
            .library
            .db
            .read(move |c| Ok::<_, Error>((store::known(c, &keys)?, store::marked_missing(c, &keys)?)))
            .await?;
        // A file marked missing that is back has to be scanned to be found again, whatever its size and time.
        let same = files.into_iter().filter(|(path, stamp)| {
            let key = path.to_string_lossy();
            !gone.contains(key.as_ref())
                && known
                    .get(key.as_ref())
                    .is_some_and(|k| k.read_at > 0 && k.size == stamp.size as i64 && k.modified == stamp.mtime_ns)
        });
        Ok(folders.into_iter().chain(same.map(|(path, _)| path)).collect())
    }

    async fn begin(
        &self,
        library: i64,
        mode: ScanMode,
        scope: Option<Vec<Scope>>,
        asker: Asker,
    ) -> Result<(Started, Option<i64>), Error> {
        let inner = &self.inner;
        let lib = inner.library.core.library_for_server(library).await.map_err(core_error)?;
        let word = lib.kind.word();
        let kind = Kind::parse(word).unwrap_or(Kind::Videos);
        let module = inner.scan_module(word).await?;
        match &module {
            // A kind the server knows, with nothing in folders to scan. A kind a module scans, with no module at all,
            // is scanned all the same: the scan says what is missing, and what the library has is kept.
            None if kind.info().profile == ScanProfile::None && super::modules::own_scan(word) => {
                return Ok((Started::NothingToScan, None));
            }
            Some(m) if !m.on => return Ok((Started::ModuleOff { id: m.id.clone(), name: m.name.clone() }, None)),
            _ => {}
        }
        let handle = Arc::new(Handle {
            ctl: Control::new(),
            status: Mutex::new(Status {
                library,
                state: State::Queued,
                progress: None,
                problems: vec![],
                result: None,
                files: 0,
            }),
            task: OnceLock::new(),
            number: OnceLock::new(),
        });
        {
            let mut runs = lock(&inner.runs);
            if let Some(going) = runs.get(&library) {
                return Ok((Started::AlreadyRunning, going.number.get().copied()));
            }
            runs.insert(library, Arc::clone(&handle));
        }
        // On a task of its own, so that it isn't left half started when whoever asked goes away.
        let inner = Arc::clone(inner);
        let begin = tokio::spawn(async move {
            // Unique per run, so what one run saw is never taken for what the next saw.
            static RUNS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
            let token = now().saturating_mul(1_000_000) + RUNS.fetch_add(1, Ordering::SeqCst) % 1_000_000;
            let started = now();
            let run = inner.library.db.write(move |tx| store::begin_run(tx, library, mode, started, token)).await;
            let run = match run {
                Ok(r) => r,
                Err(e) => {
                    lock(&inner.runs).remove(&library);
                    return Err(e);
                }
            };
            // The list of tasks has every scan, whatever started it. The key is the run's own, so that a scan started right
            // after another ended never waits for that one's task to be put away.
            let full = run.mode == ScanMode::Full;
            let scope = scope.filter(|_| module.is_none());
            let (held, numbered) = (Arc::clone(&handle), Arc::clone(&handle));
            let doing = if full { "Full rescan of" } else { "Scanning" };
            let title = match &asker.module {
                Some(module) => format!("{doing} {}, asked for by {module}", lib.name),
                None => format!("{doing} {}", lib.name),
            };
            let spec = TaskSpec {
                key: Some(run.token.to_string()),
                pauses: Some(Pauses::new(move |pause| held.hold(pause))),
                admin_only: false,
                // What a watched folder set off is over in a moment, and there may be hundreds a day.
                quiet: scope.is_some(),
                by: asker.by,
                library: Some((library, lib.name.clone())),
                again: serde_json::to_string(&(library, full)).ok(),
                ..TaskSpec::new("scan", title)
            };
            let mut runner = Runner::new(Arc::clone(&inner), handle, lib, kind, run);
            runner.scope = scope;
            runner.module = module;
            let work = move |task: wms_core::Progress| {
                let _ = runner.handle.task.set(task.clone());
                runner.task = Some(task);
                Box::pin(runner.go())
            };
            match inner.library.core.start_task(spec, work).await {
                Ok(task) => {
                    let _ = numbered.number.set(task.id);
                    Ok((Started::Started, Some(task.id)))
                }
                Err(e) => {
                    lock(&inner.runs).remove(&library);
                    Err(core_error(e))
                }
            }
        });
        begin.await.map_err(|_| Error::invalid("scan", "the scan couldn't be started"))?
    }

    fn handle(&self, library: i64) -> Option<Arc<Handle>> {
        lock(&self.inner.runs).get(&library).cloned()
    }

    /// Pauses a scan at the next file or folder; the disk is given up meanwhile (LIB-005, LIB-009). False when there
    /// is no scan.
    pub fn pause(&self, library: i64) -> bool {
        let Some(h) = self.handle(library) else { return false };
        h.hold(true);
        h.tell_paused(true);
        true
    }

    /// Carries on a paused scan.
    pub fn resume(&self, library: i64) -> bool {
        let Some(h) = self.handle(library) else { return false };
        h.hold(false);
        h.tell_paused(false);
        true
    }

    /// Whether a scan is to be paused: it is at its next file or folder.
    pub fn paused(&self, library: i64) -> bool {
        self.handle(library).is_some_and(|h| h.ctl.paused.load(Ordering::SeqCst))
    }

    /// Ends a scan. What it did stays.
    pub fn cancel(&self, library: i64) -> bool {
        let Some(h) = self.handle(library) else { return false };
        h.ctl.stop_with(Stop::Cancelled);
        true
    }

    /// Whether a scan of this library is queued or under way.
    pub fn running(&self, library: i64) -> bool {
        lock(&self.inner.runs).contains_key(&library)
    }

    /// How a library's scan is: under way, or what the last one said.
    pub fn status(&self, library: i64) -> Status {
        if let Some(h) = self.handle(library) {
            return lock(&h.status).clone();
        }
        lock(&self.inner.last).get(&library).cloned().unwrap_or(Status {
            library,
            state: State::Idle,
            progress: None,
            problems: vec![],
            result: None,
            files: 0,
        })
    }

    /// What a library's scan has done so far, for a module that asks (getLibraryScan).
    pub fn snapshot(&self, library: i64) -> ScanNow {
        let status = self.status(library);
        let running = self.running(library);
        match status.progress.filter(|_| running) {
            Some(p) => ScanNow {
                running: true,
                total: p.counted(),
                scan: Some(p.scan),
                done: p.looked,
                found: p.found,
                started_at: Some(p.started_at),
            },
            None => ScanNow::default(),
        }
    }

    /// The server is stopping: a scan that ends now carries on at the next start (LIB-006).
    pub fn stopping(&self) {
        self.inner.stopping.store(true, Ordering::SeqCst);
        for h in lock(&self.inner.runs).values() {
            h.ctl.stop_with(Stop::Stopping);
        }
    }

    /// Carries on the scans a restart cut short, each with the mode it was asked for. A library that is gone is
    /// dropped from the list (LIB-006). Gives how many were started.
    pub async fn resume_unfinished(&self) -> Result<usize, Error> {
        let runs = self.inner.library.db.read(store::unfinished).await?;
        let mut n = 0;
        for (library, mode, _since) in runs {
            match self.start(library, mode).await {
                Ok(Started::Started) => n += 1,
                Ok(_) => {}
                Err(Error::NotFound) => {
                    self.inner.library.db.write(move |tx| store::end_run(tx, library)).await?;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(n)
    }

    /// Keeps every scan waiting while this is held, once the turns under way have ended: for work that needs the
    /// files and the database to hold still, such as a backup.
    pub async fn hold(&self) -> Held {
        self.inner.turns.hold().await
    }

    /// Somebody has this library's page open: its turn comes first.
    pub fn opened(&self, library: i64) {
        self.inner.turns.opened(library);
    }

    /// Where a library's scan is, as its page says it. `None` with no scan.
    pub fn stage(&self, library: i64) -> Option<Stage> {
        let status = lock(&self.handle(library)?.status).clone();
        let waiting = || Stage::Waiting { ahead: self.inner.turns.ahead(library) as u64 };
        if status.state == State::Paused {
            return Some(Stage::Paused);
        }
        let Some(p) = status.progress else { return Some(waiting()) };
        let (done, total) = (p.done, p.total);
        Some(match p.phase {
            Phase::Waiting => waiting(),
            Phase::Looking if status.state == State::Queued => waiting(),
            Phase::Looking | Phase::Tidying => Stage::Listing { files: p.looked },
            Phase::Reading | Phase::Sound => Stage::Reading { done, total },
            Phase::Describing => Stage::Describing { done, total },
        })
    }
}

/// Where a library's scan is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Behind this many libraries.
    Waiting {
        /// How many are listed first.
        ahead: u64,
    },
    /// Listing its folders.
    Listing {
        /// Files looked at so far.
        files: u64,
    },
    /// Reading inside its files.
    Reading {
        /// How many are done.
        done: u64,
        /// Of how many.
        total: u64,
    },
    /// Describing what is new.
    Describing {
        /// How many are done.
        done: u64,
        /// Of how many.
        total: u64,
    },
    /// Held by somebody.
    Paused,
}

/// How a scan is going, as a module is told.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanNow {
    /// Whether a scan is going on.
    pub running: bool,
    /// Its id, the same as `library.scan.started` gave.
    pub scan: Option<String>,
    /// How many files it has looked at.
    pub done: u64,
    /// How many of them it has taken in as items.
    pub found: u64,
    /// How many files it looks at, once that is known.
    pub total: Option<u64>,
    /// When it began, Unix seconds.
    pub started_at: Option<i64>,
}

/// A scan, running.
pub(crate) struct Runner {
    pub(crate) inner: Arc<Inner>,
    handle: Arc<Handle>,
    pub(crate) library: i64,
    /// The library's kind, as modules' manifests name it.
    pub(crate) word: &'static str,
    pub(crate) kind: Kind,
    pub(crate) roots: Vec<PathBuf>,
    pub(crate) run: Run,
    pub(crate) rules: RuleSet,
    pub(crate) opts: Options,
    pub(crate) budget: Budget,
    /// Files handed to ffprobe to find out what they are.
    pub(crate) probes: usize,
    /// How many files are read ahead: one on a server that spares its processor.
    pub(crate) lookahead: usize,
    pub(crate) offline: Vec<PathBuf>,
    pub(crate) cache: HashMap<(String, String), i64>,
    /// Files read since the last save that gave nothing to play, and why, in words.
    pub(crate) unread: HashMap<String, String>,
    turn: Option<Turn>,
    /// Which turn the work at hand takes, and since when it has had it.
    lane: Lane,
    since: Instant,
    low_power: bool,
    /// Titles are being taken from the names: what is inside the files is read later.
    pub(crate) listing: bool,
    /// The second pass, over the files the listing left unread.
    pub(crate) second: bool,
    /// Files the listing left to be read.
    pub(crate) to_read: u64,
    /// Titles this scan added while listing.
    pub(crate) fresh: HashSet<i64>,
    /// Files looked at, once the listing is over.
    listed: Option<u64>,
    pub(crate) done: u64,
    /// Items taken in so far.
    pub(crate) found: u64,
    /// Titles this scan added, changed and took away, as told to listeners.
    pub(crate) counted: [u64; 3],
    pub(crate) failed: u64,
    started: Instant,
    /// When progress was last told to listeners, in milliseconds after the start; 0 for never.
    told_at: std::sync::atomic::AtomicU64,
    module: Option<super::modules::ModuleInfo>,
    /// The part of the library this scan is kept to. `None` is all of it.
    pub(crate) scope: Option<Vec<Scope>>,
    /// Files a module took, which the server's own walk leaves out.
    pub(crate) taken: HashSet<PathBuf>,
    /// The scan in the list of tasks.
    task: Option<wms_core::Progress>,
    /// Videos left out because they are as small as a sample.
    small: u64,
    /// When it was started.
    began: Instant,
}

impl Runner {
    fn new(inner: Arc<Inner>, handle: Arc<Handle>, lib: wms_core::Library, kind: Kind, run: Run) -> Runner {
        let roots: Vec<PathBuf> = lib.folders.iter().map(PathBuf::from).collect();
        let lookahead = inner.cfg.lookahead;
        Runner {
            inner,
            handle,
            library: lib.id,
            word: lib.kind.word(),
            kind,
            rules: RuleSet::default(),
            roots,
            run,
            opts: Options::default(),
            budget: Budget::default(),
            probes: 0,
            lookahead,
            offline: Vec::new(),
            cache: HashMap::new(),
            unread: HashMap::new(),
            turn: None,
            lane: Lane::List,
            since: Instant::now(),
            low_power: false,
            listing: false,
            second: false,
            to_read: 0,
            fresh: HashSet::new(),
            listed: None,
            done: 0,
            found: 0,
            counted: [0; 3],
            failed: 0,
            started: Instant::now(),
            told_at: std::sync::atomic::AtomicU64::new(0),
            module: None,
            scope: None,
            taken: HashSet::new(),
            task: None,
            small: 0,
            began: Instant::now(),
        }
    }

    pub(crate) fn ctl(&self) -> &Control {
        &self.handle.ctl
    }

    /// Updates what is shown of the scan, which also says it is moving.
    pub(crate) fn progress(&self, change: impl FnOnce(&mut Progress)) {
        let snapshot = {
            let mut s = lock(&self.handle.status);
            let p = s.progress.get_or_insert_with(|| Progress {
                library: self.library,
                phase: Phase::Waiting,
                current: String::new(),
                done: 0,
                total: 0,
                started_at: self.run.since,
                mode: self.run.mode,
                resumed: self.run.resumed,
                scan: self.run.token.to_string(),
                looked: 0,
                found: 0,
            });
            change(p);
            p.looked = self.listed.unwrap_or(self.done);
            p.found = self.found;
            let what = if p.current.is_empty() {
                format!("it was {}", p.phase.words().to_lowercase())
            } else {
                format!("it was on {}", p.current)
            };
            self.handle.ctl.doing(what);
            p.clone()
        };
        self.report(&snapshot);
        (self.inner.cfg.progress)(&snapshot);
        self.tell_progress(&snapshot);
    }

    /// Says in the list of tasks how far the scan is: its phase, and the files done of those there are where that is
    /// known. No file is named: people who aren't administrators may see it.
    fn report(&self, p: &Progress) {
        let Some(task) = &self.task else { return };
        // A short look at part of a library stays out of the history.
        if self.scope.is_some() && self.began.elapsed() < SHORT_LOOK {
            return;
        }
        let count = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
        if p.total > 0 {
            let unit = if p.phase == Phase::Describing { "titles" } else { "files" };
            task.report_work(count(p.done), Some(count(p.total)), unit, p.phase.words());
        } else {
            task.report_work(count(p.looked), None, "files", p.phase.words());
        }
    }

    /// Says in the list of tasks that the scan is held.
    fn report_paused(&self) {
        let progress = lock(&self.handle.status).progress.clone();
        if let (Some(task), Some(p)) = (&self.task, progress) {
            task.report_work(i64::try_from(p.looked).unwrap_or(i64::MAX), None, "files", "Paused");
        }
    }

    /// Tells listeners how far the scan is, at most once a second.
    fn tell_progress(&self, p: &Progress) {
        use std::sync::atomic::Ordering;
        let library = &self.inner.library;
        if !library.listened_to() {
            return;
        }
        let now_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX).max(1);
        let last = self.told_at.load(Ordering::Relaxed);
        if last != 0 && now_ms.saturating_sub(last) < 1000 {
            return;
        }
        self.told_at.store(now_ms, Ordering::Relaxed);
        library.emit(|| LibraryEvent::ScanProgress {
            library: self.library,
            scan: p.scan.clone(),
            done: p.looked,
            found: p.found,
            total: p.counted(),
        });
    }

    pub(crate) fn phase(&self, phase: Phase) {
        self.progress(|p| {
            p.phase = phase;
            p.current.clear();
            p.done = 0;
            p.total = 0;
        });
    }

    /// Leaves a note for the owner about something that went wrong, without stopping the scan.
    pub(crate) fn problem(&self, path: &str, message: &str) {
        tracing::warn!(library = self.library, path, "{message}");
        let mut s = lock(&self.handle.status);
        if let Some(p) = s.problems.iter_mut().find(|p| p.message == message && p.path == path) {
            p.count += 1;
        } else if s.problems.len() < 200 {
            s.problems.push(Problem { path: path.to_owned(), message: message.to_owned(), count: 1 });
        }
    }

    /// A file couldn't be added; the scan goes on.
    pub(crate) fn failed_file(&mut self, path: &std::path::Path, what: &str) {
        self.failed += 1;
        self.problem(&path.to_string_lossy(), what);
    }

    /// A point where the scan may be paused, cancelled or told to wait for people being served. Called at every file or
    /// folder.
    pub(crate) async fn point(&mut self) -> R<()> {
        let mut held = false;
        let mut new = false;
        loop {
            let handle = Arc::clone(&self.handle);
            let n = handle.ctl.notify.notified();
            tokio::pin!(n);
            if let Some(s) = handle.ctl.stopped() {
                return Err(s.into());
            }
            if handle.ctl.paused.load(Ordering::SeqCst) {
                held = true;
                // Paused: another library may have the disk meanwhile (LIB-009).
                self.turn = None;
                lock(&handle.status).state = State::Paused;
                self.report_paused();
                handle.tell_paused(true);
                handle.ctl.waiting.fetch_add(1, Ordering::SeqCst);
                n.await;
                handle.ctl.waiting.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            if held {
                held = false;
                handle.tell_paused(false);
            }
            let spent = self.since.elapsed() >= self.inner.cfg.batch || self.inner.turns.listing_waits();
            if self.lane != Lane::List && spent {
                self.turn = None;
            }
            if self.turn.is_some() {
                break;
            }
            new = true;
            self.take_turn().await?;
            if self.turn.is_some() {
                break;
            }
        }
        let mut waited = Duration::ZERO;
        while (self.inner.cfg.busy)() && waited < self.inner.cfg.busy_max {
            // Someone is being served: the scan waits its turn, and waiting isn't being stuck. It never waits for
            // ever: after a while one piece goes through, so a long film cannot hold a scan back for good (LIB-009).
            self.ctl().nap(self.inner.cfg.busy_wait).await;
            waited += self.inner.cfg.busy_wait;
            if let Some(s) = self.ctl().stopped() {
                return Err(s.into());
            }
        }
        if new {
            self.since = Instant::now();
        }
        self.ctl().moved();
        Ok(())
    }

    /// Waits for a turn; comes back without one when the scan is paused meanwhile.
    async fn take_turn(&mut self) -> R<()> {
        let turns = Arc::clone(&self.inner.turns);
        let ask = Ask {
            library: self.library,
            lane: self.lane,
            small: self.scope.is_some(),
            alone: self.low_power || (self.inner.cfg.alone)(),
        };
        let handle = Arc::clone(&self.handle);
        let task = self.task.clone();
        let queued = move || {
            let progress = {
                let mut status = lock(&handle.status);
                status.state = State::Queued;
                status.progress.clone()
            };
            if let (Some(task), Some(p)) = (task, progress) {
                let count = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
                let total = (p.total > 0).then(|| count(p.total));
                let unit = if p.phase == Phase::Describing { "titles" } else { "files" };
                let done = if total.is_some() { p.done } else { p.looked };
                task.report_work(count(done), total, unit, Phase::Waiting.words());
            }
        };
        self.ctl().waiting.fetch_add(1, Ordering::SeqCst);
        let take = turns.take(ask, queued);
        tokio::pin!(take);
        let got = loop {
            let n = self.ctl().notify.notified();
            tokio::pin!(n);
            if self.ctl().stopped().is_some() || self.handle.ctl.paused.load(Ordering::SeqCst) {
                break None;
            }
            tokio::select! {
                t = &mut take => break Some(t),
                () = &mut n => {}
            }
        };
        self.ctl().waiting.fetch_sub(1, Ordering::SeqCst);
        let Some(turn) = got else { return self.ctl().stopped().map_or(Ok(()), |s| Err(s.into())) };
        self.turn = Some(turn);
        let progress = {
            let mut status = lock(&self.handle.status);
            status.state = State::Running;
            status.progress.clone()
        };
        if let Some(progress) = progress {
            self.report(&progress);
        }
        self.ctl().moved();
        Ok(())
    }

    /// Gives the turn back and has the next point wait for one of this kind.
    fn then(&mut self, lane: Lane) {
        self.turn = None;
        self.lane = lane;
    }

    /// Runs blocking work without keeping a cancelled scan waiting: a share that hangs may never answer.
    pub(crate) async fn blocking<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> R<T> {
        let work: Box<dyn FnOnce() -> Box<dyn std::any::Any + Send> + Send> = Box::new(move || Box::new(work()));
        let made = self.blocking_dyn(work).await?;
        made.downcast::<T>().map(|b| *b).map_err(|_| {
            Fail::Error(Error::invalid("scan", "the scan stopped while reading a folder. Scan the library again"))
        })
    }

    /// What `blocking` does, once for every kind of answer.
    #[inline(never)]
    async fn blocking_dyn(
        &self,
        work: Box<dyn FnOnce() -> Box<dyn std::any::Any + Send> + Send>,
    ) -> R<Box<dyn std::any::Any + Send>> {
        let mut task = tokio::task::spawn_blocking(work);
        loop {
            let n = self.ctl().notify.notified();
            tokio::pin!(n);
            if let Some(s) = self.ctl().stopped() {
                return Err(s.into());
            }
            tokio::select! {
                r = &mut task => {
                    return r.map_err(|_| Fail::Error(Error::invalid("scan", "the scan stopped while reading a folder. Scan the library again")));
                }
                () = &mut n => {}
            }
        }
    }

    /// Waits for something outside (a module's answer) without keeping a cancelled or stuck scan waiting.
    pub(crate) async fn raced<T: Send>(&self, work: impl std::future::Future<Output = T> + Send) -> R<T> {
        let mut answer = None;
        let slot = &mut answer;
        self.raced_unit(Box::pin(async move { *slot = Some(work.await) })).await?;
        answer
            .ok_or_else(|| Fail::Error(Error::invalid("scan", "the scan stopped unexpectedly. Scan the library again")))
    }

    /// What `raced` does, once for every kind of answer.
    #[inline(never)]
    async fn raced_unit(
        &self,
        mut work: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>>,
    ) -> R<()> {
        loop {
            let n = self.ctl().notify.notified();
            tokio::pin!(n);
            if let Some(s) = self.ctl().stopped() {
                return Err(s.into());
            }
            tokio::select! {
                () = &mut work => return Ok(()),
                () = &mut n => {}
            }
        }
    }

    /// Reads from the database, in the scan's own time.
    pub(crate) async fn read<T: Send + 'static>(
        &self,
        work: impl FnOnce(&wms_db::rusqlite::Connection) -> Result<T, Error> + Send + 'static,
    ) -> R<T> {
        self.ctl().moved();
        Ok(self.inner.library.db.read(work).await?)
    }

    /// Writes to the database, in the scan's own time.
    pub(crate) async fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&wms_db::rusqlite::Transaction<'_>) -> Result<T, Error> + Send + 'static,
    ) -> R<T> {
        self.ctl().moved();
        Ok(self.inner.library.db.write(work).await?)
    }

    pub(crate) fn core(&self) -> &Core {
        &self.inner.library.core
    }

    // -------------------------------------------------------------------------------------------- the run

    /// The scan from beginning to end, and what becomes of it, in the words of the list of tasks.
    async fn go(self) -> Result<String, Unfinished> {
        let inner = Arc::clone(&self.inner);
        let handle = Arc::clone(&self.handle);
        let (library, run, part) = (self.library, self.run, self.scope.is_some());
        let (check, after) = (inner.cfg.stuck_check, inner.cfg.stuck_after);
        let watching = {
            let h = Arc::clone(&handle);
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(check);
                tick.tick().await;
                loop {
                    tick.tick().await;
                    let idle = lock(&h.ctl.last).elapsed();
                    if h.ctl.waiting.load(Ordering::SeqCst) == 0 && idle >= after {
                        let what = lock(&h.ctl.what).clone();
                        let what = if what.is_empty() { "scanning".to_owned() } else { what };
                        h.ctl.stop_with(Stop::Stuck(format!(
                            "Nothing moved for {} while {what}, so the scan was stopped as stuck. Scan the library again. \
                             If it stops at the same place, the log has the details.",
                            minutes(after)
                        )));
                        return;
                    }
                }
            })
        };
        // Stopping it from the list of tasks is cancelling it. The server stopping isn't: then it carries on later.
        let stopping_task = self.task.clone().map(|task| {
            let (h, core) = (Arc::clone(&handle), self.core().clone());
            tokio::spawn(async move {
                task.stopped().await;
                if !core.is_stopping() {
                    h.ctl.stop_with(Stop::Cancelled);
                }
            })
        });
        let task = tokio::spawn(async move {
            let mut me = self;
            let r = Box::pin(me.scan()).await;
            (r, me.problems_count(), me.done)
        });
        let (result, problems, files) = match task.await {
            Ok(x) => x,
            Err(_) => (
                Err(Fail::Error(Error::invalid(
                    "scan",
                    "the scan stopped unexpectedly. Scan the library again. If it stops again, look in Settings, Logs",
                ))),
                0,
                0,
            ),
        };
        watching.abort();
        if let Some(waiting) = stopping_task {
            waiting.abort();
        }
        let _ = problems;
        let stopping = inner.stopping.load(Ordering::SeqCst);
        let ending = match result {
            Ok(_) => Ending::Done,
            Err(Fail::Stop(Stop::Cancelled)) => Ending::Cancelled,
            Err(Fail::Stop(Stop::Stuck(m))) => Ending::Stuck(m),
            Err(Fail::Stop(Stop::Stopping)) => Ending::Stopped,
            Err(Fail::Error(_)) if stopping => Ending::Stopped,
            Err(Fail::Error(e)) => Ending::Failed(e.to_string()),
        };
        // What a restart cut short carries on at the next start; anything else is over.
        if ending != Ending::Stopped {
            let _ = inner.library.db.write(move |tx| store::end_run(tx, library)).await;
        }
        let mut status = lock(&handle.status).clone();
        status.state = State::Idle;
        status.progress = None;
        status.files = files;
        match &ending {
            Ending::Done => {}
            Ending::Cancelled => status.result = Some("The scan was canceled. What it had done is kept.".into()),
            Ending::Stuck(m) => status.result = Some(m.clone()),
            Ending::Stopped => {
                status.result = Some(
                    "The server stopped during this scan. It carries on where it left off when the server starts again."
                        .into(),
                );
            }
            Ending::Failed(m) => status.result = Some(m.clone()),
        }
        let words = status.result.clone().unwrap_or_default();
        // The task ends with the files the scan did, whatever it counted last.
        if !part && let (Some(task), Ok(files)) = (handle.task.get(), i64::try_from(files)) {
            task.report_count(files, files, "files");
        }
        lock(&inner.last).insert(library, status);
        lock(&inner.runs).remove(&library);
        (inner.cfg.ended)(library, &ending);
        if ending == Ending::Done {
            let _ = run;
        }
        match ending {
            Ending::Done => Ok(words),
            Ending::Cancelled => Err(Unfinished::Cancelled),
            Ending::Stuck(why) | Ending::Failed(why) => Err(Unfinished::Failed(why)),
            Ending::Stopped => Err(Unfinished::Interrupted(words)),
        }
    }

    fn problems_count(&self) -> u64 {
        lock(&self.handle.status).problems.iter().map(|p| p.count).sum::<u64>()
    }

    /// The scan itself.
    async fn scan(&mut self) -> R<()> {
        // First, so nothing about the scan is told before it began.
        let (scan_id, library_id) = (self.run.token.to_string(), self.library);
        self.inner.library.emit(|| LibraryEvent::ScanStarted { library: library_id, scan: scan_id });
        self.progress(|p| p.phase = Phase::Waiting);
        let library = self.library;
        self.core().tell(Change::Items { library });
        self.low_power = self.core().settings().await.is_ok_and(|s| s.playback.low_power);
        self.point().await?;
        let opts = self.read(move |c| store::options(c, library)).await?;
        self.rules = store::rule_set(&opts, &self.roots);
        self.opts = opts;
        if self.low_power {
            self.lookahead = 1;
        }
        // Only videos have a second pass. A song's place is in its tags, so songs are read as they are listed.
        let videos = matches!(self.kind.info().profile, ScanProfile::Video | ScanProfile::Clips | ScanProfile::Creator);
        self.listing = videos && self.inner.cfg.tools.is_some();
        self.phase(Phase::Looking);
        let before = self.read(move |c| store::newest_before(c, library)).await?;
        if let Some(m) = self.module.take() {
            // It may have been turned off or removed while the scan waited for its turn.
            let now = self.inner.scan_module(self.word).await?;
            self.module = Some(now.unwrap_or(super::modules::ModuleInfo { on: false, ..m }));
        }
        // Files that entries of a module have are its items already: nothing is made of them again.
        let library = self.library;
        let entries = self.read(move |c| store::entry_files(c, library)).await?;
        self.taken.extend(entries.into_iter().map(PathBuf::from));
        if let Some(m) = self.module.clone().filter(|m| m.on) {
            Box::pin(super::by_module::scan(self, &m)).await?;
        } else if let Some(m) = self.module.clone() {
            // Without the module nothing can be told to be one, which isn't everything being gone.
            self.problem("", &format!("{} isn't installed or is turned off, so nothing here can tell what these files are. The library's items are kept as they are.", m.name));
            return Ok(());
        } else if !super::modules::own_scan(self.word) {
            // Never walked by the server: what it would make of a game's file is a video.
            // What the library has says which module scanned it before.
            let was = match self.read(move |c| store::made_by(c, library)).await? {
                Some(module) => format!("The module {module} scanned this one before. "),
                None => String::new(),
            };
            self.problem("", &format!("No installed module scans {} libraries, so nothing here can tell what these files are. {was}Install a module that scans {}, then scan again. The library's items are kept as they are.", self.word, self.word));
            return Ok(());
        } else {
            Box::pin(super::claims::scan(self)).await?;
            if self.kind == wms_scan::names::LibraryKind::Commercials {
                let (library, at) = (self.library, now());
                let changed = self.write(move |tx| store::extras_to_clips(tx, library, at)).await?;
                self.counted[1] += changed.len() as u64;
                self.inner.library.emit_items(library, ItemChange::Changed, changed).await;
            }
            Box::pin(self.walk_roots()).await?;
        }
        Box::pin(self.tidy()).await?;
        // The titles are there to see from now on; the rest waits behind libraries not listed yet.
        self.listing = false;
        self.core().tell(Change::Items { library: self.library });
        self.then(Lane::Read);
        if self.to_read > 0 {
            Box::pin(self.read_files()).await?;
        }
        Box::pin(super::disc_length::read(self)).await?;
        Box::pin(self.fill_sounds()).await?;
        // Pictures chosen by older rules are looked at once more, before the describing that gives a title another.
        let rechosen = Box::pin(self.recheck_pictures()).await?;
        self.then(Lane::Look);
        Box::pin(self.describe_phase()).await?;
        self.then(Lane::Read);
        let (library, at) = (self.library, now());
        if self.scope.is_none() {
            // Part of a library isn't the library: the periodic scan still goes by the last whole one.
            self.write(move |tx| store::touch_last_scan(tx, library, at)).await?;
        }
        let ids_with_no_pictures = Box::pin(self.items_wanting_pictures()).await?;
        if !ids_with_no_pictures.is_empty() || rechosen > 0 {
            Box::pin(self.make_pictures(ids_with_no_pictures)).await?;
        }
        self.core().tell(Change::Items { library });
        let [added, changed, removed] = self.counted;
        let scan = self.run.token.to_string();
        self.inner.library.emit(|| LibraryEvent::ScanFinished { library, scan, added, changed, removed });
        self.turn = None;
        if let Some(after) = before.filter(|_| added > 0) {
            self.inner.hooks.grown(library, after).await;
        }
        self.inner.hooks.finished(library).await;
        let took = self.started.elapsed();
        let msg = result_words(self.done, self.failed + self.problems_count(), self.small, took);
        lock(&self.handle.status).result = Some(msg);
        Ok(())
    }

    /// Walks the folders again and reads inside the files the listing left unread.
    async fn read_files(&mut self) -> R<()> {
        let found = self.found;
        self.listed = Some(self.done);
        self.done = 0;
        self.second = true;
        self.phase(Phase::Reading);
        let total = self.to_read;
        self.progress(|p| p.total = total);
        self.point().await?;
        Box::pin(self.walk_roots()).await?;
        self.second = false;
        self.done = self.listed.take().unwrap_or(self.done);
        self.found = self.found.max(found);
        Ok(())
    }

    /// Posters for the titles that have none, a few at a time. None named is all of them.
    async fn make_pictures(&mut self, items: Vec<i64>) -> R<()> {
        let library = self.library;
        let mut left = items.as_slice();
        let mut size = 8;
        loop {
            self.point().await?;
            let (chunk, rest) = left.split_at(size.min(left.len()));
            let began = Instant::now();
            self.inner.hooks.pictures(library, chunk.to_vec()).await;
            size = next_size(size, began.elapsed());
            left = rest;
            if left.is_empty() {
                return Ok(());
            }
        }
    }

    /// What to walk: each library folder, or the parts of them a scope names, each with the library folder it is in
    /// and whether only its own files are meant.
    fn targets(&self) -> Vec<(PathBuf, PathBuf, bool)> {
        match &self.scope {
            None => self.roots.iter().map(|r| (r.clone(), r.clone(), false)).collect(),
            Some(scope) => scope
                .iter()
                .map(|s| {
                    let root = wms_scan::names::rules::root_for(&self.roots, s.path());
                    (root, s.path().to_path_buf(), matches!(s, Scope::Files(_)))
                })
                .collect(),
        }
    }

    fn walk_options(&self, start: PathBuf, files_only: bool) -> WalkOptions {
        let mut options = WalkOptions::new(self.kind, start);
        if files_only {
            options.max_depth = 0;
        }
        options.roots = self.roots.clone();
        options
    }

    /// The files this scan looks at whose names end in one of `endings`, for modules that take such files. A folder
    /// that can't be read is left to the walk that follows to say so.
    pub(crate) async fn offered(&self, endings: Vec<String>) -> R<Vec<FileEntry>> {
        let walks: Vec<WalkOptions> = self
            .targets()
            .into_iter()
            .map(|(_, start, files_only)| WalkOptions {
                endings: endings.clone(),
                ..self.walk_options(start, files_only)
            })
            .collect();
        let handle = Arc::clone(&self.handle);
        self.blocking(move || {
            let mut out = Vec::new();
            for options in walks {
                let mut walker = Walker::new(options);
                while let Some(found) = walker.next_folder() {
                    if handle.ctl.stopped().is_some() {
                        return out;
                    }
                    handle.ctl.moved();
                    out.extend(found.into_iter().filter_map(|i| match i {
                        WalkItem::File(f) => Some(f),
                        _ => None,
                    }));
                }
            }
            out
        })
        .await
    }

    /// Walks each folder of the library, one directory at a time, so what is in memory is a folder, never a library.
    async fn walk_roots(&mut self) -> R<()> {
        self.learn_endings(self.inner.cfg.tools.clone()).await?;
        let targets = self.targets();
        let mut reachable: HashMap<PathBuf, bool> = HashMap::new();
        for (root, start, files_only) in targets {
            self.point().await?;
            if !reachable.contains_key(&root) {
                self.progress(|p| p.current = root.to_string_lossy().into_owned());
                // A drive or share that is away (an unmounted mount point reads as an empty folder) is not the same
                // as every file having been deleted (LIB-010).
                let probe = root.clone();
                let listed = self.blocking(move || std::fs::read_dir(&probe).map(|mut d| d.next().is_some())).await?;
                let ok = matches!(listed, Ok(true));
                if !ok && self.second {
                    self.offline.push(root.clone());
                } else if !ok {
                    tracing::warn!(library = self.library, dir = %root.display(), "library folder is empty or can't be reached; keeping its items: {listed:?}");
                    self.problem(
                        &root.to_string_lossy(),
                        "This folder is empty or can't be reached, so what it held is being kept for now. If it's on a drive or a share, check that it's connected.",
                    );
                    self.offline.push(root.clone());
                }
                reachable.insert(root.clone(), ok);
            }
            if reachable.get(&root) != Some(&true) {
                continue;
            }
            if start != root {
                // Part of a library folder that is there: when the part is gone, so is what it held.
                let probe = start.clone();
                if !self.blocking(move || probe.is_dir()).await? {
                    continue;
                }
            }
            let mut walk_opts = self.walk_options(start.clone(), files_only);
            walk_opts.playlists = self.kind.is_audio();
            let (tx, mut rx) = mpsc::channel::<WalkItem>(256);
            let walker = tokio::task::spawn_blocking(move || {
                let mut walk = Walker::new(walk_opts);
                for item in walk.by_ref() {
                    if tx.blocking_send(item).is_err() {
                        break; // the scan stopped listening
                    }
                }
                walk.left_out_small()
            });
            let mut dir: Option<PathBuf> = None;
            let mut group: Vec<WalkItem> = Vec::new();
            let mut unreadable = 0usize;
            let result: R<()> = async {
                loop {
                    let item = {
                        let n = self.ctl().notify.notified();
                        tokio::pin!(n);
                        if let Some(s) = self.ctl().stopped() {
                            return Err(s.into());
                        }
                        tokio::select! {
                            i = rx.recv() => i,
                            () = &mut n => continue,
                        }
                    };
                    self.ctl().moved();
                    let Some(item) = item else { break };
                    match &item {
                        WalkItem::Unreadable { path, error, missing } => {
                            if !missing && !self.second {
                                unreadable += 1;
                                if unreadable <= 2000 {
                                    self.offline.push(path.clone());
                                }
                                self.problem(
                                    &path.to_string_lossy(),
                                    &format!(
                                        "Some of this folder couldn't be read ({error}). What it held is kept for now."
                                    ),
                                );
                            }
                            continue;
                        }
                        WalkItem::TooDeep(_) if files_only || self.second => continue, // its folders are not this scan's
                        WalkItem::TooDeep(path) => {
                            self.problem(&path.to_string_lossy(), "This folder is nested too deep to be scanned.");
                            continue;
                        }
                        _ => {}
                    }
                    let parent = match &item {
                        WalkItem::File(f) => f.path.parent().map(PathBuf::from),
                        WalkItem::Disc(d) => d.path.parent().map(PathBuf::from),
                        _ => None,
                    }
                    .unwrap_or_default();
                    if dir.as_ref().is_some_and(|d| *d != parent) {
                        let d = dir.take().unwrap_or_default();
                        Box::pin(self.group(&d, std::mem::take(&mut group))).await?;
                    }
                    dir = Some(parent);
                    group.push(item);
                }
                if let Some(d) = dir.take() {
                    Box::pin(self.group(&d, std::mem::take(&mut group))).await?;
                }
                Ok(())
            }
            .await;
            drop(rx);
            let small = walker.await.unwrap_or(0);
            if !self.second {
                self.small += small; // the second pass meets the same ones
            }
            result?;
            if unreadable > 2000 {
                // Too many places to name: nothing under the folder can be called gone.
                self.offline.push(start);
            }
        }
        Ok(())
    }

    /// One folder's worth of what the walk found.
    async fn group(&mut self, dir: &std::path::Path, mut items: Vec<WalkItem>) -> R<()> {
        self.point().await?;
        items.retain(|i| !matches!(i, WalkItem::File(f) if self.taken.contains(&f.path)));
        self.progress(|p| p.current = dir.to_string_lossy().into_owned());
        match self.kind.info().profile {
            ScanProfile::Video | ScanProfile::Clips if self.kind.is_episodic() => {
                Box::pin(super::tv::group(self, dir, items)).await
            }
            ScanProfile::Video | ScanProfile::Clips | ScanProfile::Creator => {
                Box::pin(super::video::group(self, dir, items)).await
            }
            ScanProfile::Audio => Box::pin(super::music::group(self, dir, items)).await,
            ScanProfile::Books => Box::pin(super::books::group(self, dir, items)).await,
            ScanProfile::Photos => Box::pin(super::photos::group(self, dir, items)).await,
            ScanProfile::None => Ok(()),
        }
    }

    /// Marks what has gone, puts albums together and reads playlists (LIB-011, LIB-077).
    pub(crate) async fn tidy(&mut self) -> R<()> {
        self.phase(Phase::Tidying);
        self.point().await?;
        let (library, run, offline, scope) = (self.library, self.run, self.offline.clone(), self.scope.clone());
        // Which titles this takes away, when someone listens: the live ones that are missing after, minus before.
        let before = if self.inner.library.listened_to() {
            Some(self.read(move |c| store::live_items(c, library)).await?)
        } else {
            None
        };
        self.write(move |tx| store::mark_missing(tx, library, &run, &offline, scope.as_deref())).await?;
        if let Some(before) = before {
            let after = self.read(move |c| store::live_items(c, library)).await?;
            let after: std::collections::HashSet<i64> = after.into_iter().collect();
            let gone: Vec<i64> = before.into_iter().filter(|id| !after.contains(id)).collect();
            self.counted[2] += gone.len() as u64;
            self.inner.library.emit_items(library, ItemChange::Removed, gone).await;
        }
        if matches!(self.kind, Kind::Music | Kind::Audiobooks | Kind::Podcasts) {
            Box::pin(super::music::finish(self)).await?;
        }
        Ok(())
    }

    /// Hands what is new to be described: with a full rescan, every item (LIB-003).
    async fn describe_phase(&mut self) -> R<()> {
        let (library, run) = (self.library, self.run);
        if run.full() && !run.queued {
            self.write(move |tx| store::queue_all(tx, library)).await?;
            self.run.queued = true;
        }
        let total = self.read(move |c| store::describe_count(c, library)).await?;
        if total == 0 {
            return Ok(());
        }
        self.phase(Phase::Describing);
        self.progress(|p| p.total = total);
        let mut after = 0;
        let mut done = 0u64;
        let mut size = 8;
        loop {
            self.point().await?;
            let batch = self.read(move |c| store::to_describe(c, library, after, size)).await?;
            let Some(last) = batch.last().copied() else { break };
            after = last;
            let hooked = Arc::clone(&self.inner.hooks);
            let began = Instant::now();
            hooked.describe(library, batch.clone(), run.full()).await;
            size = next_size(size, began.elapsed());
            done += batch.len() as u64;
            self.write(move |tx| store::described(tx, &batch)).await?;
            self.progress(|p| p.done = done);
        }
        Ok(())
    }

    /// The one re-check of local artwork after the rules for it changed. A failure is logged and left for the next
    /// scan: it is no reason for this one to fail.
    async fn recheck_pictures(&mut self) -> R<usize> {
        self.point().await?;
        let (library, id) = (self.inner.library.clone(), self.library);
        let handle = Arc::clone(&self.handle);
        let go_on = move || {
            // Looking at many pictures takes a while, and isn't being stuck.
            handle.ctl.moved();
            handle.ctl.stopped().is_none()
        };
        let done = self
            .raced(async move {
                library.ask_with_new_key(id).await?;
                library.recheck_art_for_new_rules(id, go_on).await
            })
            .await?;
        Ok(done.unwrap_or_else(|error| {
            tracing::warn!(library = id, %error, "local artwork couldn't be checked again");
            0
        }))
    }

    async fn items_wanting_pictures(&mut self) -> R<Vec<i64>> {
        let library = self.library;
        self.read(move |c| {
            let mut q = c.prepare(
                "SELECT id FROM items WHERE library_id = ?1 AND missing = 0 AND hidden = 0
                   AND NOT EXISTS (SELECT 1 FROM item_pictures p WHERE p.item_id = items.id
                                   AND (p.role IN ('poster', 'thumbnail', 'cover')
                                        OR items.kind NOT IN ('movie', 'video'))) LIMIT 5000",
            )?;
            let rows = q.query_map([library], |r| r.get::<_, i64>(0))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await
    }
}

/// How many to hand over next, so that one piece stays within a few seconds.
fn next_size(size: usize, took: Duration) -> usize {
    if took > Duration::from_secs(3) { (size / 2).max(1) } else { (size * 2).min(50) }
}

/// "a minute", "10 minutes".
fn minutes(d: Duration) -> String {
    let m = (d.as_secs_f64() / 60.0).round() as u64;
    match m {
        0 => format!("{} seconds", d.as_secs()),
        1 => "a minute".into(),
        n => format!("{n} minutes"),
    }
}

/// How a scan went, in a sentence.
fn result_words(files: u64, problems: u64, small: u64, took: Duration) -> String {
    let plural = |n: u64, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    let s = format!("Looked at {} in {}s", plural(files, "file", "files"), took.as_secs());
    let s = if problems == 0 {
        format!("{s}, with no problems.")
    } else {
        format!("{s}, with {}.", plural(problems, "problem", "problems"))
    };
    match small {
        0 => s,
        1 => format!("{s} 1 video under 5 MB was left out as a sample."),
        n => format!("{s} {n} videos under 5 MB were left out as samples."),
    }
}
