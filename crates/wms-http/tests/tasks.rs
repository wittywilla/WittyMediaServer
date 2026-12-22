// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server is doing and did, through the typed client: who may look, and what an administrator can do with it.

#![allow(clippy::unwrap_used)]

mod support;

use std::time::Duration;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};
use wms_core::Unfinished;

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

async fn until(client: &Client<Wire>, id: &str, good: impl Fn(&Task) -> bool) -> Task {
    for _ in 0..500 {
        let task = client.get_task(id).await.unwrap();
        if good(&task) {
            return task;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the task never got there");
}

#[tokio::test]
async fn a_task_is_paused_resumed_done_again_and_forgotten() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let work = |progress: wms_core::Progress| async move {
        loop {
            progress.pause_point().await?;
            progress.report(Some(10), "Reading /films/one.mkv");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let id = server.core.start_task("example.1", "Example", work).await.unwrap().id.to_string();
    let can = |t: &Task, a: TaskAction| t.actions.iter().flatten().any(|x| *x == a);
    until(&owner, &id, |t| can(t, TaskAction::Pause)).await;
    owner.pause_task(&id).await.unwrap();
    assert_eq!(owner.get_task(&id).await.unwrap().state, TaskState::Paused);
    owner.resume_task(&id).await.unwrap();
    assert_eq!(owner.get_task(&id).await.unwrap().state, TaskState::Running);
    assert_eq!(code(owner.forget_task(&id).await), "conflict");
    owner.cancel_task(&id).await.unwrap();
    let ended = until(&owner, &id, |t| t.state == TaskState::Cancelled).await;
    assert!(ended.actions.is_none());
    assert_eq!(code(owner.retry_task(&id).await), "conflict");

    server.core.on_retry("example.", |core, kind| async move {
        core.start_task(kind, "Example", |_| async { Err(Unfinished::Failed("No.".into())) }).await
    });
    let again = owner.retry_task(&id).await.unwrap();
    until(&owner, &again.id, |t| t.state == TaskState::Failed).await;
    let failed = ListTasksQuery { state: Some(TaskState::Failed), ..Default::default() };
    assert_eq!(owner.list_tasks(&failed).await.unwrap().tasks.len(), 1);
    let older = ListTasksQuery { before: Some(again.id.clone()), limit: Some(5), ..Default::default() };
    assert_eq!(owner.list_tasks(&older).await.unwrap().tasks[0].id, id);

    owner.forget_task(&id).await.unwrap();
    assert_eq!(code(owner.get_task(&id).await), "not_found");
    owner.clear_task_history().await.unwrap();
    assert!(owner.list_tasks(&ListTasksQuery::default()).await.unwrap().tasks.is_empty());
}

#[tokio::test]
async fn others_see_the_tasks_when_the_settings_say_so_and_never_the_details() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let password = || Some(PASSWORD.into_secret());
    for (name, role) in [("adult", Role::Adult), ("guest", Role::Guest)] {
        let new = NewAccount { name: name.into(), password: password(), role, picture: None };
        owner.create_account(&new).await.unwrap();
    }
    let (adult, guest) = (server.sign_in("adult").await, server.sign_in("guest").await);
    let task = server.core.start_task("example", "Example", |_| async { Ok("Read /films/one.mkv".into()) }).await;
    let id = task.unwrap().id.to_string();
    until(&owner, &id, |t| t.state == TaskState::Done).await;

    let set = |key: &str, value: serde_json::Value| {
        let values = [(key.to_owned(), value)].into_iter().collect();
        SettingsChange { values: Some(values), ..Default::default() }
    };
    let all = ListTasksQuery::default();
    assert_eq!(code(adult.list_tasks(&all).await), "not_allowed");
    owner.change_settings(&set("activityViewers", "adults".into())).await.unwrap();
    let seen = adult.list_tasks(&all).await.unwrap().tasks;
    assert!(seen[0].title == "Example" && seen[0].detail.is_none() && seen[0].actions.is_none(), "{seen:?}");
    assert_eq!(code(guest.get_task(&id).await), "not_allowed");
    owner.change_settings(&set("activityViewers", "everyone".into())).await.unwrap();
    assert!(guest.get_task(&id).await.unwrap().detail.is_none());
    assert_eq!(code(adult.clear_task_history().await), "admin_only");
    // Off: only administrators see what is running.
    owner.change_settings(&set("activityEnabled", false.into())).await.unwrap();
    assert_eq!(code(guest.list_tasks(&all).await), "not_allowed");
    assert!(owner.list_tasks(&all).await.unwrap().tasks[0].detail.is_some());
}
