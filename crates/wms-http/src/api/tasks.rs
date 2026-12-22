// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tasks, and running them now.

use jiff::{Timestamp, tz::TimeZone};
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::TasksApi};
use wms_core as core;

use super::*;
use crate::{App, Caller, module_jobs};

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

    async fn cancel_task(&self, _: Caller, task_id: String) -> Outcome<()> {
        self.core.cancel_task(number(&task_id)?).await.map_err(problem)?;
        Ok(().into())
    }
}
