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

use crate::{Core, Error, events::Change, happened::end_sessions, now};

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

#[derive(Debug, Default)]
pub(crate) struct Tasks {
    running: Mutex<HashMap<Arc<str>, Running>>,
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
}

impl Tasks {
    fn with<T>(&self, work: impl FnOnce(&mut HashMap<Arc<str>, Running>) -> T) -> T {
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
    kind: Arc<str>,
    stop: watch::Receiver<bool>,
}

impl Progress {
    /// Says how far it is. It can be called as often as it likes: only some of it is passed on.
    pub fn report(&self, percent: Option<u8>, detail: impl Into<String>) {
        let news = self.core.inner.tasks.with(|running| {
            let running = running.get_mut(&*self.kind)?;
            let task = running.task.as_mut()?;
            task.percent = percent.map(|p| p.min(100));
            task.detail = Some(detail.into());
            let due = running.told.elapsed() >= NEWS;
            if due {
                running.told = Instant::now();
            }
            due.then(|| task.clone())
        });
        if let Some(task) = news {
            self.core.tell(Change::Task(task));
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
    })
}

const COLUMNS: &str = "id, kind, title, state, detail, started_at, ended_at";

/// Marks what an earlier run left unfinished.
pub(crate) fn tidy(c: &wms_db::rusqlite::Connection) -> Result<(), Error> {
    c.execute("UPDATE tasks SET state = 'interrupted', ended_at = ?1 WHERE state = 'running'", [now()])?;
    Ok(())
}

impl Core {
    /// Starts `work`, unless work of this kind is running already. What it answers is kept as what it did. A kind may
    /// be made as the server runs, such as `module.<id>.<job>` for a module's job.
    pub async fn start_task<F, W>(&self, kind: impl Into<Arc<str>>, title: &str, work: F) -> Result<Task, Error>
    where
        F: FnOnce(Progress) -> W,
        W: Future<Output = Result<String, Unfinished>> + Send + 'static,
    {
        let (kind, (stop, stopped)) = (kind.into(), watch::channel(false));
        self.inner.tasks.with(|running| {
            if running.contains_key(&kind) {
                return Err(Error::Conflict("That's running already."));
            }
            running.insert(kind.clone(), Running { task: None, told: Instant::now(), stop });
            Ok(())
        })?;
        let (title, started_at, written) = (title.to_owned(), now(), kind.clone());
        let insert = move |tx: &wms_db::rusqlite::Transaction<'_>| {
            let sql = "INSERT INTO tasks (kind, title, state, started_at) VALUES (?1, ?2, 'running', ?3)";
            tx.execute(sql, params![&*written, title, started_at])?;
            let id = tx.last_insert_rowid();
            Ok::<_, Error>(tx.query_row(&format!("SELECT {COLUMNS} FROM tasks WHERE id = ?1"), [id], read)?)
        };
        // On a task of its own, so that it isn't left half-started when whoever asked goes away.
        let core = self.clone();
        let work = work(Progress { core: self.clone(), kind: kind.clone(), stop: stopped });
        let started = tokio::spawn(async move {
            let task = match core.inner.db.write(insert).await {
                Ok(task) => task,
                Err(error) => {
                    core.inner.tasks.with(|running| running.remove(&kind));
                    return Err(error);
                }
            };
            core.inner.tasks.with(|running| {
                if let Some(running) = running.get_mut(&kind) {
                    running.task = Some(task.clone());
                }
            });
            core.tell(Change::Task(task.clone()));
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
                core.end_task(kind, id, outcome).await;
            });
            Ok(task)
        });
        started.await.map_err(|_| Error::Database(wms_db::Error::Stopped))?
    }

    async fn end_task(&self, kind: Arc<str>, id: i64, outcome: Result<String, Unfinished>) {
        let (state, detail) = match outcome {
            Ok(did) => (TaskState::Done, Some(did)),
            Err(Unfinished::Cancelled) => (TaskState::Cancelled, None),
            Err(Unfinished::Failed(why)) => (TaskState::Failed, Some(why)),
        };
        // First, so whoever sees it ended can start another at once.
        self.inner.tasks.with(|running| running.remove(&kind));
        let write = self.inner.db.write(move |tx| {
            let sql = "UPDATE tasks SET state = ?1, detail = ?2, ended_at = ?3 WHERE id = ?4";
            tx.execute(sql, params![state.word(), detail, now(), id])?;
            let old = "DELETE FROM tasks WHERE state <> 'running' AND id <= (SELECT max(id) FROM tasks) - ?1";
            tx.execute(old, [KEPT])?;
            Ok::<_, Error>(tx.query_row(&format!("SELECT {COLUMNS} FROM tasks WHERE id = ?1"), [id], read)?)
        });
        let ended = write.await;
        match ended {
            Ok(task) => {
                tracing::info!(task = id, kind = &*kind, state = state.word(), "a task ended");
                self.tell(Change::Task(task));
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
            self.tell(Change::Task(task));
        }
    }

    /// Ends work that is shown, which broke off: unlike what ended well, it's kept, with why, so that someone can find
    /// out. Only the last time is, for each kind.
    pub async fn shown_task_failed(&self, kind: &str, why: String) -> Result<(), Error> {
        let Some((task, _)) = self.inner.tasks.shown().all.remove(kind) else { return Ok(()) };
        let ended = Task { state: TaskState::Failed, detail: Some(why), ended_at: Some(now()), ..task };
        self.tell(Change::Task(ended.clone()));
        let write = self.inner.db.write(move |tx| {
            tx.execute("DELETE FROM tasks WHERE kind = ?1 AND state = 'failed'", [&ended.kind])?;
            let sql = "INSERT INTO tasks (kind, title, state, detail, started_at, ended_at)
                       VALUES (?1, ?2, 'failed', ?3, ?4, ?5)";
            tx.execute(sql, params![ended.kind, ended.title, ended.detail, ended.started_at, ended.ended_at])?;
            let old = "DELETE FROM tasks WHERE state <> 'running' AND id <= (SELECT max(id) FROM tasks) - ?1";
            tx.execute(old, [KEPT])?;
            Ok::<_, Error>(())
        });
        write.await
    }

    /// What's running, and what was lately, the newest first; before them what others show.
    pub async fn tasks(&self) -> Result<Vec<Task>, Error> {
        let read = self.inner.db.read(|c| {
            let mut query = c.prepare_cached(&format!("SELECT {COLUMNS} FROM tasks ORDER BY id DESC LIMIT ?1"))?;
            let rows = query.query_map([KEPT], read)?;
            Ok::<Vec<Task>, Error>(rows.collect::<Result<_, _>>()?)
        });
        let mut tasks = read.await?;
        tasks.iter_mut().for_each(|task| self.as_it_is(task));
        let mut all: Vec<Task> = self.inner.tasks.shown().all.values().map(|(task, _)| task.clone()).collect();
        all.sort_unstable_by_key(|task| task.id);
        all.append(&mut tasks);
        Ok(all)
    }

    /// One task.
    pub async fn task(&self, id: i64) -> Result<Task, Error> {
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
        self.task(id).await?;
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
                self.start_task("housekeeping", "Clearing out what's no longer needed", |progress| async move {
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Db;

    async fn ended(core: &Core, id: i64) -> Task {
        for _ in 0..500 {
            let task = core.task(id).await.expect("task");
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
        let task = core.start_task("test", "Test", work).await.expect("started");
        assert!(matches!(core.start_task("test", "Test", work).await, Err(Error::Conflict(_))));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(core.task(task.id).await.expect("task").percent, Some(40));
        core.cancel_task(task.id).await.expect("asked");
        assert_eq!(ended(&core, task.id).await.state, TaskState::Cancelled);
        assert!(matches!(core.cancel_task(task.id).await, Err(Error::Conflict(_))));
    }

    #[tokio::test]
    async fn work_that_is_only_shown_is_there_while_it_lasts() {
        let (_folder, core) = core().await;
        let kept = core.start_task("test", "Test", |_| async { Ok("Done.".into()) }).await.expect("started");
        ended(&core, kept.id).await;
        let show = |title: &str, percent| Showing { title: title.into(), percent, detail: None };
        core.show_task("module.tv.one", Some(show("Recording", None)));
        core.show_task("module.tv.two", Some(show("Tuning", None)));
        core.show_task("module.tv.one", Some(show("Recording", Some(250))));
        let all = core.tasks().await.expect("tasks");
        assert_eq!(all.iter().map(|t| t.kind.as_str()).collect::<Vec<_>>(), ["module.tv.two", "module.tv.one", "test"]);
        assert_eq!((all[1].percent, all[1].state), (Some(100), TaskState::Running));
        assert_eq!(core.task(all[1].id).await.expect("task"), all[1]);
        assert!(matches!(core.cancel_task(all[1].id).await, Err(Error::Conflict(_))), "it isn't the core's to stop");
        core.show_task("module.tv.one", None);
        core.show_task("module.tv.one", None);
        assert!(matches!(core.task(all[1].id).await, Err(Error::NotFound)));
        assert_eq!(core.tasks().await.expect("tasks").len(), 2);
    }

    #[tokio::test]
    async fn a_task_that_breaks_still_ends() {
        let (_folder, core) = core().await;
        let broken = core.start_task("test", "Test", |_| async { panic!("on purpose") }).await.expect("started");
        assert_eq!(ended(&core, broken.id).await.state, TaskState::Failed);
        let again = core.start_task("test", "Test", |_| async { Ok("Done.".into()) }).await;
        assert_eq!(ended(&core, again.expect("started").id).await.detail.as_deref(), Some("Done."));
    }

    #[tokio::test]
    async fn what_a_stopped_server_left_is_interrupted() {
        let folder = tempfile::tempdir().expect("folder");
        let db = Db::open(folder.path()).expect("database");
        let sql = "INSERT INTO tasks (kind, title, state, started_at) VALUES ('test', 'Test', 'running', 1)";
        db.write(move |tx| Ok::<_, Error>(tx.execute(sql, [])?)).await.expect("row");
        let core = Core::new(db).await.expect("core");
        assert_eq!(core.tasks().await.expect("tasks")[0].state, TaskState::Interrupted);
    }

    #[tokio::test]
    async fn shown_work_that_broke_off_is_kept_once_with_why() {
        let (_folder, core) = core().await;
        let kind = "module.tv.recording";
        core.shown_task_failed(kind, "nothing was shown".into()).await.expect("fine");
        assert!(core.tasks().await.expect("tasks").is_empty());
        for why in ["it crashed", "it crashed again"] {
            core.show_task(kind, Some(Showing { title: "Recording".into(), percent: Some(40), detail: None }));
            core.shown_task_failed(kind, why.into()).await.expect("kept");
        }
        let all = core.tasks().await.expect("tasks");
        assert_eq!(all.len(), 1, "only the last time, and it isn't shown as running");
        let t = &all[0];
        assert_eq!((t.kind.as_str(), t.title.as_str(), t.state), (kind, "Recording", TaskState::Failed));
        assert_eq!(t.detail.as_deref(), Some("it crashed again"));
        assert!(t.id > 0 && t.ended_at.is_some());
    }
}
