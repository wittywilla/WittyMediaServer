// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The history of the server's work: who sees it, clearing it, and doing a task again.

#![allow(clippy::unwrap_used)]

mod support;

use std::time::Duration;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};
use wms_core::{TaskSpec, Unfinished};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

async fn over(owner: &Client<Wire>, id: &str) -> Task {
    for _ in 0..500 {
        let task = owner.get_task(id).await.unwrap();
        if !matches!(task.state, TaskState::Running | TaskState::Paused) {
            return task;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the task didn't end");
}

async fn viewers(owner: &Client<Wire>, who: TaskViewers) {
    let change = SettingsChange { task_viewers: Some(who), ..Default::default() };
    assert_eq!(owner.change_settings(&change).await.unwrap().task_viewers, who);
}

#[tokio::test]
async fn who_sees_the_history_is_chosen() {
    let server = Server::start().await;
    let owner = server.owner().await;
    for (name, role) in [("adult", Role::Adult), ("kid", Role::Kids)] {
        let password = Some(PASSWORD.into_secret());
        owner.create_account(&NewAccount { name: name.into(), password, role, picture: None }).await.unwrap();
    }
    let (adult, kid) = (server.sign_in("adult").await, server.sign_in("kid").await);
    let open = TaskSpec { admin_only: false, by: Some(1), ..TaskSpec::new("open", "Tidying pictures") };
    let task = server.core.start_task(open, |_| async { Ok("Tidied /media/film.mkv".into()) }).await.unwrap();
    let id = task.id.to_string();
    assert!(over(&owner, &id).await.detail.is_some());
    let secret =
        server.core.start_task(TaskSpec::new("secret", "Backup"), |_| async { Ok("Made".into()) }).await.unwrap();
    over(&owner, &secret.id.to_string()).await;

    let all = ListTaskHistoryQuery::default();
    let settings = owner.get_settings().await.unwrap();
    assert_eq!(settings.task_viewers, TaskViewers::Admins);
    assert_eq!((settings.task_history_count, settings.task_history_days), (500, 30));
    assert_eq!(owner.list_task_history(&all).await.unwrap().tasks.len(), 2);
    assert_eq!(code(adult.list_task_history(&all).await), "not_allowed");
    assert_eq!(code(adult.list_tasks().await), "not_allowed");
    assert_eq!(code(adult.get_task(&id).await), "not_found");

    viewers(&owner, TaskViewers::Adults).await;
    let seen = adult.list_task_history(&all).await.unwrap().tasks;
    assert_eq!(seen.len(), 1, "never what is for administrators");
    assert_eq!((seen[0].title.as_str(), &seen[0].detail, &seen[0].by), ("Tidying pictures", &None, &None));
    assert_eq!(code(kid.list_task_history(&all).await), "not_allowed");
    viewers(&owner, TaskViewers::Everyone).await;
    assert_eq!(kid.list_task_history(&all).await.unwrap().tasks.len(), 1);
    viewers(&owner, TaskViewers::Nobody).await;
    assert_eq!(code(owner.list_task_history(&all).await), "not_allowed");
    assert_eq!(code(owner.list_tasks().await), "not_allowed");
    owner.get_task(&id).await.unwrap();
    viewers(&owner, TaskViewers::Admins).await;

    let running = ListTaskHistoryQuery { state: Some(TaskState::Running), ..Default::default() };
    assert_eq!(code(owner.list_task_history(&running).await), "invalid");
    for change in [
        SettingsChange { task_history_count: Some(9), ..Default::default() },
        SettingsChange { task_history_days: Some(366), ..Default::default() },
    ] {
        assert_eq!(code(owner.change_settings(&change).await), "invalid");
    }

    // Only administrators do anything with them.
    assert_eq!(code(adult.forget_task(&id).await), "forbidden");
    assert_eq!(code(adult.clear_task_history().await), "forbidden");
    for refused in [adult.pause_task(&id).await, adult.resume_task(&id).await, adult.retry_task(&id).await] {
        assert_eq!(code(refused), "forbidden");
    }
    assert_eq!(code(owner.pause_task(&id).await), "conflict");
    assert_eq!(code(owner.retry_task(&id).await), "conflict");
    owner.forget_task(&id).await.unwrap();
    assert_eq!(owner.list_task_history(&all).await.unwrap().tasks.len(), 1);
    owner.clear_task_history().await.unwrap();
    assert!(owner.list_task_history(&all).await.unwrap().tasks.is_empty());
}

#[tokio::test]
async fn a_task_is_paused_stopped_and_done_again() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let spec = TaskSpec { can_pause: true, again: Some("{}".into()), ..TaskSpec::new("housekeeping", "Tidying") };
    let work = |progress: wms_core::Progress| async move {
        loop {
            progress.check()?;
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        #[allow(unreachable_code)]
        Err(Unfinished::Cancelled)
    };
    let id = server.core.start_task(spec, work).await.unwrap().id.to_string();
    assert_eq!(owner.pause_task(&id).await.unwrap().state, TaskState::Paused);
    assert_eq!(owner.get_task(&id).await.unwrap().state, TaskState::Paused);
    assert_eq!(owner.resume_task(&id).await.unwrap().state, TaskState::Running);
    assert_eq!(code(owner.retry_task(&id).await), "conflict");
    owner.cancel_task(&id).await.unwrap();
    let stopped = over(&owner, &id).await;
    assert_eq!((stopped.state, stopped.can_retry, stopped.can_pause), (TaskState::Cancelled, true, false));
    let again = owner.retry_task(&id).await.unwrap();
    assert_ne!(again.id, id);
    assert_eq!(over(&owner, &again.id).await.state, TaskState::Done);
}
