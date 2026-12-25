// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! One title, several versions, over the API: which copy plays, one place for all of them, and who gets none. Only media
//! made here, and nothing is ever played.

#![allow(clippy::unwrap_used)]

mod support;

use std::path::Path;

use serde_json::{Value, json};
use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::*;

fn make_film(ffmpeg: &Path, to: &Path, size: &str) {
    let picture = format!("testsrc=size={size}:rate=5");
    let mut command = std::process::Command::new(ffmpeg);
    command.args(["-v", "error", "-y", "-f", "lavfi", "-i", &picture, "-t", "2", "-c:v", "libx264", "-pix_fmt"]);
    command.args(["yuv420p", "-preset", "ultrafast"]).arg(to);
    let out = support::run_timed(command, 60);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

async fn call(server: &Server, method: &str, path: &str, token: &str, body: Option<Value>) -> (u16, Value) {
    let body = body.map(|b| b.to_string());
    let body = body.as_deref().map(|b| ("application/json", b));
    let (status, _, text) = server.raw(method, &format!("/api/v2{path}"), Some(token), body).await;
    (status.as_u16(), serde_json::from_str(&text).unwrap_or(Value::Null))
}

#[tokio::test]
async fn the_copy_that_suits_the_device_plays_and_a_child_gets_none_through_another() {
    let Some(server) = Server::start_media().await else { return };
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ffmpeg = wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap().ffmpeg;
    let (small, large) = (folder.path().join("lantern small.mp4"), folder.path().join("lantern large.mp4"));
    make_film(&ffmpeg, &small, "1280x720");
    make_film(&ffmpeg, &large, "1920x1080");
    let paths = [small, large].map(|p| p.to_string_lossy().into_owned());
    let [small, large] = server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Movies', 'movies', 0)", [])?;
            let add = |path: &str| -> i64 {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, year, runtime_ms, added_at, updated_at)
                     VALUES (1, 'movie', ?1, 'Lantern', 'lantern', 2020, 2000, 0, 0)",
                    [path],
                )
                .unwrap();
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1, 0)",
                    wms_db::rusqlite::params![id, path],
                )
                .unwrap();
                id
            };
            Ok::<_, wms_library::Error>([add(&paths[0]), add(&paths[1])])
        })
        .await
        .unwrap();

    let (status, found) = call(&server, "GET", "/admin/versions", token, None).await;
    assert_eq!(status, 200, "{found}");
    assert_eq!(found["likely"][0]["copies"].as_array().unwrap().len(), 2, "{found}");
    assert_eq!(found["joined"].as_array().unwrap().len(), 0, "nothing is joined unasked");
    let ids = json!({ "ids": [small.to_string(), large.to_string()] });
    let (status, said) = call(&server, "POST", "/admin/versions", token, Some(ids)).await;
    assert_eq!(status, 204, "{said}");

    let (_, profiles) = call(&server, "GET", "/playback/profiles", token, None).await;
    let web = profiles["profiles"].as_array().unwrap().iter().find(|p| p["id"] == "web").unwrap()["device"].clone();
    let play = async |who: &str, id: i64, mut body: Value| {
        body["device"] = web.clone();
        call(&server, "POST", &format!("/items/{id}/playback"), who, Some(body)).await
    };
    let chosen = async |body: Value| {
        let (status, played) = play(token, small, body).await;
        assert_eq!(status, 201, "{played}");
        played["version"].as_str().unwrap().parse::<i64>().unwrap()
    };
    assert_eq!(chosen(json!({ "screenHeight": 1080 })).await, large);
    assert_eq!(chosen(json!({ "screenHeight": 720 })).await, small);
    assert_eq!(chosen(json!({ "screenHeight": 1080, "quality": "h720-b4000" })).await, small);
    // A person's own pick, the main file included.
    assert_eq!(chosen(json!({ "screenHeight": 720, "version": large.to_string() })).await, large);
    assert_eq!(chosen(json!({ "screenHeight": 1080, "version": small.to_string() })).await, small);
    let (status, _) = play(token, small, json!({ "version": "99999" })).await;
    assert_eq!(status, 404);

    // One place for both.
    let place = Some(json!({ "positionMs": 1000 }));
    let (status, said) = call(&server, "PUT", &format!("/items/{large}/progress"), token, place).await;
    assert_eq!(status, 204, "{said}");
    let (_, kept) = call(&server, "GET", &format!("/items/{small}/progress"), token, None).await;
    assert_eq!(kept["positionMs"], 1000, "{kept}");

    // A child who may not have one copy has none, by either number.
    let kid = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let limits = owner.get_limits(&kid.id).await.unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 12, unrated: true }), ..limits };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    let kid = server.token("Little").await;
    let kid = kid.expose();
    let (status, _) = call(&server, "GET", &format!("/items/{small}"), kid, None).await;
    assert_eq!(status, 200, "allowed before");
    let (status, _) = call(&server, "GET", "/admin/versions", kid, None).await;
    assert_eq!(status, 403);
    server
        .db
        .write(move |tx| {
            Ok::<_, wms_library::Error>(tx.execute("UPDATE items SET min_age = 18 WHERE id = ?1", [large])?)
        })
        .await
        .unwrap();
    for id in [small, large] {
        let (status, _) = call(&server, "GET", &format!("/items/{id}"), kid, None).await;
        assert_eq!(status, 404);
        let (status, _) = call(&server, "GET", &format!("/items/{id}/progress"), kid, None).await;
        assert_eq!(status, 404);
        for body in [json!({}), json!({ "version": small.to_string() }), json!({ "version": large.to_string() })] {
            let (status, played) = play(kid, id, body).await;
            assert_eq!(status, 404, "{played}");
        }
    }
}
