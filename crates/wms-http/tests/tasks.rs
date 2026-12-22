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

async fn keep(server: &Server, key: &'static str, value: &'static str) {
    let write = server.db.write(move |tx| {
        let sql = "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)";
        tx.execute(sql, [key, value]).map_err(wms_library::Error::from)
    });
    write.await.unwrap();
}

async fn see(owner: &Client<Wire>, who: ActivityViewers) {
    let change = SettingsChange { activity_viewers: Some(who), ..Default::default() };
    assert_eq!(owner.change_settings(&change).await.unwrap().activity_viewers, who);
}

#[tokio::test]
async fn only_an_administrator_chooses_who_sees_tasks() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert_eq!(owner.get_settings().await.unwrap().activity_viewers, ActivityViewers::Admins);
    let password = Some(PASSWORD.into_secret());
    let new = NewAccount { name: "adult".into(), password, role: Role::Adult, picture: None };
    owner.create_account(&new).await.unwrap();
    let adult = server.sign_in("adult").await;
    let everyone = SettingsChange { activity_viewers: Some(ActivityViewers::Everyone), ..Default::default() };
    assert_eq!(code(adult.change_settings(&everyone).await), "forbidden");
    let token = server.token("owner").await;
    let body = Some(("application/json", r#"{"activityViewers":"friends"}"#));
    let (status, ..) = server.raw("PATCH", "/api/v2/settings", Some(token.expose()), body).await;
    assert_eq!(status, 400, "there is no such choice");
    assert_eq!(owner.get_settings().await.unwrap().activity_viewers, ActivityViewers::Admins);
    for who in [ActivityViewers::Everyone, ActivityViewers::Adults, ActivityViewers::Admins] {
        see(&owner, who).await;
        assert_eq!(owner.get_settings().await.unwrap().activity_viewers, who);
        assert_eq!(adult.list_tasks().await.is_ok(), who != ActivityViewers::Admins);
    }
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
    assert_eq!(owner.list_task_history(&all).await.unwrap().tasks.len(), 2);
    assert_eq!(code(adult.list_task_history(&all).await), "not_allowed");
    assert_eq!(code(adult.list_tasks().await), "not_allowed");
    assert_eq!(code(adult.get_task(&id).await), "not_found");

    see(&owner, ActivityViewers::Adults).await;
    let seen = adult.list_task_history(&all).await.unwrap().tasks;
    assert_eq!(seen.len(), 1, "never what is for administrators");
    assert_eq!((seen[0].title.as_str(), &seen[0].detail, &seen[0].by), ("Tidying pictures", &None, &None));
    assert_eq!(code(kid.list_task_history(&all).await), "not_allowed");
    see(&owner, ActivityViewers::Everyone).await;
    assert_eq!(kid.list_task_history(&all).await.unwrap().tasks.len(), 1);
    keep(&server, "activityEnabled", "0").await;
    assert_eq!(code(owner.list_task_history(&all).await), "not_allowed");
    assert_eq!(code(owner.list_tasks().await), "not_allowed");
    owner.get_task(&id).await.unwrap();
    keep(&server, "activityEnabled", "1").await;
    see(&owner, ActivityViewers::Admins).await;

    let running = ListTaskHistoryQuery { state: Some(TaskState::Running), ..Default::default() };
    assert_eq!(code(owner.list_task_history(&running).await), "invalid");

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
