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

use crate::{Core, Error, Viewer, events::Change, happened::end_sessions, now};

/// How many finished tasks are kept.
const KEPT: i64 = 200;

/// How often a task's progress is told.
const NEWS: Duration = Duration::from_millis(500);

/// How a task is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    /// Going on now.
    Running,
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
    const ALL: [TaskState; 5] =
        [TaskState::Running, TaskState::Done, TaskState::Failed, TaskState::Cancelled, TaskState::Interrupted];

    fn word(self) -> &'static str {
        match self {
            TaskState::Running => "running",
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
}

/// How a task is to be run.
#[derive(Debug, Clone)]
pub struct TaskSpec {
    /// What sort of work, for programs. It may be made as the server runs, such as `module.<id>.<job>` for a module's
    /// job.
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
        }
    }
}

impl Task {
    /// Whether a viewer may see it: an administrator any, anyone else what is not for administrators only, and of a
    /// library only what their limits let them see.
    pub fn is_for(&self, viewer: &Viewer) -> bool {
        viewer.is_admin()
            || (!self.admin_only && self.library.as_ref().is_none_or(|(id, _)| viewer.limits.allows_library(*id)))
    }
}

/// Why a task ended without being finished.
#[derive(Debug)]
pub enum Unfinished {
    /// It was asked to stop, and did.
    Cancelled,
    /// It failed, for this reason, in words fit to show.
    Failed(String),
}

impl From<Error> for Unfinished {
    fn from(error: Error) -> Self {
        match error {
            Error::Database(_) | Error::Crypto(_) | Error::Kept(_) => {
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

#[derive(Debug, Default)]
pub(crate) struct Tasks {
    running: Mutex<HashMap<Slot, Running>>,
    /// What others show here while they do it, by kind.
    shown: Mutex<Shown>,
}

/// Work that isn't the core's own, which it only shows. Its records aren't kept, so they are numbered below 0, where
/// no kept task is.
#[derive(Debug, Default)]
struct Shown {
    last: i64,
    all: HashMap<String, (Task, Instant)>,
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
    stop: watch::Sender<bool>,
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
                r.stop.send_replace(true);
            })
        });
    }
}

/// A running task's own handle.
#[derive(Debug, Clone)]
pub struct Progress {
    core: Core,
    slot: Slot,
    stop: watch::Receiver<bool>,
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

    /// Ends the task here if it was asked to stop. Call it wherever stopping is safe.
    pub fn check(&self) -> Result<(), Unfinished> {
        if *self.stop.borrow() { Err(Unfinished::Cancelled) } else { Ok(()) }
    }
}

fn read(row: &Row<'_>) -> wms_db::rusqlite::Result<Task> {
    let word: String = row.get(3)?;
    let state = TaskState::ALL.into_iter().find(|s| s.word() == word).unwrap_or(TaskState::Interrupted);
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
    })
}

const COLUMNS: &str = "id, kind, title, state, detail, started_at, ended_at, done, total, unit, by_account, library_id, library_name, admin_only";

/// Marks what an earlier run left unfinished.
pub(crate) fn tidy(c: &wms_db::rusqlite::Connection) -> Result<(), Error> {
    c.execute("UPDATE tasks SET state = 'interrupted', ended_at = ?1 WHERE state = 'running'", [now()])?;
    Ok(())
}

impl Core {
    /// Starts `work`, unless work of this kind and key is running already. What it answers is kept as what it did.
    pub async fn start_task<F, W>(&self, spec: TaskSpec, work: F) -> Result<Task, Error>
    where
        F: FnOnce(Progress) -> W,
        W: Future<Output = Result<String, Unfinished>> + Send + 'static,
    {
        let (stop, stopped) = watch::channel(false);
        let slot: Slot = (spec.kind.clone(), spec.key.clone());
        self.inner.tasks.with(|running| {
            if running.contains_key(&slot) {
                return Err(Error::Conflict("That's running already."));
            }
            running.insert(
                slot.clone(),
                Running { task: None, told: Instant::now(), stop, quiet: spec.quiet, reported: false },
            );
            Ok(())
        })?;
        let started_at = now();
        let (kind, written) = (spec.kind.clone(), spec.kind);
        let insert = move |tx: &wms_db::rusqlite::Transaction<'_>| {
            let sql =
                "INSERT INTO tasks (kind, title, state, started_at, admin_only, by_account, library_id, library_name)
                       VALUES (?1, ?2, 'running', ?3, ?4, ?5, ?6, ?7)";
            let (library, name) = spec.library.map_or((None, None), |(id, name)| (Some(id), Some(name)));
            tx.execute(
                sql,
                params![&*written, spec.title, started_at, i64::from(spec.admin_only), spec.by, library, name],
            )?;
            let id = tx.last_insert_rowid();
            Ok::<_, Error>(tx.query_row(&format!("SELECT {COLUMNS} FROM tasks WHERE id = ?1"), [id], read)?)
        };
        // On a task of its own, so that it isn't left half-started when whoever asked goes away.
        let core = self.clone();
        let work = work(Progress { core: self.clone(), slot: slot.clone(), stop: stopped });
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
        let (state, detail) = match outcome {
            Ok(did) => (TaskState::Done, Some(did)),
            Err(Unfinished::Cancelled) => (TaskState::Cancelled, None),
            Err(Unfinished::Failed(why)) => (TaskState::Failed, Some(why)),
        };
        // First, so whoever sees it ended can start another at once.
        let ran = self.inner.tasks.with(|running| running.remove(&slot));
        // A quiet task that told nothing and ended well leaves nothing behind.
        let forget = state == TaskState::Done && ran.as_ref().is_some_and(|r| r.quiet && !r.reported);
        let counted = ran
            .as_ref()
            .and_then(|r| r.task.as_ref())
            .map_or((None, None, None), |t| (t.done, t.total, t.unit.clone()));
        let write = self.inner.db.write(move |tx| {
            let sql = "UPDATE tasks SET state = ?1, detail = ?2, ended_at = ?3, done = ?5, total = ?6, unit = ?7 WHERE id = ?4";
            tx.execute(sql, params![state.word(), detail, now(), id, counted.0, counted.1, counted.2])?;
            let old = "DELETE FROM tasks WHERE state <> 'running' AND id <= (SELECT max(id) FROM tasks) - ?1";
            tx.execute(old, [KEPT])?;
            let ended = tx.query_row(&format!("SELECT {COLUMNS} FROM tasks WHERE id = ?1"), [id], read)?;
            if forget {
                tx.execute("DELETE FROM tasks WHERE id = ?1", [id])?;
            }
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
                        admin_only: true,
                    };
                    shown.all.insert(kind.to_owned(), (task.clone(), Instant::now()));
                    Some(task)
                }
                (None, _) => shown.all.remove(kind).map(|(task, _)| Task {
                    state: TaskState::Done,
                    ended_at: Some(now()),
                    ..task
                }),
            }
        };
        if let Some(task) = news {
            self.tell(Change::Task(Box::new(task)));
        }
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
            let old = "DELETE FROM tasks WHERE state <> 'running' AND id <= (SELECT max(id) FROM tasks) - ?1";
            tx.execute(old, [KEPT])?;
            Ok::<_, Error>(())
        });
        write.await
    }

    /// What's running, and what was lately, the newest first, as this viewer may see it; before them what others show.
    pub async fn tasks(&self, viewer: &Viewer) -> Result<Vec<Task>, Error> {
        let read = self.inner.db.read(|c| {
            let mut query = c.prepare_cached(&format!("SELECT {COLUMNS} FROM tasks ORDER BY id DESC LIMIT ?1"))?;
            let rows = query.query_map([KEPT], read)?;
            Ok::<Vec<Task>, Error>(rows.collect::<Result<_, _>>()?)
        });
        let mut tasks = read.await?;
        tasks.retain(|task| task.is_for(viewer));
        tasks.iter_mut().for_each(|task| self.as_it_is(task));
        let mut all: Vec<Task> = self.inner.tasks.shown().all.values().map(|(task, _)| task.clone()).collect();
        all.retain(|task| task.is_for(viewer));
        all.sort_unstable_by_key(|task| task.id);
        all.append(&mut tasks);
        Ok(all)
    }

    /// One task, if this viewer may see it.
    pub async fn task(&self, viewer: &Viewer, id: i64) -> Result<Task, Error> {
        let task = self.find_task(id).await?;
        if task.is_for(viewer) { Ok(task) } else { Err(Error::NotFound) }
    }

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

    /// Asks a task to stop at its next safe place.
    pub async fn cancel_task(&self, id: i64) -> Result<(), Error> {
        self.find_task(id).await?;
        if id < 0 {
            return Err(Error::Conflict("The server only shows this. Whatever does it has to stop it."));
        }
        let asked = self.inner.tasks.with(|running| {
            let running = running.values().find(|r| r.task.as_ref().is_some_and(|t| t.id == id));
            running.map(|r| r.stop.send_replace(true)).is_some()
        });
        if asked { Ok(()) } else { Err(Error::Conflict("It isn't running any more.")) }
    }

    /// Does one of the regular jobs now.
    pub async fn start_job(&self, job: Job) -> Result<Task, Error> {
        let core = self.clone();
        match job {
            Job::Housekeeping => {
                let spec = TaskSpec::new("housekeeping", "Clearing out what's no longer needed");
                self.start_task(spec, |progress| async move {
                    progress.check()?;
                    let write = core.inner.db.write(|tx| {
                        let gone = end_sessions(tx, "expires_at <= ?1", [now()])?;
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Db;

    async fn ended(core: &Core, id: i64) -> Task {
        for _ in 0..500 {
            let task = core.find_task(id).await.expect("task");
            if task.state != TaskState::Running {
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
        core.cancel_task(task.id).await.expect("asked");
        assert_eq!(ended(&core, task.id).await.state, TaskState::Cancelled);
        assert!(matches!(core.cancel_task(task.id).await, Err(Error::Conflict(_))));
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
        assert!(matches!(core.cancel_task(all[1].id).await, Err(Error::Conflict(_))), "it isn't the core's to stop");
        assert!(core.tasks(&kid).await.expect("tasks").is_empty(), "what a module does is for administrators");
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

    const HERE: std::net::IpAddr = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

    async fn people(core: &Core) -> (Viewer, Viewer) {
        let owner = core
            .create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE)
            .await
            .expect("owner");
        let admin = core.viewer(&owner.token).await.expect("viewer").expect("signed in");
        core.create_account(&admin, "Little", crate::Role::Kids, None, None).await.expect("kid");
        let origin = crate::Origin { address: HERE, here: true, home: true };
        let signed = core.sign_in("Little", None, None, "test".into(), origin).await.expect("signed in");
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
        core.cancel_task(one.id).await.expect("asked");
        core.cancel_task(two.id).await.expect("asked");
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
        let kid_sees: Vec<i64> = core.tasks(&kid).await.expect("tasks").iter().map(|t| t.id).collect();
        assert!(!kid_sees.contains(&hidden.id), "an administrators' task is hidden");
        assert!(matches!(core.task(&kid, hidden.id).await, Err(Error::NotFound)));
        assert_eq!(core.tasks(&admin).await.expect("tasks").len(), 2);
        assert!(!hidden.is_for(&kid) && hidden.is_for(&admin));
        core.cancel_task(open.id).await.expect("asked");
        core.cancel_task(hidden.id).await.expect("asked");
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
        assert!(core.tasks(&kid).await.expect("tasks").is_empty(), "it is for administrators");
        let t = &all[0];
        assert_eq!((t.kind.as_str(), t.title.as_str(), t.state), (kind, "Recording", TaskState::Failed));
        assert_eq!(t.detail.as_deref(), Some("it crashed again"));
        assert!(t.id > 0 && t.ended_at.is_some());
    }
}
