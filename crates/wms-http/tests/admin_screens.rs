// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The administrator's screens, through the API: each page renders for an administrator and passes the page checker,
//! is not there for anyone else, says so when its area is missing, and each command works only from a page that offered
//! it and only for an administrator. A command answers an Answer, with what someone typed wrong as its errors; secrets
//! never reach a page; tabs, uploads and downloads work as SDUI's first phase says.

#![allow(clippy::unwrap_used)]

mod support;

use http::StatusCode;
use serde_json::{Value, json};
use std::sync::Arc;

use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::{Credentials, NewAccount, Role};
use witty_screens::{Issue, ModuleSet, Page, has_errors, validate_module, validate_page};
use wms_admin_screens::Admin;
use wms_http::App;
use wms_screens::{Ask, Pages};

const WEB: &str =
    r#"{"platform":"web","formFactor":"web","width":1280,"height":800,"scalePercent":100,"locale":"en-GB"}"#;

/// Every page, by its id.
const PAGES: [&str; 25] = [
    "admin/agents",
    "admin/agents/new",
    "admin/settings",
    "admin/settings/general",
    "admin/settings/people",
    "admin/settings/playback",
    "admin/settings/metadata",
    "admin/settings/language",
    "admin/settings/converting",
    "admin/settings/discs",
    "admin/settings/music",
    "admin/settings/karaoke",
    "admin/settings/sharing",
    "admin/settings/activity",
    "admin/settings/modules",
    "admin/backup",
    "admin/logs",
    "admin/health",
    "admin/update",
    "admin/after-update",
    "admin/data",
    "admin/tasks",
    "admin/tasks/history",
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

/// A page with one of its tabs open.
async fn page_on_tab(server: &Server, token: &str, id: &str, tab: &str) -> (StatusCode, String) {
    let mut ask: Value = serde_json::from_str(WEB).unwrap();
    ask["params"] = json!({"tab": tab});
    let (status, _, body) = server.json(&route(id), &[("authorization", token)], &ask.to_string()).await;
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
        away: None,
        reached: None,
        server: wms_screens::ServerCan::default(),
        clock: wms_screens::PersonClock::default(),
        kept: wms_screens::Kept::default(),
    };
    Admin::new(Arc::new(app.clone())).page(&ask, id).await.unwrap()
}

fn modules() -> ModuleSet {
    ModuleSet::new(vec![wms_admin_screens::declaration()])
}

/// What the page checker finds wrong with a page. It knows a module's commands, `<module>:<name>`, but not the bare ones
/// the server declares for itself, so those (and only those) are let through here; the server knows them
/// (`wms_screens::Screens::command`).
fn checked(page: &Page) -> Vec<Issue> {
    let declared = |i: &Issue| {
        wms_admin_screens::COMMANDS.iter().any(|c| {
            let named = format!("{:?} is not", c.op);
            i.message.starts_with(&named) && (i.message.contains("a command") || i.message.contains("a choice for op"))
        })
    };
    validate_page(page, &modules()).into_iter().filter(|i| !declared(i)).collect()
}

#[test]
fn the_declaration_passes_the_module_checker() {
    // The module checker holds the sources to a module's rules. The commands are the server's own, so they are bare,
    // which it would refuse in a module's file; they are checked by name in the crate's own test.
    let declaration = wms_admin_screens::declaration();
    assert_eq!(declaration.module, wms_screens::SERVER);
    let sources = witty_screens::ModuleUi { commands: Vec::new(), ..declaration.clone() };
    // How much one module may add is a limit for modules; these pages are the server's own.
    let ours = |i: &Issue| !(i.path == "/sources" && i.message.starts_with("a module adds at most"));
    let issues: Vec<Issue> =
        validate_module(&sources, wms_screens::SERVER, &[], &[]).into_iter().filter(ours).collect();
    assert!(!has_errors(&issues), "{issues:?}");
    assert_eq!(declaration.commands.len(), wms_admin_screens::COMMANDS.len());
    assert!(declaration.commands.iter().all(|c| !c.op.contains(':')));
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
        let issues = checked(&page);
        assert!(!has_errors(&issues), "{id}: {issues:?}");
    }
}

/// A page as it is while this is typed in its search box.
async fn searched(server: &Server, token: &str, id: &str, words: &str) -> String {
    let mut ask: Value = serde_json::from_str(WEB).unwrap();
    ask["params"] = json!({"query": {"search": words}});
    let (status, _, body) = server.json(&route(id), &[("authorization", token)], &ask.to_string()).await;
    assert_eq!(status, StatusCode::OK, "{id}, {words}: {body}");
    body
}

#[tokio::test]
async fn a_setting_is_found_by_an_everyday_word_and_only_by_whom_it_is_for() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let found = searched(&server, &token, "admin/settings", "dark mode").await;
    assert!(found.contains("/page/admin%2Flooks") && found.contains("/page/you%2Flooks"), "{found}");
    assert!(!found.contains("/page/admin%2Fbackup"), "what wasn't found isn't there: {found}");
    let found = searched(&server, &token, "admin/settings", "parental controls").await;
    assert!(found.contains("Parents' PIN") && found.contains("/page/profiles%2Fall"), "{found}");
    let none = searched(&server, &token, "admin/settings", "zebra").await;
    assert!(none.contains("Nothing here matches that."), "{none}");

    server
        .sign_in("owner")
        .await
        .create_account(&NewAccount {
            name: "adult".into(),
            password: Some(support::IntoSecret::into_secret(PASSWORD)),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let adult = format!("Bearer {}", server.token("adult").await.expose());
    let found = searched(&server, &adult, "you/account", "dark mode").await;
    assert!(found.contains("/page/you%2Flooks") && !found.contains("admin%2F"), "{found}");
    let none = searched(&server, &adult, "you/account", "backup").await;
    assert!(none.contains("Nothing here matches that.") && !none.contains("admin%2F"), "{none}");
}

/// The administrator's pages are added to the library's, not put in their place.
#[tokio::test]
async fn the_librarys_pages_are_there_beside_them() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let (status, body) = page(&server, &token, "transcode-manager").await;
    assert_eq!(status, StatusCode::OK, "{body}");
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
async fn a_titles_details_are_edited_by_an_administrator_alone() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let id = server
        .db
        .write(|tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, added_at, updated_at)
                 VALUES (1, 'movie', 'm-Paper Lantern', 'Paper Lantern', 'paper lantern', 0, 0, 0)",
                [],
            )?;
            Ok::<_, wms_db::Error>(tx.last_insert_rowid())
        })
        .await
        .unwrap();
    let screen = format!("admin/title/{id}");
    let (status, body) = page(&server, &token, &screen).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("Paper Lantern") && body.contains("admin.title.save"), "{body}");
    let item = id.to_string();
    let (status, body) =
        command(&server, &token, "admin.title.save", &screen, Some(&item), json!({"title": "Paper Lanterns"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, body) = page(&server, &token, &screen).await;
    assert!(body.contains("Paper Lanterns"), "{body}");

    let owner = server.sign_in("owner").await;
    owner
        .create_account(&NewAccount {
            name: "adult".into(),
            password: Some(support::IntoSecret::into_secret(PASSWORD)),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let other = format!("Bearer {}", server.token("adult").await.expose());
    let (status, body) = page(&server, &other, &screen).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) =
        command(&server, &other, "admin.title.save", &screen, Some(&item), json!({"title": "Mine"})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
}

#[tokio::test]
async fn a_server_without_an_area_says_so() {
    let (server, app) = Server::start_admin(false, false).await;
    let token = owner_token(&server).await;
    for id in ["admin/logs", "admin/health", "admin/update", "admin/data", "admin/connect", "admin/notifications"] {
        let (status, body) = page(&server, &token, id).await;
        assert_eq!(status, StatusCode::OK, "{id}: {body}");
        assert!(body.contains("available on this server"), "{id} says it isn't on this server: {body}");
        let page = authored(&server, &app, &token, id).await.unwrap();
        assert!(!has_errors(&checked(&page)), "{id}");
    }
}

#[tokio::test]
async fn remote_access_says_how_safe_signing_in_is() {
    let (server, app) = Server::start_admin(false, true).await;
    let token = owner_token(&server).await;
    let guess = Credentials {
        name: "owner".into(),
        password: Some("not the password".into_secret()),
        code: None,
        device: "test".into(),
    };
    for _ in 0..5 {
        assert!(server.home().create_session(&guess).await.is_err());
    }
    let (status, body) = page(&server, &token, "admin/connect").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for words in ["Locked out until", "5 wrong tries", "Sign-ins refused in the last day", "with a password only"] {
        assert!(body.contains(words), "{words}: {body}");
    }
    let authored = authored(&server, &app, &token, "admin/connect").await.unwrap();
    assert!(!has_errors(&checked(&authored)));
}

#[tokio::test]
async fn a_command_runs_only_from_a_page_that_offered_it() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let (status, body) = command(&server, &token, "admin.p2p.check", "admin/connect", None, json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body.contains(r#""code":"not_offered""#), "{body}");
    // The first tab, remote access, is open: the private connections' buttons aren't on the page yet.
    let (status, _) = page(&server, &token, "admin/connect").await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = command(&server, &token, "admin.p2p.check", "admin/connect", None, json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, _) = page_on_tab(&server, &token, "admin/connect", "private").await;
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
        "settings.save",
        "admin/settings/general",
        Some("general"),
        json!({"serverName": "Hall", "markKind": "letter", "markText": "", "updateCheck": false, "lanDiscovery": false}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains(r#""refresh":true"#), "{body}");
    let settings = server.core.settings().await.unwrap();
    assert_eq!(settings.server_name, "Hall");
    assert!(!settings.update_check);
    assert!(!settings.lan_discovery);
    // What the contract refuses, the screen refuses: by the control it is about, in a 200, and the form stays open.
    let (status, body) = command(
        &server,
        &token,
        "settings.save",
        "admin/settings/general",
        Some("general"),
        json!({"ratingCountry": "not a country"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let answer: Value = serde_json::from_str(&body).unwrap();
    assert!(answer["errors"]["ratingCountry"].as_str().is_some_and(|w| !w.is_empty()), "{body}");
    assert!(answer.get("refresh").is_none(), "{body}");
    assert_eq!(server.core.settings().await.unwrap().rating_country, settings.rating_country);
}

#[tokio::test]
async fn finding_the_server_at_home_is_a_switch_on_the_general_settings() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let (status, body) = page(&server, &token, "admin/settings/general").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains(r#""name":"lanDiscovery""#), "{body}");
    assert!(server.core.settings().await.unwrap().lan_discovery, "on until it is turned off");
    let save = |on: bool| {
        command(
            &server,
            &token,
            "settings.save",
            "admin/settings/general",
            Some("general"),
            json!({"lanDiscovery": on}),
        )
    };
    assert_eq!(save(false).await.0, StatusCode::OK);
    assert!(!server.core.settings().await.unwrap().lan_discovery);
    page(&server, &token, "admin/settings/general").await;
    assert_eq!(save(true).await.0, StatusCode::OK);
    assert!(server.core.settings().await.unwrap().lan_discovery);
}

#[tokio::test]
async fn a_secret_never_reaches_a_page_and_left_empty_is_kept() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let (_, body) = page(&server, &token, "admin/settings/people").await;
    let pin = |body: &str| {
        let doc: Value = serde_json::from_str(body).unwrap();
        let mut found = None;
        find_control(&doc, "parentsPin", &mut found);
        found.unwrap_or_else(|| panic!("no PIN control: {body}"))
    };
    let control = pin(&body);
    assert_eq!(control["type"], "secret", "{control}");
    assert_eq!(control["input"], "pin", "{control}");
    assert!(control.get("value").is_none(), "{control}");
    assert!(control.get("hasValue").is_none_or(|v| v == false), "no PIN yet: {control}");
    let save = |pin: &'static str| {
        command(&server, &token, "settings.save", "admin/settings/people", Some("people"), json!({"parentsPin": pin}))
    };
    assert_eq!(save("4826").await.0, StatusCode::OK);
    assert!(server.core.settings().await.unwrap().parents_pin_set);
    let (_, body) = page(&server, &token, "admin/settings/people").await;
    let control = pin(&body);
    assert_eq!(control["hasValue"], true, "{control}");
    assert!(control.get("value").is_none(), "{control}");
    assert!(!body.contains("4826"), "the PIN is never in a page");
    // An untouched secret keeps the one stored.
    assert_eq!(save("").await.0, StatusCode::OK);
    assert!(server.core.settings().await.unwrap().parents_pin_set);
}

#[tokio::test]
async fn whether_devices_show_a_pin_is_chosen_beside_who_signs_in() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let (_, body) = page(&server, &token, "admin/settings/people").await;
    let mut control = None;
    find_control(&serde_json::from_str(&body).unwrap(), "pairingPin", &mut control);
    assert!(control.is_some(), "{body}");
    assert!(server.core.pairing_needs_pin());
    let off = json!({"pairingPin": false});
    let saved = command(&server, &token, "settings.save", "admin/settings/people", Some("people"), off).await;
    assert_eq!(saved.0, StatusCode::OK);
    assert!(!server.core.pairing_needs_pin());
}

/// The control named `name` anywhere in a rendered page.
fn find_control(json: &Value, name: &str, found: &mut Option<Value>) {
    match json {
        Value::Object(m) => {
            if let Some(c) = m.get("control").filter(|c| c["name"] == name) {
                *found = Some(c.clone());
            }
            m.values().for_each(|v| find_control(v, name, found));
        }
        Value::Array(a) => a.iter().for_each(|v| find_control(v, name, found)),
        _ => {}
    }
}

#[tokio::test]
async fn tabs_say_which_is_open_and_draw_only_it() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let (status, body) = page(&server, &token, "admin/logs").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains(r#""type":"Tabs""#) && body.contains(r#""selected":"all""#), "{body}");
    let (status, body) = page_on_tab(&server, &token, "admin/logs", "problems").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains(r#""selected":"problems""#), "{body}");
    assert!(body.contains("problem-lines") && !body.contains("all-lines"), "only the open tab is drawn: {body}");
}

#[tokio::test]
async fn one_piece_of_work_is_followed_through_the_log() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    tracing::info!(target: "p2p", session = "p2p-follow-me", "a device asked to connect");
    tracing::info!(target: "p2p", session = "p2p-someone-else", "another device asked");
    let (status, body) = page(&server, &token, "admin/logs").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("/page/admin%2Flogs%2Fkind%2Fp2p"), "{body}");
    let (status, body) = page(&server, &token, "admin/logs/kind/p2p").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("/page/admin%2Flogs%2Fsession%2Fp2p-follow-me") && body.contains("another device asked"));
    let (status, body) = page(&server, &token, "admin/logs/session/p2p-follow-me").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("a device asked to connect") && !body.contains("another device asked"), "{body}");
    for nothing in ["admin/logs/kind/made-up", "admin/logs/session/a$b", "admin/logs/else/x"] {
        assert_eq!(page(&server, &token, nothing).await.0, StatusCode::NOT_FOUND, "{nothing}");
    }
}

#[tokio::test]
async fn the_log_bundle_is_shown_before_it_is_made() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let (status, body) = page(&server, &token, "admin/logs").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body.contains(r#""type":"download""#) && body.contains("/api/v2/logs/bundle?days=3&sanitize=true"),
        "{body}"
    );
    assert!(body.contains("before packing") && body.contains("Paths, addresses and names are hidden"), "{body}");
    let (status, body) = page_on_tab(&server, &token, "admin/logs", "bundle-raw").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("days=3&sanitize=false") && body.contains("Only for someone you trust"), "{body}");
}

#[tokio::test]
async fn a_backup_is_sent_through_the_upload_and_checked_once() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let bare = token.trim_start_matches("Bearer ");
    let upload = "/api/v2/uploads?action=admin%2Fbackup%2Fbackup-file";
    // Not before the page offered it.
    let (status, _, body) =
        server.raw("POST", upload, Some(bare), Some(("application/zip", "not a real backup"))).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, body) = page(&server, &token, "admin/backup").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains(r#""type":"upload""#) && body.contains("backup-file"), "{body}");
    let (status, _, body) =
        server.raw("POST", upload, Some(bare), Some(("application/zip", "not a real backup"))).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = serde_json::from_str::<Value>(&body).unwrap()["upload"].as_str().unwrap().to_owned();
    let params = json!({"name": "backup-file", "upload": id});
    let (status, body) = command(&server, &token, "admin.backup.check", "admin/backup", None, params.clone()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Used once.
    let (status, body) = command(&server, &token, "admin.backup.check", "admin/backup", None, params).await;
    assert_eq!(status, StatusCode::GONE, "{body}");
    // An upload the page doesn't have.
    let other = "/api/v2/uploads?action=admin%2Fbackup%2Fsomething-else";
    let (status, _, body) = server.raw("POST", other, Some(bare), Some(("application/zip", "x"))).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
}

#[tokio::test]
async fn an_upload_of_the_wrong_type_is_refused_and_the_answer_is_read() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let bare = token.trim_start_matches("Bearer ");
    let upload = "/api/v2/uploads?action=admin%2Fbackup%2Fbackup-file";
    assert_eq!(page(&server, &token, "admin/backup").await.0, StatusCode::OK);
    // A body that is not taken is answered, and the answer arrives whole.
    let big = "x".repeat(2 << 20);
    let (status, _, body) = server.raw("POST", upload, Some(bare), Some(("text/html", big.as_str()))).await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{body}");
    assert!(body.contains("wrong_type"), "{body}");
    // A file ending in the page's list takes what is not named better.
    let (status, _, body) =
        server.raw("POST", upload, Some(bare), Some(("application/octet-stream; charset=x", "zip"))).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

/// A refusal of a file still arriving is read by the sender, not met with a reset (which Windows does when a server
/// answers over a body it hasn't read).
#[tokio::test]
async fn a_refused_backup_upload_is_answered_whole() {
    let (server, _) = Server::start_admin(true, true).await;
    // With an account made, someone who isn't signed in may not send a backup.
    let token = owner_token(&server).await;
    let bare = token.trim_start_matches("Bearer ");
    let big = "x".repeat(4 << 20);
    // It's refused before any of the body is read.
    let (status, _, body) =
        server.raw("POST", "/api/v2/backup/restore/upload", None, Some(("application/zip", big.as_str()))).await;
    assert!(matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN), "{status} {body}");
    // A signed-in person's too-large JSON is refused on the way in, and the answer comes whole.
    let (status, _, body) =
        server.raw("POST", "/api/v2/backup/restore/upload", Some(bare), Some(("application/zip", "tiny"))).await;
    assert_ne!(status, StatusCode::UNAUTHORIZED, "{body}");
    let huge = format!("{{\"screen\":\"{}\"}}", "x".repeat(4 << 20));
    let (status, _, body) =
        server.raw("POST", "/api/v2/commands/refresh", Some(bare), Some(("application/json", huge.as_str()))).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
}

#[tokio::test]
async fn only_a_few_files_wait_for_an_account() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let bare = token.trim_start_matches("Bearer ");
    let upload = "/api/v2/uploads?action=admin%2Fbackup%2Fbackup-file";
    assert_eq!(page(&server, &token, "admin/backup").await.0, StatusCode::OK);
    for _ in 0..4 {
        let (status, _, body) = server.raw("POST", upload, Some(bare), Some(("application/zip", "a"))).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (status, _, body) = server.raw("POST", upload, Some(bare), Some(("application/zip", "a"))).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert!(body.contains("too_many"), "{body}");
}

#[tokio::test]
async fn a_wrong_or_other_commands_ticket_is_gone_before_the_command_runs() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let bare = token.trim_start_matches("Bearer ");
    let upload = "/api/v2/uploads?action=admin%2Fbackup%2Fbackup-file";
    assert_eq!(page(&server, &token, "admin/backup").await.0, StatusCode::OK);
    let (_, _, body) = server.raw("POST", upload, Some(bare), Some(("application/zip", "not a real backup"))).await;
    let id = serde_json::from_str::<Value>(&body).unwrap()["upload"].as_str().unwrap().to_owned();
    // A ticket nobody made, and the ticket of another command: refused before either command runs.
    for (op, ticket) in [("admin.backup.check", "nonsense"), ("admin.confirm", id.as_str())] {
        let params = json!({"upload": ticket, "password": "wrong"});
        let (status, body) = command(&server, &token, op, "admin/backup", None, params).await;
        assert_eq!(status, StatusCode::GONE, "{body}");
        assert!(body.contains("upload_gone"), "{body}");
    }
    // The other command did not use it up.
    let params = json!({"name": "backup-file", "upload": id});
    let (status, body) = command(&server, &token, "admin.backup.check", "admin/backup", None, params).await;
    assert_eq!(status, StatusCode::OK, "{body}");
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
    // A wrong password is the password control's error, and the form stays open.
    let (status, body) =
        command(&server, &token, "admin.confirm", "admin/backup", None, json!({"password": "wrong"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains(r#""errors":{"password":"#), "{body}");
    let (status, body) =
        command(&server, &token, "admin.confirm", "admin/backup", None, json!({"password": PASSWORD})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // A folder that can't be used is the folder control's error.
    let (status, body) =
        command(&server, &token, "admin.backup.folder", "admin/backup", None, json!({"folder": "/nowhere/at/all"}))
            .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains(r#""errors":{"folder":"#), "{body}");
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
    // With no backup there is no button to delete one, so the command is not offered.
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body.contains("not_offered"), "{body}");
}

#[tokio::test]
async fn the_single_settings_are_saved_from_their_pages() {
    let (server, _) = Server::start_admin(false, false).await;
    let token = owner_token(&server).await;
    let owner = server.client().with_token(server.token("owner").await);
    let (status, body) = page(&server, &token, "admin/settings/converting").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Largest picture") && body.contains("x264Preset"), "{body}");
    let screen = "admin/settings/converting";
    let save = |params: Value| command(&server, &token, "settings.save", screen, Some("converting"), params);
    let (status, body) = save(json!({"maxHeight": 1080, "lowPower": true, "maxBitrate": "8M"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let now = owner.get_settings().await.unwrap().values;
    assert_eq!((&now["maxHeight"], &now["lowPower"], &now["maxBitrate"]), (&json!(1080), &json!(true), &json!("8M")));
    // What can't be kept is said beside its own control, and nothing of the form is saved.
    let (_, body) = save(json!({"crf": 99, "maxHeight": 720})).await;
    let answer: Value = serde_json::from_str(&body).unwrap();
    assert!(answer["errors"]["crf"].is_string(), "{body}");
    assert_eq!(owner.get_settings().await.unwrap().values["maxHeight"], json!(1080));

    // A key is saved, never shown, and taken away again.
    let screen = "admin/settings/metadata";
    page(&server, &token, screen).await;
    let key = json!({"tmdbKey": "a-secret-key"});
    let (status, body) = command(&server, &token, "settings.save", screen, Some("metadata"), key).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, body) = page(&server, &token, screen).await;
    assert!(!body.contains("a-secret-key") && body.contains("admin.settings.clearSecret"), "{body}");
    let gone = json!({"key": "tmdbKey"});
    let (status, body) = command(&server, &token, "admin.settings.clearSecret", screen, None, gone).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(owner.get_settings().await.unwrap().secrets_set.is_empty());
}

#[tokio::test]
async fn work_in_the_background_is_followed_and_stopped_from_its_page() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let (_, index) = page(&server, &token, "admin/settings").await;
    assert!(index.contains("admin%2Ftasks"), "{index}");
    assert!(index.contains(concat!("WittyMediaServer ", env!("CARGO_PKG_VERSION"))), "{index}");
    let (_, body) = page(&server, &token, "admin/tasks").await;
    assert!(body.contains("Nothing is running.") && body.contains("Housekeeping"), "{body}");

    let work = |progress: wms_core::Progress| async move {
        progress.report(Some(40), "Shelf 4 of 10");
        progress.stopped().await;
        Err::<String, _>(wms_core::Unfinished::Cancelled)
    };
    let task = server.core.start_task(wms_core::TaskSpec::new("sorting", "Sorting the shelves"), work).await.unwrap();
    let mut body = String::new();
    for _ in 0..100 {
        body = page(&server, &token, "admin/tasks").await.1;
        if body.contains("Shelf 4 of 10") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(body.contains("Sorting the shelves") && body.contains("40%"), "{body}");

    let id = json!({"id": task.id.to_string()});
    let (status, said) = command(&server, &token, "admin.tasks.cancel", "admin/tasks", None, id.clone()).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    for _ in 0..100 {
        body = page(&server, &token, "admin/tasks").await.1;
        if body.contains("Cancelled") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(body.contains("Canceled") && body.contains("Nothing is running."), "{body}");
    // The button went with the work.
    let (status, _) = command(&server, &token, "admin.tasks.cancel", "admin/tasks", None, id).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, said) = command(&server, &token, "admin.tasks.housekeeping", "admin/tasks", None, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{said}");
}

#[tokio::test]
async fn work_is_held_done_again_and_forgotten_from_the_pages_of_tasks() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    let work = |progress: wms_core::Progress| async move {
        progress.stopped().await;
        Err::<String, _>(wms_core::Unfinished::Cancelled)
    };
    let spec = wms_core::TaskSpec {
        can_pause: true,
        again: Some("{}".into()),
        ..wms_core::TaskSpec::new("housekeeping", "Clearing out")
    };
    let task = server.core.start_task(spec, work).await.unwrap();
    let id = json!({"id": task.id.to_string()});
    let act = async |on: &'static str, op: &'static str, params: Value| {
        page(&server, &token, on).await;
        let (status, said) = command(&server, &token, op, on, None, params).await;
        assert_eq!(status, StatusCode::OK, "{op}: {said}");
        page(&server, &token, on).await.1
    };
    let body = act("admin/tasks", "admin.tasks.pause", id.clone()).await;
    assert!(body.contains("Paused") && body.contains("admin.tasks.resume"), "{body}");
    let body = act("admin/tasks", "admin.tasks.resume", id.clone()).await;
    assert!(body.contains("admin.tasks.pause") && !body.contains("admin.tasks.resume"), "{body}");
    act("admin/tasks", "admin.tasks.cancel", id.clone()).await;
    let viewer = server.core.viewer(token.trim_start_matches("Bearer ")).await.unwrap().unwrap();
    for _ in 0..200 {
        if server.core.task(&viewer, task.id).await.unwrap().state == wms_core::TaskState::Cancelled {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let history = "admin/tasks/history";
    act("admin/tasks", "admin.tasks.retry", id.clone()).await;
    for _ in 0..200 {
        if !server.core.is_running("housekeeping") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let body = act(history, "admin.tasks.forget", id).await;
    assert!(!body.contains("Canceled") && body.contains("Done"), "{body}");
    let body = act(history, "admin.tasks.clear", json!({})).await;
    assert!(body.contains("Nothing has run yet."), "{body}");

    // With the history off the regular jobs are still there.
    let owner = server.sign_in("owner").await;
    let off = serde_json::from_value(json!({"values": {"activityEnabled": false}})).unwrap();
    owner.change_settings(&off).await.unwrap();
    let (_, body) = page(&server, &token, "admin/tasks").await;
    assert!(body.contains("The history is off") && body.contains("Housekeeping"), "{body}");
}

#[tokio::test]
async fn custom_agents_are_added_ordered_and_removed_on_their_pages() {
    let (server, _) = Server::start_admin(true, true).await;
    let token = owner_token(&server).await;
    page(&server, &token, "admin/agents/new").await;
    let new = json!({"name": "", "url": "http://films.example.test/{title}", "enabled": true, "kind-movies": true});
    let (status, answer) = command(&server, &token, "admin.agents.save", "admin/agents/new", None, new.clone()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(serde_json::from_str::<Value>(&answer).unwrap()["errors"]["name"].is_string(), "{answer}");
    for name in ["Film Club", "Film club!"] {
        let mut form = new.clone();
        form["name"] = name.into();
        form["header"] = "X-Key: hidden-key".into();
        page(&server, &token, "admin/agents/new").await;
        let (status, answer) = command(&server, &token, "admin.agents.save", "admin/agents/new", None, form).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert!(answer.contains("admin%2Fagents"), "{answer}");
    }
    let (_, body) = page(&server, &token, "admin/agents").await;
    assert!(body.contains("Film Club") && body.contains("admin%2Fagents%2Ffilm-club-2"), "{body}");
    let (status, body) = page(&server, &token, "admin/agents/film-club-2").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("X-Key") && !body.contains("hidden-key"), "{body}");

    // A change keeps the key; the second one is put first, then taken away.
    let mut form = new.clone();
    form["name"] = "Archive".into();
    let on = "admin/agents/film-club-2";
    let (status, answer) = command(&server, &token, "admin.agents.save", on, Some("film-club-2"), form).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let owner = server.sign_in("owner").await;
    let names = async || {
        let list = owner.list_metadata_agents().await.unwrap().agents;
        assert!(list.iter().all(|a| a.header_name.as_deref() == Some("X-Key")));
        list.into_iter().map(|a| a.name).collect::<Vec<_>>()
    };
    assert_eq!(names().await, ["Film Club", "Archive"]);
    page(&server, &token, on).await;
    command(&server, &token, "admin.agents.first", on, None, json!({"id": "film-club-2"})).await;
    assert_eq!(names().await, ["Archive", "Film Club"]);
    page(&server, &token, on).await;
    let (status, answer) =
        command(&server, &token, "admin.agents.remove", on, None, json!({"id": "film-club-2"})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(names().await, ["Film Club"]);
    assert_eq!(page(&server, &token, on).await.0, StatusCode::NOT_FOUND);
}
