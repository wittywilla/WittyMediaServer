// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server is doing by itself, what it did lately, and the jobs that can be started by hand.

use serde_json::json;
use witty_client_api::types::{ModuleJob, ModuleJobList, Task, TaskList, TaskState};
use witty_screens::{Item, Page};
use wms_screens::Ask;
use wms_words::isolate;

use crate::{
    Fault, Listing,
    backend::{Backend, Read, get},
    fault_page,
    parts::*,
};

const ID: &str = "admin-tasks";
const TITLE: &str = "Tasks";

/// The page.
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask) -> Page {
    if let Err(fault) = backend.read(&ask.viewer, Read::Tasks).await {
        return fault_page(ID, TITLE, "history", &fault, "This server doesn't say what it's doing.");
    }
    let sections = vec![
        list("now", "Now", "server.tasksNow", json!({}), "Nothing is running."),
        list("recent", "Recent tasks", "server.tasksRecent", json!({}), "Nothing has run yet."),
        list("jobs", "Regular jobs", "server.tasksJobs", json!({}), ""),
    ];
    document(ID, TITLE, "history", sections)
}

/// The rows of one of the page's lists.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, kind: &str) -> Result<Listing, Fault> {
    let tasks = get::<TaskList>(backend, &ask.viewer, Read::Tasks).await?.tasks;
    let running = tasks.iter().any(|t| t.state == TaskState::Running);
    let items = match kind {
        "server.tasksNow" => tasks.iter().filter(|t| t.state == TaskState::Running).map(now).collect(),
        "server.tasksRecent" => tasks.iter().filter(|t| t.state != TaskState::Running).map(ended).collect(),
        "server.tasksJobs" => {
            let cleaning = tasks.iter().any(|t| t.kind == "housekeeping" && t.state == TaskState::Running);
            let mut rows = vec![housekeeping(cleaning)];
            let jobs = get::<ModuleJobList>(backend, &ask.viewer, Read::ModuleJobs).await?.jobs;
            rows.extend(jobs.iter().enumerate().map(|(n, job)| module_job(n, job)));
            rows
        }
        _ => Vec::new(),
    };
    // Quick while something runs. Otherwise often enough to show what starts by itself.
    Ok(Listing { items, refresh_sec: if running { 2 } else { 30 } })
}

/// A task's name and what it says of itself. A module's are in its own words, not the server's.
fn said(task: &Task) -> (String, String) {
    let detail = task.detail.clone().unwrap_or_default();
    if task.kind.starts_with("module.") {
        (isolate(&task.title), isolate(&detail))
    } else {
        (task.title.clone(), detail)
    }
}

fn now(task: &Task) -> Item {
    let (title, detail) = said(task);
    let mut it = item(&format!("task-{}", task.id), &title, &detail);
    it.trailing = task.percent.map(|p| format!("{p}%")).unwrap_or_default();
    with_actions(it, vec![("cancel", "Cancel", command("admin.tasks.cancel", json!({"id": task.id}), ""))])
}

fn ended(task: &Task) -> Item {
    let (title, detail) = said(task);
    let at = when(task.ended_at.as_deref().unwrap_or(&task.started_at));
    let about = if detail.is_empty() { at } else { format!("{detail} · {at}") };
    let mut it = item(&format!("task-{}", task.id), &title, &about);
    it.trailing = match task.state {
        TaskState::Done => "Done",
        TaskState::Failed => "Failed",
        TaskState::Cancelled => "Cancelled",
        TaskState::Interrupted => "Interrupted",
        _ => "",
    }
    .into();
    it
}

fn housekeeping(running: bool) -> Item {
    let about = "Clears out what's no longer needed. It runs by itself every day.";
    let it = item("housekeeping", "Housekeeping", about);
    startable(it, running, "admin.tasks.housekeeping", json!({}))
}

fn module_job(n: usize, job: &ModuleJob) -> Item {
    let mut about = vec![isolate(&job.module)];
    if let Some(last) = &job.last_at {
        about.push(format!("Last ran {}", when(last)));
    }
    if let Some(next) = job.next_at.as_ref().filter(|_| !job.running) {
        about.push(format!("Runs next {}", when(next)));
    }
    let it = item(&format!("job-{n}"), &isolate(&job.title), &about.join(" · "));
    if !job.by_hand {
        return if job.running { Item { trailing: "Running".into(), ..it } } else { it };
    }
    startable(it, job.running, "admin.tasks.start", json!({"module": job.module_id, "job": job.id}))
}

/// A job with a button that starts it, unless it is running.
fn startable(it: Item, running: bool, op: &str, params: serde_json::Value) -> Item {
    if running {
        return Item { trailing: "Running".into(), ..it };
    }
    with_actions(it, vec![("start", "Start now", command(op, params, ""))])
}
