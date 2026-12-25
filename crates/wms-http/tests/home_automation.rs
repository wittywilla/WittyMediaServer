// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Home automation through the client API: who may set it up, and which addresses are refused.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::{Error, types::*};

fn save(on: bool, url: &str, secret: Option<&str>) -> HomeAutomationSave {
    HomeAutomationSave { on, url: url.into(), secret: secret.map(|s| s.into_secret()), music: None }
}

fn status<T: std::fmt::Debug>(result: Result<T, Error>) -> i32 {
    match result {
        Err(Error::Problem(problem)) => problem.status,
        other => panic!("expected a problem, not {other:?}"),
    }
}

#[tokio::test]
async fn only_an_administrator_sets_it_up_and_only_for_the_house() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let password = Some(PASSWORD.into_secret());
    owner
        .create_account(&NewAccount { name: "sam".into(), password, role: Role::Adult, picture: None })
        .await
        .unwrap();
    let sam = server.client_as("sam").await;
    let (hub, secret) = ("http://10.255.254.3:8123/hook", Some("sixteen letters or more"));
    assert_eq!(status(sam.get_home_automation().await), 403);
    assert_eq!(status(sam.save_home_automation(&save(true, hub, secret)).await), 403);
    assert_eq!(status(sam.test_home_automation().await), 403);
    assert_eq!(status(sam.forget_home_automation().await), 403);

    let before = owner.get_home_automation().await.unwrap();
    assert!(!before.on && !before.secret_set && before.url.is_empty());
    for refused in ["http://127.0.0.1:8123/", "http://localhost/", "http://169.254.169.254/", "https://hub.example:25/"] {
        assert_eq!(status(owner.save_home_automation(&save(true, refused, secret)).await), 400, "{refused}");
    }
    assert_eq!(status(owner.save_home_automation(&save(true, hub, None)).await), 400, "no secret");
    let kept = owner.save_home_automation(&save(true, hub, secret)).await.unwrap();
    assert!(kept.on && kept.secret_set && kept.url == hub);
    assert!(!serde_json::to_string(&kept).unwrap().contains("sixteen letters"));
    owner.forget_home_automation().await.unwrap();
    assert!(!owner.get_home_automation().await.unwrap().on);
}
