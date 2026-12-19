// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A song's words: from a file beside it first, then (only when the owner turned it on) from the lyrics service, whose
//! answer is kept. Every lookup here goes to a fixture: nothing asks the internet.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use http::StatusCode;
use serde_json::{Value, json};
use support::Server;
use witty_client_api::types::SettingsChange;
use wms_metadata::{FixtureFetch, Response};

/// A music library in a folder with three songs: one with a timed file beside it, one with a plain text file, and one
/// with nothing.
async fn seed(server: &Server, folder: &std::path::Path) -> [i64; 3] {
    let songs = folder.to_str().unwrap().to_owned();
    std::fs::write(folder.join("Lantern Song.flac"), b"not really audio").unwrap();
    std::fs::write(folder.join("Lantern Song.LRC"), "[00:01.00]First line\n[00:05.50]Second line\n").unwrap();
    std::fs::write(folder.join("Quiet Song.flac"), b"not really audio").unwrap();
    std::fs::write(folder.join("Quiet Song.txt"), "Just words\nand more").unwrap();
    std::fs::write(folder.join("Bare Song.flac"), b"not really audio").unwrap();
    server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Music', 'music', 0)", [])?;
            tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [&songs])?;
            let mut ids = [0; 3];
            for (n, name) in ["Lantern Song", "Quiet Song", "Bare Song"].into_iter().enumerate() {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, artist, album, runtime_ms, added_at, updated_at)
                     VALUES (1, 'track', ?1, ?1, lower(?1), 'Paper Birds', 'Quiet Rooms', 200000, ?2, 0)",
                    wms_db::rusqlite::params![name, n as i64],
                )?;
                ids[n] = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 16, 0)",
                    wms_db::rusqlite::params![ids[n], format!("{songs}/{name}.flac")],
                )?;
            }
            Ok::<_, wms_db::Error>(ids)
        })
        .await
        .unwrap()
}

async fn words(server: &Server, id: i64) -> (StatusCode, Value) {
    let token = server.token("owner").await;
    let (status, _, body) = server.fetch_bytes("GET", &format!("/api/v2/items/{id}/lyrics"), token.expose()).await;
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn a_song_has_the_words_of_the_file_beside_it() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start_scanning().await;
    let [timed, plain, bare] = seed(&server, folder.path()).await;
    let (status, got) = words(&server, timed).await;
    assert_eq!(status, StatusCode::OK, "{got}");
    assert_eq!(got["source"], "sidecar");
    assert_eq!(
        got["synced"],
        json!([{"startMs": 1000, "text": "First line"}, {"startMs": 5500, "text": "Second line"}])
    );
    let (status, got) = words(&server, plain).await;
    assert_eq!(status, StatusCode::OK, "{got}");
    assert_eq!((got["plain"].as_str(), got.get("synced")), (Some("Just words\nand more"), None));
    // Nothing anywhere, and the owner has not turned the service on: nothing is asked.
    let (status, _) = words(&server, bare).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = words(&server, 9999).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_service_is_asked_only_when_turned_on_and_its_answer_is_kept() {
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    let fetch = FixtureFetch::new().reply(None, "/api/get", move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        Ok(Response::ok(
            json!({"id": 7, "trackName": "Bare Song", "duration": 200.0, "syncedLyrics": "[00:02.00]From afar", "plainLyrics": "From afar"})
                .to_string(),
        ))
    });
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start_describing(fetch).await;
    let [_, _, bare] = seed(&server, folder.path()).await;
    let (status, _) = words(&server, bare).await;
    assert_eq!((status, asked.load(Ordering::SeqCst)), (StatusCode::NOT_FOUND, 0), "off until the owner says");
    let owner = server.sign_in("owner").await;
    owner.change_settings(&SettingsChange { lyrics_online: Some(true), ..Default::default() }).await.unwrap();
    let (status, got) = words(&server, bare).await;
    assert_eq!(status, StatusCode::OK, "{got}");
    assert_eq!(got["source"], "online");
    assert_eq!(got["synced"], json!([{"startMs": 2000, "text": "From afar"}]));
    // Kept: asked again, the service isn't.
    let (status, again) = words(&server, bare).await;
    assert_eq!((status, again, asked.load(Ordering::SeqCst)), (StatusCode::OK, got, 1));
}

#[tokio::test]
async fn a_song_the_service_has_nothing_for_is_not_asked_about_again_at_once() {
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    let fetch = FixtureFetch::new()
        .reply(None, "/api/get", move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(Response { status: 404, headers: vec![], body: b"{}".to_vec() })
        })
        .json("/api/search", json!([]));
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start_describing(fetch).await;
    let [_, _, bare] = seed(&server, folder.path()).await;
    let owner = server.sign_in("owner").await;
    owner.change_settings(&SettingsChange { lyrics_online: Some(true), ..Default::default() }).await.unwrap();
    for _ in 0..2 {
        let (status, _) = words(&server, bare).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}
