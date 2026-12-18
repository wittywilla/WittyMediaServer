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
            let add = |kind: &str, title: &str, path: &str| -> i64 {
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
    // Time is counted in steps, as a player reports where it is.
    for seconds in [30, 40] {
        server.core.turn_screen_clock(Duration::from_secs(seconds));
        server.core.still_watching(&viewer).await;
    }
    let (status, _, body) = server.raw("GET", &path, Some(token.expose()), None).await;
    assert_eq!(status, 403);
    assert!(body.contains("screen_time"), "{body}");
}

// ---- video, subtitles and conversion: these need FFmpeg, and are skipped where there is none ----

use serde_json::{Value, json};

/// Makes a silent song and a short film (a test picture and silence) with FFmpeg. Nothing is played.
fn make_media(ffmpeg: &Path, folder: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let song = folder.join("silent song.mp3");
    let film = folder.join("test film.mp4");
    let run = |args: &[&str]| {
        let out = std::process::Command::new(ffmpeg).args(["-v", "error", "-y"]).args(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    run(&["-f", "lavfi", "-i", "anullsrc=r=44100:cl=stereo", "-t", "2", "-c:a", "libmp3lame", song.to_str().unwrap()]);
    run(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=160x96:rate=10",
        "-f",
        "lavfi",
        "-i",
        "anullsrc=r=44100:cl=stereo",
        "-t",
        "3",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-g",
        "10",
        "-c:a",
        "aac",
        film.to_str().unwrap(),
    ]);
    (song, film)
}

/// A library holding the made song, the made film (with a subtitle file beside it), and a show.
async fn seed_media(server: &Server, song: &Path, film: &Path, srt: &Path) -> (i64, i64, i64) {
    let (song, film, srt) =
        (song.to_string_lossy().into_owned(), film.to_string_lossy().into_owned(), srt.to_string_lossy().into_owned());
    server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Mixed', 'movies', 0)", [])?;
            let add = |kind: &str, title: &str, path: Option<&str>| -> i64 {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, runtime_ms, added_at, updated_at)
                     VALUES (1, ?1, ?2, ?2, lower(?2), 3000, 0, 0)",
                    wms_db::rusqlite::params![kind, title],
                )
                .unwrap();
                let id = tx.last_insert_rowid();
                if let Some(path) = path {
                    tx.execute(
                        "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1, 0)",
                        wms_db::rusqlite::params![id, path],
                    )
                    .unwrap();
                }
                id
            };
            let film_id = add("movie", "Test Film", Some(&film));
            tx.execute(
                "INSERT INTO side_files (item_id, role, path, facts) VALUES (?1, 'subtitle', ?2, '{\"language\":\"en\"}')",
                wms_db::rusqlite::params![film_id, srt],
            )
            .unwrap();
            Ok::<_, wms_library::Error>((add("track", "Silent Song", Some(&song)), film_id, add("show", "A Show", None)))
        })
        .await
        .unwrap()
}

async fn post(server: &Server, path: &str, token: &str, body: &Value) -> (http::StatusCode, Value) {
    let (status, _, text) = server.raw("POST", path, Some(token), Some(("application/json", &body.to_string()))).await;
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

async fn web_device(server: &Server, token: &str) -> Value {
    let (status, _, text) = server.raw("GET", "/api/v2/playback/profiles", Some(token), None).await;
    assert_eq!(status, 200, "{text}");
    let profiles: Value = serde_json::from_str(&text).unwrap();
    let all = profiles["profiles"].as_array().unwrap();
    assert!(all.len() >= 4, "web, two Apple TVs and Android TV");
    all.iter().find(|p| p["id"] == "web").unwrap()["device"].clone()
}

#[tokio::test]
async fn songs_and_films_say_how_they_play() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ffmpeg = wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap().ffmpeg;
    let (song_file, film_file) = make_media(&ffmpeg, folder.path());
    let srt = folder.path().join("test film.en.srt");
    std::fs::write(&srt, "1\n00:00:00,500 --> 00:00:02,000\nA line of words\n").unwrap();
    let (song, film, show) = seed_media(&server, &song_file, &film_file, &srt).await;
    let device = web_device(&server, token).await;

    // A song plays as it is, with no picture: the client shows a visualiser.
    let (status, played) =
        post(&server, &format!("/api/v2/items/{song}/playback"), token, &json!({ "device": device })).await;
    assert_eq!(status, 201, "{played}");
    assert_eq!(
        (played["kind"].as_str(), played["hasVideo"].as_bool(), played["method"].as_str()),
        (Some("music"), Some(false), Some("direct"))
    );
    let url = played["url"].as_str().unwrap();
    assert!(url.starts_with("/api/v2/playbacks/v-"), "{url}");
    // The address stands for the sign-in: no header, and pieces work.
    let (status, headers, body) = server.send("GET", url, &[("range", "bytes=0-3")]).await;
    assert_eq!(status, 206);
    assert_eq!(headers["content-range"].to_str().unwrap().split('/').next().unwrap(), "bytes 0-3");
    assert_eq!(body.len(), 4);
    let (status, ..) = server.send("GET", "/api/v2/playbacks/v-0123456789abcdef/file", &[]).await;
    assert_eq!(status, 404, "an address nobody was given");

    // A film the web can play as it is: direct, with its picture.
    let (status, played) =
        post(&server, &format!("/api/v2/items/{film}/playback"), token, &json!({ "device": device })).await;
    assert_eq!(status, 201, "{played}");
    assert_eq!((played["kind"].as_str(), played["hasVideo"].as_bool()), (Some("film"), Some(true)));
    assert_eq!(played["method"], "direct", "{played}");
    assert_eq!(played["mimeType"], "video/mp4");
    assert_eq!(played["audioTracks"].as_array().unwrap().len(), 1);
    // The subtitle file beside it is a track, served as WebVTT.
    let subs = played["subtitleTracks"].as_array().unwrap();
    assert_eq!(subs.len(), 1, "{played}");
    let (status, headers, vtt) = server.send("GET", subs[0]["url"].as_str().unwrap(), &[]).await;
    assert_eq!(status, 200, "{vtt}");
    assert!(headers["content-type"].to_str().unwrap().starts_with("text/vtt"));
    assert!(vtt.starts_with("WEBVTT") && vtt.contains("A line of words"), "{vtt}");

    // Only titles that play can be played, and nothing is made for a title nobody can see.
    let (status, refused) =
        post(&server, &format!("/api/v2/items/{show}/playback"), token, &json!({ "device": device })).await;
    assert_eq!((status.as_u16(), refused["code"].as_str()), (400, Some("invalid")));
    let (status, _) = post(&server, "/api/v2/items/99999/playback", token, &json!({ "device": device })).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_converted_film_plays_in_pieces_and_stops() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ffmpeg = wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap().ffmpeg;
    let (song_file, film_file) = make_media(&ffmpeg, folder.path());
    let srt = folder.path().join("test film.en.srt");
    std::fs::write(&srt, "1\n00:00:00,500 --> 00:00:02,000\nA line of words\n").unwrap();
    let (_, film, _) = seed_media(&server, &song_file, &film_file, &srt).await;
    let device = web_device(&server, token).await;

    let (status, played) = post(
        &server,
        &format!("/api/v2/items/{film}/playback"),
        token,
        &json!({ "device": device, "forceTranscode": true }),
    )
    .await;
    assert_eq!(status, 201, "{played}");
    assert_ne!(played["method"], "direct");
    assert_eq!(played["mimeType"], "application/vnd.apple.mpegurl");
    assert!(!played["reasons"].as_array().unwrap().is_empty(), "it says why");
    let master = played["url"].as_str().unwrap().to_owned();
    let base = master.strip_suffix("master.m3u8").unwrap().to_owned();

    let (status, headers, text) = server.send("GET", &master, &[]).await;
    assert_eq!(status, 200, "{text}");
    assert_eq!(headers["content-type"], "application/vnd.apple.mpegurl");
    assert!(text.contains("playlist.m3u8"), "{text}");
    let (status, _, list) = server.send("GET", &format!("{base}playlist.m3u8"), &[]).await;
    assert_eq!(status, 200, "{list}");
    assert!(list.contains("segments/0.m4s") && list.contains("segments/init.mp4"), "{list}");
    let (status, headers, _) = server.raw("GET", &format!("{base}segments/init.mp4"), None, None).await;
    assert_eq!(status, 200);
    assert_eq!(headers["content-type"], "video/mp4");
    let (status, headers, _) = server.raw("GET", &format!("{base}segments/0.m4s"), None, None).await;
    assert_eq!(status, 200);
    assert!(headers["content-length"].to_str().unwrap().parse::<u32>().unwrap() > 0);
    let (status, ..) = server.raw("GET", &format!("{base}segments/oops.m4s"), None, None).await;
    assert_eq!(status, 404, "not a segment");

    // How it is keeping up, and the rate the player says.
    let (status, _, work) = server.send("GET", &format!("{base}work"), &[]).await;
    assert_eq!(status, 200, "{work}");
    assert!(serde_json::from_str::<Value>(&work).unwrap()["work"]["encoder"].is_string());
    let (status, _, pace) =
        server.raw("PUT", &format!("{base}rate"), None, Some(("application/json", "{\"ratePercent\":200}"))).await;
    assert_eq!(status, 200, "{pace}");
    assert_eq!(serde_json::from_str::<Value>(&pace).unwrap()["ratePercent"], 200);
    let (status, ..) =
        server.raw("PUT", &format!("{base}rate"), None, Some(("application/json", "{\"ratePercent\":0}"))).await;
    assert_eq!(status, 400);

    // Only whoever started it may stop it, and then its addresses are gone.
    let owner = server.sign_in("owner").await;
    let other = owner
        .create_account(&NewAccount {
            name: "Neighbour".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let neighbour = server.token("Neighbour").await;
    let id = played["id"].as_str().unwrap();
    let (status, ..) = server.raw("DELETE", &format!("/api/v2/playbacks/{id}"), Some(neighbour.expose()), None).await;
    assert_eq!(status, 404);
    let (status, ..) = server.raw("DELETE", &format!("/api/v2/playbacks/{id}"), Some(token), None).await;
    assert_eq!(status, 204);
    let (status, ..) = server.send("GET", &master, &[]).await;
    assert_eq!(status, 404);
    drop(other);
}

#[tokio::test]
async fn the_speed_test_sends_zeros_and_profiles_are_listed() {
    let server = Server::start().await;
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let (status, headers, body) = server.raw("GET", "/api/v2/playback/speedtest", Some(token), None).await;
    assert_eq!((status.as_u16(), body.len()), (200, 512 * 1024));
    assert!(body.bytes().all(|b| b == 0));
    assert_eq!(headers["cache-control"], "no-store");
    let (_, _, body) = server.raw("GET", "/api/v2/playback/speedtest?kb=64", Some(token), None).await;
    assert_eq!(body.len(), 64 * 1024);
    for kb in ["63", "4097", "x"] {
        let (status, ..) = server.raw("GET", &format!("/api/v2/playback/speedtest?kb={kb}"), Some(token), None).await;
        assert_eq!(status, 400, "kb={kb}");
    }
    let (status, ..) = server.raw("GET", "/api/v2/playback/speedtest", None, None).await;
    assert_eq!(status, 401);
    assert!(!web_device(&server, token).await["containers"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn playing_is_refused_when_time_is_up() {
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
    let viewer = server.core.viewer(token.expose()).await.unwrap().unwrap();
    server.core.start_playing(&viewer).await.unwrap();
    // Time is counted in steps, as a player reports where it is.
    for seconds in [30, 40] {
        server.core.turn_screen_clock(Duration::from_secs(seconds));
        server.core.still_watching(&viewer).await;
    }
    let device = json!({ "containers": [], "video": [], "audio": [], "subtitles": [], "hls": true });
    let (status, refused) =
        post(&server, &format!("/api/v2/items/{song}/playback"), token.expose(), &json!({ "device": device })).await;
    assert_eq!((status.as_u16(), refused["code"].as_str()), (403, Some("screen_time")), "{refused}");
}
