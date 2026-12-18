// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pictures of titles: by role, at the size asked, with caching headers, and only for those who may see the title.

#![allow(clippy::unwrap_used)]

mod support;

use http::StatusCode;
use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::*;
use wms_pictures::{TitlePoster, read_header, render_title_poster};

/// A film for everyone with a poster, a film for adults with a poster, and a film with none. The poster is a made
/// one, in the image cache, as describing leaves them.
struct Seeded {
    open: i64,
    adult: i64,
    bare: i64,
    original: Vec<u8>,
}

async fn seed(server: &Server) -> Seeded {
    let original = render_title_poster(
        &TitlePoster { title: "A Paper Lantern".into(), line: "2011".into(), hue: None, frame: false },
        None,
    )
    .unwrap();
    let stored = server.images().put(&original).unwrap();
    let location = stored.reference();
    let ids = server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            let mut ids = Vec::new();
            for (n, (title, age)) in [("Open", 0), ("Adult", 18), ("Bare", 0)].into_iter().enumerate() {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, runtime_ms, added_at,
                       updated_at) VALUES (1, 'movie', ?1, ?1, lower(?1), ?2, 3600000, ?3, 0)",
                    wms_db::rusqlite::params![title, age, n as i64],
                )?;
                ids.push(tx.last_insert_rowid());
                if n < 2 {
                    tx.execute(
                        "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'poster', 'made', ?2)",
                        wms_db::rusqlite::params![ids[n], location],
                    )?;
                }
            }
            Ok::<_, wms_db::rusqlite::Error>(ids)
        })
        .await
        .unwrap();
    Seeded { open: ids[0], adult: ids[1], bare: ids[2], original }
}

async fn child(server: &Server, owner: &witty_client_api::Client<support::Wire>) {
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: false }), ..Limits::default() };
    owner.set_limits(&made.id, &limits).await.unwrap();
    let _ = server;
}

fn asked(id: &str, width: u32, height: u32) -> String {
    format!("/api/v2/pictures/{id}?width={width}&height={height}")
}

#[tokio::test]
async fn a_picture_comes_by_the_id_the_title_tells() {
    let server = Server::start_scanning().await;
    let s = seed(&server).await;
    let owner = server.sign_in("owner").await;
    let item = owner.get_item(&s.open.to_string()).await.unwrap();
    let id = item.pictures.unwrap().poster.unwrap();
    assert_eq!(id, format!("{}-poster", s.open));
    let token = server.token("owner").await;
    let (status, headers, body) = server.bytes("GET", &asked(&id, 3840, 3840), token.expose()).await;
    assert_eq!(status, StatusCode::OK);
    // Never enlarged: asked for more than it is, it is sent as it is.
    assert_eq!(body.as_ref(), s.original.as_slice());
    assert_eq!(headers["content-type"], "image/png");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert!(headers["content-security-policy"].to_str().unwrap().contains("sandbox"));
}

#[tokio::test]
async fn it_comes_no_bigger_than_asked_and_the_small_copy_is_kept() {
    let server = Server::start_scanning().await;
    let s = seed(&server).await;
    let token = server.token("owner").await;
    let source = read_header(std::io::Cursor::new(s.original.clone())).unwrap();
    assert!(source.width > 320, "the made poster is {}x{}", source.width, source.height);
    let id = format!("{}-poster", s.open);
    let (status, headers, body) = server.bytes("GET", &asked(&id, 320, 320), token.expose()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "image/jpeg");
    let small = read_header(std::io::Cursor::new(body.to_vec())).unwrap();
    assert!(
        small.width <= 320 && small.height <= 320 && small.width < source.width,
        "{}x{}",
        small.width,
        small.height
    );
    assert!(body.len() < s.original.len() || small.width < source.width);
    // The shape is kept.
    let (ratio, was) =
        (f64::from(small.width) / f64::from(small.height), f64::from(source.width) / f64::from(source.height));
    assert!((ratio - was).abs() < 0.02, "{ratio} vs {was}");
    // Asked again, the same copy: the same tag, and the copy is in the cache once.
    let (_, again, body2) = server.bytes("GET", &asked(&id, 320, 320), token.expose()).await;
    assert_eq!(again["etag"], headers["etag"]);
    assert_eq!(body2, body);
    let copies = std::fs::read_dir(server.images().dir())
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("small-"))
        .count();
    assert_eq!(copies, 1);
    // A different box is a different copy, with its own tag.
    let (_, wide, _) = server.bytes("GET", &asked(&id, 160, 160), token.expose()).await;
    assert_ne!(wide["etag"], headers["etag"]);
}

#[tokio::test]
async fn the_tag_and_caching_let_apps_ask_again_cheaply() {
    let server = Server::start_scanning().await;
    let s = seed(&server).await;
    let token = server.token("owner").await;
    let id = format!("{}-poster", s.open);
    let (_, headers, _) = server.bytes("GET", &asked(&id, 320, 320), token.expose()).await;
    assert_eq!(headers["cache-control"], "private, max-age=86400");
    let tag = headers["etag"].to_str().unwrap().to_owned();
    let auth = format!("Bearer {}", token.expose());
    let held = [("authorization", auth.as_str()), ("if-none-match", tag.as_str())];
    let (status, headers, body) = server.send("GET", &asked(&id, 320, 320), &held).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    assert_eq!(headers["etag"].to_str().unwrap(), tag);
    // A tag for something else gets the picture.
    let other = [("authorization", auth.as_str()), ("if-none-match", "\"0000\"")];
    assert_eq!(server.send("GET", &asked(&id, 320, 320), &other).await.0, StatusCode::OK);
}

#[tokio::test]
async fn a_title_the_viewer_may_not_see_has_no_picture_for_them() {
    let server = Server::start_scanning().await;
    let s = seed(&server).await;
    let owner = server.sign_in("owner").await;
    child(&server, &owner).await;
    let kid = server.token("Little").await;
    let boss = server.token("owner").await;
    let adult = format!("{}-poster", s.adult);
    assert_eq!(server.bytes("GET", &asked(&adult, 320, 320), boss.expose()).await.0, StatusCode::OK);
    assert_eq!(server.bytes("GET", &asked(&adult, 320, 320), kid.expose()).await.0, StatusCode::NOT_FOUND);
    // What they may see, they get.
    let open = format!("{}-poster", s.open);
    assert_eq!(server.bytes("GET", &asked(&open, 320, 320), kid.expose()).await.0, StatusCode::OK);
    // Signed out, nothing.
    assert_eq!(server.raw("GET", &asked(&open, 320, 320), None, None).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn what_is_missing_is_not_found() {
    let server = Server::start_scanning().await;
    let s = seed(&server).await;
    let token = server.token("owner").await;
    for id in [
        format!("{}-poster", s.bare),    // no picture, and no FFmpeg here to take a frame
        format!("{}-logo", s.open),      // no such picture of it
        format!("{}-thumbnail", s.open), // nor this
        "9999-poster".to_owned(),        // no such title
        format!("{}-banner", s.open),    // no such kind of picture
        "poster".to_owned(),
        "x-poster".to_owned(),
    ] {
        let (status, _, _) = server.bytes("GET", &asked(&id, 320, 320), token.expose()).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{id}");
    }
    // A backdrop with none stands in the poster, as the first server did.
    let backdrop = format!("{}-backdrop", s.open);
    assert_eq!(server.bytes("GET", &asked(&backdrop, 3840, 3840), token.expose()).await.0, StatusCode::OK);
    // A picture that has gone from the cache is not found either, and nothing wrong is sent.
    for e in std::fs::read_dir(server.images().dir()).unwrap() {
        std::fs::remove_file(e.unwrap().path()).unwrap();
    }
    let gone = format!("{}-poster", s.open);
    assert_eq!(server.bytes("GET", &asked(&gone, 320, 320), token.expose()).await.0, StatusCode::NOT_FOUND);
    // The size is checked: too small is refused.
    let (status, ..) = server.bytes("GET", &asked(&gone, 8, 8), token.expose()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
