// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server says is in the language of whoever asks, or in the one it is set to: its pages, the menu, what a
//! command answers and what went wrong. What people typed and what media is called stays as it is.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::{Arc, LazyLock};

use http::{HeaderMap, StatusCode, header};
use serde_json::{Value, json};
use support::{PASSWORD, Server};
use witty_client_api::{
    Secret,
    types::{Confirmation, LibraryInput, LibraryKind, NewAccount, Role, SettingsChange},
};
use witty_screens::{Item, SourceError, SourceRequest, SourceResult};
use wms_notify::{Kind, Note};
use wms_screens::{Ask, BoxFuture, Screens, Source};
use wms_words::isolate;

/// Asks for a page or the menu as a device in this language does.
async fn ask(server: &Server, token: &str, path: &str, locale: &str) -> (HeaderMap, String) {
    ask_tab(server, token, path, locale, "").await
}

/// The same, with one of the page's tabs open.
async fn ask_tab(server: &Server, token: &str, path: &str, locale: &str, tab: &str) -> (HeaderMap, String) {
    let params = if tab.is_empty() { json!({}) } else { json!({"tab": tab}) };
    let device = json!({"platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100, "locale": locale, "params": params});
    let (status, headers, body) = server.json(path, &[("authorization", token)], &device.to_string()).await;
    assert_eq!(status, StatusCode::OK, "{path}: {body}");
    (headers, body)
}

/// Signs the owner in, with a library and a kid called what the server has words of its own for.
async fn house(server: &Server) -> (String, String) {
    let owner = server.owner().await;
    let folder = server.data.join("films");
    std::fs::create_dir(&folder).unwrap();
    let library = LibraryInput {
        name: "Music".into(),
        kind: LibraryKind::Movies,
        folders: vec![folder.to_str().unwrap().into()],
    };
    owner.create_library(&library).await.unwrap();
    let kid = NewAccount { name: "Remove".into(), password: None, role: Role::Kids, picture: None };
    let kid = owner.create_account(&kid).await.unwrap();
    (format!("Bearer {}", server.token("owner").await.expose()), kid.id)
}

async fn set_language(server: &Server, language: &str) {
    let change = SettingsChange { ui_language: Some(language.into()), ..SettingsChange::default() };
    server.sign_in("owner").await.change_settings(&change).await.unwrap();
}

fn tag(headers: &HeaderMap) -> &str {
    headers[header::ETAG].to_str().unwrap()
}

#[tokio::test]
async fn an_admin_page_is_in_the_language_of_the_device_and_leaves_names_alone() {
    let (server, _) = Server::start_admin(true, true).await;
    let (token, kid) = house(&server).await;
    let path = format!("/api/v2/screens/profiles%2F{kid}");
    let (english, body) = ask(&server, &token, &path, "en-GB").await;
    assert!(body.contains("What they see") && !body.contains('\u{2068}'), "{body}");
    assert_eq!(english[header::CONTENT_LANGUAGE], "en");

    let (german, body) = ask(&server, &token, &path, "de-AT").await;
    assert_eq!(german[header::CONTENT_LANGUAGE], "de");
    assert!(body.contains("Was sie sehen") && !body.contains("What they see"), "{body}");
    // The kid and the library are called what the German for "Remove" and "Music" would be.
    assert!(body.contains(r#""Remove""#) && !body.contains(r#""title":"Entfernen""#), "{body}");
    let (_, see) = ask_tab(&server, &token, &path, "de", "see").await;
    assert!(see.contains(r#""Music""#) && !see.contains(r#""Musik""#) && see.contains("Musik und Audio"), "{see}");
    // What a form sends back and where a button leads are the same.
    let (english, german) = (server_words(&ask(&server, &token, &path, "en").await.1), server_words(&body));
    assert_eq!(english, german);
}

#[tokio::test]
async fn only_words_change_with_the_language_on_every_page() {
    let (server, _) = Server::start_admin(true, true).await;
    let (token, _) = house(&server).await;
    for id in [
        "admin/settings/general",
        "admin/settings/people",
        "admin/backup",
        "admin/connect",
        "admin/data",
        "you/playing",
    ] {
        let path = format!("/api/v2/screens/{}", id.replace('/', "%2F"));
        let (_, english) = ask(&server, &token, &path, "en").await;
        for language in ["de", "ar"] {
            let (_, other) = ask(&server, &token, &path, language).await;
            assert_ne!(english, other, "{id} in {language}");
            assert_eq!(server_words(&english), server_words(&other), "{id} in {language}");
        }
        assert!(!english.contains(['\u{2068}', '\u{2069}']), "{id}: no marks where they aren't needed");
    }
}

/// Everything in a page that isn't for reading: ids, commands, routes and values.
fn server_words(page: &str) -> Vec<String> {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(all) => {
                for (name, v) in all {
                    if matches!(name.as_str(), "id" | "op" | "route" | "value" | "type" | "name" | "icon" | "kind") {
                        out.push(format!("{name} {v}"));
                    }
                    walk(v, out);
                }
            }
            Value::Array(all) => all.iter().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(&serde_json::from_str(page).unwrap(), &mut out);
    out
}

#[tokio::test]
async fn a_page_has_a_tag_of_its_own_in_each_language() {
    let (server, _) = Server::start_admin(true, true).await;
    let (token, _) = house(&server).await;
    let path = "/api/v2/screens/you%2Fdevices";
    let (english, _) = ask(&server, &token, path, "en").await;
    let (german, body) = ask(&server, &token, path, "de").await;
    assert_ne!(tag(&english), tag(&german));
    assert!(body.contains("Deine Geräte"), "{body}");
    assert_eq!(tag(&german), tag(&ask(&server, &token, path, "de-CH").await.0), "the same words, the same tag");

    let device = r#"{"platform":"web","formFactor":"web","width":1280,"height":800,"scalePercent":100,"locale":"de"}"#;
    let again = |etag: String| {
        let (server, token) = (&server, &token);
        async move { server.json(path, &[("authorization", token), ("if-none-match", &etag)], device).await.0 }
    };
    assert_eq!(again(tag(&german).to_owned()).await, StatusCode::NOT_MODIFIED);
    assert_eq!(again(tag(&english).to_owned()).await, StatusCode::OK, "the English one is not what was asked for");
}

/// Every shelf there is, with the same film in it.
struct Films;

impl Source for Films {
    fn types(&self) -> &[&'static str] {
        static TYPES: LazyLock<Vec<&'static str>> =
            LazyLock::new(|| witty_screens::catalogue::catalogue().sources.iter().map(|s| s.kind.as_str()).collect());
        &TYPES
    }

    fn items<'a>(&'a self, _: &'a Ask, _: SourceRequest) -> BoxFuture<'a, Result<SourceResult, SourceError>> {
        let film = Item { id: "7".into(), title: "Settings".into(), subtitle: "Delete".into(), ..Item::default() };
        Box::pin(async { Ok(SourceResult { items: vec![film], total: 1, ..SourceResult::default() }) })
    }
}

#[tokio::test]
async fn a_browse_page_says_its_own_words_and_leaves_titles_alone() {
    let server = Server::start().await;
    let (token, _) = house(&server).await;
    let screens = Screens::builder(server.core.clone()).source(Arc::new(Films)).build();
    let viewer = server.core.viewer(token.trim_start_matches("Bearer ")).await.unwrap().unwrap();
    let library = server.core.libraries(&viewer).await.unwrap()[0].id;
    let ask = |locale: &str| Ask {
        viewer: viewer.clone(),
        platform: "web".into(),
        form_factor: "web".into(),
        width: 1280,
        height: 800,
        scale_percent: 100,
        locale: locale.into(),
        capabilities: Vec::new(),
        native_views: Vec::new(),
        params: [("library".to_owned(), library.to_string())].into(),
        away: None,
        reached: None,
        server: wms_screens::ServerCan::default(),
        clock: wms_screens::PersonClock::default(),
        kept: wms_screens::Kept::default(),
    };
    for (page, english, german) in [("home", "Recently added", "Zuletzt hinzugefügt"), ("library", "Music", "Music")] {
        let shown = String::from_utf8(screens.page(ask("en"), page).await.unwrap().json).unwrap();
        assert!(shown.contains(english), "{page}: {shown}");
        let rendered = screens.page(ask("de"), page).await.unwrap();
        assert_eq!(rendered.language, "de");
        let shown = String::from_utf8(rendered.json).unwrap();
        assert!(shown.contains(german), "{page}: {shown}");
        assert!(shown.contains(r#""Settings""#) && !shown.contains("Einstellungen"), "{page}: {shown}");
        assert!(shown.contains(r#""Delete""#) && !shown.contains("Löschen"), "{page}: {shown}");
        assert!(!shown.contains("Musik"), "{page}: {shown}");
    }
    // In Arabic a name inside a sentence keeps its own direction, and one that stands alone needs no marks.
    let rendered = screens.page(ask("ar"), "library").await.unwrap();
    assert!(String::from_utf8(rendered.json).unwrap().contains(r#""Settings""#));
}

#[tokio::test]
async fn the_menu_is_in_the_language_too() {
    let server = Server::start().await;
    let (token, _) = house(&server).await;
    let (headers, body) = ask(&server, &token, "/api/v2/menu", "de").await;
    assert_eq!(headers[header::CONTENT_LANGUAGE], "de");
    assert!(body.contains("Startseite") && body.contains("Einstellungen"), "{body}");
    assert!(
        body.contains(r#""Music""#) && !body.contains("Musik"),
        "a library is called what somebody called it: {body}"
    );
}

#[tokio::test]
async fn what_went_wrong_is_said_in_german() {
    let server = Server::start().await;
    let (token, _) = house(&server).await;
    let file = server.data.join("a file");
    std::fs::write(&file, "").unwrap();
    let path = format!("/api/v2/fs?path={}", file.to_str().unwrap().replace(' ', "%20"));
    let asked = |languages: &'static str| {
        let (server, token, path) = (&server, &token, &path);
        async move {
            let headers = [("authorization", token.as_str()), ("accept-language", languages)];
            let (status, headers, body) = server.bytes("GET", path, None, &headers, "".into()).await;
            (status, headers, serde_json::from_slice::<Value>(&body).unwrap())
        }
    };
    let (status, _, english) = asked("en").await;
    let (same, headers, german) = asked("fy, de-DE;q=0.9, en;q=0.5").await;
    assert_eq!(status, same);
    assert_eq!(english["detail"], "That's a file, not a folder.");
    assert_eq!(german["detail"], "Das ist eine Datei, kein Ordner.");
    assert_eq!((&german["code"], &german["field"]), (&english["code"], &english["field"]));
    assert_eq!(headers[header::CONTENT_LANGUAGE], "de");
    assert!(headers.get_all(header::VARY).iter().any(|v| v == "accept-language"), "{headers:?}");
}

#[tokio::test]
async fn the_language_the_server_is_set_to_wins() {
    let (server, _) = Server::start_admin(true, true).await;
    let (token, _) = house(&server).await;
    assert_eq!(server.client().get_server().await.unwrap().ui_language, "", "each device has its own");
    set_language(&server, "de").await;
    assert_eq!(server.client().get_server().await.unwrap().ui_language, "de", "told before signing in");
    let (headers, body) = ask(&server, &token, "/api/v2/screens/you%2Fdevices", "fr").await;
    assert_eq!(headers[header::CONTENT_LANGUAGE], "de");
    assert!(body.contains("Deine Geräte"), "{body}");
    let (_, headers, _) = server.bytes("GET", "/api/v2/me", None, &[("accept-language", "fr")], "".into()).await;
    assert_eq!(headers[header::CONTENT_LANGUAGE], "de", "and what went wrong");
    set_language(&server, "").await;
    let (headers, _) = ask(&server, &token, "/api/v2/screens/you%2Fdevices", "fr").await;
    assert_eq!(headers[header::CONTENT_LANGUAGE], "fr");
}

#[tokio::test]
async fn only_a_language_there_is_can_be_chosen() {
    let server = Server::start().await;
    let owner = server.owner().await;
    for language in ["", "en", "de", "pt-BR", "zh"] {
        let change = SettingsChange { ui_language: Some(language.into()), ..SettingsChange::default() };
        assert_eq!(owner.change_settings(&change).await.unwrap().ui_language, language);
    }
    for language in ["tlh", "pt", "DE", "../de"] {
        let change = SettingsChange { ui_language: Some(language.into()), ..SettingsChange::default() };
        assert!(owner.change_settings(&change).await.is_err(), "{language}");
        assert_eq!(owner.get_settings().await.unwrap().ui_language, "zh", "{language} changed nothing");
    }
}

#[tokio::test]
async fn a_command_answers_in_the_language() {
    let (server, _) = Server::start_admin(true, true).await;
    let (token, kid) = house(&server).await;
    // The password isn't typed twice the same, which the form is told.
    let page = format!("profiles/{kid}");
    ask(&server, &token, &format!("/api/v2/screens/profiles%2F{kid}"), "de").await;
    let sent = json!({"screen": page, "item": null, "params": {"password": PASSWORD, "again": "another one"}});
    let headers = [("authorization", token.as_str()), ("accept-language", "de")];
    let (status, headers, body) = server.json("/api/v2/commands/profiles.password", &headers, &sent.to_string()).await;
    assert_eq!(headers[header::CONTENT_LANGUAGE], "de", "{status} {body}");
}

#[tokio::test]
async fn a_notice_is_read_in_german_and_by_someone_else_in_english() {
    let (server, _) = Server::start_admin(true, true).await;
    let (token, _) = house(&server).await;
    let owner = server.sign_in("owner").await;
    owner.confirm_me(&Confirmation { password: Secret::new(PASSWORD), code: None }).await.unwrap();
    let me: i64 = owner.get_me().await.unwrap().id.parse().unwrap();
    let ben =
        NewAccount { name: "Ben".into(), password: Some(Secret::new(PASSWORD)), role: Role::Admin, picture: None };
    let ben: i64 = owner.create_account(&ben).await.unwrap().id.parse().unwrap();
    let bens = format!("Bearer {}", server.token("Ben").await.expose());
    let mut note = Note::new(Kind::Server, "Choose at least one folder.");
    note.body = format!("Update to {}", isolate("Settings"));
    server.notify.as_ref().unwrap().notes().send(&[me, ben], note, "").await.unwrap();

    let (german, english) = (
        ("Wähle mindestens einen Ordner.", "Auf Settings aktualisieren"),
        ("Choose at least one folder.", "Update to Settings"),
    );
    for (token, language, (title, body)) in [(&token, "de", german), (&bens, "en", english)] {
        let headers = [("authorization", token.as_str()), ("accept-language", language)];
        let (_, _, answer) = server.bytes("GET", "/api/v2/me/notifications", None, &headers, "".into()).await;
        let list: Value = serde_json::from_slice(&answer).unwrap();
        let one = &list["notifications"][0];
        assert_eq!((one["title"].as_str(), one["body"].as_str()), (Some(title), Some(body)), "{list}");
        for path in ["/api/v2/screens/you%2Fnotifications", "/api/v2/screens/admin%2Fnotifications"] {
            let (_, page) = ask(&server, token, path, language).await;
            assert!(page.contains(title) && page.contains(body), "{path} in {language}: {page}");
            assert!(!page.contains(['\u{2068}', '\u{2069}']), "{path} in {language}");
        }
    }
}
