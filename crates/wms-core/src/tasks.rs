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

use crate::{Core, Error, Viewer, events::Change, now};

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
    /// It is one person's own: only the account that started it and administrators may see it, and either may stop it.
    pub private: bool,
    /// What starts it again, for the kinds that can be.
    pub retry: Option<Retry>,
}

/// What a kind of task that can be started again needs for it. It is kept with the task, so that it works after a
/// restart of the server too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Retry {
    /// A scan of a library.
    Scan {
        /// The library.
        library: i64,
        /// Every file is read again, not only what changed.
        full: bool,
    },
    /// A run that converts a library's files: its number, under which what it was asked is kept.
    Conversion {
        /// The run.
        run: i64,
    },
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
    /// Only the account that started it (`by`) and administrators may see it, and either may stop it.
    pub private: bool,
    /// It is shown while it runs and never kept in the history, for what comes and goes all the time.
    pub passing: bool,
    /// What starts it again when it failed or was stopped.
    pub retry: Option<Retry>,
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
            private: false,
            passing: false,
            retry: None,
        }
    }
}

impl Task {
    /// Whether a viewer may see it: an administrator any; anyone else what is not for administrators only, of a private
    /// one only their own, and of a library only what their limits let them see.
    pub fn is_for(&self, viewer: &Viewer) -> bool {
        viewer.is_admin()
            || (!self.admin_only
                && (!self.private || self.is_by(viewer))
                && self.library.as_ref().is_none_or(|(id, _)| viewer.limits.allows_library(*id)))
    }

    fn is_by(&self, viewer: &Viewer) -> bool {
        self.by == Some(viewer.account.id)
    }

    /// The task in the words this viewer may read. Who else started it, and why it failed (which may name files), are
    /// for administrators.
    pub(crate) fn told_to(mut self, viewer: &Viewer) -> Task {
        if !viewer.is_admin() {
            if !self.is_by(viewer) {
                self.by = None;
            }
            if self.state == TaskState::Failed {
                self.detail = Some("This didn't finish. An administrator can see why.".into());
            }
        }
        self
    }

    /// Whether it can be started again: it is of a kind that can be, and it failed, was stopped, or was cut short by the
    /// server stopping. A scan cut short carries on by itself.
    pub fn can_retry(&self) -> bool {
        match self.retry {
            None => false,
            Some(Retry::Scan { .. }) => matches!(self.state, TaskState::Failed | TaskState::Cancelled),
            Some(Retry::Conversion { .. }) => {
                matches!(self.state, TaskState::Failed | TaskState::Cancelled | TaskState::Interrupted)
            }
        }
    }
}

/// Why a task ended without being finished.
#[derive(Debug)]
pub enum Unfinished {
    /// It was asked to stop, and did.
    Cancelled,
    /// It failed, for this reason, in words fit to show.
    Failed(String),
    /// The server is stopping, and this says what becomes of it.
    Interrupted(String),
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
}

/// `task` is `None` while its record is being made.
#[derive(Debug)]
struct Running {
    task: Option<Task>,
    told: Instant,
    stop: watch::Sender<bool>,
    quiet: bool,
    passing: bool,
    /// It has said something.
    reported: bool,
}

impl Tasks {
    fn with<T>(&self, work: impl FnOnce(&mut HashMap<Slot, Running>) -> T) -> T {
        work(&mut self.running.lock().unwrap_or_else(PoisonError::into_inner))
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

    /// Ends the task here if it was asked to stop. Call it wherever stopping is safe.
    pub fn check(&self) -> Result<(), Unfinished> {
        if *self.stop.borrow() { Err(Unfinished::Cancelled) } else { Ok(()) }
    }

    /// Resolves when it is asked to stop: for work that waits for something else to happen.
    pub async fn stopped(&self) {
        let _ = self.stop.clone().wait_for(|stop| *stop).await;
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
        private: row.get::<_, i64>(14)? != 0,
        retry: row.get::<_, Option<String>>(15)?.and_then(|kept| serde_json::from_str(&kept).ok()),
    })
}

const COLUMNS: &str = "id, kind, title, state, detail, started_at, ended_at, done, total, unit, by_account, library_id, library_name, admin_only, private, retry";

/// Marks what an earlier run left unfinished, and forgets what is only shown while it runs.
pub(crate) fn tidy(c: &wms_db::rusqlite::Connection) -> Result<(), Error> {
    c.execute("DELETE FROM tasks WHERE passing = 1", [])?;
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
                Running {
                    task: None,
                    told: Instant::now(),
                    stop,
                    quiet: spec.quiet,
                    passing: spec.passing,
                    reported: false,
                },
            );
            Ok(())
        })?;
        let started_at = now();
        let (kind, written) = (spec.kind.clone(), spec.kind);
        let retry = spec.retry.map(|r| serde_json::to_string(&r)).transpose();
        let insert = move |tx: &wms_db::rusqlite::Transaction<'_>| {
            let retry = retry.map_err(|e| Error::Kept(e.to_string()))?;
            let sql = "INSERT INTO tasks (kind, title, state, started_at, admin_only, by_account, library_id,
                         library_name, private, passing, retry)
                       VALUES (?1, ?2, 'running', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)";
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
                    i64::from(spec.private),
                    i64::from(spec.passing),
                    retry
                ],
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
            Err(Unfinished::Interrupted(why)) => (TaskState::Interrupted, Some(why)),
        };
        // First, so whoever sees it ended can start another at once.
        let ran = self.inner.tasks.with(|running| running.remove(&slot));
        // A quiet task that told nothing and ended well leaves nothing behind, and a passing one never does.
        let forget = ran.as_ref().is_some_and(|r| r.passing || (state == TaskState::Done && r.quiet && !r.reported));
        let counted = ran
            .as_ref()
            .and_then(|r| r.task.as_ref())
            .map_or((None, None, None), |t| (t.done, t.total, t.unit.clone()));
        let write = self.inner.db.write(move |tx| {
            let sql = "UPDATE tasks SET state = ?1, detail = ?2, ended_at = ?3, done = ?5, total = ?6, unit = ?7 WHERE id = ?4";
            tx.execute(sql, params![state.word(), detail, now(), id, counted.0, counted.1, counted.2])?;
            // Counted by rows, not by numbers: passing tasks use numbers up and leave no rows.
            let old = "DELETE FROM tasks WHERE state <> 'running'
                       AND id <= (SELECT id FROM tasks ORDER BY id DESC LIMIT 1 OFFSET ?1)";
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

    /// What's running, and what was lately, the newest first, as this viewer may see it.
    pub async fn tasks(&self, viewer: &Viewer) -> Result<Vec<Task>, Error> {
        let read = self.inner.db.read(|c| {
            let mut query = c.prepare_cached(&format!("SELECT {COLUMNS} FROM tasks ORDER BY id DESC LIMIT ?1"))?;
            let rows = query.query_map([KEPT], read)?;
            Ok::<Vec<Task>, Error>(rows.collect::<Result<_, _>>()?)
        });
        let mut tasks = read.await?;
        tasks.retain(|task| task.is_for(viewer));
        tasks.iter_mut().for_each(|task| self.as_it_is(task));
        Ok(tasks.into_iter().map(|task| task.told_to(viewer)).collect())
    }

    /// One task, if this viewer may see it.
    pub async fn task(&self, viewer: &Viewer, id: i64) -> Result<Task, Error> {
        let task = self.find_task(id).await?;
        if task.is_for(viewer) { Ok(task.told_to(viewer)) } else { Err(Error::NotFound) }
    }

    async fn find_task(&self, id: i64) -> Result<Task, Error> {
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

    /// What starts a task again, for an administrator. `Conflict` when it can't be.
    pub async fn task_retry(&self, viewer: &Viewer, id: i64) -> Result<Retry, Error> {
        if !viewer.is_admin() {
            return Err(Error::NotAllowed("Only an administrator can start that again."));
        }
        let task = self.find_task(id).await?;
        if task.state == TaskState::Running {
            return Err(Error::Conflict("It's still running."));
        }
        task.retry.filter(|_| task.can_retry()).ok_or(Error::Conflict("That can't be started again."))
    }

    /// Asks a task to stop at its next safe place: any, for an administrator; their own private ones, for anyone else.
    pub async fn cancel_task(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        let task = self.task(viewer, id).await?;
        let theirs = task.private && task.is_by(viewer);
        if !viewer.is_admin() && !theirs {
            return Err(Error::NotAllowed("Only an administrator can stop that."));
        }
        self.stop_task(id)?;
        tracing::info!(task = id, by = viewer.account.id, "a task was asked to stop");
        Ok(())
    }

    fn stop_task(&self, id: i64) -> Result<(), Error> {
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
                        let gone = tx.execute("DELETE FROM sessions WHERE expires_at <= ?1", [now()])?;
                        // Keeps the facts SQLite plans its queries with up to date. It only looks where it has to.
                        tx.execute_batch("PRAGMA optimize")?;
                        Ok::<_, Error>(gone)
                    });
                    Ok(match write.await? {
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
            private: false,
            retry: None,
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
        core.stop_task(task.id).expect("asked");
        assert_eq!(ended(&core, task.id).await.state, TaskState::Cancelled);
        assert!(matches!(core.stop_task(task.id), Err(Error::Conflict(_))));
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
        core.stop_task(one.id).expect("asked");
        core.stop_task(two.id).expect("asked");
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
        core.stop_task(open.id).expect("asked");
        core.stop_task(hidden.id).expect("asked");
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
    async fn a_private_task_is_its_owners_and_leaves_no_history() {
        let (_folder, core) = core().await;
        let (admin, kid) = people(&core).await;
        core.create_account(&admin, "Other", crate::Role::Kids, None, None).await.expect("other");
        let origin = crate::Origin { address: HERE, here: true, home: true };
        let signed = core.sign_in("Other", None, None, "test".into(), origin).await.expect("signed in");
        let other = core.viewer(&signed.token).await.expect("viewer").expect("other");
        let hold = |progress: Progress| async move {
            progress.report_work(1, Some(4), "pieces", "Converting");
            progress.stopped().await;
            Err(Unfinished::Cancelled)
        };
        let spec = |by: &Viewer| TaskSpec {
            admin_only: false,
            private: true,
            passing: true,
            by: Some(by.account.id),
            ..TaskSpec::new("transcode", "Converting")
        };
        let task = core.start_task(spec(&kid), hold).await.expect("started");
        for _ in 0..200 {
            if core.task(&kid, task.id).await.expect("theirs").percent == Some(25) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(core.task(&admin, task.id).await.expect("an administrator's too").percent, Some(25));
        assert!(matches!(core.task(&other, task.id).await, Err(Error::NotFound)));
        assert!(core.tasks(&other).await.expect("tasks").is_empty());
        assert!(matches!(core.cancel_task(&other, task.id).await, Err(Error::NotFound)));
        core.cancel_task(&kid, task.id).await.expect("their own to stop");
        for _ in 0..200 {
            if core.tasks(&admin).await.expect("tasks").is_empty() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("it stayed in the history");
    }

    #[tokio::test]
    async fn only_a_kind_that_can_be_is_started_again_and_not_while_it_runs() {
        let (_folder, core) = core().await;
        let (admin, kid) = people(&core).await;
        let scan = Retry::Scan { library: 7, full: true };
        let spec = TaskSpec { admin_only: false, retry: Some(scan), ..TaskSpec::new("scan", "Scanning") };
        let stop = |progress: Progress| async move {
            progress.stopped().await;
            Err(Unfinished::Failed("/films/a file broke".into()))
        };
        let task = core.start_task(spec, stop).await.expect("started");
        assert!(!task.can_retry());
        assert!(matches!(core.task_retry(&admin, task.id).await, Err(Error::Conflict(_))));
        assert!(matches!(core.cancel_task(&kid, task.id).await, Err(Error::NotAllowed(_))), "seen, not theirs to stop");
        core.cancel_task(&admin, task.id).await.expect("asked");
        assert_eq!(ended(&core, task.id).await.state, TaskState::Failed);
        assert_eq!(core.task_retry(&admin, task.id).await.expect("again"), scan);
        assert!(matches!(core.task_retry(&kid, task.id).await, Err(Error::NotAllowed(_))));
        // Why it failed may name a file: only an administrator reads it.
        let told = core.task(&kid, task.id).await.expect("seen").detail.expect("something");
        assert!(!told.contains("/films"), "{told}");
        assert_eq!(core.task(&admin, task.id).await.expect("seen").detail.as_deref(), Some("/films/a file broke"));
        let other = core
            .start_task(TaskSpec::new("housekeeping", "Clearing"), |_| async { Err(Unfinished::Failed("No.".into())) })
            .await
            .expect("started");
        ended(&core, other.id).await;
        assert!(matches!(core.task_retry(&admin, other.id).await, Err(Error::Conflict(_))), "no such kind");
    }
}
