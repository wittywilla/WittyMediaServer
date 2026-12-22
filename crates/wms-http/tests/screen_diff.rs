// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What changed on a page since the render an app has.

#![allow(clippy::unwrap_used, missing_docs)]

mod support;

use http::StatusCode;
use serde_json::{Value, json};
use support::Server;

async fn save(server: &Server, token: &str, text: &str) {
    let document = json!({"id": "welcome", "kind": "custom", "title": "Welcome",
        "sections": [{"id": "hello", "component": "Text", "props": {"text": text}}]});
    let body = json!({"document": document, "publish": true}).to_string();
    let path = "/api/v2/admin/screens/welcome";
    let (status, _, now) = server.raw("GET", path, Some(token), None).await;
    let mut body: Value = serde_json::from_str(&body).unwrap();
    if status == StatusCode::OK {
        body["revision"] = serde_json::from_str::<Value>(&now).unwrap()["revision"].clone();
    }
    let body = body.to_string();
    let (status, _, said) = server.raw("PUT", path, Some(token), Some(("application/json", &body))).await;
    assert_eq!(status, StatusCode::OK, "{said}");
}

#[tokio::test]
async fn a_page_is_sent_as_patches_from_the_render_the_app_has() {
    let server = Server::start().await;
    server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    save(&server, token, "First words").await;
    let device = json!({"platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100,
        "locale": "en-GB"})
    .to_string();
    let ask = async |path: String| {
        server.raw("POST", &path, Some(token), Some(("application/json", &device))).await
    };
    let (status, headers, _) = ask("/api/v2/screens/welcome".into()).await;
    assert_eq!(status, StatusCode::OK);
    let tag = headers["etag"].to_str().unwrap().to_owned();
    let since = |tag: &str| {
        let tag: String = url::form_urlencoded::byte_serialize(tag.as_bytes()).collect();
        format!("/api/v2/screens/welcome/diff?since={tag}")
    };
    assert_eq!(ask(since(&tag)).await.0, StatusCode::NOT_MODIFIED);
    save(&server, token, "Second words").await;
    let (status, _, said) = ask(since(&tag)).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    let said: Value = serde_json::from_str(&said).unwrap();
    assert!(said["patches"].to_string().contains("Second words"), "{said}");
    assert!(said.get("document").is_none(), "{said}");
    let whole: Value = serde_json::from_str(&ask(since("W/\"never-sent\"")).await.2).unwrap();
    assert!(whole["document"].to_string().contains("Second words"), "{whole}");
}
