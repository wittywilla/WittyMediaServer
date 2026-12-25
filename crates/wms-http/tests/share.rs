// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Share links over the wire: making them, what a visitor with the secret gets, and when it all stops.

#![allow(clippy::unwrap_used)]

mod support;

use std::path::Path;

use bytes::Bytes;
use http::StatusCode;
use image::{ImageEncoder, RgbImage};
use serde_json::{Value, json};
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, types::*};
use wms_media::{Locate, Tools};

/// Text a camera or phone might leave in a file.
const PRIVATE: &str = "SomewhereSecret";

/// A JPEG 100 wide and 60 high as stored, held sideways (EXIF orientation 6), with a place noted in its EXIF and again
/// in an XMP block.
fn photo() -> Vec<u8> {
    let picture = RgbImage::from_fn(100, 60, |x, y| image::Rgb([x as u8, y as u8, 90]));
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
        .write_image(picture.as_raw(), 100, 60, image::ExtendedColorType::Rgb8)
        .unwrap();
    // One entry: orientation (tag 0x0112, a short, once) is 6. Then words that must not get out.
    let mut tiff = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec();
    tiff.extend_from_slice(format!("GPSLatitude {PRIVATE}").as_bytes());
    let mut out = jpeg[..2].to_vec();
    for body in [[&b"Exif\0\0"[..], &tiff].concat(), format!("http://ns.adobe.com/xap/1.0/\0{PRIVATE}").into_bytes()] {
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&u16::try_from(body.len() + 2).unwrap().to_be_bytes());
        out.extend_from_slice(&body);
    }
    out.extend_from_slice(&jpeg[2..]);
    out
}

fn has(bytes: &[u8], words: &str) -> bool {
    bytes.windows(words.len()).any(|w| w == words.as_bytes())
}

struct World {
    server: Server,
    owner: Client<Wire>,
    /// A picture for everyone, a video for adults, a film for everyone, a song.
    photo: i64,
    grown: i64,
    film: i64,
    song: i64,
    folder: tempfile::TempDir,
}

/// Puts a title with one file in the library.
async fn add(
    server: &Server,
    kind: &'static str,
    title: &'static str,
    age: i64,
    file: &Path,
    probe: Option<String>,
) -> i64 {
    let path = file.to_string_lossy().into_owned();
    let size = std::fs::metadata(file).map_or(0, |m| m.len() as i64);
    server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT OR IGNORE INTO libraries (id, name, kind, created_at) VALUES (1, 'P', 'photos', 0)",
                [],
            )?;
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, added_at, updated_at)
                 VALUES (1, ?1, ?2, ?2, lower(?2), ?3, 0, 0)",
                wms_db::rusqlite::params![kind, title, age],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO media_files (item_id, part, path, size, modified, probe) VALUES (?1, 0, ?2, ?3, 0, ?4)",
                wms_db::rusqlite::params![id, path, size, probe],
            )?;
            Ok::<_, wms_db::Error>(id)
        })
        .await
        .unwrap()
}

async fn world_with(tools: Option<Tools>) -> World {
    let server = Server::start_describing_with(wms_metadata::FixtureFetch::new(), tools).await;
    let folder = tempfile::tempdir().unwrap();
    let file = |name: &str, bytes: &[u8]| {
        let path = folder.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let photo = add(&server, "photo", "Harbour", 0, &file("harbour.jpg", &photo()), None).await;
    let grown = add(&server, "photo", "Grown", 18, &file("grown.jpg", &self::photo()), None).await;
    let film = add(&server, "movie", "Film", 0, &file("film.mp4", b"no video at all"), None).await;
    let song = add(&server, "track", "Song", 0, &file("song.mp3", b"la"), None).await;
    let owner = server.sign_in("owner").await;
    World { server, owner, photo, grown, film, song, folder }
}

async fn world() -> World {
    world_with(None).await
}

async fn person(w: &World, name: &str, role: Role) -> (Client<Wire>, String) {
    let made = w
        .owner
        .create_account(&NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None })
        .await
        .unwrap();
    (w.server.sign_in(name).await, made.id)
}

fn new_share(kind: ShareKind, ids: &[i64]) -> NewShare {
    NewShare {
        kind,
        item_ids: ids.iter().map(i64::to_string).collect(),
        title: (kind == ShareKind::Photos).then(|| "Summer".into()),
        days: 7,
        allow_download: false,
    }
}

/// What a visitor gets from an address: no account, no cookie.
async fn get(w: &World, path: &str) -> (StatusCode, http::HeaderMap, Bytes) {
    w.server.send_bytes("GET", path, &[]).await
}

async fn read(w: &World, path: &str) -> (StatusCode, Value) {
    let (status, _, body) = get(w, path).await;
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

/// The status and words of a refusal, so two can be compared.
async fn refusal(w: &World, path: &str) -> (StatusCode, Value) {
    let (status, mut body) = read(w, path).await;
    if let Some(body) = body.as_object_mut() {
        body.remove("instance");
    }
    (status, body)
}

fn at(secret: &str) -> String {
    format!("/api/v2/shared/{secret}")
}

fn item(secret: &str, id: i64, what: &str) -> String {
    format!("{}/items/{id}/{what}", at(secret))
}

#[tokio::test]
async fn a_visitor_sees_what_the_link_holds_and_no_more() {
    let w = world().await;
    let made = w.owner.create_share(&new_share(ShareKind::Photos, &[w.photo, w.film])).await.unwrap();
    let secret = made.secret.expose().to_owned();
    assert_eq!((made.share.items, made.share.title.as_deref()), (2, Some("Summer")));
    assert!(made.share.expires_at.is_some());

    let (status, held) = read(&w, &at(&secret)).await;
    assert_eq!(status, StatusCode::OK, "{held}");
    assert_eq!(held["kind"], "photos");
    assert_eq!(held["title"], "Summer");
    assert_eq!(held["allowDownload"], false);
    assert!(held["expiresAt"].is_string());
    let items = held["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(
        items[0],
        json!({ "id": w.photo.to_string(), "kind": "picture", "title": "Harbour",
        "picture": item(&secret, w.photo, "picture") })
    );
    assert_eq!(
        items[1],
        json!({ "id": w.film.to_string(), "kind": "video", "title": "Film",
        "playback": item(&secret, w.film, "playback") })
    );

    // What isn't in the link, what doesn't exist and originals not allowed are all the same nothing.
    let missing = refusal(&w, &at(&"A".repeat(43))).await;
    assert_eq!(missing.0, StatusCode::NOT_FOUND);
    let other = w.owner.create_share(&new_share(ShareKind::Item, &[w.photo])).await.unwrap();
    let other = other.secret.expose().to_owned();
    for path in [
        item(&other, w.film, "playback"),
        item(&secret, w.grown, "picture"),
        item(&secret, 999_999, "picture"),
        item(&secret, w.photo, "original"),
        item(&secret, w.photo, "playback"),
        item(&secret, w.photo, "video"),
        format!("{}/items/abc/picture", at(&secret)),
    ] {
        assert_eq!(refusal(&w, &path).await, missing, "{path}");
    }
}

#[tokio::test]
async fn a_shared_picture_loses_what_the_camera_noted() {
    let w = world().await;
    let made = w.owner.create_share(&new_share(ShareKind::Item, &[w.photo])).await.unwrap();
    let path = item(made.secret.expose(), w.photo, "picture");
    let (status, headers, body) = get(&w, &path).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "image/jpeg");
    assert_eq!(headers["cache-control"], "private, no-store");
    assert_eq!(headers["x-robots-tag"], "noindex");
    assert_eq!(headers["referrer-policy"], "no-referrer");
    assert!(has(&photo(), PRIVATE) && has(&photo(), "Exif"), "the file had something to lose");
    for words in [PRIVATE, "Exif", "GPS", "adobe"] {
        assert!(!has(&body, words), "{words}");
    }
    // Turned the way it was held.
    let header = wms_pictures::read_header(std::io::Cursor::new(body.to_vec())).unwrap();
    assert_eq!((header.width, header.height), (60, 100));
    // Never wider than asked for by more than the next fixed width, nor than the picture; nonsense is the widest.
    for ask in ["?w=10", "?w=1920", "?w=5000", "?w=-1", "?w=0"] {
        let (status, _, body) = get(&w, &format!("{path}{ask}")).await;
        assert_eq!(status, StatusCode::OK, "{ask}");
        assert!(!has(&body, PRIVATE), "{ask}");
    }
    // A picture the server can't read is not sent as it is.
    std::fs::write(w.folder.path().join("harbour.jpg"), format!("junk {PRIVATE}")).unwrap();
    assert_eq!(get(&w, &path).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_original_comes_only_when_the_link_allows_it() {
    let w = world().await;
    let body = NewShare { allow_download: true, ..new_share(ShareKind::Item, &[w.photo]) };
    let made = w.owner.create_share(&body).await.unwrap();
    let secret = made.secret.expose();
    let (_, held) = read(&w, &at(secret)).await;
    assert_eq!(held["allowDownload"], true);
    assert_eq!(held["title"], "Harbour");
    assert_eq!(held["items"][0]["original"], item(secret, w.photo, "original"));
    let path = item(secret, w.photo, "original");
    let (status, headers, body) = get(&w, &path).await;
    assert_eq!(status, StatusCode::OK);
    // The picture as it is, without what the camera and others noted, the place among it.
    assert!(!has(&body, PRIVATE) && !has(&body, "GPS") && !has(&body, "ns.adobe.com"));
    let shown = |bytes: &[u8]| image::load_from_memory(bytes).unwrap().to_rgb8();
    assert_eq!(shown(&body), shown(&photo()));
    let whole = body;
    assert_eq!(headers["content-type"], "image/jpeg");
    assert_eq!(headers["content-disposition"], format!("attachment; filename=\"picture-{}.jpg\"", w.photo).as_str());
    let (status, headers, body) = w.server.send_bytes("GET", &path, &[("range", "bytes=2-5")]).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(body.as_ref(), &whole[2..=5]);
    assert_eq!(headers["content-range"].to_str().unwrap(), format!("bytes 2-5/{}", whole.len()));
}

#[tokio::test]
async fn who_may_make_list_and_end_links() {
    let w = world().await;
    let (adult, adult_id) = person(&w, "Ada", Role::Adult).await;
    let (other, _) = person(&w, "Bo", Role::Adult).await;
    let status = |result: Result<ShareMade, witty_client_api::Error>| match result {
        Err(witty_client_api::Error::Problem(p)) => (p.status, p.code),
        other => panic!("expected a refusal, not {other:?}"),
    };
    let body = new_share(ShareKind::Item, &[w.photo]);
    for (name, role) in [("Kit", Role::Kids), ("Gus", Role::Guest)] {
        let (client, _) = person(&w, name, role).await;
        assert_eq!(status(client.create_share(&body).await), (403, "forbidden".into()), "{name}");
    }
    assert_eq!(status(w.owner.create_share(&new_share(ShareKind::Item, &[w.song])).await), (400, "invalid".into()));
    assert_eq!(status(w.owner.create_share(&NewShare { days: 3651, ..body.clone() }).await).0, 400);
    let mine = adult.create_share(&body).await.unwrap();

    // Lists and ends are each person's own; an administrator has everyone's.
    let token = w.server.token("Bo").await;
    let none = w.server.raw("GET", "/api/v2/shares", Some(token.expose()), None).await;
    assert_eq!(serde_json::from_str::<Value>(&none.2).unwrap(), json!({ "shares": [] }));
    let all = w.server.raw("GET", "/api/v2/shares?all=true", Some(token.expose()), None).await;
    assert_eq!(all.0, StatusCode::FORBIDDEN, "{}", all.2);
    let token = w.server.token("owner").await;
    let all = w.server.raw("GET", "/api/v2/shares?all=true", Some(token.expose()), None).await;
    let all: Value = serde_json::from_str(&all.2).unwrap();
    assert_eq!(all["shares"][0]["by"], json!({ "id": adult_id, "name": "Ada" }));
    assert!(!all.to_string().contains(mine.secret.expose()), "a secret is shown once");
    assert!(other.end_share(&mine.share.id).await.is_err());
    adult.end_share(&mine.share.id).await.unwrap();
    assert!(adult.end_share(&mine.share.id).await.is_err());
    let theirs = adult.create_share(&body).await.unwrap();
    w.owner.end_share(&theirs.share.id).await.unwrap();

    // The profile's limit and the server's setting.
    let limits = Limits { off: Some(vec![LimitFeature::Sharing]), ..Limits::default() };
    w.owner.set_limits(&adult_id, &limits).await.unwrap();
    assert_eq!(status(adult.create_share(&body).await), (403, "feature_off".into()));
    w.owner.set_limits(&adult_id, &Limits::default()).await.unwrap();
    let kept = at(adult.create_share(&body).await.unwrap().secret.expose());
    assert_eq!(get(&w, &kept).await.0, StatusCode::OK);
    let turn = async |on| {
        let values = [("shareLinks".to_owned(), Value::from(on))].into_iter().collect();
        w.owner.change_settings(&SettingsChange { values: Some(values), ..SettingsChange::default() }).await
    };
    assert_eq!(turn(false).await.unwrap().values["shareLinks"], false);
    assert_eq!(status(adult.create_share(&body).await), (403, "not_allowed".into()));
    assert_eq!(get(&w, &kept).await.0, StatusCode::NOT_FOUND, "links that were made rest too");
    turn(true).await.unwrap();
    assert_eq!(get(&w, &kept).await.0, StatusCode::OK);
    let token = w.server.token("Ada").await;
    let list = w.server.raw("GET", "/api/v2/shares", Some(token.expose()), None).await;
    let list: Value = serde_json::from_str(&list.2).unwrap();
    assert_eq!(list["shares"][0]["opened"], 2, "times its page was opened");
}

#[tokio::test]
async fn an_ended_expired_or_orphaned_link_is_like_one_that_never_was() {
    let w = world().await;
    let (adult, adult_id) = person(&w, "Ada", Role::Adult).await;
    let missing = refusal(&w, &at(&"A".repeat(43))).await;
    let make = || async { adult.create_share(&new_share(ShareKind::Item, &[w.grown])).await.unwrap() };

    let ended = make().await;
    let path = at(ended.secret.expose());
    assert_eq!(get(&w, &path).await.0, StatusCode::OK);
    adult.end_share(&ended.share.id).await.unwrap();
    assert_eq!(refusal(&w, &path).await, missing);

    let expired = make().await;
    let secret = expired.secret.expose();
    assert_eq!(get(&w, &item(secret, w.grown, "picture")).await.0, StatusCode::OK);
    w.server
        .db
        .write(|tx| tx.execute("UPDATE share_links SET expires_at = unixepoch()", []).map_err(wms_db::Error::from))
        .await
        .unwrap();
    for path in [at(secret), item(secret, w.grown, "picture")] {
        assert_eq!(refusal(&w, &path).await, missing, "{path}");
    }

    // The maker loses sight of the title after making the link, and every address of it stops.
    let kept = make().await;
    let secret = kept.secret.expose();
    let picture = item(secret, w.grown, "picture");
    assert_eq!(get(&w, &picture).await.0, StatusCode::OK);
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: true }), ..Limits::default() };
    w.owner.set_limits(&adult_id, &limits).await.unwrap();
    for path in [at(secret), picture.clone()] {
        assert_eq!(refusal(&w, &path).await.0, StatusCode::NOT_FOUND, "{path}");
    }
    w.owner.set_limits(&adult_id, &Limits::default()).await.unwrap();
    assert_eq!(get(&w, &picture).await.0, StatusCode::OK);
}

/// On its own, so that the guesses the other endings count don't make this address wait.
#[tokio::test]
async fn a_link_goes_with_its_makers_account() {
    let w = world().await;
    let (adult, adult_id) = person(&w, "Ada", Role::Adult).await;
    let kept = adult.create_share(&new_share(ShareKind::Item, &[w.grown])).await.unwrap();
    let secret = kept.secret.expose();
    let picture = item(secret, w.grown, "picture");
    assert_eq!(get(&w, &picture).await.0, StatusCode::OK);

    w.owner.delete_account(&adult_id).await.unwrap();
    for path in [at(secret), picture] {
        assert_eq!(refusal(&w, &path).await.0, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn guesses_from_one_address_have_to_wait() {
    let w = world().await;
    for n in 0..5 {
        assert_eq!(get(&w, &at(&format!("{n:0>43}"))).await.0, StatusCode::NOT_FOUND);
    }
    let (status, headers, _) = get(&w, &at("wrong")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(headers.contains_key("retry-after"));
}

/// Makes a two second video with FFmpeg.
fn video(tools: &Tools, path: &Path, codec: &str, extra: &[&str]) {
    let made = std::process::Command::new(&tools.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc=duration=2:size=320x240:rate=10"])
        .args(["-f", "lavfi", "-i", "sine=duration=2", "-pix_fmt", "yuv420p", "-c:v", codec])
        .args(extra)
        .arg("-y")
        .arg(path)
        .status()
        .unwrap();
    assert!(made.success(), "{path:?}");
}

#[tokio::test]
async fn a_video_is_sent_as_it_is_only_when_that_is_safe() {
    let Ok(tools) = Tools::locate(Locate::from_env()).await else {
        eprintln!("skipped: no ffmpeg on this machine");
        return;
    };
    let w = world_with(Some(tools.clone())).await;
    let dir = w.folder.path();
    let (plain, placed, old, webm) =
        (dir.join("plain.mp4"), dir.join("placed.mp4"), dir.join("old.mp4"), dir.join("small.webm"));
    video(&tools, &plain, "libx264", &["-c:a", "aac"]);
    // FFmpeg notes a place as `loci` in an MP4, and as `©xyz` (as phones do) in QuickTime's kind of the same file.
    let quicktime = dir.join("phone.mp4");
    let place = "location=+52.0000+004.0000/";
    video(&tools, &placed, "libx264", &["-c:a", "aac", "-metadata", place]);
    video(&tools, &quicktime, "libx264", &["-c:a", "aac", "-metadata", place, "-f", "mov"]);
    video(&tools, &old, "mpeg4", &["-c:a", "aac"]);
    video(&tools, &webm, "libvpx", &["-c:a", "libopus"]);
    let mut ids = Vec::new();
    for (title, file) in [("Plain", &plain), ("Placed", &placed), ("Old", &old), ("Web", &webm), ("Phone", &quicktime)]
    {
        ids.push(add(&w.server, "video", title, 0, file, None).await);
    }
    let made = w.owner.create_share(&new_share(ShareKind::Photos, &ids)).await.unwrap();
    let secret = made.secret.expose();

    for (id, file, kind) in [(ids[0], &plain, "video/mp4"), (ids[3], &webm, "video/webm")] {
        let (status, how) = read(&w, &item(secret, id, "playback")).await;
        assert_eq!(status, StatusCode::OK, "{how}");
        assert_eq!(how, json!({ "state": "file", "url": item(secret, id, "video") }), "{kind}");
        let bytes = std::fs::read(file).unwrap();
        let (status, headers, body) = get(&w, &item(secret, id, "video")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers["content-type"], kind);
        assert_eq!(headers["accept-ranges"], "bytes");
        assert_eq!(body.as_ref(), bytes.as_slice());
        let (status, _, body) = w.server.send_bytes("GET", &item(secret, id, "video"), &[("range", "bytes=-10")]).await;
        assert_eq!(status, StatusCode::PARTIAL_CONTENT);
        assert_eq!(body.as_ref(), &bytes[bytes.len() - 10..]);
    }
    assert!(has(&std::fs::read(&placed).unwrap(), "loci"), "the file says where");
    assert!(has(&std::fs::read(&quicktime).unwrap(), "+52.0000"), "the file says where");
    for id in [ids[1], ids[2], ids[4]] {
        let (status, how) = read(&w, &item(secret, id, "playback")).await;
        assert_eq!(status, StatusCode::OK, "{how}");
        assert_eq!(how, json!({ "state": "unavailable", "message": "This video can't be played from a share link." }));
        assert_eq!(get(&w, &item(secret, id, "video")).await.0, StatusCode::NOT_FOUND);
    }
    // No original of a video, even where originals of pictures are allowed.
    let body = NewShare { allow_download: true, ..new_share(ShareKind::Item, &[ids[1]]) };
    let made = w.owner.create_share(&body).await.unwrap();
    assert_eq!(get(&w, &item(made.secret.expose(), ids[1], "original")).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_video_that_has_to_be_converted_is_streamed_without_its_place() {
    let Ok(tools) = Tools::locate(Locate::from_env()).await else {
        eprintln!("skipped: no ffmpeg on this machine");
        return;
    };
    let w = world_with(Some(tools.clone())).await;
    let dir = w.folder.path();
    let (placed, old, third) = (dir.join("placed.mp4"), dir.join("old.mp4"), dir.join("third.mp4"));
    let place = ["-c:a", "aac", "-metadata", "location=+52.0000+004.0000/"];
    video(&tools, &placed, "libx264", &[&place[..], &["-f", "mov"]].concat());
    video(&tools, &old, "mpeg4", &place);
    video(&tools, &third, "mpeg4", &place);
    let mut ids = Vec::new();
    for (title, file) in [("Placed", &placed), ("Old", &old), ("Third", &third)] {
        ids.push(add(&w.server, "video", title, 0, file, None).await);
    }
    // In two files, which play as one.
    let part = dir.join("old part 2.mp4");
    std::fs::copy(&old, &part).unwrap();
    let second = part.to_string_lossy().into_owned();
    let first = ids[1];
    w.server
        .db
        .write(move |tx| {
            let sql = "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 1, ?2, 1, 0)";
            tx.execute(sql, wms_db::rusqlite::params![first, second]).map_err(wms_db::Error::from)
        })
        .await
        .unwrap();
    let made = w.owner.create_share(&new_share(ShareKind::Photos, &ids)).await.unwrap();
    let secret = made.secret.expose();
    // Without anything to convert with there is nothing to offer.
    assert_eq!(read(&w, &item(secret, ids[0], "playback")).await.1["state"], "unavailable");
    let folder = dir.join("transcode");
    w.server.app.enable_playback(wms_http::Playback::new(tools.clone(), folder.clone(), 2));

    let mut lengths = Vec::new();
    for id in [ids[0], ids[1]] {
        let list = item(secret, id, "hls/playlist.m3u8");
        let (status, how) = read(&w, &item(secret, id, "playback")).await;
        assert_eq!((status, &how), (StatusCode::OK, &json!({ "state": "stream", "url": list })));
        let (status, headers, body) = get(&w, &list).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            (&headers["x-robots-tag"], &headers["cache-control"]),
            (&"noindex".parse().unwrap(), &"no-store".parse().unwrap())
        );
        let text = String::from_utf8(body.to_vec()).unwrap();
        let mut film = Vec::new();
        let pieces = text.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).map(str::to_owned);
        for piece in std::iter::once("segments/init.mp4".to_owned()).chain(pieces) {
            let (status, headers, bytes) = get(&w, &item(secret, id, &format!("hls/{piece}"))).await;
            assert_eq!(status, StatusCode::OK, "{piece}");
            assert_eq!(headers["x-robots-tag"], "noindex");
            film.extend_from_slice(&bytes);
        }
        for words in ["+52.0", "loci", "location"] {
            assert!(!has(&film, words), "{words} got out");
        }
        let whole = dir.join(format!("whole-{id}.mp4"));
        std::fs::write(&whole, &film).unwrap();
        let info = tools.probe(&whole).await.unwrap();
        assert_eq!(info.video().unwrap().codec, "h264");
        lengths.push(info.duration_ms.unwrap());
    }
    assert!(lengths[1] > lengths[0] * 3 / 2, "both files of the second: {lengths:?}");

    // Two at once, whoever asks; a piece that never was is nothing.
    let (status, headers, _) = get(&w, &item(secret, ids[2], "hls/playlist.m3u8")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(headers.contains_key("retry-after"));
    assert_eq!(get(&w, &item(secret, ids[1], "hls/segments/9999.m4s")).await.0, StatusCode::NOT_FOUND);
    assert_eq!(get(&w, &item(secret, ids[0], "hls/segments/..%2Finit.mp4")).await.0, StatusCode::NOT_FOUND);
    assert_eq!(get(&w, &item(secret, w.film, "hls/playlist.m3u8")).await.0, StatusCode::NOT_FOUND, "not in the link");

    // An ended link stops its streams, and leaves nothing of them.
    w.owner.end_share(&made.share.id).await.unwrap();
    for what in ["hls/playlist.m3u8", "hls/segments/init.mp4", "hls/segments/0.m4s"] {
        assert_eq!(get(&w, &item(secret, ids[0], what)).await.0, StatusCode::NOT_FOUND, "{what}");
    }
    let left =
        |dir: &Path| std::fs::read_dir(dir).map_or(0, |d| d.flatten().filter(|e| e.file_name() != "lists").count());
    assert_eq!((left(&folder), left(&folder.join("lists"))), (0, 0));
}

#[tokio::test]
async fn a_picture_only_ffmpeg_reads_is_shared_clean_too() {
    let Ok(tools) = Tools::locate(Locate::from_env()).await else {
        eprintln!("skipped: no ffmpeg on this machine");
        return;
    };
    let w = world_with(Some(tools.clone())).await;
    let dir = w.folder.path();
    let make = |name: &str, size: &str, extra: &[&str]| {
        let path = dir.join(name);
        let source = format!("testsrc=size={size}:rate=1");
        let made = std::process::Command::new(&tools.ffmpeg)
            .args(["-v", "error", "-f", "lavfi", "-i", &source, "-frames:v", "1"])
            .args(extra)
            .arg(&path)
            .status()
            .unwrap();
        assert!(made.success(), "{name}");
        path
    };
    let words = format!("comment={PRIVATE}");
    let tiff = make("scan.tif", "640x480", &["-metadata", &words]);
    let big = make("big.jpg", "9000x6000", &["-update", "1", "-metadata", &words]);
    // Calls itself a picture, and is a list that names another file.
    let list = dir.join("list.heic");
    std::fs::write(&list, "#EXTM3U\n#EXTINF:1,\nharbour.jpg\n").unwrap();
    let mut ids = Vec::new();
    for (title, file) in [("Scan", &tiff), ("Big", &big), ("List", &list)] {
        ids.push(add(&w.server, "photo", title, 0, file, None).await);
    }
    let made = w.owner.create_share(&new_share(ShareKind::Photos, &ids)).await.unwrap();
    let secret = made.secret.expose();
    assert_eq!(get(&w, &item(secret, ids[0], "picture")).await.0, StatusCode::NOT_FOUND, "nothing reads it yet");
    w.server.app.enable_playback(wms_http::Playback::new(tools.clone(), dir.join("transcode"), 2));
    for (id, ask, size) in [(ids[0], "", (640, 480)), (ids[1], "", (1920, 1280)), (ids[0], "?w=320", (320, 240))] {
        let (status, headers, body) = get(&w, &format!("{}{ask}", item(secret, id, "picture"))).await;
        assert_eq!(status, StatusCode::OK, "{id}{ask}");
        assert_eq!(headers["content-type"], "image/jpeg");
        assert!(!has(&body, PRIVATE) && !has(&body, "Lavc"), "{id}{ask}");
        let header = wms_pictures::read_header(std::io::Cursor::new(body.to_vec())).unwrap();
        assert_eq!((header.width, header.height), size, "{id}{ask}");
    }
    assert_eq!(get(&w, &item(secret, ids[2], "picture")).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_shared_film_shows_its_poster() {
    let w = world().await;
    // Where the server keeps the artwork it fetched, as the scan and the signed-in picture route have it.
    let kept = wms_pictures::ImageCache::new(w.server.data.join("artwork")).put(&photo()).unwrap();
    let (film, location) = (w.film, format!("cache:{}", kept.name));
    let write = w.server.db.write(move |tx| {
        tx.execute(
            "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'poster', 'tmdb', ?2)",
            wms_db::rusqlite::params![film, location],
        )?;
        Ok::<_, wms_db::Error>(())
    });
    write.await.unwrap();
    let made = w.owner.create_share(&new_share(ShareKind::Item, &[w.film])).await.unwrap();
    let secret = made.secret.expose();
    for role in ["poster", "backdrop"] {
        let write = w.server.db.write(move |tx| {
            tx.execute("UPDATE item_pictures SET role = ?2 WHERE item_id = ?1", wms_db::rusqlite::params![film, role])?;
            Ok::<_, wms_db::Error>(())
        });
        write.await.unwrap();
        let (_, held) = read(&w, &at(secret)).await;
        assert_eq!(held["items"][0]["picture"], item(secret, w.film, "picture"), "{role}: {held}");
        let (status, headers, body) = get(&w, &item(secret, w.film, "picture")).await;
        assert_eq!(status, StatusCode::OK, "{role}");
        assert_eq!(headers["content-type"], "image/jpeg");
        assert!(!has(&body, PRIVATE), "written again without what the camera noted");
    }
    // A title that isn't in the link stays unfound.
    assert_eq!(get(&w, &item(secret, w.photo, "picture")).await.0, StatusCode::NOT_FOUND);
}

/// A link's page as a messenger asks for it.
async fn page_of(server: &Server, secret: &str) -> (StatusCode, http::HeaderMap, String) {
    server.send("GET", &format!("/s/{secret}"), &[("host", "media.example:9797")]).await
}

#[tokio::test]
async fn a_links_page_tells_a_messenger_what_it_is_only_while_it_stands() {
    let web = tempfile::tempdir().unwrap();
    let app_page = "<html><head><title>App</title></head><body></body></html>";
    std::fs::write(web.path().join("index.html"), app_page).unwrap();
    let folder = web.path().to_path_buf();
    let server = Server::start_built(move |app| app.web_folder(Some(folder))).await;
    let files = tempfile::tempdir().unwrap();
    let file = files.path().join("harbour.jpg");
    std::fs::write(&file, photo()).unwrap();
    let odd = add(&server, "photo", "<Kites> & \"string\"", 0, &file, None).await;
    let owner = server.sign_in("owner").await;
    let make = || async { owner.create_share(&new_share(ShareKind::Item, &[odd])).await.unwrap() };

    let good = make().await;
    let secret = good.secret.expose();
    let (status, headers, page) = page_of(&server, secret).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["x-robots-tag"], "noindex");
    assert!(page.contains(r#"<meta name="robots" content="noindex">"#), "{page}");
    assert!(page.contains(r#"content="&lt;Kites&gt; &amp; &quot;string&quot;""#), "{page}");
    assert!(!page.contains("<Kites>"), "{page}");
    let picture = format!(r#"content="http://media.example:9797/api/v2/shared/{secret}/items/{odd}/picture""#);
    assert!(page.contains(&picture), "{page}");
    assert!(page.contains("og:description") && page.contains("summary_large_image"), "{page}");
    assert_eq!(owner.list_shares(&Default::default()).await.unwrap().shares[0].opened, 0, "looking isn't opening");

    let ended = make().await;
    owner.end_share(&ended.share.id).await.unwrap();
    let expired = make().await;
    let id: i64 = expired.share.id.parse().unwrap();
    server
        .db
        .write(move |tx| {
            tx.execute("UPDATE share_links SET expires_at = unixepoch() - 1 WHERE id = ?1", [id])
                .map_err(wms_db::Error::from)
        })
        .await
        .unwrap();
    let (_, _, unknown) = page_of(&server, &"A".repeat(43)).await;
    assert!(unknown.contains("noindex") && !unknown.contains("og:") && !unknown.contains("twitter:"), "{unknown}");
    for gone in [ended.secret.expose(), expired.secret.expose()] {
        let (status, _, page) = page_of(&server, gone).await;
        assert_eq!((status, page), (StatusCode::OK, unknown.clone()));
    }
}
