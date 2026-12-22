// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tasks, and running them now.

use jiff::{Timestamp, tz::TimeZone};
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::TasksApi};
use wms_core as core;

use super::*;
use crate::{App, Caller, module_jobs};

/// What was asked for the first time.
fn again<T: serde::de::DeserializeOwned>(asked: &str) -> Result<T, Problem> {
    serde_json::from_str(asked).map_err(|e| Problem::internal(&e))
}

/// What a scan was asked for.
#[derive(serde::Deserialize)]
struct ScanAgain {
    library: i64,
    mode: String,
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

    async fn list_module_jobs(&self, _: Caller) -> Outcome<ModuleJobList> {
        // Without a module host there are no modules, and so no jobs.
        let declared = self.modules.as_ref().map(wms_modules::Modules::jobs).unwrap_or_default();
        let (now, zone) = (Timestamp::now(), TimeZone::system());
        let mut jobs = Vec::with_capacity(declared.len());
        for job in declared {
            let last = module_jobs::last(&self.core, &job).await.map_err(problem)?;
            jobs.push(ModuleJob {
                running: self.core.is_running(&module_jobs::kind(&job)),
                last_at: last.map(|at| at.to_string()),
                // One that waits for its turn is as good as now.
                next_at: job.due(last, &zone).map(|at| at.max(now).to_string()),
                module_id: job.module,
                module: job.module_name,
                id: job.id,
                title: job.label,
                by_hand: job.by_hand,
            });
        }
        Ok(ModuleJobList { jobs }.into())
    }

    async fn start_module_job(&self, _: Caller, module_id: String, job_id: String) -> Outcome<Task> {
        let modules = self.running_modules()?;
        let job = modules.jobs().into_iter().find(|j| j.module == module_id && j.id == job_id);
        let job = job.ok_or_else(Problem::not_found)?;
        if !job.by_hand {
            return Err(problem(core::Error::Conflict(
                "Its module runs that by itself, and doesn't let anyone start it.",
            )));
        }
        let started = module_jobs::start(&self.core, modules, &job, wms_modules::JobRunWhy::Hand, ()).await;
        Ok(task(started.map_err(problem)?).into())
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
            "metadata" => {
                self.meta_export(by, again(&asked)?).await?;
                "metadata"
            }
            "intros" => {
                let (show, body): (String, IntroRequest) = again(&asked)?;
                self.listen_to_show(caller.viewer()?, &show, body).await?;
                "intros"
            }
            "scan" => {
                let asked: ScanAgain = again(&asked)?;
                let mode = wms_library::ScanMode::from_word(&asked.mode).unwrap_or(wms_library::ScanMode::Changes);
                self.scan()?.scanner.start(asked.library, mode).await.map_err(super::library_problem)?;
                // The scan shows itself among the tasks a moment after it began.
                for _ in 0..100 {
                    if self.core.latest_task("scan").await.is_ok_and(|latest| latest.id > id) {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
                "scan"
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
