// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server says it can do.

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

    let off = SettingsChange { share_links: Some(false), ..Default::default() };
    owner.change_settings(&off).await.unwrap();
    assert!(!has(&anyone.get_server().await.unwrap().features, "sharing"));
}
