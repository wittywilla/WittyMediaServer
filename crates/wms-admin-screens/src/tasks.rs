// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server is doing by itself, what it did lately, and the jobs that can be started by hand.

use serde_json::json;
use witty_client_api::types::{ModuleJob, ModuleJobList, Settings, Task, TaskHistory, TaskList, TaskState};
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
const ICON: &str = "history";
const HISTORY: &str = "admin/tasks/history";
const MISSING: &str = "This server doesn't say what it's doing.";
/// How many finished ones the first page shows. The others are in the history.
const RECENT: usize = 20;

/// The page.
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask) -> Page {
    let jobs = list("jobs", "Regular jobs", "server.tasksJobs", json!({}), "");
    let settings = match get::<Settings>(backend, &ask.viewer, Read::Settings).await {
        Ok(settings) => settings,
        Err(fault) => return fault_page(ID, TITLE, ICON, &fault, MISSING),
    };
    if settings.values.get("activityEnabled").and_then(serde_json::Value::as_bool) == Some(false) {
        let off = "Turn it on in the settings under Activity to see what the server is doing and has done.";
        return document(ID, TITLE, ICON, vec![notice("off", "info", "The history is off", off), jobs]);
    }
    if let Err(fault) = backend.read(&ask.viewer, Read::Tasks).await {
        return fault_page(ID, TITLE, ICON, &fault, MISSING);
    }
    let sections = vec![
        list("now", "Now", "server.tasksNow", json!({}), "Nothing is running."),
        list("recent", "Recent tasks", "server.tasksRecent", json!({}), "Nothing has run yet."),
        links("more", "", vec![go("history", "The whole history", "Everything that's still kept", HISTORY, ICON)]),
        jobs,
    ];
    document(ID, TITLE, ICON, sections)
}

/// Everything that's kept, a page at a time: what finished before the task `before`.
pub(crate) async fn history(backend: &dyn Backend, ask: &Ask, before: Option<&str>) -> Page {
    const NAME: &str = "Task history";
    let read = Read::TaskHistory(before.map(str::to_owned));
    let past = match get::<TaskHistory>(backend, &ask.viewer, read).await {
        Ok(past) => past,
        Err(fault) => return fault_page(ID, NAME, ICON, &fault, MISSING),
    };
    let source = before.map_or_else(|| json!({}), |id| json!({"before": id}));
    let mut sections = vec![list("past", "", "server.tasksHistory", source, "Nothing has run yet.")];
    if let Some(last) = past.tasks.last().filter(|_| past.more) {
        let older = format!("{HISTORY}/{}", last.id);
        sections.push(links("more", "", vec![go("older", "Older tasks", "", &older, ICON)]));
    }
    if !past.tasks.is_empty() {
        let ask_first = "Forget every finished task? What is still going on stays.";
        sections.push(button("clear", "Clear the history", "admin.tasks.clear", json!({}), ask_first, "danger"));
    }
    document("admin-task-history", NAME, ICON, sections)
}

/// What the server is doing and did, for someone the settings let see it. There is nothing to press.
pub(crate) async fn activity(backend: &dyn Backend, ask: &Ask) -> Page {
    if let Err(fault) = backend.read(&ask.viewer, Read::Tasks).await {
        return fault_page("you-activity", "Activity", ICON, &fault, MISSING);
    }
    let sections = vec![
        list("now", "Now", "server.youTasksNow", json!({}), "Nothing is running."),
        list("past", "Before", "server.youTasksPast", json!({}), "Nothing has run yet."),
    ];
    document("you-activity", "Activity", ICON, sections)
}

/// The rows of that page's lists.
pub(crate) async fn seen(backend: &dyn Backend, ask: &Ask, kind: &str) -> Result<Listing, Fault> {
    let tasks = get::<TaskList>(backend, &ask.viewer, Read::Tasks).await?.tasks;
    let running = tasks.iter().any(going);
    let only = |it: Item| Item { actions: Vec::new(), ..it };
    let items = if kind == "server.youTasksNow" {
        tasks.iter().filter(|t| going(t)).map(|t| only(now(t))).collect()
    } else {
        tasks.iter().filter(|t| !going(t)).map(|t| only(ended(t, false))).collect()
    };
    Ok(Listing { items, refresh_sec: if running { 2 } else { 30 } })
}

/// Whether a task still has something to do.
fn going(task: &Task) -> bool {
    matches!(task.state, TaskState::Running | TaskState::Paused)
}

/// The rows of one of the pages' lists.
pub(crate) async fn items(
    backend: &dyn Backend,
    ask: &Ask,
    kind: &str,
    source: &serde_json::Map<String, serde_json::Value>,
) -> Result<Listing, Fault> {
    if kind == "server.tasksHistory" {
        let before = source.get("before").and_then(serde_json::Value::as_str).map(str::to_owned);
        let past: TaskHistory = get(backend, &ask.viewer, Read::TaskHistory(before)).await?;
        return Ok(past.tasks.iter().map(|task| ended(task, true)).collect::<Vec<_>>().into());
    }
    let tasks = match get::<TaskList>(backend, &ask.viewer, Read::Tasks).await {
        Ok(list) => list.tasks,
        // The regular jobs are there without a history too.
        Err(_) if kind == "server.tasksJobs" => Vec::new(),
        Err(fault) => return Err(fault),
    };
    let running = tasks.iter().any(|t| t.state == TaskState::Running);
    let items = match kind {
        "server.tasksNow" => tasks.iter().filter(|t| going(t)).map(now).collect(),
        "server.tasksRecent" => tasks.iter().filter(|t| !going(t)).take(RECENT).map(|t| ended(t, false)).collect(),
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
    let paused = task.state == TaskState::Paused;
    it.trailing = if paused { "Paused".into() } else { task.percent.map(|p| format!("{p}%")).unwrap_or_default() };
    let act = |op: &str| command(op, json!({"id": task.id}), "");
    let mut actions = Vec::new();
    if paused {
        actions.push(("resume", "Resume", act("admin.tasks.resume")));
    } else if task.can_pause {
        actions.push(("pause", "Pause", act("admin.tasks.pause")));
    }
    actions.push(("cancel", "Cancel", act("admin.tasks.cancel")));
    with_actions(it, actions)
}

/// A finished one, with a way to do it again where there is one. `forget` adds taking it out of the history.
fn ended(task: &Task, forget: bool) -> Item {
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
    let act = |op: &str| command(op, json!({"id": task.id}), "");
    let mut actions = Vec::new();
    if task.can_retry {
        actions.push(("retry", "Try again", act("admin.tasks.retry")));
    }
    if forget {
        actions.push(("forget", "Forget", act("admin.tasks.forget")));
    }
    with_actions(it, actions)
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
