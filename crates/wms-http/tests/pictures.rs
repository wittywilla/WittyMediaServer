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
            Ok::<_, wms_db::Error>(ids)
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
    format!("/api/v2/pictures/{id}?w={width}&h={height}")
}

#[tokio::test]
async fn a_picture_comes_by_the_id_the_title_tells() {
    let server = Server::start_scanning().await;
    let s = seed(&server).await;
    let owner = server.sign_in("owner").await;
    let item = owner.get_item(&s.open.to_string()).await.unwrap();
    let id = item.pictures.unwrap().poster.unwrap();
    assert!(id.starts_with(&format!("{}-poster.", s.open)), "{id}");
    let token = server.token("owner").await;
    let (status, headers, body) = server.fetch_bytes("GET", &asked(&id, 3840, 3840), token.expose()).await;
    assert_eq!(status, StatusCode::OK);
    // Never enlarged: asked for more than it is, it is sent as it is.
    assert_eq!(body.as_ref(), s.original.as_slice());
    assert_eq!(headers["content-type"], "image/jpeg");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert!(headers["content-security-policy"].to_str().unwrap().contains("sandbox"));
}

#[tokio::test]
async fn another_picture_has_another_address_on_every_page() {
    let server = Server::start_scanning().await;
    let s = seed(&server).await;
    let owner = server.sign_in("owner").await;
    let token = format!("Bearer {}", server.token("owner").await.expose());
    let body = serde_json::json!({"platform": "web", "formFactor": "web", "width": 1280, "height": 800,
        "scalePercent": 100, "locale": "en-GB", "params": {"item": s.open.to_string()}})
    .to_string();
    let page = async || {
        let sent = [("authorization", token.as_str())];
        let (status, headers, page) = server.json("/api/v2/screens/detail", &sent, &body).await;
        assert!(status.is_success(), "{status} {page}");
        let page = page.to_string();
        let start = page.find(&format!("/api/v2/pictures/{}-poster.", s.open)).expect("the poster's address");
        (page[start..].split('"').next().unwrap().to_owned(), headers["etag"].clone())
    };
    let (before, tag) = page().await;
    assert_eq!(page().await, (before.clone(), tag.clone()), "nothing changed");
    let id = owner.get_item(&s.open.to_string()).await.unwrap().pictures.unwrap().poster.unwrap();
    assert!(before.contains(&id), "one id everywhere: {before} {id}");

    let title = TitlePoster { title: "Another".into(), line: "2012".into(), hue: None, frame: false };
    let new = render_title_poster(&title, None).unwrap();
    let location = server.images().put(&new).unwrap().reference();
    let open = s.open;
    server
        .db
        .write(move |tx| {
            tx.execute(
                "UPDATE item_pictures SET location = ?1 WHERE item_id = ?2",
                wms_db::rusqlite::params![location, open],
            )?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let (after, new_tag) = page().await;
    assert!(after != before && new_tag != tag, "{after}");
    // The old address, still held somewhere, gives the picture the title has now.
    let (status, _, sent) = server.fetch_bytes("GET", &before, token.trim_start_matches("Bearer ")).await;
    let (_, _, now) = server.fetch_bytes("GET", &after, token.trim_start_matches("Bearer ")).await;
    assert_eq!((status, sent), (StatusCode::OK, now));
}

#[tokio::test]
async fn it_comes_no_bigger_than_asked_and_the_small_copy_is_kept() {
    let server = Server::start_scanning().await;
    let s = seed(&server).await;
    let token = server.token("owner").await;
    let source = read_header(std::io::Cursor::new(s.original.clone())).unwrap();
    assert!(source.width > 320, "the made poster is {}x{}", source.width, source.height);
    let id = format!("{}-poster", s.open);
    let (status, headers, body) = server.fetch_bytes("GET", &asked(&id, 320, 320), token.expose()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "image/jpeg");
    let small = read_header(std::io::Cursor::new(body.to_vec())).unwrap();
    assert!(
        // The next fixed width up from what fits (a tall poster asked 320 high is 213 wide, so 320), never the original.
        small.width <= 320 && small.width < source.width,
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
    let (_, again, body2) = server.fetch_bytes("GET", &asked(&id, 320, 320), token.expose()).await;
    assert_eq!(again["etag"], headers["etag"]);
    assert_eq!(body2, body);
    let copies = std::fs::read_dir(server.images().dir())
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("small-"))
        .count();
    assert_eq!(copies, 1);
    // A different box is a different copy, with its own tag.
    let (_, wide, _) = server.fetch_bytes("GET", &asked(&id, 160, 160), token.expose()).await;
    assert_ne!(wide["etag"], headers["etag"]);
}

#[tokio::test]
async fn the_tag_and_caching_let_apps_ask_again_cheaply() {
    let server = Server::start_scanning().await;
    let s = seed(&server).await;
    let token = server.token("owner").await;
    let id = format!("{}-poster", s.open);
    let (_, headers, _) = server.fetch_bytes("GET", &asked(&id, 320, 320), token.expose()).await;
    assert_eq!(headers["cache-control"], "private, no-cache");
    let tag = headers["etag"].to_str().unwrap().to_owned();
    let auth = format!("Bearer {}", token.expose());
    let held = [("authorization", auth.as_str()), ("if-none-match", tag.as_str())];
    let (status, headers, body) = server.send_bytes("GET", &asked(&id, 320, 320), &held).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    assert_eq!(headers["etag"].to_str().unwrap(), tag);
    // A tag for something else gets the picture.
    let other = [("authorization", auth.as_str()), ("if-none-match", "\"0000\"")];
    assert_eq!(server.send_bytes("GET", &asked(&id, 320, 320), &other).await.0, StatusCode::OK);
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
    assert_eq!(server.fetch_bytes("GET", &asked(&adult, 320, 320), boss.expose()).await.0, StatusCode::OK);
    assert_eq!(server.fetch_bytes("GET", &asked(&adult, 320, 320), kid.expose()).await.0, StatusCode::NOT_FOUND);
    // What they may see, they get.
    let open = format!("{}-poster", s.open);
    assert_eq!(server.fetch_bytes("GET", &asked(&open, 320, 320), kid.expose()).await.0, StatusCode::OK);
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
        let (status, _, _) = server.fetch_bytes("GET", &asked(&id, 320, 320), token.expose()).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{id}");
    }
    // A backdrop with none stands in the poster, as the first server did.
    let backdrop = format!("{}-backdrop", s.open);
    assert_eq!(server.fetch_bytes("GET", &asked(&backdrop, 3840, 3840), token.expose()).await.0, StatusCode::OK);
    // A picture that has gone from the cache is not found either, and nothing wrong is sent.
    for e in std::fs::read_dir(server.images().dir()).unwrap() {
        std::fs::remove_file(e.unwrap().path()).unwrap();
    }
    let gone = format!("{}-poster", s.open);
    assert_eq!(server.fetch_bytes("GET", &asked(&gone, 320, 320), token.expose()).await.0, StatusCode::NOT_FOUND);
    // A size outside the range is clamped, not refused: what is not there is still not found.
    let (status, ..) = server.fetch_bytes("GET", &asked(&gone, 8, 8), token.expose()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// ---------------------------------------------------------------- pictures beside the media

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let mut body = kind.to_vec();
    body.extend(data);
    out.extend(&body);
    out.extend(crc32(&body).to_be_bytes());
}

/// A zlib stream of stored (uncompressed) blocks.
fn zlib(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(60_000).collect();
    for (n, block) in blocks.iter().enumerate() {
        out.push(u8::from(n + 1 == blocks.len()));
        out.extend((block.len() as u16).to_le_bytes());
        out.extend((!(block.len() as u16)).to_le_bytes());
        out.extend(*block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in raw {
        a = (a + u32::from(x)) % 65_521;
        b = (b + a) % 65_521;
    }
    out.extend(((b << 16) | a).to_be_bytes());
    out
}

/// An animated PNG of two frames, 400 by 300, grey: the first frame dark, the second light.
fn animated_png() -> Vec<u8> {
    let (w, h) = (400u32, 300u32);
    let frame = |grey: u8| -> Vec<u8> {
        let mut raw = Vec::new();
        for _ in 0..h {
            raw.push(0);
            raw.extend(std::iter::repeat_n(grey, w as usize));
        }
        zlib(&raw)
    };
    let control = |n: u32| -> Vec<u8> {
        let mut c = n.to_be_bytes().to_vec();
        for v in [w, h, 0, 0] {
            c.extend(v.to_be_bytes());
        }
        c.extend([0, 1, 0, 10, 0, 0]); // delay 1/10 s, no disposal, no blend
        c
    };
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut header = w.to_be_bytes().to_vec();
    header.extend(h.to_be_bytes());
    header.extend([8, 0, 0, 0, 0]); // 8-bit grey
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]);
    chunk(&mut out, b"fcTL", &control(0));
    chunk(&mut out, b"IDAT", &frame(40));
    chunk(&mut out, b"fcTL", &control(1));
    let mut next = 2u32.to_be_bytes().to_vec();
    next.extend(frame(220));
    chunk(&mut out, b"fdAT", &next);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// A library folder with pictures of other kinds beside its films, and one film each.
struct Beside {
    dir: tempfile::TempDir,
    outside: tempfile::TempDir,
    ids: std::collections::BTreeMap<&'static str, i64>,
}

async fn beside(server: &Server) -> Beside {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><script>alert(1)</script><rect width="10" height="10" onload="x()"/></svg>"#;
    std::fs::write(dir.path().join("logo.svg"), svg).unwrap();
    std::fs::write(dir.path().join("cover.jpg"), animated_png()).unwrap();
    std::fs::write(outside.path().join("secret.png"), animated_png()).unwrap();
    std::fs::write(dir.path().join("notes.jpg"), b"not a picture at all").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path().join("secret.png"), dir.path().join("link.png")).unwrap();
    let mut files: Vec<(&'static str, String)> = vec![
        ("svg", dir.path().join("logo.svg").to_string_lossy().into_owned()),
        ("apng", dir.path().join("cover.jpg").to_string_lossy().into_owned()),
        ("away", outside.path().join("secret.png").to_string_lossy().into_owned()),
        ("text", dir.path().join("notes.jpg").to_string_lossy().into_owned()),
    ];
    #[cfg(unix)]
    files.push(("link", dir.path().join("link.png").to_string_lossy().into_owned()));
    let folder = dir.path().to_string_lossy().into_owned();
    let ids = server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [folder])?;
            let mut ids = std::collections::BTreeMap::new();
            for (n, (name, location)) in files.into_iter().enumerate() {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, runtime_ms, added_at, updated_at)
                     VALUES (1, 'movie', ?1, ?1, lower(?1), 3600000, ?2, 0)",
                    wms_db::rusqlite::params![name, n as i64],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'logo', 'beside', ?2)",
                    wms_db::rusqlite::params![id, location],
                )?;
                ids.insert(name, id);
            }
            Ok::<_, wms_db::Error>(ids)
        })
        .await
        .unwrap();
    Beside { dir, outside, ids }
}

#[tokio::test]
async fn a_drawing_is_cleaned_and_sent_sandboxed() {
    let server = Server::start_scanning().await;
    let b = beside(&server).await;
    let token = server.token("owner").await;
    let id = format!("{}-logo", b.ids["svg"]);
    let (status, headers, body) = server.fetch_bytes("GET", &asked(&id, 320, 320), token.expose()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "image/svg+xml");
    assert_eq!(headers["content-security-policy"], "default-src 'none'; sandbox");
    let text = String::from_utf8(body.to_vec()).unwrap();
    assert!(text.contains("<rect") && !text.contains("script") && !text.contains("onload"), "{text}");
    let _ = &b.dir;
}

#[tokio::test]
async fn an_animated_picture_named_jpg_is_read_by_its_bytes_and_shrunk_from_its_first_frame() {
    let server = Server::start_scanning().await;
    let b = beside(&server).await;
    let token = server.token("owner").await;
    let id = format!("{}-logo", b.ids["apng"]);
    let (status, headers, body) = server.fetch_bytes("GET", &asked(&id, 160, 160), token.expose()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "image/jpeg");
    let small = read_header(std::io::Cursor::new(body.to_vec())).unwrap();
    assert!(small.width <= 320, "{}x{}", small.width, small.height);
    // Asked for no smaller than it is, it is sent whole, as the picture its bytes say it is.
    let (_, headers, whole) = server.fetch_bytes("GET", &asked(&id, 3840, 3840), token.expose()).await;
    assert_eq!(headers["content-type"], "image/png");
    assert_eq!(whole.as_ref(), animated_png().as_slice());
    // Something named like a picture that isn't one is not sent.
    let text = format!("{}-logo", b.ids["text"]);
    assert_eq!(server.fetch_bytes("GET", &asked(&text, 320, 320), token.expose()).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn only_what_is_inside_the_library_is_read() {
    let server = Server::start_scanning().await;
    let b = beside(&server).await;
    let token = server.token("owner").await;
    // A picture outside the library's folders is not served, though the database says it is the title's.
    let away = format!("{}-logo", b.ids["away"]);
    assert_eq!(server.fetch_bytes("GET", &asked(&away, 320, 320), token.expose()).await.0, StatusCode::NOT_FOUND);
    // Nor one inside that is a link leading out of them.
    #[cfg(unix)]
    {
        let link = format!("{}-logo", b.ids["link"]);
        assert_eq!(server.fetch_bytes("GET", &asked(&link, 320, 320), token.expose()).await.0, StatusCode::NOT_FOUND);
    }
    let _ = &b.outside;
}

#[tokio::test]
async fn a_persons_photo_is_fetched_once_and_served_by_their_number() {
    let poster = render_title_poster(
        &TitlePoster { title: "Mira Vale".into(), line: String::new(), hue: None, frame: false },
        None,
    )
    .unwrap();
    let fetch = wms_metadata::FixtureFetch::new().bytes("mira.jpg", poster.clone());
    let server = Server::start_describing(fetch).await;
    let s = seed(&server).await;
    let (open, adult) = (s.open, s.adult);
    let person = server
        .db
        .write(move |tx| {
            for (name, photo) in [("Mira Vale", "https://pictures.example/mira.jpg"), ("Only Adult", "https://pictures.example/mira.jpg")] {
                tx.execute(
                    "INSERT INTO people (name, key, sort_name, photo) VALUES (?1, lower(?1), ?1, ?2)",
                    wms_db::rusqlite::params![name, photo],
                )?;
            }
            let (mira, grown) = (tx.last_insert_rowid() - 1, tx.last_insert_rowid());
            for (item, who) in [(open, mira), (adult, grown)] {
                tx.execute(
                    "INSERT INTO credits (item_id, person_id, source, role, position) VALUES (?1, ?2, 'test', 'cast', 0)",
                    wms_db::rusqlite::params![item, who],
                )?;
            }
            Ok::<_, wms_db::Error>(mira)
        })
        .await
        .unwrap();
    let token = server.token("owner").await;
    let id = format!("person-{person}");
    let (status, headers, body) = server.fetch_bytes("GET", &asked(&id, 3840, 3840), token.expose()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(read_header(std::io::Cursor::new(body.to_vec())).is_ok());
    assert_eq!(headers["content-type"], "image/jpeg");
    // Kept: asked again, it is not fetched again and the photo is a cached picture.
    let (_, _, again) = server.fetch_bytes("GET", &asked(&id, 3840, 3840), token.expose()).await;
    assert_eq!(again, body);
    let photo: String = server
        .db
        .read(move |c| {
            Ok::<_, wms_db::Error>(c.query_row("SELECT photo FROM people WHERE id = ?1", [person], |r| r.get(0))?)
        })
        .await
        .unwrap();
    assert!(photo.starts_with("cache:"), "{photo}");
    // Nobody and nothing else: a number that isn't anyone's.
    let (status, ..) = server.fetch_bytes("GET", &asked("person-999", 320, 320), token.expose()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn one_side_or_none_asked_keeps_the_shape_and_the_stored_size() {
    let server = Server::start_scanning().await;
    let s = seed(&server).await;
    let token = server.token("owner").await;
    let id = format!("{}-poster", s.open);
    let source = read_header(std::io::Cursor::new(s.original.clone())).unwrap();
    // Only a width: the height follows the shape.
    let (status, _, body) = server.fetch_bytes("GET", &format!("/api/v2/pictures/{id}?w=200"), token.expose()).await;
    assert_eq!(status, StatusCode::OK);
    let small = read_header(std::io::Cursor::new(body.to_vec())).unwrap();
    assert!(small.width <= 320 && small.width < source.width, "{}x{}", small.width, small.height);
    let (ratio, was) =
        (f64::from(small.width) / f64::from(small.height), f64::from(source.width) / f64::from(source.height));
    assert!((ratio - was).abs() < 0.02, "{ratio} vs {was}");
    // Only a height works the same.
    let (status, _, body) = server.fetch_bytes("GET", &format!("/api/v2/pictures/{id}?h=200"), token.expose()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(read_header(std::io::Cursor::new(body.to_vec())).unwrap().width < source.width);
    // Neither: as stored, since it is less than the cap.
    let (status, _, body) = server.fetch_bytes("GET", &format!("/api/v2/pictures/{id}"), token.expose()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.as_ref(), s.original.as_slice());
    // Too big or too small an ask is clamped, not refused.
    let (status, _, body) =
        server.fetch_bytes("GET", &format!("/api/v2/pictures/{id}?w=99999&h=0"), token.expose()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.is_empty());
}

#[tokio::test]
async fn a_photo_is_its_own_picture_without_what_the_camera_noted() {
    let server = Server::start_scanning().await;
    let s = seed(&server).await;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("a.jpg");
    // The camera's notes come first in the file: a place, in words here.
    let note = b"Exif\0\0SOMEWHERE";
    let mut noted = vec![0xFF, 0xD8, 0xFF, 0xE1, 0, u8::try_from(note.len() + 2).unwrap()];
    noted.extend(note);
    noted.extend(&s.original[2..]);
    std::fs::write(&file, &noted).unwrap();
    let path = file.to_string_lossy().into_owned();
    let write = server.db.write(move |tx| {
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (2, 'Photos', 'photos', 0)", [])?;
        tx.execute(
            "INSERT INTO items (library_id, kind, key, title, sort_title, added_at, updated_at)
             VALUES (2, 'photo', ?1, 'a', 'a', 0, 0)",
            [&path],
        )?;
        let item = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO media_files (item_id, path, size, modified) VALUES (?1, ?2, 1, 0)",
            wms_db::rusqlite::params![item, path],
        )?;
        Ok::<_, wms_db::Error>(item)
    });
    let photo = write.await.unwrap();
    let token = server.token("owner").await;
    for role in ["thumbnail", "poster"] {
        let ask = asked(&format!("{photo}-{role}"), 160, 160);
        let (status, headers, body) = server.fetch_bytes("GET", &ask, token.expose()).await;
        assert_eq!((status, headers["content-type"].to_str().unwrap()), (StatusCode::OK, "image/jpeg"), "{role}");
        let made = read_header(std::io::Cursor::new(body.to_vec())).unwrap();
        assert!(made.width <= 160, "{}", made.width);
        assert!(!body.windows(9).any(|w| w == b"SOMEWHERE"));
    }
}
