// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Work that takes a while: what's running, how far it is, and what happened lately.

use std::{
    collections::HashMap,
    future::Future,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use tokio::sync::watch;
use wms_db::rusqlite::{OptionalExtension, Row, params};

use crate::{ActivityViewers, Core, Error, Role, Viewer, events::Change, happened::end_sessions, now, settings};

/// How many tasks the list of what goes on now and went on lately has.
const RECENT: i64 = 200;

/// The most finished tasks one page of the history has.
pub const HISTORY_PAGE: u32 = 200;

/// How often a task's progress is told.
const NEWS: Duration = Duration::from_millis(500);

/// How a task is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    /// Going on now.
    Running,
    /// Held by someone until they let it go on.
    Paused,
    /// Finished.
    Done,
    /// It couldn't be finished.
    Failed,
    /// Someone stopped it.
    Cancelled,
    /// The server stopped first.
    Interrupted,
}

impl TaskState {
    /// How a task can have ended.
    const ENDS: [TaskState; 4] = [TaskState::Done, TaskState::Failed, TaskState::Cancelled, TaskState::Interrupted];

    /// Whether it's over.
    pub fn is_over(self) -> bool {
        TaskState::ENDS.contains(&self)
    }

    /// The word for it that programs know.
    pub fn word(self) -> &'static str {
        match self {
            TaskState::Running => "running",
            TaskState::Paused => "paused",
            TaskState::Done => "done",
            TaskState::Failed => "failed",
            TaskState::Cancelled => "cancelled",
            TaskState::Interrupted => "interrupted",
        }
    }
}

/// Some work the server does or did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    /// Its number.
    pub id: i64,
    /// What sort of work, for programs.
    pub kind: String,
    /// The same in plain words.
    pub title: String,
    /// How it is.
    pub state: TaskState,
    /// How far it is, when that's known.
    pub percent: Option<u8>,
    /// What it's doing, what it did, or why it failed.
    pub detail: Option<String>,
    /// When it began.
    pub started_at: i64,
    /// When it ended.
    pub ended_at: Option<i64>,
    /// How much it did, of how much, when it counts: 12 of 40 episodes.
    pub done: Option<i64>,
    /// How much there is to do.
    pub total: Option<i64>,
    /// What it counts: episodes, titles, files.
    pub unit: Option<String>,
    /// The account that started it, when a person did.
    pub by: Option<i64>,
    /// The library it is about: its number and name.
    pub library: Option<(i64, String)>,
    /// Only administrators may see it.
    pub admin_only: bool,
    /// It is one person's own: only administrators and the account that started it may see it.
    pub private: bool,
    /// Whether it can be paused and let go on.
    pub can_pause: bool,
    /// Whether it ended unfinished and can be done again.
    pub can_retry: bool,
    /// Whether it's going on here and can be asked to stop.
    pub can_cancel: bool,
    /// What to do about it, when it failed and what failed knows.
    pub fix: Option<String>,
}

/// Which finished tasks to list.
#[derive(Debug, Clone, Default)]
pub struct TaskQuery {
    /// Only those before this one: the last of the page before.
    pub before: Option<i64>,
    /// Only this kind.
    pub kind: Option<String>,
    /// Only those that ended this way.
    pub state: Option<TaskState>,
    /// Only those about this library.
    pub library: Option<i64>,
    /// At most this many, 1 to [`HISTORY_PAGE`]. 50 when left out.
    pub limit: Option<u32>,
}

/// What a task that ended unfinished was asked to do, to do it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Again {
    /// What sort of work.
    pub kind: String,
    /// What was asked for, as [`TaskSpec::again`] had it.
    pub asked: String,
}

/// How work that pauses itself is told to: `true` to stop at its next safe place, `false` to go on.
#[derive(Clone)]
pub struct Pauses(Arc<dyn Fn(bool) + Send + Sync>);

impl Pauses {
    /// `tell` is called while the list of tasks is locked: it only passes the word on.
    pub fn new(tell: impl Fn(bool) + Send + Sync + 'static) -> Pauses {
        Pauses(Arc::new(tell))
    }
}

impl std::fmt::Debug for Pauses {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pauses")
    }
}

/// How a task is to be run.
#[derive(Debug, Clone)]
pub struct TaskSpec {
    /// What sort of work, for programs. A kind may be made as the server runs, such as `module.<id>.<job>` for a
    /// module's job.
    pub kind: Arc<str>,
    /// Tells apart tasks of one kind that may run side by side, such as a scan of each library (its number). One of a
    /// kind and key runs at a time.
    pub key: Option<String>,
    /// The same in plain words.
    pub title: String,
    /// Only administrators may see it.
    pub admin_only: bool,
    /// The account that started it.
    pub by: Option<i64>,
    /// The library it is about.
    pub library: Option<(i64, String)>,
    /// A task that told nothing and ended well is not kept in the history.
    pub quiet: bool,
    /// Whether it can be paused: it then stops where it next waits for something. Only for work that does its steps in
    /// its own future, and that nothing else waits on.
    pub can_pause: bool,
    /// For work that pauses itself, because it does its steps elsewhere or has to stop at a safe place: it can be
    /// paused, and is told so this way.
    pub pauses: Option<Pauses>,
    /// What was asked for, as JSON, when it can be done again after it failed or was stopped.
    pub again: Option<String>,
    /// It is the own business of the account that started it (`by`), for what comes and goes all the time: nobody else
    /// but administrators may see it, and it is never kept in the history.
    pub private: bool,
}

impl TaskSpec {
    /// An administrators' task of a kind, with nothing else said.
    pub fn new(kind: impl Into<Arc<str>>, title: impl Into<String>) -> TaskSpec {
        TaskSpec {
            kind: kind.into(),
            key: None,
            title: title.into(),
            admin_only: true,
            by: None,
            library: None,
            quiet: false,
            can_pause: false,
            pauses: None,
            again: None,
            private: false,
        }
    }
}

impl Task {
    /// Whether it is held now and can be let go on.
    pub fn can_resume(&self) -> bool {
        self.can_pause && self.state == TaskState::Paused
    }

    /// Whether a viewer may see it: an administrator any; anyone else what is not for administrators only, of what is
    /// private only their own, and of a library only what their limits let them see.
    pub fn is_for(&self, viewer: &Viewer) -> bool {
        viewer.is_admin()
            || (!self.admin_only
                && (!self.private || self.by == Some(viewer.account.id))
                && self.library.as_ref().is_none_or(|(id, _)| viewer.limits.allows_library(*id)))
    }

    /// The task as a viewer sees it. What it's doing can name files, and who started it is their own business: only
    /// administrators see those. Nobody else can do anything with it either. What is private is theirs to read.
    pub(crate) fn seen_by(mut self, viewer: &Viewer) -> Task {
        if !viewer.is_admin() {
            self.detail = self.detail.filter(|_| self.private);
            self.by = self.by.filter(|by| *by == viewer.account.id);
            self.can_pause = false;
            self.can_retry = false;
            self.can_cancel = false;
            self.fix = self.fix.filter(|_| self.private);
        }
        self
    }
}

/// Why a task ended without being finished.
#[derive(Debug)]
pub enum Unfinished {
    /// It was asked to stop, and did.
    Cancelled,
    /// It failed, for this reason, in words fit to show.
    Failed(String),
    /// It failed, for this reason, and this is what to do about it; both in words fit to show.
    Advised {
        /// Why it failed.
        why: String,
        /// What to do about it.
        fix: String,
    },
    /// The server is stopping, and this says what becomes of it.
    Interrupted(String),
}

impl From<Error> for Unfinished {
    fn from(error: Error) -> Self {
        match error {
            Error::Database(_) | Error::Crypto(_) | Error::Kept(_) | Error::LimitsUnread(_) => {
                tracing::error!(%error, "a task failed");
                Unfinished::Failed("Something went wrong on the server. Its log has the details.".into())
            }
            other => Unfinished::Failed(other.to_string()),
        }
    }
}

/// The server's regular jobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    /// Clears out what's no longer needed.
    Housekeeping,
}

/// A task's kind and key: what runs one at a time.
type Slot = (Arc<str>, Option<String>);

/// What a task is to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Order {
    Go,
    Pause,
    Stop,
}

/// Does `work`, but none of it while it's paused: what isn't asked how far it is does nothing more.
async fn held<T>(work: impl Future<Output = T>, mut order: watch::Receiver<Order>) -> T {
    let mut work = std::pin::pin!(work);
    loop {
        let paused = *order.borrow_and_update() == Order::Pause;
        if paused && order.changed().await.is_ok() {
            continue;
        }
        tokio::select! {
            biased;
            did = &mut work => return did,
            Ok(()) = order.changed() => {}
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Tasks {
    running: Mutex<HashMap<Slot, Running>>,
    /// What others show here while they do it, by kind.
    shown: Mutex<Shown>,
}

/// Work that isn't the core's own, which it only shows. Its records aren't kept, so they are numbered below 0, where
/// no kept task is.
#[derive(Default)]
struct Shown {
    last: i64,
    all: HashMap<String, (Task, Instant)>,
    /// What stops those someone may stop, by kind.
    cancels: HashMap<String, Arc<dyn Fn() + Send + Sync>>,
}

impl std::fmt::Debug for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shown").field("all", &self.all).finish_non_exhaustive()
    }
}

/// Work that isn't the core's own, as it's shown among the tasks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Showing {
    /// What is being done, in plain words.
    pub title: String,
    /// How far it is, when that's known.
    pub percent: Option<u8>,
    /// What it's doing right now.
    pub detail: Option<String>,
}

/// `task` is `None` while its record is being made.
#[derive(Debug)]
struct Running {
    task: Option<Task>,
    told: Instant,
    order: watch::Sender<Order>,
    pauses: Option<Pauses>,
    quiet: bool,
    /// It has said something.
    reported: bool,
}

impl Tasks {
    fn with<T>(&self, work: impl FnOnce(&mut HashMap<Slot, Running>) -> T) -> T {
        work(&mut self.running.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn shown(&self) -> std::sync::MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn stop(&self) {
        self.with(|running| {
            running.values().for_each(|r| {
                r.order.send_replace(Order::Stop);
            })
        });
    }
}

/// A running task's own handle.
#[derive(Debug, Clone)]
pub struct Progress {
    core: Core,
    slot: Slot,
    order: watch::Receiver<Order>,
}

impl Progress {
    /// Says how far it is. It can be called as often as it likes: only some of it is passed on.
    pub fn report(&self, percent: Option<u8>, detail: impl Into<String>) {
        let detail = detail.into();
        self.tell_with(|task| {
            task.percent = percent.map(|p| p.min(100));
            task.detail = Some(detail);
        });
    }

    /// Says how much it has done of how much, in a unit such as "episodes"; the percent follows from it.
    pub fn report_count(&self, done: i64, total: i64, unit: &str) {
        self.tell_with(|task| {
            task.done = Some(done);
            task.total = Some(total);
            task.unit = Some(unit.to_owned());
            task.percent = (total > 0).then(|| u8::try_from((done.max(0) * 100 / total).min(100)).unwrap_or(100));
        });
    }

    /// Says how much it has done, of how much when that's known, and what it is doing, all at once.
    pub fn report_work(&self, done: i64, total: Option<i64>, unit: &str, detail: &str) {
        self.tell_with(|task| {
            task.done = Some(done);
            task.total = total;
            if task.unit.as_deref() != Some(unit) {
                task.unit = Some(unit.to_owned());
            }
            task.percent = total
                .filter(|total| *total > 0)
                .map(|total| u8::try_from((done.max(0) * 100 / total).min(100)).unwrap_or(100));
            if task.detail.as_deref() != Some(detail) {
                task.detail = Some(detail.to_owned());
            }
        });
    }

    fn tell_with(&self, change: impl FnOnce(&mut Task)) {
        let news = self.core.inner.tasks.with(|running| {
            let running = running.get_mut(&self.slot)?;
            running.reported = true;
            let task = running.task.as_mut()?;
            change(task);
            let due = running.told.elapsed() >= NEWS;
            if due {
                running.told = Instant::now();
            }
            due.then(|| task.clone())
        });
        if let Some(task) = news {
            self.core.tell(Change::Task(Box::new(task)));
        }
    }

    /// Says that work that pauses itself was paused, or let go on, in another way than through its task.
    pub fn tell_paused(&self, paused: bool) {
        let to = if paused { TaskState::Paused } else { TaskState::Running };
        let news = self.core.inner.tasks.with(|running| {
            let running = running.get_mut(&self.slot)?;
            let stopping = *running.order.borrow() == Order::Stop;
            let task = running.task.as_mut()?;
            (task.state != to && !stopping).then(|| {
                task.state = to;
                task.clone()
            })
        });
        if let Some(task) = news {
            self.core.tell(Change::Task(Box::new(task)));
        }
    }

    /// Says that what it told came to nothing: a quiet task then leaves nothing behind when it ends well.
    pub fn came_to_nothing(&self) {
        self.core.inner.tasks.with(|running| {
            if let Some(running) = running.get_mut(&self.slot) {
                running.reported = false;
            }
        });
    }

    /// Ends the task here if it was asked to stop. Call it wherever stopping is safe.
    pub fn check(&self) -> Result<(), Unfinished> {
        if *self.order.borrow() == Order::Stop { Err(Unfinished::Cancelled) } else { Ok(()) }
    }

    /// Resolves when it is asked to stop: for work that waits for something else to happen, or can be dropped at any
    /// time.
    pub async fn stopped(&self) {
        // The sender goes only with the task itself.
        if self.order.clone().wait_for(|order| *order == Order::Stop).await.is_err() {
            std::future::pending().await
        }
    }
}

fn read(row: &Row<'_>) -> wms_db::rusqlite::Result<Task> {
    let word: String = row.get(3)?;
    let state = match word.as_str() {
        "running" => TaskState::Running,
        word => TaskState::ENDS.into_iter().find(|s| s.word() == word).unwrap_or(TaskState::Interrupted),
    };
    let again: bool = row.get(14)?;
    Ok(Task {
        id: row.get(0)?,
        kind: row.get(1)?,
        title: row.get(2)?,
        state,
        percent: None,
        detail: row.get(4)?,
        started_at: row.get(5)?,
        ended_at: row.get(6)?,
        done: row.get(7)?,
        total: row.get(8)?,
        unit: row.get(9)?,
        by: row.get(10)?,
        library: row
            .get::<_, Option<i64>>(11)?
            .map(|id| (id, row.get::<_, Option<String>>(12).ok().flatten().unwrap_or_default())),
        admin_only: row.get::<_, i64>(13)? != 0,
        // Only one that's going on can be paused, and that isn't kept in the database.
        can_pause: false,
        can_retry: again && state.is_over() && state != TaskState::Done,
        private: row.get::<_, i64>(15)? != 0,
        can_cancel: state == TaskState::Running,
        fix: row.get(16)?,
    })
}

const COLUMNS: &str = "id, kind, title, state, detail, started_at, ended_at, done, total, unit, by_account, library_id, library_name, admin_only, again IS NOT NULL, private, fix";

/// Marks what an earlier run left unfinished, and forgets what is only shown while it runs.
pub(crate) fn tidy(c: &wms_db::rusqlite::Connection) -> Result<(), Error> {
    c.execute("DELETE FROM tasks WHERE private = 1", [])?;
    c.execute("UPDATE tasks SET state = 'interrupted', ended_at = ?1 WHERE state = 'running'", [now()])?;
    Ok(())
}

/// Drops finished tasks that are older, or more, than the settings keep.
fn trim(tx: &wms_db::rusqlite::Connection) -> Result<(), Error> {
    let number = |key, allowed: std::ops::RangeInclusive<i64>, usual| {
        let kept = settings::get(tx, key)?.and_then(|v| v.parse().ok()).filter(|n| allowed.contains(n));
        Ok::<_, Error>(kept.unwrap_or(usual))
    };
    let (count, days) = (number("activityKeepCount", 10..=5000, 500)?, number("activityKeepDays", 1..=365, 30)?);
    tx.execute(
        "DELETE FROM tasks WHERE state <> 'running' AND (ended_at < ?1 OR id <=
           (SELECT id FROM tasks WHERE state <> 'running' ORDER BY id DESC LIMIT 1 OFFSET ?2))",
        params![now() - days * 24 * 60 * 60, count],
    )?;
    Ok(())
}

impl Core {
    /// Starts `work`, unless work of this kind and key is running already. What it answers is kept as what it did.
    pub async fn start_task<F, W>(&self, spec: TaskSpec, work: F) -> Result<Task, Error>
    where
        F: FnOnce(Progress) -> W,
        W: Future<Output = Result<String, Unfinished>> + Send + 'static,
    {
        let (order, orders) = watch::channel(Order::Go);
        let slot: Slot = (spec.kind.clone(), spec.key.clone());
        self.inner.tasks.with(|running| {
            if running.contains_key(&slot) {
                return Err(Error::Conflict("That's running already."));
            }
            running.insert(
                slot.clone(),
                Running {
                    task: None,
                    told: Instant::now(),
                    order,
                    pauses: spec.pauses.clone(),
                    quiet: spec.quiet,
                    reported: false,
                },
            );
            Ok(())
        })?;
        let started_at = now();
        let (kind, written, can_pause) = (spec.kind.clone(), spec.kind, spec.can_pause || spec.pauses.is_some());
        let insert = move |tx: &wms_db::rusqlite::Transaction<'_>| {
            let sql =
                "INSERT INTO tasks (kind, title, state, started_at, admin_only, by_account, library_id, library_name, again, private)
                       VALUES (?1, ?2, 'running', ?3, ?4, ?5, ?6, ?7, ?8, ?9)";
            let (library, name) = spec.library.map_or((None, None), |(id, name)| (Some(id), Some(name)));
            tx.execute(
                sql,
                params![
                    &*written,
                    spec.title,
                    started_at,
                    i64::from(spec.admin_only),
                    spec.by,
                    library,
                    name,
                    spec.again,
                    i64::from(spec.private)
                ],
            )?;
            let id = tx.last_insert_rowid();
            let began = "INSERT INTO task_began (kind, at) VALUES (?1, ?2) ON CONFLICT (kind) DO UPDATE SET at = ?2";
            tx.execute(began, params![&*written, started_at])?;
            let task = tx.query_row(&format!("SELECT {COLUMNS} FROM tasks WHERE id = ?1"), [id], read)?;
            Ok::<_, Error>(Task { can_pause, ..task })
        };
        // On a task of its own, so that it isn't left half-started when whoever asked goes away.
        let core = self.clone();
        let work = work(Progress { core: self.clone(), slot: slot.clone(), order: orders.clone() });
        let started = tokio::spawn(async move {
            let task = match core.inner.db.write(insert).await {
                Ok(task) => task,
                Err(error) => {
                    core.inner.tasks.with(|running| running.remove(&slot));
                    return Err(error);
                }
            };
            core.inner.tasks.with(|running| {
                if let Some(running) = running.get_mut(&slot) {
                    running.task = Some(task.clone());
                }
            });
            core.tell(Change::Task(Box::new(task.clone())));
            let id = task.id;
            tokio::spawn(async move {
                // Its own task once more: if the work panics, the record still ends.
                let work = held(work, orders);
                let outcome = match tokio::spawn(work).await {
                    Ok(outcome) => outcome,
                    Err(error) => {
                        tracing::error!(%error, kind = &*kind, "a task broke off");
                        Err(Unfinished::Failed("It broke off. The server's log has the details.".into()))
                    }
                };
                core.end_task(slot, id, outcome).await;
            });
            Ok(task)
        });
        started.await.map_err(|_| Error::Database(wms_db::Error::Stopped))?
    }

    async fn end_task(&self, slot: Slot, id: i64, outcome: Result<String, Unfinished>) {
        let kind = slot.0.clone();
        let mut fix = None;
        let (state, detail) = match outcome {
            Ok(did) => (TaskState::Done, Some(did)),
            Err(Unfinished::Cancelled) => (TaskState::Cancelled, None),
            Err(Unfinished::Failed(why)) => (TaskState::Failed, Some(why)),
            Err(Unfinished::Advised { why, fix: what }) => {
                fix = Some(what);
                (TaskState::Failed, Some(why))
            }
            Err(Unfinished::Interrupted(why)) => (TaskState::Interrupted, Some(why)),
        };
        // First, so whoever sees it ended can start another at once.
        let ran = self.inner.tasks.with(|running| running.remove(&slot));
        // A quiet task that told nothing and ended well leaves nothing behind, and a private one never does.
        let forget = ran.as_ref().is_some_and(|r| {
            r.task.as_ref().is_some_and(|t| t.private) || (state == TaskState::Done && r.quiet && !r.reported)
        });
        let counted = ran
            .as_ref()
            .and_then(|r| r.task.as_ref())
            .map_or((None, None, None), |t| (t.done, t.total, t.unit.clone()));
        let write = self.inner.db.write(move |tx| {
            let sql = "UPDATE tasks SET state = ?1, detail = ?2, ended_at = ?3, done = ?5, total = ?6, unit = ?7, fix = ?8 WHERE id = ?4";
            tx.execute(sql, params![state.word(), detail, now(), id, counted.0, counted.1, counted.2, fix])?;
            // Read before it is trimmed away.
            let ended = tx.query_row(&format!("SELECT {COLUMNS} FROM tasks WHERE id = ?1"), [id], read)?;
            if forget {
                tx.execute("DELETE FROM tasks WHERE id = ?1", [id])?;
            }
            trim(tx)?;
            Ok::<_, Error>(ended)
        });
        let ended = write.await;
        match ended {
            Ok(task) => {
                tracing::info!(task = id, kind = &*kind, state = state.word(), "a task ended");
                self.tell(Change::Task(Box::new(task)));
            }
            Err(error) => tracing::error!(%error, task = id, kind = &*kind, "a task's end couldn't be kept"),
        }
    }

    /// Shows some work that isn't the core's own among the running tasks, or says that it ended. `kind` is what tells
    /// it apart, such as `module.<id>.<key>`. It isn't kept: once it has ended it's gone.
    pub fn show_task(&self, kind: &str, now_doing: Option<Showing>) {
        let news = {
            let mut guard = self.inner.tasks.shown();
            let shown = &mut *guard;
            match (now_doing, shown.all.get_mut(kind)) {
                (Some(s), Some((task, told))) => {
                    (task.title, task.percent, task.detail) = (s.title, s.percent.map(|p| p.min(100)), s.detail);
                    let due = told.elapsed() >= NEWS;
                    if due {
                        *told = Instant::now();
                    }
                    due.then(|| task.clone())
                }
                (Some(s), None) => {
                    shown.last -= 1;
                    let task = Task {
                        id: shown.last,
                        kind: kind.to_owned(),
                        title: s.title,
                        state: TaskState::Running,
                        percent: s.percent.map(|p| p.min(100)),
                        detail: s.detail,
                        started_at: now(),
                        ended_at: None,
                        done: None,
                        total: None,
                        unit: None,
                        by: None,
                        library: None,
                        // What a module does can name what someone else's is.
                        admin_only: true,
                        private: false,
                        can_pause: false,
                        can_retry: false,
                        can_cancel: false,
                        fix: None,
                    };
                    shown.all.insert(kind.to_owned(), (task.clone(), Instant::now()));
                    Some(task)
                }
                (None, _) => {
                    shown.cancels.remove(kind);
                    let done =
                        |(task, _): (Task, Instant)| Task { state: TaskState::Done, ended_at: Some(now()), ..task };
                    shown.all.remove(kind).map(done)
                }
            }
        };
        if let Some(task) = news {
            self.tell(Change::Task(Box::new(task)));
        }
    }

    /// Says what stops some work that is shown, when someone may stop it: `cancel` passes the word on to whatever does
    /// it, which says itself how the work ended.
    pub fn shown_task_cancel(&self, kind: &str, cancel: Option<Arc<dyn Fn() + Send + Sync>>) {
        let mut shown = self.inner.tasks.shown();
        match cancel.filter(|_| shown.all.contains_key(kind)) {
            Some(cancel) => shown.cancels.insert(kind.to_owned(), cancel),
            None => shown.cancels.remove(kind),
        };
    }

    /// Ends work that is shown, and keeps how it ended with the line that says so.
    pub async fn shown_task_ended(&self, kind: &str, state: TaskState, detail: Option<String>) -> Result<(), Error> {
        let task = {
            let mut shown = self.inner.tasks.shown();
            shown.cancels.remove(kind);
            shown.all.remove(kind)
        };
        let Some((task, _)) = task else { return Ok(()) };
        let detail = detail.or_else(|| task.detail.clone());
        let ended = Task { state, detail, ended_at: Some(now()), ..task };
        self.tell(Change::Task(Box::new(ended.clone())));
        let write = self.inner.db.write(move |tx| {
            let sql = "INSERT INTO tasks (kind, title, state, detail, started_at, ended_at, admin_only)
                       VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1)";
            let word = ended.state.word();
            tx.execute(sql, params![ended.kind, ended.title, word, ended.detail, ended.started_at, ended.ended_at])?;
            trim(tx)
        });
        write.await
    }

    /// Ends work that is shown, which broke off: unlike what ended well, it's kept, with why, so that someone can find
    /// out. Only the last time is, for each kind.
    pub async fn shown_task_failed(&self, kind: &str, why: String) -> Result<(), Error> {
        let Some((task, _)) = self.inner.tasks.shown().all.remove(kind) else { return Ok(()) };
        let ended = Task { state: TaskState::Failed, detail: Some(why), ended_at: Some(now()), ..task };
        self.tell(Change::Task(Box::new(ended.clone())));
        let write = self.inner.db.write(move |tx| {
            tx.execute("DELETE FROM tasks WHERE kind = ?1 AND state = 'failed'", [&ended.kind])?;
            let sql = "INSERT INTO tasks (kind, title, state, detail, started_at, ended_at, admin_only)
                       VALUES (?1, ?2, 'failed', ?3, ?4, ?5, 1)";
            tx.execute(sql, params![ended.kind, ended.title, ended.detail, ended.started_at, ended.ended_at])?;
            trim(tx)
        });
        write.await
    }

    /// What's running, and what was lately, the newest first, as this viewer may see it; before them what others show.
    pub async fn tasks(&self, viewer: &Viewer) -> Result<Vec<Task>, Error> {
        self.may_see_tasks(viewer).await?;
        let read = self.inner.db.read(|c| {
            let mut query = c.prepare_cached(&format!("SELECT {COLUMNS} FROM tasks ORDER BY id DESC LIMIT ?1"))?;
            let rows = query.query_map([RECENT], read)?;
            Ok::<Vec<Task>, Error>(rows.collect::<Result<_, _>>()?)
        });
        let mut tasks = read.await?;
        tasks.retain(|task| task.is_for(viewer));
        tasks.iter_mut().for_each(|task| self.as_it_is(task));
        let mut all: Vec<Task> = self.inner.tasks.shown().all.values().map(|(task, _)| task.clone()).collect();
        all.retain(|task| task.is_for(viewer));
        all.sort_unstable_by_key(|task| task.id);
        all.append(&mut tasks);
        Ok(all.into_iter().map(|task| task.seen_by(viewer)).collect())
    }

    /// Finished tasks, the newest first, as this viewer may see them, and whether there are more.
    pub async fn task_history(&self, viewer: &Viewer, query: TaskQuery) -> Result<(Vec<Task>, bool), Error> {
        self.may_see_tasks(viewer).await?;
        let limit = query.limit.unwrap_or(50).clamp(1, HISTORY_PAGE) as usize;
        let person = viewer.clone();
        let read = self.inner.db.read(move |c| {
            let sql = format!(
                "SELECT {COLUMNS} FROM tasks WHERE state <> 'running' AND (?1 IS NULL OR id < ?1)
                 AND (?2 IS NULL OR kind = ?2) AND (?3 IS NULL OR state = ?3) AND (?4 IS NULL OR library_id = ?4)
                 ORDER BY id DESC"
            );
            let mut rows = c.prepare_cached(&sql)?;
            let state = query.state.map(TaskState::word);
            let rows = rows.query_map(params![query.before, query.kind, state, query.library], read)?;
            // What someone may not see is left out here, so that their pages are as full as anyone's.
            let theirs = rows.filter(|task| task.as_ref().map_or(true, |task| task.is_for(&person)));
            Ok::<Vec<Task>, Error>(theirs.take(limit + 1).collect::<Result<_, _>>()?)
        });
        let mut tasks = read.await?;
        let more = tasks.len() > limit;
        tasks.truncate(limit);
        Ok((tasks.into_iter().map(|task| task.seen_by(viewer)).collect(), more))
    }

    /// Forgets every finished task.
    pub async fn clear_task_history(&self, viewer: &Viewer) -> Result<(), Error> {
        let forget =
            self.inner.db.write(|tx| Ok::<_, Error>(tx.execute("DELETE FROM tasks WHERE state <> 'running'", [])?));
        let forgotten = forget.await?;
        tracing::info!(by = viewer.account.id, forgotten, "the history of tasks was cleared");
        Ok(())
    }

    /// Forgets one finished task.
    pub async fn forget_task(&self, id: i64) -> Result<(), Error> {
        if !self.find_task(id).await?.state.is_over() {
            return Err(Error::Conflict("It's still going on."));
        }
        let forget = self.inner.db.write(move |tx| {
            tx.execute("DELETE FROM tasks WHERE id = ?1 AND state <> 'running'", [id]).map_err(Error::from)
        });
        forget.await?;
        Ok(())
    }

    /// Whether someone may see what the server is doing, as the settings have it: administrators, unless it is turned
    /// off, and whoever else they chose.
    pub(crate) async fn sees_tasks(&self, viewer: &Viewer) -> Result<bool, Error> {
        Ok(self.tasks_kept_from(viewer).await?.is_none())
    }

    /// Why this viewer isn't shown what the server is doing, saying who is; nothing for one who is.
    pub async fn tasks_kept_from(&self, viewer: &Viewer) -> Result<Option<&'static str>, Error> {
        let role = viewer.account.role;
        let read = self.inner.db.read(move |c| {
            if settings::get(c, "activityEnabled")?.as_deref() == Some("0") {
                return Ok::<_, Error>(Some("Activity is turned off on this server. An administrator can turn it on."));
            }
            let who = ActivityViewers::of(settings::get(c, settings::ACTIVITY_VIEWERS)?.as_deref());
            let may = match role {
                Role::Admin => true,
                Role::Adult => who != ActivityViewers::Admins,
                Role::Kids | Role::Guest => who == ActivityViewers::Everyone,
            };
            Ok((!may).then_some(if who == ActivityViewers::Admins {
                "Only administrators may see what the server is doing."
            } else {
                "Only administrators and adults may see what the server is doing."
            }))
        });
        read.await
    }

    async fn may_see_tasks(&self, viewer: &Viewer) -> Result<(), Error> {
        if self.sees_tasks(viewer).await? {
            return Ok(());
        }
        Err(Error::NotAllowed("What the server is doing isn't shown to this account."))
    }

    /// Whether work of this kind is going on now.
    pub fn is_running(&self, kind: &str) -> bool {
        self.inner.tasks.with(|running| running.keys().any(|slot| &*slot.0 == kind))
    }

    /// When work of this kind last began, if it ever did. Clearing the history of tasks leaves it known, so that a
    /// regular job isn't due again for it.
    pub async fn last_began(&self, kind: String) -> Result<Option<i64>, Error> {
        let sql = "SELECT max(at) FROM task_began WHERE kind = ?1";
        self.inner.db.read(move |c| Ok(c.query_row(sql, [kind], |row| row.get(0))?)).await
    }

    /// One task, if this viewer may see it.
    pub async fn task(&self, viewer: &Viewer, id: i64) -> Result<Task, Error> {
        let task = self.find_task(id).await?;
        // An administrator can always follow what they started, even with the list turned off.
        let shown = viewer.is_admin() || (task.is_for(viewer) && self.sees_tasks(viewer).await?);
        if shown { Ok(task.seen_by(viewer)) } else { Err(Error::NotFound) }
    }

    /// One task, whoever it is for: for the server's own work, never for an answer to someone.
    async fn find_task(&self, id: i64) -> Result<Task, Error> {
        if id < 0 {
            let shown = self.inner.tasks.shown();
            return shown.all.values().find(|(t, _)| t.id == id).map(|(t, _)| t.clone()).ok_or(Error::NotFound);
        }
        let read = self.inner.db.read(move |c| {
            let sql = format!("SELECT {COLUMNS} FROM tasks WHERE id = ?1");
            c.query_row(&sql, [id], read).optional()?.ok_or(Error::NotFound)
        });
        let mut task = read.await?;
        self.as_it_is(&mut task);
        Ok(task)
    }

    /// Adds how far a running task is, which isn't kept in the database.
    fn as_it_is(&self, task: &mut Task) {
        self.inner.tasks.with(|running| {
            let now = running.values().filter_map(|r| r.task.as_ref()).find(|t| t.id == task.id);
            if let Some(now) = now.filter(|_| task.state == TaskState::Running) {
                task.clone_from(now);
            }
        });
    }

    /// The task of this kind and key that is running now, when there is one: what a title's page shows of work on it.
    /// Its detail can name files, so it is for administrators' eyes.
    pub fn running_task(&self, kind: &str, key: &str) -> Option<Task> {
        let slot: Slot = (Arc::from(kind), Some(key.to_owned()));
        self.inner.tasks.with(|running| running.get(&slot).and_then(|r| r.task.clone()))
    }

    /// Asks a task to stop at its next safe place.
    pub async fn cancel_task(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        self.find_task(id).await?;
        if id < 0 {
            let cancel = {
                let shown = self.inner.tasks.shown();
                let kind = shown.all.iter().find(|(_, (t, _))| t.id == id).map(|(k, _)| k);
                kind.and_then(|k| shown.cancels.get(k)).cloned()
            };
            let Some(cancel) = cancel else {
                return Err(Error::Conflict("The server only shows this. Whatever does it has to stop it."));
            };
            cancel();
            return Ok(());
        }
        let asked = self.inner.tasks.with(|running| {
            let running = running.values().find(|r| r.task.as_ref().is_some_and(|t| t.id == id));
            running.map(|r| r.order.send_replace(Order::Stop)).is_some()
        });
        if !asked {
            return Err(Error::Conflict("It isn't running any more."));
        }
        tracing::info!(task = id, by = viewer.account.id, "a task was asked to stop");
        Ok(())
    }

    /// Pauses a task, or lets one that's paused go on. It takes effect where the work next waits for something.
    pub async fn pause_task(&self, viewer: &Viewer, id: i64, pause: bool) -> Result<Task, Error> {
        self.find_task(id).await?;
        let (from, to, order) = if pause {
            (TaskState::Running, TaskState::Paused, Order::Pause)
        } else {
            (TaskState::Paused, TaskState::Running, Order::Go)
        };
        let task = self.inner.tasks.with(|running| {
            let found = running.values_mut().find(|r| r.task.as_ref().is_some_and(|t| t.id == id));
            let running = found.ok_or(Error::Conflict("It isn't running any more."))?;
            let task = running.task.as_mut().ok_or(Error::NotFound)?;
            if !task.can_pause {
                return Err(Error::Conflict("This can't be paused. It can only be stopped."));
            }
            if *running.order.borrow() == Order::Stop {
                return Err(Error::Conflict("It's stopping."));
            }
            if task.state != from {
                return Err(Error::Conflict(if pause { "It's paused already." } else { "It isn't paused." }));
            }
            task.state = to;
            match &running.pauses {
                Some(work) => (work.0)(pause),
                None => {
                    running.order.send_replace(order);
                }
            }
            Ok(task.clone())
        })?;
        tracing::info!(task = id, by = viewer.account.id, pause, "a task was paused or let go on");
        self.tell(Change::Task(Box::new(task.clone())));
        Ok(task)
    }

    /// What a task that ended unfinished was asked, for whoever does that work to do it again.
    pub async fn task_again(&self, id: i64) -> Result<Again, Error> {
        if !self.find_task(id).await?.can_retry {
            return Err(Error::Conflict("This can't be done again from here."));
        }
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT kind, again FROM tasks WHERE id = ?1";
            let row = c.query_row(sql, [id], |r| Ok(Again { kind: r.get(0)?, asked: r.get(1)? }));
            row.optional()?.ok_or(Error::NotFound)
        });
        read.await
    }

    /// The task of a kind that's going on or was started last.
    pub async fn latest_task(&self, kind: &'static str) -> Result<Task, Error> {
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT max(id) FROM tasks WHERE kind = ?1";
            c.query_row(sql, [kind], |r| r.get::<_, Option<i64>>(0))?.ok_or(Error::NotFound)
        });
        self.find_task(read.await?).await
    }

    /// Does one of the regular jobs now.
    pub async fn start_job(&self, job: Job) -> Result<Task, Error> {
        let core = self.clone();
        match job {
            Job::Housekeeping => {
                let title = "Clearing out what's no longer needed";
                let spec = TaskSpec { again: Some("{}".into()), ..TaskSpec::new("housekeeping", title) };
                self.start_task(spec, |progress| async move {
                    progress.check()?;
                    let of = core.clone();
                    let write = core.inner.db.write(move |tx| {
                        crate::activity::prune(tx, &of)?;
                        let gone = end_sessions(tx, "expires_at <= ?1", [now()])?;
                        trim(tx)?;
                        // Keeps the facts SQLite plans its queries with up to date. It only looks where it has to.
                        tx.execute_batch("PRAGMA optimize")?;
                        Ok::<_, Error>(gone)
                    });
                    let gone = write.await?;
                    core.sessions_ended(&gone);
                    Ok(match gone.len() {
                        0 => "There was nothing to clear out.".into(),
                        1 => "Cleared out 1 sign-in that had run out.".into(),
                        n => format!("Cleared out {n} sign-ins that had run out."),
                    })
                })
                .await
            }
        }
    }

    /// Does the regular jobs by themselves, for as long as it's awaited: the first ones a little after the start, so
    /// they don't slow it down, and then daily.
    pub async fn do_jobs(&self) {
        let mut wait = Duration::from_secs(10 * 60);
        loop {
            tokio::time::sleep(wait).await;
            if let Err(error) = self.start_job(Job::Housekeeping).await {
                tracing::warn!(%error, "the housekeeping didn't start");
            }
            wait = Duration::from_secs(24 * 60 * 60);
        }
    }
}

#[cfg(test)]
impl Task {
    pub(crate) fn example(id: i64, percent: u8) -> Task {
        Task {
            id,
            kind: "example".into(),
            title: "Example".into(),
            state: TaskState::Running,
            percent: Some(percent),
            detail: None,
            started_at: 0,
            ended_at: None,
            done: None,
            total: None,
            unit: None,
            by: None,
            library: None,
            admin_only: true,
            can_pause: false,
            can_retry: false,
            can_cancel: false,
            fix: None,
            private: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::Db;

    async fn ended(core: &Core, id: i64) -> Task {
        for _ in 0..500 {
            let task = core.find_task(id).await.expect("task");
            if task.state.is_over() {
                return task;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the task didn't end");
    }

    async fn core() -> (tempfile::TempDir, Core) {
        let folder = tempfile::tempdir().expect("folder");
        let core = Core::new(Db::open(folder.path()).expect("database")).await.expect("core");
        (folder, core)
    }

    #[tokio::test]
    async fn one_of_a_kind_runs_at_a_time_and_stops_when_asked() {
        let (_folder, core) = core().await;
        let work = |progress: Progress| async move {
            loop {
                progress.check()?;
                progress.report(Some(40), "Working");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let task = core.start_task(TaskSpec::new("test", "Test"), work).await.expect("started");
        assert!(matches!(core.start_task(TaskSpec::new("test", "Test"), work).await, Err(Error::Conflict(_))));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(core.find_task(task.id).await.expect("task").percent, Some(40));
        core.cancel_task(&owner(&core).await, task.id).await.expect("asked");
        assert_eq!(ended(&core, task.id).await.state, TaskState::Cancelled);
        assert!(matches!(core.cancel_task(&owner(&core).await, task.id).await, Err(Error::Conflict(_))));
    }

    #[tokio::test]
    async fn work_that_is_only_shown_is_there_while_it_lasts() {
        let (_folder, core) = core().await;
        let (admin, kid) = people(&core).await;
        let kept =
            core.start_task(TaskSpec::new("test", "Test"), |_| async { Ok("Done.".into()) }).await.expect("started");
        ended(&core, kept.id).await;
        let show = |title: &str, percent| Showing { title: title.into(), percent, detail: None };
        core.show_task("module.tv.one", Some(show("Recording", None)));
        core.show_task("module.tv.two", Some(show("Tuning", None)));
        core.show_task("module.tv.one", Some(show("Recording", Some(250))));
        let all = core.tasks(&admin).await.expect("tasks");
        assert_eq!(all.iter().map(|t| t.kind.as_str()).collect::<Vec<_>>(), ["module.tv.two", "module.tv.one", "test"]);
        assert_eq!((all[1].percent, all[1].state), (Some(100), TaskState::Running));
        assert_eq!(core.task(&admin, all[1].id).await.expect("task"), all[1]);
        assert!(
            matches!(core.cancel_task(&admin, all[1].id).await, Err(Error::Conflict(_))),
            "it isn't the core's to stop"
        );
        assert!(core.tasks(&kid).await.unwrap_or_default().is_empty(), "what a module does is for administrators");
        assert!(matches!(core.task(&kid, all[1].id).await, Err(Error::NotFound)));
        core.show_task("module.tv.one", None);
        core.show_task("module.tv.one", None);
        assert!(matches!(core.task(&admin, all[1].id).await, Err(Error::NotFound)));
        assert_eq!(core.tasks(&admin).await.expect("tasks").len(), 2);
    }

    #[tokio::test]
    async fn a_task_that_breaks_still_ends() {
        let (_folder, core) = core().await;
        let broken =
            core.start_task(TaskSpec::new("test", "Test"), |_| async { panic!("on purpose") }).await.expect("started");
        assert_eq!(ended(&core, broken.id).await.state, TaskState::Failed);
        let again = core.start_task(TaskSpec::new("test", "Test"), |_| async { Ok("Done.".into()) }).await;
        assert_eq!(ended(&core, again.expect("started").id).await.detail.as_deref(), Some("Done."));
    }

    #[tokio::test]
    async fn when_a_kind_last_began_outlives_the_history() {
        let (_folder, core) = core().await;
        assert_eq!(core.last_began("weekly".into()).await.expect("answer"), None);
        let before = now();
        let done = |_| async { Ok("Done.".into()) };
        let task = core.start_task(TaskSpec::new("weekly", "Weekly"), done).await.expect("started");
        ended(&core, task.id).await;
        core.clear_task_history(&owner(&core).await).await.expect("cleared");
        assert!(core.find_task(task.id).await.is_err(), "its row is gone");
        assert!(core.last_began("weekly".into()).await.expect("answer").is_some_and(|at| at >= before));
    }

    #[tokio::test]
    async fn what_a_stopped_server_left_is_interrupted() {
        let folder = tempfile::tempdir().expect("folder");
        let db = Db::open(folder.path()).expect("database");
        let sql = "INSERT INTO tasks (kind, title, state, started_at) VALUES ('test', 'Test', 'running', 1)";
        db.write(move |tx| Ok::<_, Error>(tx.execute(sql, [])?)).await.expect("row");
        let core = Core::new(db).await.expect("core");
        let admin = core
            .create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE)
            .await
            .expect("owner");
        let viewer = core.viewer(&admin.token).await.expect("viewer").expect("signed in");
        assert_eq!(core.tasks(&viewer).await.expect("tasks")[0].state, TaskState::Interrupted);
    }

    const HERE: crate::Origin = crate::Origin {
        address: std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        here: true,
        home: true,
        secure: false,
        proxied: false,
    };

    async fn keep(core: &Core, key: &'static str, value: &'static str) {
        let write = core.inner.db.write(move |tx| {
            tx.execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)", [key, value])
                .map_err(Error::from)
        });
        write.await.expect("kept");
    }

    /// The server's owner, made the first time.
    async fn owner(core: &Core) -> Viewer {
        let password = || "a long password here".to_owned();
        let signed = match core.create_first_account("Owner", password(), "test".into(), None, HERE).await {
            Ok(signed) => signed,
            Err(_) => core.sign_in("Owner", Some(password()), None, "test".into(), HERE).await.expect("signed in"),
        };
        core.viewer(&signed.token).await.expect("viewer").expect("signed in")
    }

    async fn people(core: &Core) -> (Viewer, Viewer) {
        let owner = core
            .create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE)
            .await
            .expect("owner");
        let admin = core.viewer(&owner.token).await.expect("viewer").expect("signed in");
        core.create_account(&admin, "Little", crate::Role::Kids, None, None).await.expect("kid");
        core.finish_first_run("0.10.0").await.expect("set up");
        let signed = core.sign_in("Little", None, None, "test".into(), HERE).await.expect("signed in");
        (admin, core.viewer(&signed.token).await.expect("viewer").expect("kid"))
    }

    #[tokio::test]
    async fn one_of_a_kind_and_key_runs_at_a_time() {
        let (_folder, core) = core().await;
        let wait = |progress: Progress| async move {
            loop {
                progress.check()?;
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let spec = |key: &str| TaskSpec { key: Some(key.into()), ..TaskSpec::new("scan", "Scanning") };
        let one = core.start_task(spec("1"), wait).await.expect("started");
        let two = core.start_task(spec("2"), wait).await.expect("another key runs beside it");
        assert!(matches!(core.start_task(spec("1"), wait).await, Err(Error::Conflict(_))));
        assert!(matches!(
            core.start_task(TaskSpec::new("scan", "Scanning"), wait).await,
            Err(Error::Conflict(_)) | Ok(_)
        ));
        core.cancel_task(&owner(&core).await, one.id).await.expect("asked");
        core.cancel_task(&owner(&core).await, two.id).await.expect("asked");
        assert_eq!(ended(&core, one.id).await.state, TaskState::Cancelled);
        assert!(core.start_task(spec("1"), wait).await.is_ok(), "free again once it ended");
    }

    #[tokio::test]
    async fn a_task_says_how_much_it_did_and_only_those_who_may_see_it_do() {
        let (_folder, core) = core().await;
        let (admin, kid) = people(&core).await;
        let spec = TaskSpec {
            admin_only: false,
            by: Some(admin.account.id),
            library: Some((7, "Films".into())),
            ..TaskSpec::new("scan", "Scanning")
        };
        let secret = TaskSpec::new("export", "Exporting");
        let hold = |progress: Progress| async move {
            progress.report_count(12, 40, "episodes");
            loop {
                progress.check()?;
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let open = core.start_task(spec, hold).await.expect("started");
        let hidden = core.start_task(secret, hold).await.expect("started");
        tokio::time::sleep(Duration::from_millis(50)).await;
        let seen = core.task(&admin, open.id).await.expect("task");
        assert_eq!(
            (seen.done, seen.total, seen.unit.as_deref(), seen.percent),
            (Some(12), Some(40), Some("episodes"), Some(30))
        );
        assert_eq!((seen.by, seen.library.clone()), (Some(admin.account.id), Some((7, "Films".into()))));
        // The kid is limited to no library by default: a library's task is theirs only when its library is.
        assert!(
            matches!(core.tasks(&kid).await, Err(Error::NotAllowed(_))),
            "only administrators, until the settings say more"
        );
        let everyone = crate::SettingsChange {
            activity_viewers: Some(crate::ActivityViewers::Everyone),
            ..crate::SettingsChange::default()
        };
        core.change_settings(everyone).await.expect("saved");
        let kid_sees: Vec<i64> = core.tasks(&kid).await.expect("tasks").iter().map(|t| t.id).collect();
        assert!(!kid_sees.contains(&hidden.id), "an administrators' task is hidden");
        assert!(matches!(core.task(&kid, hidden.id).await, Err(Error::NotFound)));
        assert_eq!(core.tasks(&admin).await.expect("tasks").len(), 2);
        assert!(!hidden.is_for(&kid) && hidden.is_for(&admin));
        core.cancel_task(&admin, open.id).await.expect("asked");
        core.cancel_task(&admin, hidden.id).await.expect("asked");
        let ended = ended(&core, open.id).await;
        assert_eq!(
            (ended.done, ended.total, ended.unit.as_deref()),
            (Some(12), Some(40), Some("episodes")),
            "kept at the end"
        );
    }

    #[tokio::test]
    async fn a_quiet_task_that_told_nothing_leaves_no_history_but_one_that_told_something_does() {
        let (_folder, core) = core().await;
        let quiet = |progress_said: bool| TaskSpec {
            quiet: true,
            key: Some(progress_said.to_string()),
            ..TaskSpec::new("look", "Looking")
        };
        let nothing = core.start_task(quiet(false), |_| async { Ok("Nothing to do.".into()) }).await.expect("started");
        let something = core
            .start_task(quiet(true), |progress| async move {
                progress.report(None, "Found one");
                Ok("Did it.".into())
            })
            .await
            .expect("started");
        for _ in 0..200 {
            if core.find_task(something.id).await.is_ok_and(|t| t.state == TaskState::Done) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(matches!(core.find_task(nothing.id).await, Err(Error::NotFound)), "forgotten");
        assert_eq!(core.find_task(something.id).await.expect("kept").state, TaskState::Done);
        // One that failed is always kept.
        let failed =
            core.start_task(quiet(false), |_| async { Err(Unfinished::Failed("No.".into())) }).await.expect("started");
        assert_eq!(ended(&core, failed.id).await.state, TaskState::Failed);
    }

    #[tokio::test]
    async fn a_paused_task_does_nothing_until_it_goes_on() {
        let (_folder, core) = core().await;
        let admin = owner(&core).await;
        let steps = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = || steps.load(Ordering::SeqCst);
        let work = |progress: Progress| {
            let steps = std::sync::Arc::clone(&steps);
            async move {
                loop {
                    progress.check()?;
                    steps.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            }
        };
        let spec = TaskSpec { can_pause: true, ..TaskSpec::new("long", "Long") };
        let task = core.start_task(spec, work).await.expect("started");
        assert!(task.can_pause);
        assert!(matches!(core.pause_task(&admin, task.id, false).await, Err(Error::Conflict(_))), "not paused yet");
        assert_eq!(core.pause_task(&admin, task.id, true).await.expect("paused").state, TaskState::Paused);
        assert_eq!(core.find_task(task.id).await.expect("task").state, TaskState::Paused);
        tokio::time::sleep(Duration::from_millis(30)).await;
        let before = count();
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(count(), before, "nothing is done while it's paused");
        assert!(matches!(core.forget_task(task.id).await, Err(Error::Conflict(_))), "it isn't over");
        core.pause_task(&admin, task.id, false).await.expect("goes on");
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(count() > before);
        // One that's paused can be stopped without letting it go on first.
        core.pause_task(&admin, task.id, true).await.expect("paused");
        core.cancel_task(&admin, task.id).await.expect("asked");
        assert_eq!(ended(&core, task.id).await.state, TaskState::Cancelled);
        assert!(matches!(core.pause_task(&admin, task.id, true).await, Err(Error::Conflict(_))));
        assert!(matches!(core.pause_task(&admin, 999, true).await, Err(Error::NotFound)));

        let fixed = core.start_task(TaskSpec::new("fixed", "Fixed"), work).await.expect("started");
        assert!(matches!(core.pause_task(&admin, fixed.id, true).await, Err(Error::Conflict(_))), "it can't be");
        core.cancel_task(&admin, fixed.id).await.expect("asked");
        ended(&core, fixed.id).await;
    }

    #[tokio::test]
    async fn work_that_pauses_itself_is_told_and_goes_on_to_a_safe_place() {
        let (_folder, core) = core().await;
        let admin = owner(&core).await;
        let asked = std::sync::Arc::new(Mutex::new(Vec::new()));
        let heard = std::sync::Arc::clone(&asked);
        let pauses = Pauses::new(move |pause| heard.lock().unwrap_or_else(PoisonError::into_inner).push(pause));
        let spec = TaskSpec { pauses: Some(pauses), quiet: true, ..TaskSpec::new("itself", "Itself") };
        let (own, mut handed) = tokio::sync::mpsc::channel(1);
        let steps = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = std::sync::Arc::clone(&steps);
        let work = move |progress: Progress| async move {
            let _ = own.send(progress.clone()).await;
            while progress.check().is_ok() {
                count.fetch_add(1, Ordering::SeqCst);
                progress.report(None, "Working");
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            progress.came_to_nothing();
            Ok("Nothing to do".into())
        };
        let task = core.start_task(spec, work).await.expect("started");
        assert!(task.can_pause);
        assert_eq!(core.pause_task(&admin, task.id, true).await.expect("paused").state, TaskState::Paused);
        let before = steps.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(steps.load(Ordering::SeqCst) > before, "it is left to stop by itself");
        core.pause_task(&admin, task.id, false).await.expect("goes on");
        assert_eq!(*asked.lock().unwrap_or_else(PoisonError::into_inner), [true, false]);
        // Paused some other way, the task says so too.
        let progress = handed.recv().await.expect("its handle");
        progress.tell_paused(true);
        assert_eq!(core.find_task(task.id).await.expect("task").state, TaskState::Paused);
        assert!(matches!(core.pause_task(&admin, task.id, true).await, Err(Error::Conflict(_))), "paused already");
        progress.tell_paused(false);
        assert_eq!(core.find_task(task.id).await.expect("task").state, TaskState::Running);
        core.cancel_task(&admin, task.id).await.expect("asked");
        for _ in 0..200 {
            if core.find_task(task.id).await.is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("a quiet task whose work came to nothing is forgotten");
    }

    #[tokio::test]
    async fn only_what_ended_unfinished_and_says_how_can_be_done_again() {
        let (_folder, core) = core().await;
        let spec = |again: Option<&str>| TaskSpec { again: again.map(Into::into), ..TaskSpec::new("work", "Work") };
        let fail = |_| async { Err(Unfinished::Failed("No room.".into())) };
        let failed = core.start_task(spec(Some("[7]")), fail).await.expect("started").id;
        assert!(ended(&core, failed).await.can_retry);
        let again = Again { kind: "work".into(), asked: "[7]".into() };
        assert_eq!(core.task_again(failed).await.expect("again"), again);
        let plain = core.start_task(spec(None), fail).await.expect("started").id;
        assert!(!ended(&core, plain).await.can_retry);
        let done = core.start_task(spec(Some("[7]")), |_| async { Ok("Done.".into()) }).await.expect("started").id;
        assert!(!ended(&core, done).await.can_retry);
        for id in [plain, done] {
            assert!(matches!(core.task_again(id).await, Err(Error::Conflict(_))));
        }
        assert_eq!(core.latest_task("work").await.expect("task").id, done);
    }

    #[tokio::test]
    async fn the_history_is_kept_to_what_the_settings_say() {
        let (_folder, core) = core().await;
        let admin = owner(&core).await;
        keep(&core, "activityKeepCount", "10").await;
        let insert = core.inner.db.write(|tx| {
            for n in 0..14 {
                // The first four ended 31 days ago.
                let ended = if n < 4 { now() - 31 * 24 * 60 * 60 } else { now() };
                let sql =
                    "INSERT INTO tasks (kind, title, state, started_at, ended_at) VALUES ('old', 'Old', 'done', 1, ?1)";
                tx.execute(sql, [ended])?;
            }
            trim(tx)
        });
        insert.await.expect("rows");
        let all = || core.task_history(&admin, TaskQuery::default());
        assert_eq!(all().await.expect("history").0.len(), 10, "the old ones went");
        let one =
            core.start_task(TaskSpec::new("new", "New"), |_| async { Ok("Done.".into()) }).await.expect("started");
        ended(&core, one.id).await;
        let (tasks, more) = all().await.expect("history");
        assert_eq!((tasks.len(), tasks[0].id, more), (10, one.id, false), "the oldest made room");

        let page = TaskQuery { limit: Some(4), ..Default::default() };
        let (first, more) = core.task_history(&admin, page.clone()).await.expect("page");
        assert!(more && first.len() == 4);
        let next = TaskQuery { before: Some(first[3].id), ..page };
        assert!(core.task_history(&admin, next).await.expect("page").0[0].id < first[3].id);
        let of = TaskQuery { kind: Some("new".into()), state: Some(TaskState::Done), ..Default::default() };
        assert_eq!(core.task_history(&admin, of).await.expect("page").0.len(), 1);
        let failed = TaskQuery { state: Some(TaskState::Failed), ..Default::default() };
        assert!(core.task_history(&admin, failed).await.expect("page").0.is_empty());
        core.forget_task(one.id).await.expect("forgotten");
        assert!(matches!(core.forget_task(one.id).await, Err(Error::NotFound)));
        core.clear_task_history(&admin).await.expect("cleared");
        assert!(all().await.expect("history").0.is_empty());
    }

    #[tokio::test]
    async fn shown_work_that_broke_off_is_kept_once_with_why() {
        let (_folder, core) = core().await;
        let (admin, kid) = people(&core).await;
        let kind = "module.tv.recording";
        core.shown_task_failed(kind, "nothing was shown".into()).await.expect("fine");
        assert!(core.tasks(&admin).await.expect("tasks").is_empty());
        for why in ["it crashed", "it crashed again"] {
            core.show_task(kind, Some(Showing { title: "Recording".into(), percent: Some(40), detail: None }));
            core.shown_task_failed(kind, why.into()).await.expect("kept");
        }
        let all = core.tasks(&admin).await.expect("tasks");
        assert_eq!(all.len(), 1, "only the last time, and it isn't shown as running");
        assert!(core.tasks(&kid).await.unwrap_or_default().is_empty(), "it is for administrators");
        let t = &all[0];
        assert_eq!((t.kind.as_str(), t.title.as_str(), t.state), (kind, "Recording", TaskState::Failed));
        assert_eq!(t.detail.as_deref(), Some("it crashed again"));
        assert!(t.id > 0 && t.ended_at.is_some());
    }

    #[tokio::test]
    async fn a_private_task_is_its_owners_and_leaves_no_history() {
        let (_folder, core) = core().await;
        let (admin, kid) = people(&core).await;
        core.create_account(&admin, "Other", crate::Role::Kids, None, None).await.expect("other");
        let signed = core.sign_in("Other", None, None, "test".into(), HERE).await.expect("signed in");
        let other = core.viewer(&signed.token).await.expect("viewer").expect("other");
        let hold = |progress: Progress| async move {
            progress.report_work(1, Some(4), "pieces", "Converting");
            progress.stopped().await;
            Err(Unfinished::Cancelled)
        };
        let spec = TaskSpec {
            admin_only: false,
            private: true,
            by: Some(kid.account.id),
            ..TaskSpec::new("transcode", "Converting")
        };
        let task = core.start_task(spec, hold).await.expect("started");
        for _ in 0..200 {
            if core.task(&admin, task.id).await.expect("an administrator's too").percent.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(matches!(core.task(&kid, task.id).await, Err(Error::NotFound)), "not until the settings say so");
        let everyone = crate::SettingsChange {
            activity_viewers: Some(crate::ActivityViewers::Everyone),
            ..crate::SettingsChange::default()
        };
        core.change_settings(everyone).await.expect("saved");
        let seen = core.task(&kid, task.id).await.expect("theirs");
        assert_eq!((seen.percent, seen.detail.as_deref()), (Some(25), Some("Converting")));
        assert!(matches!(core.task(&other, task.id).await, Err(Error::NotFound)));
        assert!(core.tasks(&other).await.expect("tasks").is_empty());
        core.cancel_task(&admin, task.id).await.expect("asked");
        for _ in 0..200 {
            if core.tasks(&admin).await.expect("tasks").is_empty() {
                assert!(core.task_history(&admin, TaskQuery::default()).await.expect("history").0.is_empty());
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("it stayed in the history");
    }

    #[tokio::test]
    async fn a_failure_keeps_its_advice_and_only_what_goes_on_can_be_stopped() {
        let (_folder, core) = core().await;
        let fail = |_| async { Err(Unfinished::Advised { why: "No room.".into(), fix: "Make room.".into() }) };
        let task = core.start_task(TaskSpec::new("advised", "Advised"), fail).await.expect("started");
        assert!(task.can_cancel && !task.can_resume());
        let done = ended(&core, task.id).await;
        assert_eq!((done.fix.as_deref(), done.can_cancel, done.can_resume()), (Some("Make room."), false, false));
    }
}
