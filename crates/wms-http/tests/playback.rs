// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Playing: sound in pieces, and how time runs out. Only media made here, and nothing is ever played.

#![allow(clippy::unwrap_used)]

mod support;

use std::{path::Path, time::Duration};

use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::*;

/// A library of one song and one film, whose files are `bytes` long and hold a pattern of printable letters that tells where a piece comes from.
async fn seed(server: &Server, folder: &Path, bytes: usize) -> (i64, i64) {
    let song = folder.join("quiet song.mp3");
    let film = folder.join("short film.mkv");
    let pattern = pattern(0, bytes);
    std::fs::write(&song, &pattern).unwrap();
    std::fs::write(&film, &pattern).unwrap();
    let (song, film) = (song.to_string_lossy().into_owned(), film.to_string_lossy().into_owned());
    server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Mixed', 'music', 0)", [])?;
            let mut add = |kind: &str, title: &str, path: &str| -> i64 {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, runtime_ms, added_at, updated_at)
                     VALUES (1, ?1, ?2, ?2, lower(?2), 1000, 0, 0)",
                    wms_db::rusqlite::params![kind, title],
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
            Ok::<_, wms_library::Error>((add("track", "Quiet Song", &song), add("movie", "Short Film", &film)))
        })
        .await
        .unwrap()
}

fn pattern(from: usize, to: usize) -> String {
    (from..to).map(|n| char::from(b'!' + (n % 90) as u8)).collect()
}

#[tokio::test]
async fn a_song_is_sent_whole_or_in_pieces() {
    let server = Server::start().await;
    let _owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
    let (song, film) = seed(&server, folder.path(), 1000).await;
    let token = server.token("owner").await;
    let path = format!("/api/v2/items/{song}/stream");
    let at = |range: &'static str| {
        let (path, token) = (path.clone(), token.expose().to_owned());
        let server = &server;
        async move {
            let bearer = format!("Bearer {token}");
            server.send("GET", &path, &[("authorization", &bearer), ("range", range)]).await
        }
    };

    let (status, headers, body) = server.raw("GET", &path, Some(token.expose()), None).await;
    assert_eq!(status, 200);
    assert_eq!(headers["content-type"], "audio/mpeg");
    assert_eq!(headers["accept-ranges"], "bytes");
    assert_eq!(headers["content-length"], "1000");
    assert_eq!(body, pattern(0, 1000), "the whole file");

    let (status, headers, body) = at("bytes=10-19").await;
    assert_eq!((status.as_u16(), headers["content-range"].to_str().unwrap()), (206, "bytes 10-19/1000"));
    assert_eq!(headers["content-length"], "10");
    assert_eq!(body, pattern(10, 20));

    let (status, headers, body) = at("bytes=-4").await;
    assert_eq!((status.as_u16(), headers["content-range"].to_str().unwrap()), (206, "bytes 996-999/1000"));
    assert_eq!(body, pattern(996, 1000));

    let (status, headers, _) = at("bytes=2000-").await;
    assert_eq!((status.as_u16(), headers["content-range"].to_str().unwrap()), (416, "bytes */1000"));

    // What isn't sound has no sound to stream, and nobody signed out may listen.
    let (status, ..) = server.raw("GET", &format!("/api/v2/items/{film}/stream"), Some(token.expose()), None).await;
    assert_eq!(status, 404);
    let (status, ..) = server.raw("GET", "/api/v2/items/99999/stream", Some(token.expose()), None).await;
    assert_eq!(status, 404);
    let (status, ..) = server.raw("GET", &path, None, None).await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn a_child_whose_time_is_up_cannot_start_a_song() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
    let (song, _) = seed(&server, folder.path(), 100).await;
    let kid = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let time = TimeRules { school_day_minutes: Some(1), weekend_minutes: Some(1), ..TimeRules::default() };
    let limits = Limits { time: Some(time), ..owner.get_limits(&kid.id).await.unwrap() };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    let token = server.token("Little").await;
    let path = format!("/api/v2/items/{song}/stream");
    let (status, ..) = server.raw("GET", &path, Some(token.expose()), None).await;
    assert_eq!(status, 200, "time is left");
    let viewer = server.core.viewer(token.expose()).await.unwrap().unwrap();
    server.core.turn_screen_clock(Duration::from_secs(90));
    server.core.still_watching(&viewer).await;
    let (status, _, body) = server.raw("GET", &path, Some(token.expose()), None).await;
    assert_eq!(status, 403);
    assert!(body.contains("screen_time"), "{body}");
}
