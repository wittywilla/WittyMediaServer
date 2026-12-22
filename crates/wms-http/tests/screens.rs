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

#[tokio::test]
async fn a_page_is_arranged_for_me_and_for_everyone_and_put_back() {
    let server = Server::start().await;
    let token = owner_token(&server).await;
    let auth = [("authorization", token.as_str())];
    let (_, _, home) = server.json("/api/v2/screens/home", &auth, WEB).await;
    let home: serde_json::Value = serde_json::from_str(&home).unwrap();
    assert_eq!(home["personal"]["url"], "/api/v2/screens/home/personal", "{home}");
    assert_eq!(home["personal"]["editable"], true);

    let mine = r#"{"personal":{"hidden":["foryou"],"pinned":["nextup"]}}"#;
    let (status, _, body) = call(&server, "PUT", "/api/v2/screens/home/personal?for=me", &auth, mine).await;
    assert_eq!(status, 204, "{body}");
    let (status, _, kept) = call(&server, "GET", "/api/v2/screens/home/personal?for=me", &auth, "").await;
    assert_eq!(status, 200);
    let kept: serde_json::Value = serde_json::from_str(&kept).unwrap();
    assert_eq!((kept["hidden"][0].as_str(), kept["pinned"][0].as_str()), (Some("foryou"), Some("nextup")));
    let (_, _, home) = server.json("/api/v2/screens/home", &auth, WEB).await;
    let home: serde_json::Value = serde_json::from_str(&home).unwrap();
    let hidden =
        home["personal"]["sections"].as_array().unwrap().iter().any(|s| s["id"] == "foryou" && s["hidden"] == true);
    assert!(hidden, "{home}");

    let wrong = r#"{"personal":{"hidden":["not an id!"]}}"#;
    let (status, _, body) = call(&server, "PUT", "/api/v2/screens/home/personal?for=me", &auth, wrong).await;
    assert_eq!(status, 422, "{body}");
    assert!(body.contains("/personal/hidden/0"), "{body}");

    let (status, _, _) = call(&server, "PUT", "/api/v2/screens/home/personal?for=everyone", &auth, mine).await;
    assert_eq!(status, 204);
    let (status, _, _) = call(&server, "DELETE", "/api/v2/screens/home/personal?for=me", &auth, "").await;
    assert_eq!(status, 204);
    let (_, _, kept) = call(&server, "GET", "/api/v2/screens/home/personal?for=me", &auth, "").await;
    assert_eq!(kept, "{}");
    let (_, _, kept) = call(&server, "GET", "/api/v2/menu/personal?for=everyone", &auth, "").await;
    assert_eq!(kept, "{}");
}

#[tokio::test]
async fn the_owners_menu_is_the_menu_of_whoever_has_not_arranged_their_own() {
    use witty_client_api::types::{NewAccount, Role};
    let server = Server::start().await;
    let owner = server.owner().await;
    let password = support::IntoSecret::into_secret(support::PASSWORD);
    let adult = NewAccount { name: "adult".into(), password: Some(password), role: Role::Adult, picture: None };
    owner.create_account(&adult).await.unwrap();
    let token = format!("Bearer {}", server.token("owner").await.expose());
    let theirs = format!("Bearer {}", server.token("adult").await.expose());
    let theirs = [("authorization", theirs.as_str())];
    let shown = async || {
        let (_, _, menu) = server.json("/api/v2/menu", &theirs, WEB).await;
        let menu: Value = serde_json::from_str(&menu).unwrap();
        let items = menu["items"].as_array().unwrap().iter().filter(|i| i["hidden"] != true);
        items.map(|i| i["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    let before = shown().await;
    let gone = before.iter().find(|id| !id.contains("settings") && *id != "home").unwrap_or(&before[0]).clone();
    let personal = serde_json::json!({ "personal": { "hidden": [gone] } }).to_string();
    let path = "/api/v2/menu/personal?for=everyone";
    let auth = [("authorization", token.as_str())];
    let (status, _, said) = call(&server, "PUT", path, &auth, &personal).await;
    assert_eq!(status, 204, "{said}");
    let after = shown().await;
    assert!(!after.contains(&gone), "{gone} is off everyone's menu: {after:?}");
    // A guest gets it too, and has nothing to change it with.
    let guest = NewAccount {
        name: "guest".into(),
        password: Some(support::IntoSecret::into_secret(support::PASSWORD)),
        role: Role::Guest,
        picture: None,
    };
    owner.create_account(&guest).await.unwrap();
    let guests = format!("Bearer {}", server.token("guest").await.expose());
    let (_, _, menu) = server.json("/api/v2/menu", &[("authorization", guests.as_str())], WEB).await;
    let menu: Value = serde_json::from_str(&menu).unwrap();
    let items = menu["items"].as_array().unwrap();
    assert!(!items.iter().any(|i| i["id"] == gone.as_str()), "{menu}");
    assert_eq!(items.iter().filter(|i| i["screen"] == "settings").count(), 1, "one entry for settings: {menu}");
    assert!(menu["personal"].is_null(), "{menu}");
    // Their own arrangement comes before it.
    let own = "/api/v2/menu/personal?for=me";
    assert_eq!(call(&server, "PUT", own, &theirs, r#"{"personal":{"hidden":[]}}"#).await.0, 204);
    assert_eq!(call(&server, "DELETE", path, &auth, "").await.0, 204);
    assert_eq!(shown().await, before);
}

/// One request with a JSON body (or none), as text.
async fn call(server: &Server, method: &str, path: &str, auth: &[(&str, &str)], body: &str) -> (u16, (), String) {
    let mut headers = auth.to_vec();
    if !body.is_empty() {
        headers.push(("content-type", "application/json"));
    }
    let (status, _, bytes) = server.bytes(method, path, None, &headers, body.to_owned().into()).await;
    (status.as_u16(), (), String::from_utf8(bytes.to_vec()).unwrap())
}

#[tokio::test]
async fn only_an_administrator_reads_or_changes_everyones_arrangement() {
    use witty_client_api::types::{NewAccount, Role};
    let server = Server::start().await;
    let owner = server.owner().await;
    let password = support::IntoSecret::into_secret(support::PASSWORD);
    owner
        .create_account(&NewAccount {
            name: "adult".into(),
            password: Some(password),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let token = format!("Bearer {}", server.token("adult").await.expose());
    let auth = [("authorization", token.as_str())];
    let path = "/api/v2/screens/home/personal?for=everyone";
    let (status, _, said) = call(&server, "PUT", path, &auth, r#"{"personal":{"density":"compact"}}"#).await;
    assert_eq!(status, 403, "{said}");
    assert_eq!(call(&server, "DELETE", path, &auth, "").await.0, 403);
    assert_eq!(call(&server, "GET", path, &auth, "").await.0, 403);
    // Their own is theirs.
    assert_eq!(call(&server, "GET", "/api/v2/screens/home/personal?for=me", &auth, "").await.0, 200);
}
