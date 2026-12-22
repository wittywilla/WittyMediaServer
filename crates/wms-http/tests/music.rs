// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Music and people over HTTP.

#![allow(clippy::unwrap_used)]

mod support;

use http::{StatusCode, header};
use support::Server;
use witty_client_api::BASE_PATH;

/// One album of two songs with a booklet and notes beside them, and a person credited on a film.
async fn shelf(server: &Server) -> std::path::PathBuf {
    let music = server.data.join("music");
    let album = music.join("Tin Lantern/Harbour");
    std::fs::create_dir_all(&album).unwrap();
    for (name, data) in [("01.mp3", "sound"), ("Booklet.pdf", "%PDF-1.4 made up"), ("Notes.txt", "By the sea")] {
        std::fs::write(album.join(name), data).unwrap();
    }
    std::fs::write(music.join("Tin Lantern/artist.png"), b"\x89PNG\r\n\x1a\nmade up").unwrap();
    let (folder, song) = (music.to_string_lossy().into_owned(), album.join("01.mp3").to_string_lossy().into_owned());
    server
        .db
        .write(move |tx| {
            tx.execute_batch(
                "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Music', 'music', 0);
                 INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
                   VALUES (1, 1, 'artist', 'a', 'Tin Lantern', 'tin lantern', 0, 0);
                 INSERT INTO items (id, library_id, parent_id, kind, key, title, sort_title, album_artist, added_at,
                   updated_at) VALUES (2, 1, 1, 'album', 'b', 'Harbour', 'harbour', 'Tin Lantern', 0, 0);
                 INSERT INTO items (id, library_id, parent_id, kind, key, title, sort_title, artist, album, number,
                   added_at, updated_at) VALUES
                   (3, 1, 2, 'track', 'c', 'Anchor', 'anchor', 'Tin Lantern', 'Harbour', 1, 0, 0),
                   (4, 1, 2, 'track', 'd', 'Buoy', 'buoy', 'Tin Lantern', 'Harbour', 2, 0, 0);
                 INSERT INTO people (id, name, key, sort_name) VALUES (1, 'Ada Quill', 'ada quill', 'Quill, Ada');
                 INSERT INTO credits (item_id, person_id, source, role, position) VALUES (3, 1, 'test', 'cast', 0);",
            )?;
            tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [folder])?;
            tx.execute("INSERT INTO media_files (item_id, path, size, modified) VALUES (3, ?1, 5, 0)", [song])?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    music
}

async fn get(server: &Server, token: &str, path: &str) -> (StatusCode, http::HeaderMap, String) {
    server.raw("GET", &format!("{BASE_PATH}{path}"), Some(token), None).await
}

#[tokio::test]
async fn music_is_browsed_liked_and_read_over_http() {
    let server = Server::start().await;
    server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    shelf(&server).await;

    for path in [
        "/music/albums",
        "/music/artists",
        "/music/songs?view=all&sort=title&limit=1",
        "/music/home",
        "/music/artists/1",
        "/music/songs/3/loudness",
        "/music/songs/3/radio?limit=2",
        "/people?search=quill",
        "/people/1",
    ] {
        let (status, _, body) = get(&server, token, path).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
    }
    let (_, _, body) = get(&server, token, "/music/songs?limit=1").await;
    assert!(body.contains("\"Anchor\"") && body.contains("nextCursor") && body.contains("\"total\":2"), "{body}");

    let like = format!("{BASE_PATH}/items/4/reaction");
    let set = |value: &'static str| server.raw("PUT", &like, Some(token), Some(("application/json", value)));
    assert_eq!(set(r#"{"value":1}"#).await.0, StatusCode::OK);
    assert_eq!(get(&server, token, "/music/likes").await.2, r#"{"ids":["4"]}"#);
    assert_eq!(set(r#"{"value":0}"#).await.0, StatusCode::OK);
    assert_eq!(get(&server, token, "/music/likes").await.2, r#"{"ids":[]}"#);

    let (_, _, body) = get(&server, token, "/music/songs/3/extras").await;
    assert!(body.contains("Booklet.pdf") && body.contains("Notes.txt"), "{body}");
    assert_eq!(get(&server, token, "/music/songs/3/extras/file?name=Notes.txt").await.2, r#"{"text":"By the sea"}"#);
    let (status, headers, body) = get(&server, token, "/music/songs/3/extras/file?name=Booklet.pdf").await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "%PDF-1.4 made up"));
    assert_eq!(headers[header::CONTENT_TYPE], "application/pdf");
    assert_eq!(headers[header::CONTENT_DISPOSITION], "inline");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(headers[header::CONTENT_SECURITY_POLICY], "frame-ancestors 'self'");

    let path = format!("{BASE_PATH}/music/artists/1/photo");
    let (status, headers, _) = server.bytes("GET", &path, Some(token), &[], Default::default()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");

    // A person's photo and the artist's picture come no wider than asked, on the fixed widths.
    let mut wide = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(800, 800).write_to(&mut wide, image::ImageFormat::Png).unwrap();
    let face = server.data.join("music/face.png");
    std::fs::write(&face, wide.get_ref()).unwrap();
    std::fs::write(server.data.join("music/Tin Lantern/artist.png"), wide.get_ref()).unwrap();
    let at = face.to_string_lossy().into_owned();
    server
        .db
        .write(move |tx| tx.execute("UPDATE people SET photo = ?1", [at]).map(|_| ()).map_err(wms_db::Error::from))
        .await
        .unwrap();
    for path in ["/people/1/photo", "/music/artists/1/photo"] {
        let ask = |query: &str| format!("{BASE_PATH}{path}{query}");
        let (status, _, whole) = server.bytes("GET", &ask(""), Some(token), &[], Default::default()).await;
        assert_eq!((status, image::load_from_memory(&whole).unwrap().width()), (StatusCode::OK, 800), "{path}");
        let (status, headers, small) = server.bytes("GET", &ask("?w=300"), Some(token), &[], Default::default()).await;
        assert_eq!((status, image::load_from_memory(&small).unwrap().width()), (StatusCode::OK, 320), "{path}");
        assert_eq!(headers[header::CONTENT_TYPE], "image/jpeg", "{path}");
    }
    std::fs::remove_file(&face).unwrap();
    server
        .db
        .write(|tx| tx.execute("UPDATE people SET photo = NULL", []).map(|_| ()).map_err(wms_db::Error::from))
        .await
        .unwrap();

    for (path, want) in [
        ("/music/songs/3/extras/file?name=..%2F..%2Fartist.png", StatusCode::NOT_FOUND),
        ("/music/songs/99/extras", StatusCode::NOT_FOUND),
        ("/music/artists/2", StatusCode::NOT_FOUND),
        ("/music/albums?library=7", StatusCode::NOT_FOUND),
        ("/music/songs?limit=501", StatusCode::BAD_REQUEST),
        ("/music/songs?cursor=nonsense", StatusCode::BAD_REQUEST),
        ("/people/9", StatusCode::NOT_FOUND),
        ("/people/1/photo", StatusCode::NOT_FOUND),
    ] {
        let (status, _, body) = get(&server, token, path).await;
        assert_eq!(status, want, "{path}: {body}");
    }
    let long = format!("/music/songs?search={}", "a".repeat(201));
    assert_eq!(get(&server, token, &long).await.0, StatusCode::BAD_REQUEST);
    let away = server.raw("GET", &format!("{BASE_PATH}/music/songs"), None, None).await;
    assert_eq!(away.0, StatusCode::UNAUTHORIZED);
}
