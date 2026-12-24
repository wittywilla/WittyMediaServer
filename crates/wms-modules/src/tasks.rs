// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module's own long jobs on the server's Tasks page (`createTask`, `patchTask`), with a cancel button that the
//! module hears of as `task.cancelled`. A task that is open when its process stops has failed.

use std::{
    collections::HashMap,
    sync::{Arc, MutexGuard, PoisonError, mpsc::Sender},
};

use serde_json::json;
use witty_api::{
    Problem,
    host::{ActivityPut, TaskMade, TaskNew, TaskPatch, TaskPatchState},
};

use crate::{
    Inner,
    diagnose::{Diagnosed, said},
    host::Call,
    server_calls::Cancel,
};

/// The most tasks a module has open at once.
pub const MOST_TASKS: usize = 16;

/// A task that is going on.
#[derive(Debug, Clone)]
pub(crate) struct Open {
    module: String,
    process: String,
    title: String,
    detail: Option<String>,
    progress: Option<f64>,
    cancellable: bool,
    /// Who hears what the module says of it, for one that isn't on the Tasks page (see `diagnose`).
    watch: Option<Sender<Diagnosed>>,
}

/// The open tasks, by their id.
pub(crate) type OpenTasks = HashMap<String, Open>;

impl Open {
    /// A task the server made for a module to work on, heard by whoever started it.
    pub(crate) fn watched(module: &str, process: &str, title: &str, watch: Sender<Diagnosed>) -> Open {
        Open {
            module: module.to_owned(),
            process: process.to_owned(),
            title: title.to_owned(),
            detail: None,
            progress: None,
            cancellable: true,
            watch: Some(watch),
        }
    }

    fn showing(&self) -> ActivityPut {
        ActivityPut { title: self.title.clone(), progress: self.progress, detail: self.detail.clone() }
    }
}

fn short(what: &str, text: Option<&str>, most: usize) -> Result<(), Problem> {
    if text.is_some_and(|t| t.chars().count() > most) {
        return Err(Problem::mismatch(format!("{what} is at most {most} characters")));
    }
    Ok(())
}

impl Inner {
    pub(crate) fn open_tasks(&self) -> MutexGuard<'_, OpenTasks> {
        self.tasks_open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the cancel button of a task does.
    fn cancel_of(&self, module: &str, id: &str) -> Cancel {
        let (inner, module, id) = (self.me.clone(), module.to_owned(), id.to_owned());
        Arc::new(move || {
            if let Some(inner) = inner.upgrade() {
                inner.tell(&module, witty_api::host::events::TASK_CANCELLED, json!({ "id": id }));
            }
        })
    }

    /// `createTask`.
    pub(crate) async fn create_task(&self, c: &Call, b: TaskNew) -> Result<TaskMade, Problem> {
        if !(1..=80).contains(&b.title.chars().count()) {
            return Err(Problem::mismatch("title is 1 to 80 characters"));
        }
        short("detail", b.detail.as_deref(), 200)?;
        let server = self.server().await?;
        let mut all = self.open_tasks();
        if !self.process_lives(&c.module, &c.process) {
            return Err(Problem::new(503, "WM5004", "The module is off", format!("{} has stopped", c.process)));
        }
        if all.values().filter(|t| t.module == c.module && t.watch.is_none()).count() >= MOST_TASKS {
            let why = format!("the module may have at most {MOST_TASKS} tasks going on");
            return Err(Problem::new(429, "WM4033", "Too many tasks", why).fix("End one first."));
        }
        let id = witty_hostkit::secret()[..16].to_owned();
        let task = Open {
            module: c.module.clone(),
            process: c.process.clone(),
            title: b.title,
            detail: b.detail,
            progress: None,
            cancellable: b.cancellable == Some(true),
            watch: None,
        };
        let cancel = task.cancellable.then(|| self.cancel_of(&c.module, &id));
        server.task(&c.module, &id, task.showing(), cancel);
        all.insert(id.clone(), task);
        Ok(TaskMade { id })
    }

    /// `patchTask`. Another module's task, and one that ended, answer as one that isn't there.
    pub(crate) async fn patch_task(&self, c: &Call, id: &str, b: TaskPatch) -> Result<(), Problem> {
        if b.progress.is_some_and(|p| !(0.0..=1.0).contains(&p)) {
            return Err(Problem::mismatch("progress is 0 to 1"));
        }
        short("detail", b.detail.as_deref(), 200)?;
        short("result", b.result.as_deref(), 200)?;
        let server = self.server().await?;
        let mut all = self.open_tasks();
        let none = || Problem::new(404, "WM4001", "It isn't there", "there is no such task going on");
        let task = all.get_mut(id).filter(|t| t.module == c.module).ok_or_else(none)?;
        if let Some(watch) = task.watch.clone() {
            let ends = !matches!(b.state, None | Some(TaskPatchState::Running));
            // Whoever started it has gone when this can't be told, and the task goes with it.
            if watch.send(said(b)).is_err() || ends {
                all.remove(id);
            }
            return Ok(());
        }
        // Only a diagnose task takes a report.
        if b.report.is_some() {
            return Err(Problem::mismatch("report is for a diagnose task"));
        }
        task.progress = b.progress.or(task.progress);
        task.detail = b.detail.or_else(|| task.detail.take());
        match b.state {
            None | Some(TaskPatchState::Running) => {
                let cancel = task.cancellable.then(|| self.cancel_of(&c.module, id));
                server.task(&c.module, id, task.showing(), cancel);
            }
            Some(state) => {
                all.remove(id);
                server.task_ended(&c.module, id, state, b.result);
            }
        }
        Ok(())
    }

    /// Ends what a process that stopped left open, as failed.
    pub(crate) fn end_tasks(&self, module: &str, process: &str, crashed: Option<&str>) {
        let mut all = self.open_tasks();
        all.retain(|id, t| {
            let gone = t.module == module && t.process == process;
            let why = crashed.map_or_else(|| "The module stopped.".to_owned(), str::to_owned);
            if let Some(watch) = t.watch.as_ref().filter(|_| gone) {
                let _ = watch.send(Diagnosed::Failed(why));
            } else if let Some(server) = self.server.get().filter(|_| gone) {
                server.task_ended(module, id, TaskPatchState::Failed, Some(why));
            }
            !gone
        });
    }
}
