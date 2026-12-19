// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pages, the menu and commands, through the API.

#![allow(clippy::unwrap_used)]

mod support;

use http::StatusCode;
use serde_json::Value;
use support::Server;

const WEB: &str =
    r#"{"platform":"web","formFactor":"web","width":1280,"height":800,"scalePercent":100,"locale":"en-GB"}"#;
const TV: &str =
    r#"{"platform":"tvos","formFactor":"tv","width":1920,"height":1080,"scalePercent":200,"locale":"en-GB"}"#;

async fn owner_token(server: &Server) -> String {
    server.owner().await;
    format!("Bearer {}", server.token("owner").await.expose())
}

#[tokio::test]
async fn the_home_page_is_rendered_for_the_person_and_kept_by_its_tag() {
    let server = Server::start().await;
    let token = owner_token(&server).await;
    let auth = [("authorization", token.as_str())];
    let (status, headers, body) = server.json("/api/v2/screens/home", &auth, WEB).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let page: Value = serde_json::from_str(&body).unwrap();
    assert!(page.is_object(), "{body}");
    if std::env::var_os("SHOW_PAGES").is_some() {
        println!("HOME {body}");
        let (_, _, menu) = server.json("/api/v2/menu", &auth, WEB).await;
        println!("MENU {menu}");
    }
    let etag = headers["etag"].to_str().unwrap().to_owned();
    assert_eq!(headers["cache-control"], "private, no-cache");
    let again = [("authorization", token.as_str()), ("if-none-match", etag.as_str())];
    let (status, headers, body) = server.json("/api/v2/screens/home", &again, WEB).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    assert_eq!(headers["etag"].to_str().unwrap(), etag);
}

#[tokio::test]
async fn a_page_is_for_someone_signed_in_and_has_to_exist() {
    let server = Server::start().await;
    let token = owner_token(&server).await;
    let (status, _, _) = server.json("/api/v2/screens/home", &[], WEB).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let auth = [("authorization", token.as_str())];
    let (status, _, _) = server.json("/api/v2/screens/no-such-page", &auth, WEB).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = server.json("/api/v2/screens/library", &auth, WEB).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a library page needs a library this person can see");
}

#[tokio::test]
async fn the_menu_always_has_settings_and_fits_the_device() {
    let server = Server::start().await;
    let token = owner_token(&server).await;
    let auth = [("authorization", token.as_str())];
    for (device, form_factor) in [(WEB, "web"), (TV, "tv")] {
        let (status, headers, body) = server.json("/api/v2/menu", &auth, device).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(headers.contains_key("etag"));
        let menu: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(menu["formFactor"], form_factor);
        let items = menu["items"].as_array().unwrap();
        assert!(items.iter().any(|e| e["screen"] == "settings"), "{body}");
        assert!(!body.contains("/api/v1/"), "no old routes: {body}");
    }
}

#[tokio::test]
async fn a_command_runs_only_when_a_page_offered_it() {
    let server = Server::start().await;
    let token = owner_token(&server).await;
    let auth = [("authorization", token.as_str())];
    let ask = r#"{"screen":"home"}"#;
    let (status, _, body) = server.json("/api/v2/commands/refresh", &auth, ask).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "nothing was offered yet: {body}");
    assert!(body.contains(r#""code":"not_offered""#), "{body}");
    let (status, _, _) = server.json("/api/v2/commands/a%20b", &auth, ask).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = server.json("/api/v2/commands/refresh", &[], ask).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
