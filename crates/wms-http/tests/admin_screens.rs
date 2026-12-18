// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The administrator's screens, through the API: each page renders for an administrator and passes the page checker,
//! is not there for anyone else, says so when its area is missing, and each command works only from a page that offered
//! it and only for an administrator.

#![allow(clippy::unwrap_used)]

mod support;

use http::StatusCode;
use serde_json::{Value, json};
use std::sync::Arc;

use support::{PASSWORD, Server};
use witty_client_api::types::{NewAccount, Role};
use witty_screens::{ModuleSet, has_errors, validate_module, validate_page};
use wms_admin_screens::Admin;
use wms_http::App;
use wms_screens::{Ask, Pages};

const WEB: &str =
    r#"{"platform":"web","formFactor":"web","width":1280,"height":800,"scalePercent":100,"locale":"en-GB"}"#;

/// Every page, by its id.
const PAGES: [&str; 10] = [
    "admin/settings",
    "admin/settings/general",
    "admin/settings/people",
    "admin/settings/playback",
    "admin/backup",
    "admin/logs",
    "admin/health",
    "admin/update",
    "admin/connect",
    "admin/notifications",
];

fn route(id: &str) -> String {
    format!("/api/v2/screens/{}", id.replace('/', "%2F"))
}

async fn owner_token(server: &Server) -> String {
    server.owner().await;
    format!("Bearer {}", server.token("owner").await.expose())
}

async fn page(server: &Server, token: &str, id: &str) -> (StatusCode, String) {
    let (status, _, body) = server.json(&route(id), &[("authorization", token)], WEB).await;
    (status, body)
}

/// Runs a command as a page's button or form would.
async fn command(
    server: &Server,
    token: &str,
    op: &str,
    screen: &str,
    item: Option<&str>,
    params: Value,
) -> (StatusCode, String) {
    let body = json!({"screen": screen, "item": item, "params": params}).to_string();
    let (status, _, text) = server.json(&format!("/api/v2/commands/{op}"), &[("authorization", token)], &body).await;
    (status, text)
}

/// The page as the screens author it, before it is filled in, for the page checker.
async fn authored(server: &Server, app: &App, token: &str, id: &str) -> Option<witty_screens::Page> {
    let viewer = server.core.viewer(token.trim_start_matches("Bearer ")).await.unwrap().unwrap();
    let ask = Ask {
        viewer,
        platform: "web".into(),
        form_factor: "web".into(),
        width: 1280,
        height: 800,
        scale_percent: 100,
        locale: "en-GB".into(),
        capabilities: Vec::new(),
        native_views: Vec::new(),
        params: Default::default(),
    };
    Admin::new(Arc::new(app.clone())).page(&ask, id).await.unwrap()
}

fn modules() -> ModuleSet {
    ModuleSet::new(vec![wms_admin_screens::declaration()])
}

#[test]
fn the_declaration_passes_the_module_checker() {
    let issues = validate_module(&wms_admin_screens::declaration(), "admin", &[]);
    assert!(!has_errors(&issues), "{issues:?}");
}

#[tokio::test]
async fn every_page_renders_for_an_administrator_and_passes_the_page_checker() {
    let (server, app) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    for id in PAGES {
        let (status, body) = page(&server, &token, id).await;
        assert_eq!(status, StatusCode::OK, "{id}: {body}");
        assert!(!body.contains("/api/v1/"), "{id}: no old routes");
        let page = authored(&server, &app, &token, id).await.unwrap_or_else(|| panic!("{id} has no page"));
        let issues = validate_page(&page, &modules());
        assert!(!has_errors(&issues), "{id}: {issues:?}");
    }
}

#[tokio::test]
async fn nobody_but_an_administrator_has_these_pages() {
    let (server, _) = Server::start_admin(true, true).await;
    let owner = server.owner().await;
    owner
        .create_account(&NewAccount {
            name: "adult".into(),
            password: Some(support::IntoSecret::into_secret(PASSWORD)),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let token = format!("Bearer {}", server.token("adult").await.expose());
    for id in PAGES {
        let (status, body) = page(&server, &token, id).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{id}: {body}");
    }
    // The page was never offered to this person, and the command refuses anyway.
    let (status, body) =
        command(&server, &token, "admin.backup.folder", "admin/backup", None, json!({"folder": ""})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, _, _) = server.json(&route("admin/backup"), &[], WEB).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_server_without_an_area_says_so() {
    let (server, app) = Server::start_admin(false, false).await;
    let token = owner_token(&server).await;
    for id in ["admin/logs", "admin/health", "admin/update", "admin/connect", "admin/notifications"] {
        let (status, body) = page(&server, &token, id).await;
        assert_eq!(status, StatusCode::OK, "{id}: {body}");
        assert!(body.contains("isn't available"), "{id} says it isn't on this server: {body}");
        let page = authored(&server, &app, &token, id).await.unwrap();
        assert!(!has_errors(&validate_page(&page, &modules())), "{id}");
    }
}

#[tokio::test]
async fn a_command_runs_only_from_a_page_that_offered_it() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let (status, body) = command(&server, &token, "admin.p2p.check", "admin/connect", None, json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body.contains(r#""code":"not_offered""#), "{body}");
    let (status, _) = page(&server, &token, "admin/connect").await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = command(&server, &token, "admin.p2p.check", "admin/connect", None, json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body.contains(r#""code":"not_offered""#), "{body}");
    // Only the tab that is open offers its buttons: the private connections are the second.
    let (status, _, _) = server
        .json(
            &route("admin/connect"),
            &[("authorization", token.as_str())],
            r#"{"platform":"web","formFactor":"web","width":1280,"height":800,"scalePercent":100,"locale":"en-GB","params":{"tab":"private"}}"#,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = command(&server, &token, "admin.p2p.check", "admin/connect", None, json!({})).await;
    assert_ne!(status, StatusCode::FORBIDDEN, "{body}");
    assert_ne!(status, StatusCode::NOT_FOUND, "{body}");
    // A command of another page is not offered by this one.
    let (status, body) =
        command(&server, &token, "admin.backup.folder", "admin/connect", None, json!({"folder": ""})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
}

#[tokio::test]
async fn settings_are_saved_through_the_same_handler_as_the_api() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    page(&server, &token, "admin/settings/general").await;
    let (status, body) = command(
        &server,
        &token,
        "admin.settings.save",
        "admin/settings/general",
        Some("general"),
        json!({"serverName": "Hall", "markKind": "letter", "markText": "", "updateCheck": false}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains(r#""refresh":true"#), "{body}");
    let settings = server.core.settings().await.unwrap();
    assert_eq!(settings.server_name, "Hall");
    assert!(!settings.update_check);
    // What the contract refuses, the screen refuses.
    let (status, body) = command(
        &server,
        &token,
        "admin.settings.save",
        "admin/settings/general",
        Some("general"),
        json!({"ratingCountry": "not a country"}),
    )
    .await;
    assert!(status.is_client_error(), "{body}");
}

#[tokio::test]
async fn the_areas_commands_reach_their_handlers() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    for screen in ["admin/backup", "admin/notifications", "admin/logs"] {
        assert_eq!(page(&server, &token, screen).await.0, StatusCode::OK, "{screen}");
    }
    assert_eq!(page(&server, &token, "admin/connect").await.0, StatusCode::OK);
    // Sensitive things ask for the password again first.
    let (status, body) =
        command(&server, &token, "admin.backup.folder", "admin/backup", None, json!({"folder": "/nowhere/at/all"}))
            .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body.contains("confirm_needed"), "{body}");
    let (status, body) =
        command(&server, &token, "admin.confirm", "admin/backup", None, json!({"password": "wrong"})).await;
    assert!(status.is_client_error(), "{body}");
    let (status, body) =
        command(&server, &token, "admin.confirm", "admin/backup", None, json!({"password": PASSWORD})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) =
        command(&server, &token, "admin.backup.folder", "admin/backup", None, json!({"folder": "/nowhere/at/all"}))
            .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    // The notifications test says there is nowhere to send it until something is saved.
    let (status, body) =
        command(&server, &token, "admin.notifications.test", "admin/notifications", None, json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, body) = command(
        &server,
        &token,
        "admin.notifications.saveChoices",
        "admin/notifications",
        None,
        json!({"server": true, "scans": false}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = command(&server, &token, "admin.remote.check", "admin/connect", None, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) =
        command(&server, &token, "admin.logs.saveSettings", "admin/logs", None, json!({"level": "info"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) =
        command(&server, &token, "admin.backup.delete", "admin/backup", None, json!({"name": "nothing.wmsbak"})).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}
