// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tasks, and running them now.

use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::TasksApi};
use wms_core as core;

use super::*;
use crate::{App, Caller};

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

    async fn cancel_task(&self, caller: Caller, task_id: String) -> Outcome<()> {
        self.core.cancel_task(caller.viewer()?, number(&task_id)?).await.map_err(problem)?;
        Ok(().into())
    }

    async fn retry_task(&self, caller: Caller, task_id: String) -> Outcome<Task> {
        let viewer = caller.viewer()?;
        let started = match self.core.task_retry(viewer, number(&task_id)?).await.map_err(problem)? {
            core::Retry::Scan { library, full } => self.scan_again(viewer, library, full).await?,
            core::Retry::Conversion { run } => self.convert_again(viewer, run).await?,
        };
        Ok(task(self.core.task(viewer, started).await.map_err(problem)?).into())
    }
}
