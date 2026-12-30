// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The routes that look into the server's folders, asked by someone who means harm: other people's accounts, other web
//! sites, odd paths and odd names.

#![allow(clippy::unwrap_used)]

mod support;

use bytes::Bytes;
use http::StatusCode;
use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::{Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// Every route that takes a path or acts on folders, with a body it would take.
fn routes(path: &str) -> Vec<(&'static str, String, Bytes)> {
    let encoded: String = path.bytes().map(|b| format!("%{b:02X}")).collect();
    let make = serde_json::json!({ "path": path, "name": "Made" }).to_string();
    vec![
        ("GET", format!("/api/v2/fs?path={encoded}"), Bytes::new()),
        ("GET", format!("/api/v2/fs?path={encoded}&asAdmin=true"), Bytes::new()),
        ("GET", format!("/api/v2/fs/look?path={encoded}"), Bytes::new()),
        ("POST", "/api/v2/fs/folder".into(), make.into()),
        ("POST", "/api/v2/fs/admin".into(), Bytes::new()),
        ("DELETE", "/api/v2/fs/admin".into(), Bytes::new()),
        ("POST", "/api/v2/fs/pick".into(), Bytes::new()),
    ]
}

#[tokio::test]
async fn only_an_administrator_gets_an_answer_and_nobody_else_learns_what_is_there() {
    let root = tempfile::tempdir().unwrap();
    let server = Server::start().await;
    let owner = server.owner().await;
    for (name, role) in [("adult", Role::Adult), ("kid", Role::Kids)] {
        let new = NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None };
        owner.create_account(&new).await.unwrap();
    }
    let json = [("content-type", "application/json")];
    for who in [None, Some("adult"), Some("kid")] {
        let token = match who {
            Some(name) => Some(server.token(name).await),
            None => None,
        };
        let token = token.as_ref().map(|t| t.expose().to_owned());
        let want = if who.is_some() { StatusCode::FORBIDDEN } else { StatusCode::UNAUTHORIZED };
        let there = root.path().to_str().unwrap();
        for (path, other) in routes(there).into_iter().zip(routes("/not/there/at/all")) {
            let ((method, uri, body), (_, elsewhere, none)) = (path, other);
            let first = server.bytes(method, &uri, token.as_deref(), &json, body).await;
            let second = server.bytes(method, &elsewhere, token.as_deref(), &json, none).await;
            assert_eq!((first.0, second.0), (want, want), "{who:?} {method} {uri}");
            assert_eq!(first.2, second.2, "the answer doesn't say whether the folder is there: {method} {uri}");
        }
    }
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0, "nothing was made");
}

#[tokio::test]
async fn another_web_site_can_do_nothing_with_an_administrators_browser() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().to_str().unwrap();
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = asked.clone();
    let server = Server::start_built(move |app| {
        app.folder_rights(move |_| {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            wms_http::Raising::Unavailable
        })
    })
    .await;
    let owner = server.owner().await;
    let values = [("foldersReadOnly".to_owned(), serde_json::Value::Bool(false))].into_iter().collect();
    owner.change_settings(&SettingsChange { values: Some(values), ..Default::default() }).await.unwrap();
    let token = server.token("owner").await;
    let page = format!("http://{}", server.address);
    let own = [("origin", page.as_str())];
    let kept = server.bytes("POST", "/api/v2/sessions/cookie", Some(token.expose()), &own, Bytes::new()).await;
    let set = kept.1.get("set-cookie").unwrap().to_str().unwrap().to_owned();
    assert!(set.contains("SameSite=Strict") && set.contains("HttpOnly"), "{set}");
    let cookie = set.split(';').next().unwrap();

    // The browser adds the cookie; the page is another one, has no origin, or doesn't say.
    for origin in [Some("https://evil.example"), Some("null"), Some("http://127.0.0.1:1"), None] {
        let mut headers = vec![("cookie", cookie), ("content-type", "text/plain")];
        headers.extend(origin.map(|o| ("origin", o)));
        for (method, uri, body) in routes(path) {
            let (status, answer, _) = server.bytes(method, &uri, None, &headers, body).await;
            assert!(!answer.contains_key("access-control-allow-origin"), "no page elsewhere may read {uri}");
            if method != "GET" {
                assert_eq!(status, StatusCode::UNAUTHORIZED, "{origin:?} {method} {uri}");
            }
        }
    }
    // The cookie itself works: the server's own page is let in.
    let own = [("cookie", cookie), ("origin", page.as_str())];
    assert_eq!(server.bytes("DELETE", "/api/v2/fs/admin", None, &own, Bytes::new()).await.0, StatusCode::NO_CONTENT);
    // A name of the page's own that leads to this computer isn't this computer.
    let rebound = [("host", "evil.example"), ("origin", "http://evil.example"), ("cookie", cookie)];
    let (status, _, _) = server.bytes("POST", "/api/v2/fs/admin", None, &rebound, Bytes::new()).await;
    assert_ne!(status, StatusCode::NO_CONTENT);
    assert_eq!(asked.load(std::sync::atomic::Ordering::Relaxed), 0, "the system was never asked for its administrator");
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0, "nothing was made");
}

#[tokio::test]
async fn odd_paths_are_refused_or_mean_just_what_they_say() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path().canonicalize().unwrap();
    std::fs::create_dir_all(base.join("shown/in")).unwrap();
    std::fs::write(base.join("file.mkv"), "x").unwrap();
    let base = base.to_str().unwrap();
    let server = Server::start().await;
    let owner = server.owner().await;
    let list = async |path: &str| {
        owner.list_folder(&ListFolderQuery { path: Some(path.to_owned()), ..Default::default() }).await
    };
    for relative in ["shown", "../shown", "..", ".", "~", "file:///", "C:shown", "%2Fetc", "-rf", "$(id)", "`id`"] {
        assert_eq!(code(list(relative).await), "invalid", "{relative}");
    }
    assert_eq!(code(list(&format!("{base}/shown\0/in")).await), "invalid", "a NUL ends no path early");
    assert_eq!(code(list(&format!("{base}/file.mkv")).await), "invalid");
    // Encoded once more than a browser does, they are letters of a name, not separators.
    for name in ["shown%2Fin", "shown%252Fin", "%2e%2e", "..%2fshown", "shown%00"] {
        assert_eq!(code(list(&format!("{base}/{name}")).await), "not_found", "{name}");
    }
    // The way up is worked out by the system, and the answer says where that is.
    assert_eq!(list(&format!("{base}/shown/in/../..")).await.unwrap().path, base);
    let long = format!("{base}/{}", "a/".repeat(20_000));
    assert!(list(&long).await.is_err());

    // From another device no path makes the server sign in on another machine.
    let away = server.home().with_token(server.token("owner").await);
    for path in ["//evil/share", "\\\\evil\\share", " \\\\?\\UNC\\evil\\s", "\\\\.\\pipe\\x", "/\\evil/share"] {
        let asked = ListFolderQuery { path: Some(path.into()), ..Default::default() };
        assert_eq!(code(away.list_folder(&asked).await), "other_machine", "{path}");
        assert_eq!(code(away.look_folder(&LookFolderQuery { path: path.into(), kind: None }).await), "other_machine");
        let make = NewFolder { path: path.into(), name: "New".into() };
        assert_eq!(code(away.make_folder(&make).await), "other_machine");
    }
}

#[tokio::test]
async fn a_new_folder_is_made_only_in_the_folder_that_was_named() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path().join("in");
    std::fs::create_dir(&base).unwrap();
    let server = Server::start().await;
    let owner = server.owner().await;
    let values = [("foldersReadOnly".to_owned(), serde_json::Value::Bool(false))].into_iter().collect();
    owner.change_settings(&SettingsChange { values: Some(values), ..Default::default() }).await.unwrap();
    for name in ["..", "../out", "a/../../out", "..\\out", "/out", ".hid", "a\0b", "a\r\nb", "x\u{202e}gpj.exe", " "] {
        let new = NewFolder { path: base.to_str().unwrap().into(), name: name.into() };
        assert_eq!(code(owner.make_folder(&new).await), "invalid", "{name:?}");
    }
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    assert_eq!(std::fs::read_dir(&base).unwrap().count(), 0);
    // What a shell or a program would act on is only a name.
    for name in ["-rf", "$(touch x)", "a; b", "' OR 1=1 --", "<script>alert(1)</script".trim_end_matches("</script")] {
        let new = NewFolder { path: base.to_str().unwrap().into(), name: name.into() };
        if !cfg!(windows) {
            assert!(owner.make_folder(&new).await.unwrap().path.ends_with(name), "{name}");
        }
    }
}

/// Names come out as they are, in JSON, which no browser runs or guesses to be a page.
#[cfg(unix)]
#[tokio::test]
async fn names_of_files_are_data_and_nothing_is_said_of_where_a_link_goes_but_its_path() {
    let root = tempfile::tempdir().unwrap();
    let base = root.path().canonicalize().unwrap();
    let odd =
        ["<img src=x onerror=alert(1)>.mkv", "a\"b'c&.mkv", "line\nbreak.mkv", "Clip \u{202e}vkm.exe", "\\..\\up.mkv"];
    for name in odd {
        std::fs::write(base.join(name), "").unwrap();
    }
    std::os::unix::fs::symlink("/etc", base.join("away")).unwrap();
    std::os::unix::fs::symlink(base.join("round"), base.join("round")).unwrap();
    let server = Server::start().await;
    let owner = server.owner().await;
    let path = base.to_str().unwrap();
    let query = ListFolderQuery { path: Some(path.into()), ..Default::default() };
    let listing = owner.list_folder(&query).await.unwrap();
    for name in odd {
        assert!(listing.entries.iter().any(|e| e.name == name && !e.dir), "{name:?}");
    }
    let away = listing.entries.iter().find(|e| e.name == "away").unwrap();
    assert!(away.dir && away.link.is_some() && away.items.is_none(), "it says it leads out: {away:?}");
    let encoded: String = path.bytes().map(|b| format!("%{b:02X}")).collect();
    let token = server.token("owner").await;
    let (status, headers, body) =
        server.raw("GET", &format!("/api/v2/fs?path={encoded}"), Some(token.expose()), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers["content-type"].to_str().unwrap().starts_with("application/json"));
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert!(!body.contains('\n'), "a line break in a name stays in its text");
}
