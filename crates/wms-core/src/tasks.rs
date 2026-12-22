// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Work that takes a while: what's running, how far it is, and what happened lately.

use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};

use tokio::sync::watch;
use wms_db::rusqlite::{OptionalExtension, Row, params};

use crate::{Core, Error, Role, Viewer, events::Change, now, settings::get};

/// The most tasks one look answers.
const PAGE: u32 = 200;

/// With the history off, a finished task is kept this long, for whoever waits for its end.
const LINGER: i64 = 60 * 60;

/// How often a task's progress is told.
const NEWS: Duration = Duration::from_millis(500);

/// How a task is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    /// Going on now.
    Running,
    /// Held until someone lets it go on. The database says `running`: a pause doesn't outlive the server.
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
    const ALL: [TaskState; 5] =
        [TaskState::Running, TaskState::Done, TaskState::Failed, TaskState::Cancelled, TaskState::Interrupted];

    fn word(self) -> &'static str {
        match self {
            TaskState::Running | TaskState::Paused => "running",
            TaskState::Done => "done",
            TaskState::Failed => "failed",
            TaskState::Cancelled => "cancelled",
            TaskState::Interrupted => "interrupted",
        }
    }
}

/// What an administrator can do with a task as it is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskAction {
    /// Ask it to stop.
    Cancel,
    /// Hold it.
    Pause,
    /// Let it go on.
    Resume,
    /// Do it again.
    Retry,
}

/// Which tasks to look for, the newest first.
#[derive(Debug, Clone, Default)]
pub struct FindTasks {
    /// At most this many; every one that's kept, up to a page, when it isn't said.
    pub limit: Option<u32>,
    /// Only those older than this one.
    pub before: Option<i64>,
    /// Only this kind.
    pub kind: Option<String>,
    /// Only those that ended this way, or are running.
    pub state: Option<TaskState>,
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
    /// What can be done with it.
    pub actions: Vec<TaskAction>,
}

impl Task {
    /// The task as this person may see it. Only administrators read what it says, which can name files, and act on it.
    pub fn seen_by(self, viewer: &Viewer) -> Task {
        if viewer.is_admin() { self } else { Task { detail: None, actions: Vec::new(), ..self } }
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

/// Starts a task of a kind again.
type Again = Arc<dyn Fn(Core, String) -> Pin<Box<dyn Future<Output = Result<Task, Error>> + Send>> + Send + Sync>;

/// How each kind of task is started again, by the kind or the start of it.
#[derive(Default)]
struct Retries(Mutex<Vec<(String, Again)>>);

impl std::fmt::Debug for Retries {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Retries")
    }
}

impl Retries {
    fn find(&self, kind: &str) -> Option<Again> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let fits = |k: &str| k == kind || (k.ends_with('.') && kind.starts_with(k));
        all.iter().find(|(k, _)| fits(k)).map(|(_, again)| again.clone())
    }
}

#[derive(Debug, Default)]
pub(crate) struct Tasks {
    running: Mutex<HashMap<Arc<str>, Running>>,
    retries: Retries,
    /// Who sees the tasks: 0 administrators, 1 adults too, 2 everyone. The settings keep it up to date.
    viewers: AtomicU8,
}

/// Who sees the tasks, as the settings say. With the history off it's only administrators.
pub(crate) fn viewers(c: &wms_db::rusqlite::Connection) -> Result<u8, Error> {
    if get(c, "activityEnabled")?.as_deref() == Some("0") {
        return Ok(0);
    }
    Ok(match get(c, "activityViewers")?.as_deref() {
        Some("adults") => 1,
        Some("everyone") => 2,
        _ => 0,
    })
}

/// `task` is `None` while its record is being made.
#[derive(Debug)]
struct Running {
    task: Option<Task>,
    told: Instant,
    stop: watch::Sender<bool>,
    pause: watch::Sender<bool>,
    /// The work said it can be held.
    pausable: bool,
}

impl Running {
    fn actions(&self) -> Vec<TaskAction> {
        match self.task.as_ref().map(|t| t.state) {
            Some(TaskState::Paused) => vec![TaskAction::Resume, TaskAction::Cancel],
            Some(_) if self.pausable => vec![TaskAction::Pause, TaskAction::Cancel],
            Some(_) => vec![TaskAction::Cancel],
            None => Vec::new(),
        }
    }

    /// The task as it is, with what can be done with it.
    fn shown(&self) -> Option<Task> {
        self.task.clone().map(|task| Task { actions: self.actions(), ..task })
    }
}

impl Tasks {
    fn with<T>(&self, work: impl FnOnce(&mut HashMap<Arc<str>, Running>) -> T) -> T {
        work(&mut self.running.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub(crate) fn seen_by(who: u8) -> Tasks {
        Tasks { viewers: who.into(), ..Tasks::default() }
    }

    pub(crate) fn set_viewers(&self, who: u8) {
        self.viewers.store(who, Ordering::Relaxed);
    }

    /// Whether this person may see what the server is doing.
    pub(crate) fn visible_to(&self, viewer: &Viewer) -> bool {
        match viewer.account.role {
            Role::Admin => true,
            Role::Adult => self.viewers.load(Ordering::Relaxed) >= 1,
            Role::Kids | Role::Guest => self.viewers.load(Ordering::Relaxed) >= 2,
        }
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
    pause: watch::Receiver<bool>,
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
            if due { running.shown() } else { None }
        });
        if let Some(task) = news {
            self.core.tell(Change::Task(task));
        }
    }

    /// Ends the task here if it was asked to stop. Call it wherever stopping is safe.
    pub fn check(&self) -> Result<(), Unfinished> {
        if *self.stop.borrow() { Err(Unfinished::Cancelled) } else { Ok(()) }
    }

    /// As [`Progress::check`], and waits here while the task is held. Work that calls it can be paused; until it has,
    /// nobody is offered that.
    pub async fn pause_point(&self) -> Result<(), Unfinished> {
        self.check()?;
        let news = self.core.inner.tasks.with(|running| {
            let running = running.get_mut(&*self.kind).filter(|r| !r.pausable)?;
            running.pausable = true;
            running.shown()
        });
        if let Some(task) = news {
            self.core.tell(Change::Task(task));
        }
        let (mut stop, mut pause) = (self.stop.clone(), self.pause.clone());
        loop {
            if *stop.borrow_and_update() {
                return Err(Unfinished::Cancelled);
            }
            if !*pause.borrow_and_update() {
                return Ok(());
            }
            let still_there = tokio::select! {
                changed = stop.changed() => changed,
                changed = pause.changed() => changed,
            };
            if still_there.is_err() {
                return Err(Unfinished::Cancelled);
            }
        }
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
        actions: Vec::new(),
    })
}

const COLUMNS: &str = "id, kind, title, state, detail, started_at, ended_at";

/// The kind of the daily clearing out.
const HOUSEKEEPING: &str = "housekeeping";

/// Lets go of finished tasks beyond how many, and how many days, the settings keep.
fn trim(tx: &wms_db::rusqlite::Transaction<'_>) -> Result<(), Error> {
    if get(tx, "activityEnabled")?.as_deref() == Some("0") {
        tx.execute("DELETE FROM tasks WHERE state <> 'running' AND ended_at < ?1", [now() - LINGER])?;
        return Ok(());
    }
    let number = |key: &str, usual: i64| Ok::<_, Error>(get(tx, key)?.and_then(|v| v.parse().ok()).unwrap_or(usual));
    let (count, days) = (number("activityKeepCount", 500)?, number("activityKeepDays", 30)?);
    let sql = "DELETE FROM tasks WHERE state <> 'running' AND (ended_at < ?1 OR id NOT IN
               (SELECT id FROM tasks WHERE state <> 'running' ORDER BY id DESC LIMIT ?2))";
    tx.execute(sql, [now() - days * 24 * 60 * 60, count])?;
    Ok(())
}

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
        let (kind, (stop, stopped), (pause, paused)) = (kind.into(), watch::channel(false), watch::channel(false));
        self.inner.tasks.with(|running| {
            if running.contains_key(&kind) {
                return Err(Error::Conflict("That's running already."));
            }
            let new = Running { task: None, told: Instant::now(), stop, pause, pausable: false };
            running.insert(kind.clone(), new);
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
        let work = work(Progress { core: self.clone(), kind: kind.clone(), stop: stopped, pause: paused });
        let started = tokio::spawn(async move {
            let task = match core.inner.db.write(insert).await {
                Ok(task) => task,
                Err(error) => {
                    core.inner.tasks.with(|running| running.remove(&kind));
                    return Err(error);
                }
            };
            let task = core.inner.tasks.with(|running| {
                let running = running.get_mut(&kind)?;
                running.task = Some(task.clone());
                running.shown()
            });
            // It is there until `end_task`, which this starts below.
            let task = task.ok_or(Error::NotFound)?;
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
            trim(tx)?;
            Ok::<_, Error>(tx.query_row(&format!("SELECT {COLUMNS} FROM tasks WHERE id = ?1"), [id], read)?)
        });
        let ended = write.await;
        match ended {
            Ok(mut task) => {
                tracing::info!(task = id, kind = &*kind, state = state.word(), "a task ended");
                self.as_it_is(&mut task);
                self.tell(Change::Task(task));
            }
            Err(error) => tracing::error!(%error, task = id, kind = &*kind, "a task's end couldn't be kept"),
        }
    }

    /// Whether this person may see what the server is doing: administrators, and whoever the settings say.
    pub fn may_see_tasks(&self, viewer: &Viewer) -> bool {
        self.inner.tasks.visible_to(viewer)
    }

    /// Says how tasks of `kind` are started again; a kind that ends with a dot stands for every one that starts so.
    /// Only what needs nothing from a person, such as a password, can be.
    pub fn on_retry<F, W>(&self, kind: &str, again: F)
    where
        F: Fn(Core, String) -> W + Send + Sync + 'static,
        W: Future<Output = Result<Task, Error>> + Send + 'static,
    {
        let again: Again = Arc::new(move |core, kind| Box::pin(again(core, kind)));
        self.inner.tasks.retries.0.lock().unwrap_or_else(PoisonError::into_inner).push((kind.to_owned(), again));
    }

    /// What's running, and what was lately, the newest first.
    pub async fn tasks(&self, find: FindTasks) -> Result<Vec<Task>, Error> {
        let read = self.inner.db.read(move |c| {
            let sql = format!(
                "SELECT {COLUMNS} FROM tasks WHERE (?1 IS NULL OR id < ?1) AND (?2 IS NULL OR kind = ?2)
                 AND (?3 IS NULL OR state = ?3) ORDER BY id DESC LIMIT ?4"
            );
            let mut query = c.prepare_cached(&sql)?;
            let limit = find.limit.unwrap_or(PAGE).min(PAGE);
            let rows =
                query.query_map(params![find.before, find.kind, find.state.map(TaskState::word), limit], read)?;
            Ok::<Vec<Task>, Error>(rows.collect::<Result<_, _>>()?)
        });
        let mut tasks = read.await?;
        tasks.iter_mut().for_each(|task| self.as_it_is(task));
        Ok(tasks)
    }

    /// One task.
    pub async fn task(&self, id: i64) -> Result<Task, Error> {
        let read = self.inner.db.read(move |c| {
            let sql = format!("SELECT {COLUMNS} FROM tasks WHERE id = ?1");
            c.query_row(&sql, [id], read).optional()?.ok_or(Error::NotFound)
        });
        let mut task = read.await?;
        self.as_it_is(&mut task);
        Ok(task)
    }

    /// Adds how far a running task is, which isn't kept in the database, and what can be done with any task.
    fn as_it_is(&self, task: &mut Task) {
        let again = task.kind == HOUSEKEEPING || self.inner.tasks.retries.find(&task.kind).is_some();
        self.inner.tasks.with(|running| {
            if task.state == TaskState::Running {
                let now = running.values().find(|r| r.task.as_ref().is_some_and(|t| t.id == task.id));
                if let Some(now) = now.and_then(Running::shown) {
                    *task = now;
                }
            } else if again && task.state != TaskState::Done && !running.contains_key(&*task.kind) {
                task.actions = vec![TaskAction::Retry];
            }
        });
    }

    /// Holds a running task at its next safe place, or lets it go on.
    pub async fn hold_task(&self, id: i64, hold: bool) -> Result<(), Error> {
        self.task(id).await?;
        let held = self.inner.tasks.with(|running| {
            let running = running.values_mut().find(|r| r.task.as_ref().is_some_and(|t| t.id == id));
            let Some(running) = running else { return Err(Error::Conflict("It isn't running any more.")) };
            if !running.pausable {
                return Err(Error::Conflict("This can't be paused."));
            }
            running.pause.send_replace(hold);
            if let Some(task) = running.task.as_mut() {
                task.state = if hold { TaskState::Paused } else { TaskState::Running };
            }
            Ok(running.shown())
        })?;
        if let Some(task) = held {
            self.tell(Change::Task(task));
        }
        Ok(())
    }

    /// Does a task again that failed, was stopped or was interrupted.
    pub async fn retry_task(&self, id: i64) -> Result<Task, Error> {
        let task = self.task(id).await?;
        if !task.actions.contains(&TaskAction::Retry) {
            return Err(Error::Conflict("This can't be done again from here."));
        }
        if task.kind == HOUSEKEEPING {
            return self.start_job(Job::Housekeeping).await;
        }
        let again = self.inner.tasks.retries.find(&task.kind).ok_or(Error::NotFound)?;
        again(self.clone(), task.kind).await
    }

    /// Forgets one finished task.
    pub async fn forget_task(&self, id: i64) -> Result<(), Error> {
        let gone = self.inner.db.write(move |tx| {
            let word: Option<String> =
                tx.query_row("SELECT state FROM tasks WHERE id = ?1", [id], |r| r.get(0)).optional()?;
            match word.as_deref() {
                None => Err(Error::NotFound),
                Some("running") => Err(Error::Conflict("It's still running.")),
                Some(_) => Ok(tx.execute("DELETE FROM tasks WHERE id = ?1", [id])?),
            }
        });
        gone.await.map(|_| ())
    }

    /// Forgets every finished task. What is running stays.
    pub async fn forget_tasks(&self) -> Result<(), Error> {
        let write =
            self.inner.db.write(|tx| Ok::<_, Error>(tx.execute("DELETE FROM tasks WHERE state <> 'running'", [])?));
        write.await.map(|_| ())
    }

    /// Asks a task to stop at its next safe place.
    pub async fn cancel_task(&self, id: i64) -> Result<(), Error> {
        self.task(id).await?;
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
                self.start_task(HOUSEKEEPING, "Clearing out what's no longer needed", |progress| async move {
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
            actions: vec![TaskAction::Cancel],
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
        assert_eq!(core.tasks(FindTasks::default()).await.expect("tasks")[0].state, TaskState::Interrupted);
    }

    #[tokio::test]
    async fn a_task_that_can_wait_is_held_and_goes_on() {
        let (_folder, core) = core().await;
        let steps = Arc::new(AtomicU8::new(0));
        let count = steps.clone();
        let work = |progress: Progress| async move {
            for _ in 0..100 {
                progress.pause_point().await?;
                count.fetch_add(1, Ordering::Relaxed);
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            Ok("Did it all.".into())
        };
        let id = core.start_task("test", "Test", work).await.expect("started").id;
        while !core.task(id).await.expect("task").actions.contains(&TaskAction::Pause) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        core.hold_task(id, true).await.expect("held");
        let held = core.task(id).await.expect("task");
        assert_eq!((held.state, held.actions), (TaskState::Paused, vec![TaskAction::Resume, TaskAction::Cancel]));
        tokio::time::sleep(Duration::from_millis(30)).await;
        let at = steps.load(Ordering::Relaxed);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(steps.load(Ordering::Relaxed), at, "nothing is done while it's held");
        core.hold_task(id, false).await.expect("let go");
        assert_eq!(ended(&core, id).await.detail.as_deref(), Some("Did it all."));
        assert!(matches!(core.hold_task(id, true).await, Err(Error::Conflict(_))));
    }

    #[tokio::test]
    async fn a_failed_task_is_done_again_where_its_kind_says_how() {
        let (_folder, core) = core().await;
        let fail = |_: Progress| async { Err(Unfinished::Failed("No.".into())) };
        let id = core.start_task("scan.4", "Scan", fail).await.expect("started").id;
        assert!(ended(&core, id).await.actions.is_empty());
        assert!(matches!(core.retry_task(id).await, Err(Error::Conflict(_))));
        core.on_retry("scan.", |core, kind| async move {
            core.start_task(kind, "Scan", |_| async { Ok("Yes.".into()) }).await
        });
        assert_eq!(core.task(id).await.expect("task").actions, [TaskAction::Retry]);
        let again = core.retry_task(id).await.expect("again");
        assert_eq!((again.kind.as_str(), ended(&core, again.id).await.state), ("scan.4", TaskState::Done));
    }

    #[tokio::test]
    async fn the_history_is_found_trimmed_and_forgotten() {
        let (_folder, core) = core().await;
        let write = core.inner.db.write(|tx| {
            for n in 0..30 {
                let sql =
                    "INSERT INTO tasks (kind, title, state, started_at, ended_at) VALUES (?1, 'Old', 'done', ?2, ?2)";
                // Every third is two days old.
                tx.execute(
                    sql,
                    params![if n % 2 == 0 { "even" } else { "odd" }, now() - if n % 3 == 0 { 172_800 } else { 0 }],
                )?;
            }
            tx.execute(
                "INSERT INTO settings (key, value) VALUES ('activityKeepCount', '10'), ('activityKeepDays', '1')",
                [],
            )?;
            Ok::<_, Error>(())
        });
        write.await.expect("rows");
        let even = FindTasks { kind: Some("even".into()), limit: Some(4), ..FindTasks::default() };
        let page = core.tasks(even.clone()).await.expect("tasks");
        assert!(page.len() == 4 && page.iter().all(|t| t.kind == "even"));
        let next = core.tasks(FindTasks { before: Some(page[3].id), ..even }).await.expect("tasks");
        assert!(next[0].id < page[3].id);
        let id = core.start_job(Job::Housekeeping).await.expect("started").id;
        ended(&core, id).await;
        let kept = core.tasks(FindTasks::default()).await.expect("tasks");
        assert_eq!(kept.len(), 7, "of the ten newest, three were too old");
        core.forget_task(id).await.expect("forgotten");
        assert!(matches!(core.forget_task(id).await, Err(Error::NotFound)));
        core.forget_tasks().await.expect("forgotten");
        assert!(core.tasks(FindTasks::default()).await.expect("tasks").is_empty());
    }
}
