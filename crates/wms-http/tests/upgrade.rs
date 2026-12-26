// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Bringing an earlier server's data over during setup, end to end, with made-up data.

#![allow(clippy::unwrap_used)]

mod support;

use std::{path::Path, time::Duration};

use bytes::Bytes;
use serde_json::{Value, json};
use support::{PASSWORD, Server};
use wms_db::rusqlite::Connection;

const SCHEMA: &str = include_str!("../../wms-library/src/bring/go_fixtures/0.9.5.sql");

/// An old data folder: an administrator, a child, one library of one movie that the child is part way through.
fn old_data(data: &Path, movies: &Path, second: &str) {
    let folder = movies.to_str().unwrap();
    let file = movies.join("The Quiet Harbor (2001).mp4");
    std::fs::write(&file, b"made up").unwrap();
    let c = Connection::open(data.join("wms.db")).unwrap();
    c.execute_batch(SCHEMA).unwrap();
    c.execute_batch(&format!(
        "INSERT INTO settings (key, value) VALUES ('serverName', 'Attic');
         INSERT INTO users (id, name, is_admin, kind, restrictions) VALUES (1, 'ada', 1, 'adult', ''),
            (2, '{second}', 0, 'kids', '');
         INSERT INTO libraries (id, name, type) VALUES (1, 'Movies', 'movies'), (2, 'Gone', 'movies');
         INSERT INTO library_paths (id, library_id, path) VALUES (1, 1, '{folder}'), (2, 2, '/no/such/folder');
         INSERT INTO items (id, library_id, kind, path, title, year, missing)
            VALUES (1, 1, 'video', '{}', 'The Quiet Harbor', 2001, 0);
         INSERT INTO progress (user_id, item_id, position_sec, watched, updated_at) VALUES (2, 1, 0, 1, 1700000000);",
        file.to_str().unwrap()
    ))
    .unwrap();
}

async fn ask(server: &Server, method: &str, path: &str, code: Option<&str>, body: Option<Value>) -> (u16, Value) {
    let mut headers = vec![("content-type", "application/json")];
    headers.extend(code.map(|c| ("x-setup-code", c)));
    let body = body.map_or_else(Bytes::new, |b| Bytes::from(b.to_string()));
    let (status, _, text) = server.bytes(method, path, None, &headers, body).await;
    (status.as_u16(), serde_json::from_slice(&text).unwrap_or(Value::Null))
}

fn start() -> Value {
    json!({ "settings": true, "people": true, "libraries": true, "history": true,
            "admin": "1", "adminName": "ada", "password": PASSWORD })
}

async fn finished(server: &Server, code: &str) -> Value {
    for _ in 0..600 {
        let (status, view) = ask(server, "GET", "/api/v2/upgrade", Some(code), None).await;
        assert_eq!(status, 200, "{view}");
        if view["state"] != "running" {
            return view;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("it never finished")
}

#[tokio::test]
async fn nothing_is_told_without_the_setup_code_and_the_import_leaves_the_old_files() {
    let server = Server::start_scanning_unset().await;
    let movies = tempfile::tempdir().unwrap();
    let data = server.data_folder().to_owned();
    let (_, view) = ask(&server, "GET", "/api/v2/upgrade", None, None).await;
    assert_eq!(view, json!({ "found": false, "state": "none" }));
    old_data(&data, movies.path(), "kim");
    let before = std::fs::read(data.join("wms.db")).unwrap();

    let (_, view) = ask(&server, "GET", "/api/v2/upgrade", None, None).await;
    assert_eq!(view, json!({ "found": true, "state": "waiting" }));
    for (method, path, body) in
        [("GET", "/api/v2/upgrade/download", None), ("POST", "/api/v2/upgrade/start", Some(start()))]
    {
        let (status, answer) = ask(&server, method, path, None, body.clone()).await;
        assert_eq!((status, answer["code"].as_str()), (403, Some("setup_code")), "{path}: {answer}");
        let (status, answer) = ask(&server, method, path, Some("WRONG"), body).await;
        assert!(status >= 400 && answer["code"] != "ok", "{path}: {answer}");
    }

    let code = server.core.setup_code().to_owned();
    let (status, view) = ask(&server, "GET", "/api/v2/upgrade", Some(&code), None).await;
    assert_eq!(status, 200, "{view}");
    assert_eq!(view["old"]["serverName"], "Attic");
    assert_eq!(view["old"]["libraries"][1]["folders"][0]["there"], false);
    let (status, headers, zip) =
        server.bytes("GET", "/api/v2/upgrade/download", None, &[("x-setup-code", &code)], Bytes::new()).await;
    assert_eq!(status, 200);
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(&zip[..2], b"PK");

    let (status, answer) = ask(&server, "POST", "/api/v2/upgrade/start", Some(&code), Some(start())).await;
    assert_eq!(status, 204, "{answer}");
    let view = finished(&server, &code).await;
    assert_eq!(view["state"], "done", "{view}");
    let report = &view["report"];
    let seen = server.db.read(|c| {
        let mut q = c.prepare("SELECT i.kind || ' ' || i.title || ' ' || COALESCE(f.path, '-') || ' ' || i.missing || i.hidden FROM items i LEFT JOIN media_files f ON f.item_id = i.id")?;
        let all = q.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        Ok::<_, wms_db::Error>(all)
    });
    eprintln!("SEEN {:?} {}", seen.await.unwrap(), movies.path().display());
    let came = (&report["libraries"], &report["people"], &report["found"], &report["watched"]);
    assert_eq!(came, (&json!(1), &json!(2), &json!(1), &json!(1)), "{report}");
    assert_eq!(report["librariesLeft"], json!(["Gone"]));
    server.sign_in("ada").await;
    assert_eq!(std::fs::read(data.join("wms.db")).unwrap(), before);
    assert!(!data.join("from-go").exists());
    // Once there is an account, the old data isn't given out again.
    let (status, _) = ask(&server, "GET", "/api/v2/upgrade/download", Some(&code), None).await;
    assert_eq!(status, 409);
}

#[tokio::test]
async fn an_import_that_fails_leaves_the_server_as_it_was() {
    let server = Server::start_scanning_unset().await;
    let movies = tempfile::tempdir().unwrap();
    let data = server.data_folder().to_owned();
    // Two people of one name: the last step refuses them.
    old_data(&data, movies.path(), "ada");
    let code = server.core.setup_code().to_owned();
    let (status, answer) = ask(&server, "POST", "/api/v2/upgrade/start", Some(&code), Some(start())).await;
    assert_eq!(status, 204, "{answer}");
    let view = finished(&server, &code).await;
    assert_eq!(view["state"], "failed", "{view}");
    assert!(server.core.setup_required().await.unwrap());
    let left = server.db.read(|c| {
        let n = c.query_row("SELECT (SELECT COUNT(*) FROM libraries) + (SELECT COUNT(*) FROM items)", [], |r| {
            r.get::<_, i64>(0)
        })?;
        Ok::<_, wms_db::Error>(n)
    });
    assert_eq!(left.await.unwrap(), 0);
    assert!(data.join("wms.db").is_file());
}

#[tokio::test]
async fn guessing_the_setup_code_is_slowed_down() {
    let server = Server::start().await;
    old_data(server.data_folder(), tempfile::tempdir().unwrap().path(), "kim");
    let mut slowed = false;
    for _ in 0..40 {
        let (status, _) = ask(&server, "GET", "/api/v2/upgrade", Some("WRONG"), None).await;
        slowed |= status == 429;
    }
    assert!(slowed);
}
