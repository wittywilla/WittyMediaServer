// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server says it can do, and who may read that from a page elsewhere.

#![allow(clippy::unwrap_used)]

mod support;

use support::Server;
use witty_client_api::types::SettingsChange;

#[tokio::test]
async fn the_features_follow_what_is_installed_and_switched_on() {
    let server = Server::start().await;
    let anyone = server.client();
    assert!(anyone.get_server().await.unwrap().features.is_empty(), "nothing before setup");

    let owner = server.owner().await;
    let has = |list: &[String], name: &str| list.iter().any(|f| f == name);
    let now = anyone.get_server().await.unwrap().features;
    assert!(has(&now, "sharing") && has(&now, "lyrics"), "{now:?}");
    // No module is installed.
    assert!(!has(&now, "liveTv") && !has(&now, "games") && !has(&now, "recordings"), "{now:?}");

    let values = [("shareLinks".to_owned(), false.into())].into_iter().collect();
    let off = SettingsChange { values: Some(values), ..Default::default() };
    owner.change_settings(&off).await.unwrap();
    assert!(!has(&anyone.get_server().await.unwrap().features, "sharing"));
}

#[tokio::test]
async fn only_what_the_server_is_can_be_read_from_another_origin() {
    let server = Server::start().await;
    server.owner().await;
    let token = server.token("owner").await.expose().to_owned();
    let elsewhere = [("origin", "https://connect.example")];
    for (method, status) in [("GET", 200), ("OPTIONS", 204)] {
        let (got, headers, _) = server.bytes(method, "/api/v2/server", None, &elsewhere, Vec::new().into()).await;
        assert_eq!(got, status, "{method}");
        assert_eq!(headers["access-control-allow-origin"], "*", "{method}");
        assert!(!headers.contains_key("access-control-allow-credentials"), "{method}");
    }
    let signed_in = ("/api/v2/me/limits", Some(token.as_str()));
    for (path, token) in [signed_in, ("/api/v2/health", None), ("/api/v2/server/logo", None)] {
        let (_, headers, _) = server.bytes("GET", path, token, &elsewhere, Vec::new().into()).await;
        assert!(!headers.contains_key("access-control-allow-origin"), "{path}");
    }
}
