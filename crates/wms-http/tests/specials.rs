// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Special features over the API: only an administrator adds, browses or takes off, and only allowed folders are read.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::*;

#[tokio::test]
async fn only_an_administrator_adds_and_only_from_allowed_folders() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let mut tokens = Vec::new();
    for (name, role) in [("Grown", Role::Adult), ("Little", Role::Kids)] {
        owner
            .create_account(&NewAccount {
                name: name.into(),
                password: Some(PASSWORD.into_secret()),
                role,
                picture: None,
            })
            .await
            .unwrap();
        tokens.push(server.token(name).await);
    }
    let asks: [(&str, &str, Option<(&str, &str)>); 7] = [
        ("GET", "/api/v2/specials/files", None),
        ("GET", "/api/v2/items/1/specials", None),
        (
            "POST",
            "/api/v2/items/1/specials",
            Some(("application/json", r#"{"files":[{"path":"/etc/hosts","extraType":"trailer"}]}"#)),
        ),
        ("POST", "/api/v2/items/1/specials/guess", Some(("application/json", r#"{"paths":["/etc"]}"#))),
        (
            "POST",
            "/api/v2/items/1/specials/uploads?name=a.mp4&extraType=trailer",
            Some(("application/octet-stream", "x")),
        ),
        ("PUT", "/api/v2/specials/1", Some(("application/json", r#"{"onId":"1","extraType":"trailer"}"#))),
        ("DELETE", "/api/v2/specials/1", None),
    ];
    for token in &tokens {
        for (method, path, body) in &asks {
            let (status, _, text) = server.raw(method, path, Some(token.expose()), *body).await;
            assert_eq!(status.as_u16(), 403, "{method} {path}: {text}");
        }
    }
    for (method, path, body) in &asks {
        let (status, _, text) = server.raw(method, path, None, *body).await;
        assert_eq!(status.as_u16(), 401, "{method} {path}: {text}");
    }
    let admin = server.token("owner").await;
    let outside = tempfile::tempdir().unwrap();
    let path = format!("/api/v2/specials/files?path={}", outside.path().to_string_lossy());
    let (status, _, text) = server.raw("GET", &path, Some(admin.expose()), None).await;
    assert_eq!(status.as_u16(), 403, "{text}");
}
