// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tasks, and running them now.

use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::TasksApi};
use wms_core as core;

use super::*;
use crate::{App, Caller};

/// What was asked for the first time.
fn again<T: serde::de::DeserializeOwned>(asked: &str) -> Result<T, Problem> {
    serde_json::from_str(asked).map_err(|e| Problem::internal(&e))
}

impl App {
    /// The task of a library's newest scan.
    async fn scan_task(&self, viewer: &core::Viewer, library: i64) -> Result<core::Task, Problem> {
        let mut tasks = self.core.tasks(viewer).await.map_err(problem)?.into_iter();
        let newest = tasks.find(|t| t.kind == "scan" && t.library.as_ref().is_some_and(|(id, _)| *id == library));
        newest.ok_or_else(Problem::not_found)
    }
}

impl TasksApi for App {
    async fn list_tasks(&self, caller: Caller) -> Outcome<TaskList> {
        let tasks = self.core.tasks(caller.viewer()?).await.map_err(problem)?;
        Ok(TaskList { tasks: tasks.into_iter().map(task).collect() }.into())
    }

    async fn start_task(&self, _: Caller, body: TaskStart) -> Outcome<Task> {
        let job = match body.job {
            Job::Housekeeping => core::Job::Housekeeping,
            // The contract's checks have refused it already.
            Job::Unknown => return Err(Problem::not_found()),
        };
        Ok(task(self.core.start_job(job).await.map_err(problem)?).into())
    }

    async fn get_task(&self, caller: Caller, task_id: String) -> Outcome<Task> {
        Ok(task(self.core.task(caller.viewer()?, number(&task_id)?).await.map_err(problem)?).into())
    }

    async fn list_task_history(&self, caller: Caller, query: ListTaskHistoryQuery) -> Outcome<TaskHistory> {
        let state = query.state.map(|s| match s {
            TaskState::Done => Ok(core::TaskState::Done),
            TaskState::Failed => Ok(core::TaskState::Failed),
            TaskState::Cancelled => Ok(core::TaskState::Cancelled),
            TaskState::Interrupted => Ok(core::TaskState::Interrupted),
            TaskState::Running | TaskState::Paused | TaskState::Unknown => {
                Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "The history has only finished tasks")
                    .field("/state"))
            }
        });
        let query = core::TaskQuery {
            before: query.before.as_deref().map(number).transpose()?,
            kind: query.kind,
            state: state.transpose()?,
            library: query.library.as_deref().map(number).transpose()?,
            limit: query.limit.and_then(|n| u32::try_from(n).ok()),
        };
        let (tasks, more) = self.core.task_history(caller.viewer()?, query).await.map_err(problem)?;
        Ok(TaskHistory { tasks: tasks.into_iter().map(task).collect(), more }.into())
    }

    async fn clear_task_history(&self, caller: Caller) -> Outcome<()> {
        self.core.clear_task_history(caller.viewer()?).await.map_err(problem)?;
        Ok(().into())
    }

    async fn forget_task(&self, _: Caller, task_id: String) -> Outcome<()> {
        self.core.forget_task(number(&task_id)?).await.map_err(problem)?;
        Ok(().into())
    }

    async fn pause_task(&self, caller: Caller, task_id: String) -> Outcome<Task> {
        let paused = self.core.pause_task(caller.viewer()?, number(&task_id)?, true).await;
        Ok(task(paused.map_err(problem)?).into())
    }

    async fn resume_task(&self, caller: Caller, task_id: String) -> Outcome<Task> {
        let resumed = self.core.pause_task(caller.viewer()?, number(&task_id)?, false).await;
        Ok(task(resumed.map_err(problem)?).into())
    }

    async fn retry_task(&self, caller: Caller, task_id: String) -> Outcome<Task> {
        let id = number(&task_id)?;
        let core::Again { kind, asked } = self.core.task_again(id).await.map_err(problem)?;
        let by = caller.viewer()?.account.id;
        tracing::info!(task = id, kind, by, "a task is done again");
        let started = match kind.as_str() {
            "housekeeping" => {
                return Ok(task(self.core.start_job(core::Job::Housekeeping).await.map_err(problem)?).into());
            }
            "canvas" => {
                let (item, body) = again(&asked)?;
                return self.canvas_make(caller, item, body).await;
            }
            "convert" => {
                self.convert_start(by, again(&asked)?).await?;
                "convert"
            }
            "scan" => {
                let (library, full): (i64, bool) = again(&asked)?;
                let mode = if full { wms_library::ScanMode::Full } else { wms_library::ScanMode::Changes };
                match self.scan()?.scanner.start(library, mode).await.map_err(super::library_problem)? {
                    wms_library::Started::Started => {}
                    wms_library::Started::AlreadyRunning => {
                        return Err(Problem::new(
                            StatusCode::CONFLICT,
                            "scanning",
                            "This library is being scanned already",
                        ));
                    }
                    wms_library::Started::ModuleOff { name, .. } => {
                        return Err(Problem::new(
                            StatusCode::CONFLICT,
                            "module_off",
                            "The module that scans it is off",
                        )
                        .detail(format!("Turn {name} on to scan this library.")));
                    }
                    wms_library::Started::NothingToScan => {
                        return Err(Problem::new(
                            StatusCode::CONFLICT,
                            "nothing_to_scan",
                            "This library has nothing to scan",
                        ));
                    }
                }
                return Ok(task(self.scan_task(caller.viewer()?, library).await?).into());
            }
            "metadata" => {
                self.meta_export(by, again(&asked)?).await?;
                "metadata"
            }
            "intros" => {
                let (show, body): (String, IntroRequest) = again(&asked)?;
                self.listen_to_show(caller.viewer()?, &show, body).await?;
                "intros"
            }
            other => return Err(Problem::internal(&format!("nothing does a {other} task again"))),
        };
        Ok(task(self.core.latest_task(started).await.map_err(problem)?).into())
    }

    async fn cancel_task(&self, caller: Caller, task_id: String) -> Outcome<()> {
        self.core.cancel_task(caller.viewer()?, number(&task_id)?).await.map_err(problem)?;
        Ok(().into())
    }
}
