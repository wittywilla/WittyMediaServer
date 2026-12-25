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

/// The ids of the sections a rendered page lists for arranging, and which of them are hidden.
fn arranged(page: &str) -> Vec<(String, bool)> {
    let page: Value = serde_json::from_str(page).unwrap();
    page["personal"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["id"].as_str().unwrap().to_owned(), s["hidden"] == true))
        .collect()
}

fn hidden(page: &str) -> Vec<String> {
    arranged(page).into_iter().filter(|(_, h)| *h).map(|(id, _)| id).collect()
}

/// LAY-104: an arrangement is kept as what the person changed, not as a copy of the page, so a later change to the
/// page still reaches them; and asking again for a page that didn't change is answered 304.
#[tokio::test]
async fn a_saved_arrangement_keeps_later_built_in_changes() {
    let server = Server::start().await;
    let token = owner_token(&server).await;
    let auth = [("authorization", token.as_str())];
    let mine = r#"{"personal":{"hidden":["foryou"]}}"#;
    assert_eq!(call(&server, "PUT", "/api/v2/screens/home/personal?for=me", &auth, mine).await.0, 204);
    let (_, _, kept) = call(&server, "GET", "/api/v2/screens/home/personal?for=me", &auth, "").await;
    assert_eq!(serde_json::from_str::<Value>(&kept).unwrap(), serde_json::json!({"hidden": ["foryou"]}));

    // Later, Home changes: a section is added to it.
    let (status, _, stored) = call(&server, "GET", "/api/v2/admin/screens/home", &auth, "").await;
    assert_eq!(status, 200, "{stored}");
    let mut home: Value = serde_json::from_str::<Value>(&stored).unwrap()["builtIn"].clone();
    let added = serde_json::json!({"id": "hello", "component": "Notice", "props": {"text": "Something new"}});
    home["sections"].as_array_mut().unwrap().push(added);
    let save = serde_json::json!({"document": home, "publish": true}).to_string();
    let (status, _, said) = call(&server, "PUT", "/api/v2/admin/screens/home", &auth, &save).await;
    assert_eq!(status, 200, "{said}");

    // The person sees the new section, and the one they hid stays hidden.
    let (status, headers, page) = server.json("/api/v2/screens/home", &auth, WEB).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let sections = arranged(&page);
    assert!(sections.contains(&("hello".to_owned(), false)), "{sections:?}");
    assert_eq!(hidden(&page), ["foryou"]);

    // Nothing changed since: 304.
    let etag = headers["etag"].to_str().unwrap().to_owned();
    let again = [("authorization", token.as_str()), ("if-none-match", etag.as_str())];
    let (status, _, body) = server.json("/api/v2/screens/home", &again, WEB).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
}

#[tokio::test]
async fn an_arrangement_can_be_for_one_kind_of_device() {
    let server = Server::start().await;
    let token = owner_token(&server).await;
    let auth = [("authorization", token.as_str())];
    let put = |path: &'static str, body: &'static str| {
        let server = &server;
        let auth = &auth;
        async move { call(server, "PUT", path, auth, body).await.0 }
    };
    assert_eq!(
        put("/api/v2/screens/home/personal?for=everyone&formFactor=tv", r#"{"personal":{"hidden":["jump"]}}"#).await,
        204
    );
    assert_eq!(put("/api/v2/screens/home/personal?for=me", r#"{"personal":{"hidden":["nextup"]}}"#).await, 204);
    // The person's own for any device comes before everyone's for this one.
    let (_, _, page) = server.json("/api/v2/screens/home", &auth, TV).await;
    assert_eq!(hidden(&page), ["nextup"]);
    assert_eq!(call(&server, "DELETE", "/api/v2/screens/home/personal?for=me", &auth, "").await.0, 204);
    let (_, _, page) = server.json("/api/v2/screens/home", &auth, TV).await;
    assert_eq!(hidden(&page), ["jump"], "everyone's for television");
    let (_, _, page) = server.json("/api/v2/screens/home", &auth, WEB).await;
    assert!(hidden(&page).is_empty(), "nothing for a browser");
    assert_eq!(
        put("/api/v2/screens/home/personal?for=me&formFactor=web", r#"{"personal":{"hidden":["foryou"]}}"#).await,
        204
    );
    let (_, _, page) = server.json("/api/v2/screens/home", &auth, WEB).await;
    assert_eq!(hidden(&page), ["foryou"]);
    let (_, _, page) = server.json("/api/v2/screens/home", &auth, TV).await;
    assert_eq!(hidden(&page), ["jump"], "the person's for a browser isn't for a television");
    let (_, _, kept) = call(&server, "GET", "/api/v2/screens/home/personal?for=me&formFactor=web", &auth, "").await;
    assert!(kept.contains("foryou"), "{kept}");
    let (_, _, kept) = call(&server, "GET", "/api/v2/screens/home/personal?for=me", &auth, "").await;
    assert_eq!(kept, "{}");
    let (status, _, _) =
        call(&server, "GET", "/api/v2/screens/home/personal?for=me&formFactor=fridge", &auth, "").await;
    assert_eq!(status, 400);
}

/// Answers recently added and continue watching with sixty made-up titles.
struct Many;

impl wms_screens::Source for Many {
    fn types(&self) -> &[&'static str] {
        &["recentlyAdded", "continueWatching"]
    }

    fn items<'a>(
        &'a self,
        _: &'a wms_screens::Ask,
        req: wms_screens::SourceRequest,
    ) -> wms_screens::BoxFuture<'a, Result<wms_screens::SourceResult, wms_screens::SourceError>> {
        Box::pin(async move {
            let items: Vec<wms_screens::Item> = (req.offset..200)
                .take(req.limit.max(1))
                .map(|n| wms_screens::Item {
                    id: format!("t{n}"),
                    kind: "movie".into(),
                    title: format!("Title {n}"),
                    route: format!("/item/t{n}"),
                    ..wms_screens::Item::default()
                })
                .collect();
            let more = req.offset + items.len() < 200;
            Ok(wms_screens::SourceResult { items, more, total: 200, ..wms_screens::SourceResult::default() })
        })
    }
}

/// The first `more.url` in a document.
fn more_url(v: &Value) -> Option<String> {
    match v {
        Value::Object(m) => m
            .get("more")
            .and_then(|more| more["url"].as_str().map(str::to_owned))
            .or_else(|| m.values().find_map(more_url)),
        Value::Array(a) => a.iter().find_map(more_url),
        _ => None,
    }
}

#[tokio::test]
async fn a_section_pages_through_its_source_where_more_points() {
    let server = Server::start_with_sources(vec![std::sync::Arc::new(Many)]).await;
    let token = owner_token(&server).await;
    let auth = [("authorization", token.as_str())];
    let page = serde_json::json!({
        "id": "new-things", "kind": "custom", "title": "New things",
        "sections": [{"id": "all", "component": "Shelf", "props": {"title": "Everything new"}, "source": {"type": "recentlyAdded"}}]
    });
    let save = serde_json::json!({"document": page, "publish": true}).to_string();
    let (status, _, said) = call(&server, "PUT", "/api/v2/admin/screens/new-things", &auth, &save).await;
    assert_eq!(status, 200, "{said}");
    let (status, _, body) = server.json("/api/v2/screens/new-things", &auth, WEB).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let url = more_url(&serde_json::from_str(&body).unwrap()).unwrap_or_else(|| panic!("no more.url: {body}"));
    assert!(url.starts_with("/api/v2/screens/new-things/sections/"), "{url}");
    let (status, _, next) = call(&server, "GET", &url, &auth, "").await;
    assert_eq!(status, 200, "{next}");
    let next: Value = serde_json::from_str(&next).unwrap();
    let items = next["items"].as_array().unwrap();
    assert!(!items.is_empty(), "{next}");
    assert!(!next.to_string().contains("\"t0\""), "the next page starts after the first: {next}");
    let (status, _, _) =
        call(&server, "GET", "/api/v2/screens/new-things/sections/nothing/items?cursor=5", &auth, "").await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_live_section_is_answered_as_it_is_now_where_it_says() {
    let server = Server::start_with_sources(vec![std::sync::Arc::new(Many)]).await;
    let token = owner_token(&server).await;
    let auth = [("authorization", token.as_str())];
    let page = serde_json::json!({
        "id": "kept-new", "kind": "custom", "title": "Kept new",
        "sections": [{
            "id": "all", "component": "Shelf", "props": {"title": "What is new"}, "source": {"type": "recentlyAdded"},
            "live": {"everySec": 5, "pausable": true}
        }]
    });
    let save = serde_json::json!({"document": page, "publish": true}).to_string();
    let (status, _, said) = call(&server, "PUT", "/api/v2/admin/screens/kept-new", &auth, &save).await;
    assert_eq!(status, 200, "{said}");
    let mut asked: Value = serde_json::from_str(WEB).unwrap();
    asked["params"] = serde_json::json!({"of": "kites", "tab": "all"});
    let (status, _, body) = server.json("/api/v2/screens/kept-new", &auth, &asked.to_string()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let page: Value = serde_json::from_str(&body).unwrap();
    let section = &page["root"]["children"][0];
    assert_eq!((&section["live"]["everySec"], &section["live"]["pausable"]), (&5.into(), &true.into()), "{page}");
    let url = section["live"]["url"].as_str().unwrap();
    assert!(url.contains("of=kites"), "it asks about the same thing: {url}");
    let (status, _, now) = call(&server, "GET", url, &auth, "").await;
    assert_eq!(status, 200, "{now}");
    let now: Value = serde_json::from_str(&now).unwrap();
    assert_eq!((&now["section"], &now["replace"]), (&section["id"], &true.into()), "{now}");
    assert_eq!(now["props"]["title"], section["props"]["title"], "{now}");
    assert_eq!(now["live"], section["live"], "it stays live: {now}");
    assert!(now.to_string().contains("\"t0\""), "from the first item on: {now}");
    // A section is somebody's, as its page is.
    let (status, _, _) = call(&server, "GET", url, &[], "").await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn the_top_shelf_has_what_the_person_is_in_the_middle_of() {
    let server = Server::start_with_sources(vec![std::sync::Arc::new(Many)]).await;
    let token = owner_token(&server).await;
    let auth = [("authorization", token.as_str())];
    let (status, headers, body) = server.send("GET", "/api/v2/topshelf?deviceClass=4k", &auth).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let shelf: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(shelf["sections"][0]["title"], "Continue watching", "{body}");
    assert_eq!(shelf["sections"][0]["items"].as_array().unwrap().len(), 10);
    let etag = headers["etag"].to_str().unwrap().to_owned();
    let again = [("authorization", token.as_str()), ("if-none-match", etag.as_str())];
    assert_eq!(server.send("GET", "/api/v2/topshelf?deviceClass=4k", &again).await.0, StatusCode::NOT_MODIFIED);
    assert_eq!(server.send("GET", "/api/v2/topshelf?deviceClass=8k", &auth).await.0, StatusCode::BAD_REQUEST);
}

/// LAY-178: a television's summary of a settings screen shows only what the person asking may see, and the server's
/// addresses only to a device on the home network.
#[tokio::test]
async fn tv_summary_lines_show_only_what_the_asker_may_see() {
    use support::IntoSecret;
    use witty_client_api::types::{NewAccount, Role};
    let server = Server::start().await;
    let owner = server.owner().await;
    owner
        .create_account(&NewAccount {
            name: "kid".into(),
            password: Some(support::PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let admin = format!("Bearer {}", server.token("owner").await.expose());
    let kid = format!("Bearer {}", server.token("kid").await.expose());
    let summary = |token: &str, id: &str, home: bool| {
        let (server, token, id) = (&server, token.to_owned(), id.to_owned());
        async move {
            // From the home network, or passed on from outside it.
            let from: &[(&str, &str)] = if home { &[("host", "media-box.lan")] } else { &support::AWAY };
            let headers = [&[("authorization", token.as_str())][..], from].concat();
            let (status, _, body) = server.send("GET", &format!("/api/v2/tv-summaries/{id}"), &headers).await;
            assert_eq!(status, StatusCode::OK, "{id}: {body}");
            serde_json::from_str::<Value>(&body).unwrap()
        }
    };
    let lines =
        |v: &Value| v["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_owned()).collect::<Vec<_>>();

    // Administrators' screens: lines for the owner, none for a child.
    for id in ["network", "remote", "transcoding"] {
        let to_owner = summary(&admin, id, true).await;
        assert!(!lines(&to_owner).is_empty(), "{id}: {to_owner}");
        let to_kid = summary(&kid, id, true).await;
        assert!(lines(&to_kid).is_empty(), "a child is told nothing of {id}: {to_kid}");
    }
    let to_owner = summary(&admin, "network", true).await;
    assert!(lines(&to_owner)[0].starts_with("Listening on "), "{to_owner}");

    // Libraries: only the ones the person may open.
    let folder = tempfile::tempdir().unwrap();
    use witty_client_api::types::{LibraryInput, LibraryKind, Limits};
    let films = LibraryInput {
        name: "Films".into(),
        kind: LibraryKind::Movies,
        folders: vec![folder.path().to_str().unwrap().to_owned()],
    };
    owner.create_library(&films).await.unwrap();
    assert_eq!(lines(&summary(&admin, "libraries", true).await)[0], "1 library");
    assert_eq!(lines(&summary(&kid, "libraries", true).await)[0], "1 library");
    let kid_id = server.sign_in("kid").await.get_me().await.unwrap().id;
    owner.set_limits(&kid_id, &Limits { library_ids: Some(vec![]), ..Limits::default() }).await.unwrap();
    assert_eq!(
        lines(&summary(&kid, "libraries", true).await),
        ["0 libraries"],
        "a library they can't open isn't counted"
    );
    assert_eq!(lines(&summary(&admin, "libraries", true).await)[0], "1 library");

    // Addresses: from the home network, and never from outside it.
    for token in [&admin, &kid] {
        let home = summary(token, "network", true).await;
        let addresses = home["addresses"].as_array().unwrap();
        assert!(!addresses.is_empty(), "{home}");
        assert!(addresses.iter().all(|a| a.as_str().unwrap().starts_with("http://")), "{home}");
        assert!(addresses.contains(&Value::from("http://media-box.lan")), "{home}");
        let away = summary(token, "network", false).await;
        assert_eq!(away["addresses"], serde_json::json!([]), "{away}");
    }
    let away = summary(&admin, "libraries", false).await;
    assert_eq!(away["addresses"], serde_json::json!([]));

    assert_eq!(
        server.send("GET", "/api/v2/tv-summaries/no-such", &[("authorization", admin.as_str())]).await.0,
        StatusCode::NOT_FOUND
    );
}
