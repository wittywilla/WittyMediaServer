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
    // Asking for too many at once says how many there may be.
    let (status, _, body) = get(&server, token, "/items?limit=500").await;
    assert!(status == StatusCode::BAD_REQUEST && body.contains("`limit` must be at most 200."), "{body}");
    let long = format!("/music/songs?search={}", "a".repeat(201));
    assert_eq!(get(&server, token, &long).await.0, StatusCode::BAD_REQUEST);
    let away = server.raw("GET", &format!("{BASE_PATH}/music/songs"), None, None).await;
    assert_eq!(away.0, StatusCode::UNAUTHORIZED);
}

/// A PNG of one colour.
fn png(side: u32, shade: u8) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(side, side, image::Rgb([shade, 0, 0]))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

/// An MP3 with `cover` as its front cover.
fn mp3_with(cover: &[u8]) -> Vec<u8> {
    let synchsafe = |n: usize| [21, 14, 7, 0].map(|shift| (n >> shift & 0x7F) as u8);
    let body: Vec<u8> = [b"\0image/png\0\x03\0".as_slice(), cover].concat();
    let frame: Vec<u8> = [b"APIC".as_slice(), &synchsafe(body.len()), &[0, 0], &body].concat();
    [b"ID3\x04\0\0".as_slice(), &synchsafe(frame.len()), &frame, &[0xFF, 0xFB, 0x90, 0x00]].concat()
}

/// Gives the album a cover that is inside this song, as the scan records it.
async fn embedded_cover(server: &Server, song: &std::path::Path) {
    let at = song.to_string_lossy().into_owned();
    server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT OR REPLACE INTO item_pictures (item_id, role, source, location)
                 VALUES (2, 'cover', 'embedded', ?1)",
                [at],
            )
            .map(|_| ())
            .map_err(wms_db::Error::from)
        })
        .await
        .unwrap();
}

/// The album's poster at a size: its status, and the picture's width and red shade.
async fn poster(server: &Server, token: &str, query: &str) -> (StatusCode, u32, u8) {
    let path = format!("{BASE_PATH}/pictures/2-poster{query}");
    let (status, _, body) = server.bytes("GET", &path, Some(token), &[], Default::default()).await;
    if status != StatusCode::OK {
        return (status, 0, 0);
    }
    let picture = image::load_from_memory(&body).unwrap().to_rgb8();
    (status, picture.width(), picture.get_pixel(0, 0)[0])
}

/// The shade of a picture that has been through JPEG is near, not exact.
fn near(got: u8, want: u8) -> bool {
    got.abs_diff(want) < 8
}

#[tokio::test]
async fn a_cover_inside_a_song_is_a_picture_like_any_other() {
    let server = Server::start().await;
    server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let music = shelf(&server).await;
    let song = music.join("Tin Lantern/Harbour/01.mp3");
    std::fs::write(&song, mp3_with(&png(800, 200))).unwrap();
    embedded_cover(&server, &song).await;

    assert_eq!(poster(&server, token, "").await, (StatusCode::OK, 800, 200));
    // Every name a list or a queue hands out for the album's picture answers with it.
    let picture = async |role: &str| {
        let path = format!("{BASE_PATH}/pictures/2-{role}");
        let (status, _, body) = server.bytes("GET", &path, Some(token), &[], Default::default()).await;
        assert_eq!(status, StatusCode::OK, "{role}");
        body
    };
    let shown = picture("poster").await;
    for role in ["cover", "backdrop"] {
        assert_eq!(picture(role).await, shown, "{role}");
    }
    let (status, width, shade) = poster(&server, token, "?w=300").await;
    assert!(status == StatusCode::OK && width == 320 && near(shade, 200), "{status} {width} {shade}");
    let path = format!("{BASE_PATH}/pictures/2-poster");
    let (_, headers, _) = server.bytes("GET", &path, Some(token), &[], Default::default()).await;
    let tag = headers[header::ETAG].to_str().unwrap().to_owned();
    let held = [("if-none-match", tag.as_str())];
    let again = server.bytes("GET", &path, Some(token), &held, Default::default()).await;
    assert_eq!(again.0, StatusCode::NOT_MODIFIED);

    // The artist's stand-in cover comes the same way.
    std::fs::remove_file(music.join("Tin Lantern/artist.png")).unwrap();
    let path = format!("{BASE_PATH}/music/artists/1/photo?w=300");
    let (status, _, body) = server.bytes("GET", &path, Some(token), &[], Default::default()).await;
    assert_eq!((status, image::load_from_memory(&body).unwrap().width()), (StatusCode::OK, 320));

    // A song replaced by one with another cover shows the new one.
    std::fs::write(&song, mp3_with(&png(600, 90))).unwrap();
    assert_eq!(poster(&server, token, "").await, (StatusCode::OK, 600, 90));
    let (_, width, shade) = poster(&server, token, "?w=300").await;
    assert!(width == 320 && near(shade, 90), "{width} {shade}");

    // A song outside the library's folders gives nothing.
    let outside = server.data.join("outside.mp3");
    std::fs::write(&outside, mp3_with(&png(64, 10))).unwrap();
    embedded_cover(&server, &outside).await;
    assert_eq!(poster(&server, token, "").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn ffmpeg_takes_out_the_covers_the_server_cannot_read_itself() {
    let Some(server) = Server::start_media().await else { return };
    let ffmpeg = wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap().ffmpeg;
    server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let music = shelf(&server).await;
    let cover = server.data.join("cover.png");
    std::fs::write(&cover, png(400, 150)).unwrap();
    let song = music.join("Tin Lantern/Harbour/02.mka");
    let made = std::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-f", "lavfi", "-i", "anullsrc", "-t", "0.2"])
        .args(["-c:a", "pcm_s16le", "-attach"])
        .arg(&cover)
        .args(["-metadata:s:t", "mimetype=image/png"])
        .arg(&song)
        .status()
        .unwrap();
    assert!(made.success(), "FFmpeg couldn't make the song");
    embedded_cover(&server, &song).await;

    assert_eq!(poster(&server, token, "").await, (StatusCode::OK, 400, 150));
    let (status, width, shade) = poster(&server, token, "?w=150").await;
    assert!(status == StatusCode::OK && width == 160 && near(shade, 150), "{status} {width} {shade}");
}

/// Without FFmpeg a cover only it could take out isn't there, which is an answer like any other, and it isn't
/// remembered: the cover is there once the file can be read.
#[tokio::test]
async fn without_ffmpeg_a_cover_only_it_can_read_is_not_found() {
    let server = Server::start().await;
    server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let music = shelf(&server).await;
    let song = music.join("Tin Lantern/Harbour/03.mka");
    std::fs::write(&song, [0x1A, 0x45, 0xDF, 0xA3, 0, 0, 0, 0]).unwrap();
    embedded_cover(&server, &song).await;
    assert_eq!(poster(&server, token, "").await.0, StatusCode::NOT_FOUND);
    assert_eq!(poster(&server, token, "?w=150").await.0, StatusCode::NOT_FOUND);
    let notes = std::fs::read_dir(server.images().dir().join("song-covers")).map_or(0, Iterator::count);
    assert_eq!(notes, 0, "it was noted as having no cover");
}

#[tokio::test]
async fn an_album_says_how_long_it_is() {
    let server = Server::start().await;
    server.owner().await;
    let token = server.token("owner").await;
    shelf(&server).await;
    server
        .db
        .write(|tx| {
            tx.execute("UPDATE items SET runtime_ms = 60000 WHERE id IN (3, 4)", [])
                .map(|_| ())
                .map_err(wms_db::Error::from)
        })
        .await
        .unwrap();
    let (status, _, body) = get(&server, token.expose(), "/items/2").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(serde_json::from_str::<serde_json::Value>(&body).unwrap()["runtimeMs"], 120_000);
}
