// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tasks, and running them now.

use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::TasksApi};
use wms_core as core;

use super::*;
use crate::{App, Caller};

impl App {
    /// Refuses whoever the settings don't let see what the server is doing.
    fn sees_tasks<'a>(&self, caller: &'a Caller) -> Result<&'a core::Viewer, Problem> {
        let viewer = caller.viewer()?;
        match self.core.may_see_tasks(viewer) {
            true => Ok(viewer),
            false => Err(problem(core::Error::NotAllowed("Only some people may see what this server is doing."))),
        }
    }
}

impl TasksApi for App {
    async fn list_tasks(&self, caller: Caller, query: ListTasksQuery) -> Outcome<TaskList> {
        let viewer = self.sees_tasks(&caller)?;
        let find = core::FindTasks {
            limit: query.limit.and_then(|n| n.try_into().ok()),
            before: query.before.as_deref().map(number).transpose()?,
            kind: query.kind,
            state: query.state.and_then(|s| match s {
                TaskState::Running => Some(core::TaskState::Running),
                TaskState::Paused => Some(core::TaskState::Paused),
                TaskState::Done => Some(core::TaskState::Done),
                TaskState::Failed => Some(core::TaskState::Failed),
                TaskState::Cancelled => Some(core::TaskState::Cancelled),
                TaskState::Interrupted => Some(core::TaskState::Interrupted),
                // The contract's checks have refused it already.
                TaskState::Unknown => None,
            }),
        };
        let tasks = self.core.tasks(find).await.map_err(problem)?;
        Ok(TaskList { tasks: tasks.into_iter().map(|t| task(t.seen_by(viewer))).collect() }.into())
    }

    async fn clear_task_history(&self, _: Caller) -> Outcome<()> {
        self.core.forget_tasks().await.map_err(problem)?;
        Ok(().into())
    }

    async fn forget_task(&self, _: Caller, task_id: String) -> Outcome<()> {
        self.core.forget_task(number(&task_id)?).await.map_err(problem)?;
        Ok(().into())
    }

    async fn pause_task(&self, _: Caller, task_id: String) -> Outcome<()> {
        self.core.hold_task(number(&task_id)?, true).await.map_err(problem)?;
        Ok(().into())
    }

    async fn resume_task(&self, _: Caller, task_id: String) -> Outcome<()> {
        self.core.hold_task(number(&task_id)?, false).await.map_err(problem)?;
        Ok(().into())
    }

    async fn retry_task(&self, _: Caller, task_id: String) -> Outcome<Task> {
        Ok(task(self.core.retry_task(number(&task_id)?).await.map_err(problem)?).into())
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
        let viewer = self.sees_tasks(&caller)?;
        Ok(task(self.core.task(number(&task_id)?).await.map_err(problem)?.seen_by(viewer)).into())
    }

    async fn cancel_task(&self, _: Caller, task_id: String) -> Outcome<()> {
        self.core.cancel_task(number(&task_id)?).await.map_err(problem)?;
        Ok(().into())
    }
}
