// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Special features over the API: only an administrator adds, browses, takes off or searches, only allowed folders are
//! read, and only a free license makes a find downloadable.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;

use serde_json::json;
use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::*;
use wms_metadata::FixtureFetch;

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
    type Ask<'a> = (&'a str, &'a str, Option<(&'a str, &'a str)>);
    let asks: [Ask<'_>; 14] = [
        (
            "POST",
            "/api/v2/items/1/specials/downloads",
            Some(("application/json", r#"{"source":"internet-archive","ref":"a","file":"a.mp4"}"#)),
        ),
        ("GET", "/api/v2/specials/downloads", None),
        ("PUT", "/api/v2/specials/downloads/1", Some(("application/json", r#"{"action":"pause"}"#))),
        ("DELETE", "/api/v2/specials/downloads/1", None),
        ("GET", "/api/v2/specials/files", None),
        ("PUT", "/api/v2/libraries/1/auto-specials", Some(("application/json", r#"{"on":true}"#))),
        ("POST", "/api/v2/items/1/specials/find", None),
        ("GET", "/api/v2/specials/find/picture?source=internet-archive&ref=a", None),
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

#[tokio::test]
async fn nothing_is_searched_until_a_source_is_on_and_the_server_says_what_is_free() {
    let item = |license: Option<&str>| {
        let mut about = json!({});
        if let Some(license) = license {
            about["licenseurl"] = json!(license);
        }
        json!({ "metadata": about, "files": [{ "name": "clip.mp4", "source": "original", "size": "7" }] })
    };
    let fetch = Arc::new(
        FixtureFetch::new()
            .json(
                "advancedsearch.php",
                json!({ "response": { "docs": [
                    { "identifier": "unstated", "title": "Harbor Lights trailer" },
                    { "identifier": "free", "title": "Harbor Lights interview" },
                ]}}),
            )
            .json("metadata/unstated", item(None))
            .json("metadata/free", item(Some("https://creativecommons.org/publicdomain/zero/1.0/"))),
    );
    let server = Server::start_finding(fetch.clone()).await;
    let owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
    let input = LibraryInput {
        name: "Movies".into(),
        kind: LibraryKind::Movies,
        folders: vec![folder.path().to_string_lossy().into_owned()],
    };
    let library = owner.create_library(&input).await.unwrap().id;
    // The scan of the empty folder ends first: it would take what is added below for a file that has gone.
    for _ in 0..200 {
        let scan = owner.get_scan(&library).await.unwrap();
        if !scan.scanning && scan.result.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let library: i64 = library.parse().unwrap();
    let movie = server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, year, added_at, updated_at)
                 VALUES (?1, 'movie', 'harbor', 'Harbor Lights', 'harbor lights', 1999, 0, 0)",
                [library],
            )?;
            Ok::<_, wms_library::Error>(tx.last_insert_rowid())
        })
        .await
        .unwrap();
    let admin = server.token("owner").await;
    let find = format!("/api/v2/items/{movie}/specials/find");

    let (status, _, text) = server.raw("POST", &find, Some(admin.expose()), None).await;
    assert_eq!(status.as_u16(), 409, "{text}");
    assert!(fetch.requests().is_empty(), "off means nothing is asked");

    let on = r#"{"values":{"specialsArchive":true}}"#;
    let (status, _, text) =
        server.raw("PATCH", "/api/v2/settings", Some(admin.expose()), Some(("application/json", on))).await;
    assert!(status.is_success(), "{text}");
    let (status, _, text) = server.raw("POST", &find, Some(admin.expose()), None).await;
    assert_eq!(status.as_u16(), 200, "{text}");
    let found: serde_json::Value = serde_json::from_str(&text).unwrap();
    let free: Vec<(&str, bool)> = found["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| (h["ref"].as_str().unwrap(), h["downloadable"].as_bool().unwrap()))
        .collect();
    assert_eq!(free, [("free", true), ("unstated", false)]);
    assert!(fetch.requests().iter().all(|r| !r.url.contains("commons")), "that source is off");
}
