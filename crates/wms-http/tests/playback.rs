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
    let (status, _, work) = server.raw("GET", &format!("{base}work"), Some(token), None).await;
    assert_eq!(status, 200, "{work}");
    assert!(serde_json::from_str::<Value>(&work).unwrap()["work"]["encoder"].is_string());
    let (status, _, pace) = server
        .raw("PUT", &format!("{base}rate"), Some(token), Some(("application/json", "{\"ratePercent\":200}")))
        .await;
    assert_eq!(status, 200, "{pace}");
    assert_eq!(serde_json::from_str::<Value>(&pace).unwrap()["ratePercent"], 200);
    let (status, ..) =
        server.raw("PUT", &format!("{base}rate"), Some(token), Some(("application/json", "{\"ratePercent\":0}"))).await;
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

// ---- the playback address as a credential ----

use std::sync::{Arc, Mutex, OnceLock};

/// What the server logged, kept so a test can look for what must never be in it.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Log {
    type Writer = Log;
    fn make_writer(&'a self) -> Log {
        self.clone()
    }
}

fn logged() -> String {
    static LOG: OnceLock<Log> = OnceLock::new();
    let log = LOG.get_or_init(|| {
        let log = Log::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(log.clone())
            .with_max_level(tracing::Level::DEBUG)
            .with_ansi(false)
            .finish();
        let _ = tracing::subscriber::set_global_default(subscriber);
        log
    });
    String::from_utf8_lossy(&log.0.lock().unwrap()).into_owned()
}

async fn ffmpeg_path() -> std::path::PathBuf {
    wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap().ffmpeg
}

async fn adult(owner: &witty_client_api::Client<support::Wire>, name: &str) {
    owner
        .create_account(&NewAccount {
            name: name.into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_playback_address_only_fetches_and_dies_with_its_sign_in() {
    let Some(server) = Server::start_media().await else { return };
    logged(); // the log is kept from here
    let owner = server.owner().await;
    adult(&owner, "Neighbour").await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let (song_file, film_file) = make_media(&ffmpeg_path().await, folder.path());
    let srt = folder.path().join("test film.en.srt");
    std::fs::write(&srt, "1\n00:00:00,500 --> 00:00:02,000\nA line of words\n").unwrap();
    let (song, film, _) = seed_media(&server, &song_file, &film_file, &srt).await;
    let device = web_device(&server, token).await;
    let start = |item: i64, body: Value| {
        let (server, token) = (&server, token.to_owned());
        async move {
            let (status, played) = post(server, &format!("/api/v2/items/{item}/playback"), &token, &body).await;
            assert_eq!(status, 201, "{played}");
            played
        }
    };

    // 128 random bits, never the same twice.
    let one = start(song, json!({ "device": device })).await;
    let two = start(song, json!({ "device": device })).await;
    let (id, other) = (one["id"].as_str().unwrap(), two["id"].as_str().unwrap());
    let hex = |s: &str| s.strip_prefix("v-").is_some_and(|h| h.len() == 32 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    assert!(hex(id) && hex(other) && id != other, "{id} {other}");

    // Looked up whole: no part of an address, and nothing added to one, finds anything.
    for wrong in [&id[..20], &id[..id.len() - 1], "v-", "", &format!("{id}0")] {
        let (status, ..) = server.send("GET", &format!("/api/v2/playbacks/{wrong}/file"), &[]).await;
        assert_eq!(status, 404, "{wrong:?}");
    }
    let (status, ..) = server.send("GET", &format!("/api/v2/playbacks/{id}/file"), &[("range", "bytes=0-1")]).await;
    assert_eq!(status, 206);

    // It only fetches: changing or stopping needs the sign-in of whoever started it.
    let film_play = start(film, json!({ "device": device, "forceTranscode": true })).await;
    let base = film_play["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
    let neighbour = server.token("Neighbour").await;
    let rate = ("application/json", "{\"ratePercent\":100}");
    for path in [format!("{base}rate"), format!("{base}work")] {
        let method = if path.ends_with("rate") { "PUT" } else { "GET" };
        let body = (method == "PUT").then_some(rate);
        let (status, ..) = server.raw(method, &path, None, body).await;
        assert_eq!(status, 401, "{path}: the address alone doesn't change anything");
        let (status, ..) = server.raw(method, &path, Some(neighbour.expose()), body).await;
        assert_eq!(status, 404, "{path}: nor does someone else");
        let (status, ..) = server.raw(method, &path, Some(token), body).await;
        assert_eq!(status, 200, "{path}");
    }
    let (status, ..) = server.raw("DELETE", &format!("/api/v2/playbacks/{id}"), None, None).await;
    assert_eq!(status, 401);
    let (status, ..) =
        server.raw("POST", &format!("/api/v2/items/{song}/playback"), None, Some(("application/json", "{}"))).await;
    assert_eq!(status, 401, "an address starts nothing");

    // The log has the shape of every request and none of the addresses.
    let (status, ..) = server.send("GET", &format!("{base}master.m3u8"), &[]).await;
    assert_eq!(status, 200);
    let log = logged();
    assert!(log.contains("/playbacks/<redacted>/master.m3u8"), "{log}");
    for secret in [id, other, film_play["id"].as_str().unwrap()] {
        assert!(!log.contains(secret), "an address is in the log");
    }

    // It dies with the sign-in that started it: signed out...
    let signed = server.token("owner").await;
    let mine = start_with(&server, signed.expose(), song, &device).await;
    let url = mine["url"].as_str().unwrap().to_owned();
    let (status, ..) = server.send("GET", &url, &[("range", "bytes=0-1")]).await;
    assert_eq!(status, 206);
    let viewer = server.core.viewer(signed.expose()).await.unwrap().unwrap();
    server.core.sign_out(&viewer, viewer.session).await.unwrap();
    let (status, ..) = server.send("GET", &url, &[("range", "bytes=0-1")]).await;
    assert_eq!(status, 404, "signed out");

    // ... or switched to another profile.
    let switching = server.token("owner").await;
    let mine = start_with(&server, switching.expose(), song, &device).await;
    let url = mine["url"].as_str().unwrap().to_owned();
    let (status, ..) = server.send("GET", &url, &[("range", "bytes=0-1")]).await;
    assert_eq!(status, 206);
    let device_client = server.client().with_token(switching);
    device_client
        .switch_profile(&ProfileSwitch {
            name: "Neighbour".into(),
            password: Some(PASSWORD.into_secret()),
            code: None,
            device: "tv".into(),
            parents_pin: None,
        })
        .await
        .unwrap();
    let (status, ..) = server.send("GET", &url, &[("range", "bytes=0-1")]).await;
    assert_eq!(status, 404, "switched away");
    // Others that the owner started under another sign-in go on.
    let (status, ..) = server.send("GET", &format!("/api/v2/playbacks/{id}/file"), &[("range", "bytes=0-1")]).await;
    assert_eq!(status, 206);
}

async fn start_with(server: &Server, token: &str, item: i64, device: &Value) -> Value {
    let (status, played) =
        post(server, &format!("/api/v2/items/{item}/playback"), token, &json!({ "device": device })).await;
    assert_eq!(status, 201, "{played}");
    played
}

#[tokio::test]
async fn a_playback_nobody_asks_for_ends() {
    let Some(server) = Server::start_media_idle(Duration::from_secs(3)).await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let (song_file, film_file) = make_media(&ffmpeg_path().await, folder.path());
    let srt = folder.path().join("a.srt");
    std::fs::write(&srt, "1\n00:00:00,500 --> 00:00:02,000\nWords\n").unwrap();
    let (song, ..) = seed_media(&server, &song_file, &film_file, &srt).await;
    let device = web_device(&server, token).await;
    let played = start_with(&server, token, song, &device).await;
    let url = played["url"].as_str().unwrap().to_owned();
    // Each use gives it more time: it lasts as long as something asks within the time.
    for _ in 0..2 {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let (status, ..) = server.send("GET", &url, &[("range", "bytes=0-1")]).await;
        assert_eq!(status, 206);
    }
    tokio::time::sleep(Duration::from_millis(3500)).await;
    let (status, ..) = server.send("GET", &url, &[("range", "bytes=0-1")]).await;
    assert_eq!(status, 404, "nothing asked for it");
}

// ---- conversions: a ladder, parts, hardware, burned-in and listed subtitles, discs ----

/// Runs FFmpeg to make a file.
fn ffmpeg(ffmpeg: &Path, args: &[&str]) {
    let out = std::process::Command::new(ffmpeg).args(["-v", "error", "-y"]).args(args).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

/// A test picture of this size and length, with silence, as H.264 and AAC.
fn make_film(ff: &Path, to: &Path, size: &str, seconds: &str, extra: &[&str]) {
    let source = format!("testsrc=size={size}:rate=10");
    let mut args = vec!["-f", "lavfi", "-i", &source, "-f", "lavfi", "-i", "anullsrc=r=44100:cl=stereo", "-t", seconds];
    args.extend(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "10", "-c:a", "aac"]);
    args.extend(extra);
    args.push(to.to_str().unwrap());
    ffmpeg(ff, &args);
}

/// A film item whose files are these parts, in order, with this runtime.
async fn seed_film(server: &Server, runtime_ms: i64, parts: &[&Path]) -> i64 {
    let parts: Vec<String> = parts.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, runtime_ms, added_at, updated_at)
                 VALUES (1, 'movie', 'f', 'Made Film', 'made film', ?1, 0, 0)",
                [runtime_ms],
            )?;
            let id = tx.last_insert_rowid();
            for (n, path) in parts.iter().enumerate() {
                tx.execute(
                    "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, ?2, ?3, 1, 0)",
                    wms_db::rusqlite::params![id, n as i64, path],
                )?;
            }
            Ok::<_, wms_library::Error>(id)
        })
        .await
        .unwrap()
}

/// The text of a playlist, asked again while the server is still making it.
async fn playlist_when(server: &Server, url: &str, ready: impl Fn(&str) -> bool) -> String {
    for _ in 0..400 {
        let (status, _, text) = server.raw("GET", url, None, None).await;
        if status == 200 && ready(&text) {
            return text;
        }
        assert!(status == 200 || status == 503, "{url}: {status} {text}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{url} never got there");
}

/// Seconds the pieces of a playlist add up to.
fn listed(text: &str) -> f64 {
    text.lines()
        .filter_map(|l| l.strip_prefix("#EXTINF:"))
        .filter_map(|l| l.trim_end_matches(',').split(',').next()?.parse::<f64>().ok())
        .sum()
}

#[tokio::test]
async fn a_robust_stream_offers_a_ladder_of_steps() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ff = ffmpeg_path().await;
    let film = folder.path().join("tall film.mp4");
    make_film(&ff, &film, "1280x720", "2", &[]);
    let id = seed_film(&server, 2000, &[&film]).await;
    let device = web_device(&server, token).await;
    let body = json!({ "device": device, "forceTranscode": true, "streaming": "robust", "measuredKbps": 6000 });
    let (status, played) = post(&server, &format!("/api/v2/items/{id}/playback"), token, &body).await;
    assert_eq!(status, 201, "{played}");
    let master = played["url"].as_str().unwrap().to_owned();
    let base = master.strip_suffix("master.m3u8").unwrap().to_owned();
    let (status, _, text) = server.raw("GET", &master, None, None).await;
    assert_eq!(status, 200, "{text}");
    // Four steps, the one to start at first (the plan's own choice for what the connection carried).
    let steps: Vec<&str> = text.lines().filter(|l| l.starts_with("#EXT-X-STREAM-INF")).collect();
    assert_eq!(steps.len(), 4, "{text}");
    assert!(steps[0].contains("BANDWIDTH=2800000") && steps[0].contains("720"), "{}", steps[0]);
    let bandwidths: Vec<u32> = steps
        .iter()
        .map(|l| l.split("BANDWIDTH=").nth(1).unwrap().split(',').next().unwrap().parse().unwrap())
        .collect();
    assert_eq!(bandwidths[1..], [5_000_000u32.min(bandwidths[1]), bandwidths[2], bandwidths[3]][..]);
    let media: Vec<&str> = text.lines().filter(|l| l.starts_with("playlist.m3u8?rung=")).collect();
    assert_eq!(media.len(), 4, "{text}");
    // Each step has a playlist of its own, whose pieces ask for the same step.
    for (k, rung) in [(0, "rung=0"), (2, "rung=2"), (3, "rung=3")] {
        let (status, _, list) = server.raw("GET", &format!("{base}playlist.m3u8?{rung}"), None, None).await;
        assert_eq!(status, 200, "{list}");
        assert!(list.contains(&format!("segments/0.m4s?rung={k}")), "{list}");
        assert!(list.contains(&format!("segments/init.mp4?rung={k}")), "{list}");
    }
    let (status, _, _) = server.raw("GET", &format!("{base}segments/init.mp4?rung=1"), None, None).await;
    assert_eq!(status, 200);
    let (status, headers, _) = server.raw("GET", &format!("{base}segments/0.m4s?rung=2"), None, None).await;
    assert_eq!(status, 200);
    assert!(headers["content-length"].to_str().unwrap().parse::<u32>().unwrap() > 0);
    for wrong in ["rung=4", "rung=-1", "rung=99"] {
        let (status, ..) = server.raw("GET", &format!("{base}playlist.m3u8?{wrong}"), None, None).await;
        assert!(status == 404 || status == 400, "{wrong}: {status}");
    }
    // Stopping it ends every step.
    let (status, ..) =
        server.raw("DELETE", &format!("/api/v2/playbacks/{}", played["id"].as_str().unwrap()), Some(token), None).await;
    assert_eq!(status, 204);
    let (status, ..) = server.raw("GET", &master, None, None).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_film_in_two_files_plays_as_one_stream() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ff = ffmpeg_path().await;
    let (first, second) = (folder.path().join("part one.mp4"), folder.path().join("part two.mp4"));
    make_film(&ff, &first, "160x96", "2", &[]);
    make_film(&ff, &second, "160x96", "2", &[]);
    let id = seed_film(&server, 4000, &[&first, &second]).await;
    let device = web_device(&server, token).await;
    let (status, played) =
        post(&server, &format!("/api/v2/items/{id}/playback"), token, &json!({ "device": device })).await;
    assert_eq!(status, 201, "{played}");
    assert_ne!(played["method"], "direct", "a file can't be played whole when the film is in two: {played}");
    assert_eq!(played["runtimeMs"], 4000);
    let base = played["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
    let list = playlist_when(&server, &format!("{base}playlist.m3u8"), |t| t.contains("#EXT-X-ENDLIST")).await;
    let seconds = listed(&list);
    assert!((seconds - 4.0).abs() < 0.8, "both parts are in it: {seconds} s\n{list}");
    let last = list.lines().rfind(|l| l.starts_with("segments/") && l.contains(".m4s")).unwrap();
    let (status, ..) = server.raw("GET", &format!("{base}{last}"), None, None).await;
    assert_eq!(status, 200, "the end of the second part");
}

/// Whether this FFmpeg can draw subtitles into a picture.
fn can_burn(ff: &Path) -> bool {
    let out = std::process::Command::new(ff).args(["-hide_banner", "-filters"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().any(|l| l.split_whitespace().nth(1) == Some("subtitles"))
}

#[tokio::test]
async fn subtitles_are_burned_in_when_asked_for_and_listed_when_the_device_reads_them() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ff = ffmpeg_path().await;
    let film = folder.path().join("words film.mp4");
    make_film(&ff, &film, "320x180", "3", &[]);
    let srt = folder.path().join("words film.en.srt");
    std::fs::write(&srt, "1\n00:00:00,500 --> 00:00:02,500\nA line of words\n").unwrap();
    // The same film again with the words inside it.
    let inside = folder.path().join("inside film.mkv");
    ffmpeg(
        &ff,
        &[
            "-i",
            film.to_str().unwrap(),
            "-i",
            srt.to_str().unwrap(),
            "-c",
            "copy",
            "-c:s",
            "srt",
            inside.to_str().unwrap(),
        ],
    );
    let (song_file, _) = make_media(&ff, folder.path());
    let (_, with_sidecar, _) = seed_media(&server, &song_file, &film, &srt).await;
    let device = web_device(&server, token).await;
    let url = |id: i64| format!("/api/v2/items/{id}/playback");

    // Drawn into the picture: the plan says so, and the pieces are made.
    if can_burn(&ff) {
        let body = json!({ "device": device, "burnSubtitles": true, "subtitleTrack": 0, "forceTranscode": true });
        let (status, played) = post(&server, &url(with_sidecar), token, &body).await;
        assert_eq!(status, 201, "{played}");
        assert_eq!(played["method"], "transcode", "{played}");
        let base = played["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
        let (status, _, master) = server.raw("GET", &format!("{base}master.m3u8"), None, None).await;
        assert!(
            status == 200 && !master.contains("TYPE=SUBTITLES"),
            "nothing is listed when it is in the picture: {master}"
        );
        let (status, headers, _) = server.raw("GET", &format!("{base}segments/0.m4s"), None, None).await;
        assert_eq!(status, 200, "the burned picture is made");
        assert!(headers["content-length"].to_str().unwrap().parse::<u32>().unwrap() > 0);
    }

    // Listed in the master playlist, for a device that reads them there.
    let mut reads = device.clone();
    reads["hls"] = json!(true);
    reads["subtitles"] = json!([{ "format": "subrip", "hls": true }, { "format": "webvtt", "hls": true }]);
    let body = json!({ "device": reads, "forceTranscode": true, "subtitleTrack": 0 });
    let (status, played) = post(&server, &url(with_sidecar), token, &body).await;
    assert_eq!(status, 201, "{played}");
    let base = played["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
    let (status, _, master) = server.raw("GET", &format!("{base}master.m3u8"), None, None).await;
    assert_eq!(status, 200, "{master}");
    assert!(master.contains("#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\""), "{master}");
    assert!(master.contains("LANGUAGE=\"en\"") && master.contains("URI=\"subtitles/0.m3u8\""), "{master}");
    assert!(master.contains("SUBTITLES=\"subs\""), "{master}");
    let (status, _, list) = server.raw("GET", &format!("{base}subtitles/0.m3u8"), None, None).await;
    assert_eq!(status, 200, "{list}");
    assert!(list.contains("0.vtt"), "{list}");
    let (status, _, vtt) = server.raw("GET", &format!("{base}subtitles/0.vtt"), None, None).await;
    assert!(status == 200 && vtt.contains("A line of words"), "{vtt}");

    // A track inside the file is listed the same way, read from the file by FFmpeg.
    let inside_id = {
        let path = inside.to_string_lossy().into_owned();
        server
            .db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, runtime_ms, added_at, updated_at)
                     VALUES (1, 'movie', 'in', 'Inside', 'inside', 3000, 0, 0)",
                    [],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1, 0)",
                    wms_db::rusqlite::params![id, path],
                )?;
                Ok::<_, wms_library::Error>(id)
            })
            .await
            .unwrap()
    };
    let (status, played) = post(&server, &url(inside_id), token, &body).await;
    assert_eq!(status, 201, "{played}");
    let base = played["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
    let (status, _, master) = server.raw("GET", &format!("{base}master.m3u8"), None, None).await;
    assert!(status == 200 && master.contains("TYPE=SUBTITLES"), "{master}");
    let (status, _, vtt) = server.raw("GET", &format!("{base}subtitles/0.vtt"), None, None).await;
    assert!(status == 200 && vtt.contains("A line of words"), "{vtt}");
    if can_burn(&ff) {
        let body = json!({ "device": device, "burnSubtitles": true, "subtitleTrack": 0, "forceTranscode": true });
        let (status, played) = post(&server, &url(inside_id), token, &body).await;
        assert_eq!(status, 201, "{played}");
        let reasons = played["reasons"].to_string();
        assert!(reasons.contains("burn"), "it says the subtitles are drawn in: {reasons}");
        let base = played["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
        let (status, ..) = server.raw("GET", &format!("{base}segments/0.m4s"), None, None).await;
        assert_eq!(status, 200, "a track inside the file, burned in");
    }
}

#[tokio::test]
async fn a_stream_starts_again_and_is_copied_or_converted_as_the_plan_says() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ff = ffmpeg_path().await;
    // The same picture in a container the web can't open (so its picture is only copied) and in one it can.
    let mkv = folder.path().join("copied film.mkv");
    make_film(&ff, &mkv, "160x96", "3", &[]);
    let id = seed_film(&server, 3000, &[&mkv]).await;
    let device = web_device(&server, token).await;
    let start = |body: Value| {
        let server = &server;
        async move {
            let (status, played) = post(server, &format!("/api/v2/items/{id}/playback"), token, &body).await;
            assert_eq!(status, 201, "{played}");
            played
        }
    };

    // Copied: the picture is the file's own, in pieces that grow as the film is read.
    let copied = start(json!({ "device": device })).await;
    assert_eq!(copied["method"], "remux", "{copied}");
    let base = copied["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
    let list = playlist_when(&server, &format!("{base}playlist.m3u8"), |t| t.contains("#EXT-X-ENDLIST")).await;
    assert!(list.contains("EVENT") && listed(&list) > 2.0, "{list}");
    let (status, _, work) = server.raw("GET", &format!("{base}work"), Some(token), None).await;
    assert_eq!(status, 200);
    let work: Value = serde_json::from_str(&work).unwrap();
    assert_eq!(work["work"]["encoder"], "copy", "{work}");

    // Converted: a new encoding in pieces of a fixed length, known before any is made.
    let converted = start(json!({ "device": device, "forceTranscode": true })).await;
    assert_eq!(converted["method"], "transcode", "{converted}");
    let base2 = converted["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
    let (status, _, vod) = server.raw("GET", &format!("{base2}playlist.m3u8"), None, None).await;
    assert!(status == 200 && vod.contains("VOD") && vod.contains("#EXT-X-ENDLIST"), "{vod}");
    let (status, _, work) = server.raw("GET", &format!("{base2}work"), Some(token), None).await;
    assert_eq!(status, 200);
    let work: Value = serde_json::from_str(&work).unwrap();
    assert_ne!(work["work"]["encoder"], "copy", "{work}");

    // Stopped and started again: a new address, and the pieces are made again.
    for played in [&copied, &converted] {
        let (status, ..) = server
            .raw("DELETE", &format!("/api/v2/playbacks/{}", played["id"].as_str().unwrap()), Some(token), None)
            .await;
        assert_eq!(status, 204);
    }
    let again = start(json!({ "device": device, "forceTranscode": true })).await;
    assert_ne!(again["id"], converted["id"]);
    let base3 = again["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
    let (status, ..) = server.raw("GET", &format!("{base3}segments/0.m4s"), None, None).await;
    assert_eq!(status, 200, "the same film plays again");
    let (status, ..) = server.raw("GET", &format!("{base2}segments/0.m4s"), None, None).await;
    assert_eq!(status, 404, "what was stopped stays stopped");
}

/// A DVD-shaped folder of two files that join at a place a decoder can begin from, six seconds in all.
fn make_disc(ff: &Path, folder: &Path) -> std::path::PathBuf {
    let disc = folder.join("Made Disc");
    let titles = disc.join("VIDEO_TS");
    std::fs::create_dir_all(&titles).unwrap();
    let whole = folder.join("whole.vob");
    ffmpeg(
        ff,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=6:size=160x120:rate=25",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=stereo",
            "-t",
            "6",
            "-c:v",
            "mpeg2video",
            "-b:v",
            "400k",
            "-c:a",
            "mp2",
            "-f",
            "vob",
            whole.to_str().unwrap(),
        ],
    );
    let bytes = std::fs::read(&whole).unwrap();
    assert_eq!(bytes.len() % 2048, 0);
    // A disc cuts a title at a sector with a sequence header.
    let seq = bytes[bytes.len() / 2..].windows(4).position(|w| w == [0, 0, 1, 0xB3]).unwrap();
    let cut = (bytes.len() / 2 + seq) / 2048 * 2048;
    std::fs::write(titles.join("VTS_01_1.VOB"), &bytes[..cut]).unwrap();
    std::fs::write(titles.join("VTS_01_2.VOB"), &bytes[cut..]).unwrap();
    std::fs::write(titles.join("VIDEO_TS.IFO"), b"").unwrap();
    std::fs::write(titles.join("VTS_01_0.IFO"), b"").unwrap();
    disc
}

#[tokio::test]
async fn a_disc_folder_plays_through_the_same_routes_and_can_start_past_a_seam() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ff = ffmpeg_path().await;
    let disc = make_disc(&ff, folder.path());
    let id = seed_film(&server, 6000, &[&disc]).await;
    let device = web_device(&server, token).await;

    let (status, played) =
        post(&server, &format!("/api/v2/items/{id}/playback"), token, &json!({ "device": device })).await;
    assert_eq!(status, 201, "{played}");
    assert_eq!(
        (played["kind"].as_str(), played["hasVideo"].as_bool(), played["method"].as_str()),
        (Some("film"), Some(true), Some("transcode"))
    );
    assert_eq!(played["mimeType"], "application/vnd.apple.mpegurl");
    let master = played["url"].as_str().unwrap().to_owned();
    let base = master.strip_suffix("master.m3u8").unwrap().to_owned();
    let (status, _, text) = server.raw("GET", &master, None, None).await;
    assert!(status == 200 && text.contains("playlist.m3u8"), "{text}");
    // The whole title, across the seam between the files.
    let list = playlist_when(&server, &format!("{base}playlist.m3u8"), |t| t.contains("#EXT-X-ENDLIST")).await;
    let seconds = listed(&list);
    assert!((seconds - 6.0).abs() < 0.8, "{seconds} s\n{list}");
    let (status, ..) = server.raw("GET", &format!("{base}segments/init.mp4"), None, None).await;
    assert_eq!(status, 200);
    let (status, headers, _) = server.raw("GET", &format!("{base}segments/0.m4s"), None, None).await;
    assert_eq!(status, 200);
    assert!(headers["content-length"].to_str().unwrap().parse::<u32>().unwrap() > 0);
    let (status, ..) = server.raw("GET", &format!("{base}segments/oops.m4s"), None, None).await;
    assert_eq!(status, 404);
    // It is a playback like the others: stopped, it is gone.
    let (status, ..) =
        server.raw("DELETE", &format!("/api/v2/playbacks/{}", played["id"].as_str().unwrap()), Some(token), None).await;
    assert_eq!(status, 204);
    let (status, ..) = server.raw("GET", &master, None, None).await;
    assert_eq!(status, 404);

    // Starting at 4.5 s begins in the second file, with the pieces numbered where a player expects them.
    let (status, played) =
        post(&server, &format!("/api/v2/items/{id}/playback"), token, &json!({ "device": device, "positionMs": 4500 }))
            .await;
    assert_eq!(status, 201, "{played}");
    assert_eq!(played["positionMs"], 4000, "the start of the piece it begins from");
    let base = played["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
    let list = playlist_when(&server, &format!("{base}playlist.m3u8"), |t| t.contains("#EXT-X-ENDLIST")).await;
    let seconds = listed(&list);
    assert!((1.0..=3.2).contains(&seconds), "what is left of the film: {seconds} s\n{list}");
    assert!(list.contains("segments/1.m4s"), "{list}");
    let (status, ..) = server.raw("GET", &format!("{base}segments/1.m4s"), None, None).await;
    assert_eq!(status, 200);
}

// ---- more discs, and answers that end with their sign-in ----

#[tokio::test]
async fn a_blu_ray_folder_plays_its_biggest_clip() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ff = ffmpeg_path().await;
    let disc = folder.path().join("Made Bluray");
    let clips = disc.join("BDMV").join("STREAM");
    std::fs::create_dir_all(&clips).unwrap();
    std::fs::create_dir_all(disc.join("BDMV").join("PLAYLIST")).unwrap();
    std::fs::write(disc.join("BDMV").join("index.bdmv"), b"").unwrap();
    let clip = |name: &str, seconds: &str| {
        let to = clips.join(name);
        let source = "testsrc=size=320x180:rate=25";
        ffmpeg(
            &ff,
            &[
                "-f",
                "lavfi",
                "-i",
                source,
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=48000:cl=stereo",
                "-t",
                seconds,
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "ac3",
                "-f",
                "mpegts",
                to.to_str().unwrap(),
            ],
        );
    };
    clip("00000.m2ts", "1"); // a menu loop
    clip("00001.m2ts", "5"); // the film
    let id = seed_film(&server, 5000, &[&disc]).await;
    let device = web_device(&server, token).await;
    let (status, played) =
        post(&server, &format!("/api/v2/items/{id}/playback"), token, &json!({ "device": device })).await;
    assert_eq!(status, 201, "{played}");
    assert_eq!(played["method"], "transcode");
    assert_eq!(played["audioTracks"].as_array().unwrap().len(), 1, "{played}");
    let base = played["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
    let list = playlist_when(&server, &format!("{base}playlist.m3u8"), |t| t.contains("#EXT-X-ENDLIST")).await;
    let seconds = listed(&list);
    assert!((seconds - 5.0).abs() < 1.0, "the long clip, not the short one: {seconds} s\n{list}");
    let (status, ..) = server.raw("GET", &format!("{base}segments/0.m4s"), None, None).await;
    assert_eq!(status, 200);
}

/// One ISO 9660 directory record.
fn record(name: &[u8], lba: u32, size: u32, folder: bool) -> Vec<u8> {
    let mut r = vec![0u8; 33 + name.len() + usize::from(name.len() % 2 == 0)];
    r[0] = r.len() as u8;
    r[2..6].copy_from_slice(&lba.to_le_bytes());
    r[6..10].copy_from_slice(&lba.to_be_bytes());
    r[10..14].copy_from_slice(&size.to_le_bytes());
    r[14..18].copy_from_slice(&size.to_be_bytes());
    r[25] = if folder { 2 } else { 0 };
    r[32] = name.len() as u8;
    r[33..33 + name.len()].copy_from_slice(name);
    r
}

/// A DVD image of the two files of `make_disc`, in ISO 9660: system area, volume descriptor, root, VIDEO_TS, the files.
fn make_image(ff: &Path, folder: &Path) -> std::path::PathBuf {
    let disc = make_disc(ff, folder);
    let titles = disc.join("VIDEO_TS");
    let files: Vec<(String, Vec<u8>)> = ["VTS_01_1.VOB", "VTS_01_2.VOB"]
        .iter()
        .map(|n| (format!("{n};1"), std::fs::read(titles.join(n)).unwrap()))
        .collect();
    let sector = 2048usize;
    let mut image = vec![0u8; 20 * sector];
    // Volume descriptor.
    let pvd = 16 * sector;
    image[pvd] = 1;
    image[pvd + 1..pvd + 6].copy_from_slice(b"CD001");
    image[pvd + 6] = 1;
    image[pvd + 156..pvd + 156 + 34].copy_from_slice(&record(&[0], 18, sector as u32, true)[..34]);
    image[17 * sector] = 255;
    image[17 * sector + 1..17 * sector + 6].copy_from_slice(b"CD001");
    // Root holds VIDEO_TS; VIDEO_TS holds the files.
    let root = record(b"VIDEO_TS", 19, sector as u32, true);
    image[18 * sector..18 * sector + root.len()].copy_from_slice(&root);
    let mut at = 20u32;
    let mut entries = Vec::new();
    for (name, data) in &files {
        entries.extend(record(name.as_bytes(), at, data.len() as u32, false));
        at += (data.len() / sector) as u32;
    }
    image[19 * sector..19 * sector + entries.len()].copy_from_slice(&entries);
    for (_, data) in &files {
        image.extend_from_slice(data);
    }
    let to = folder.join("Made Image.iso");
    std::fs::write(&to, image).unwrap();
    to
}

#[tokio::test]
async fn a_dvd_image_plays_and_one_without_a_file_system_it_can_read_says_so() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ff = ffmpeg_path().await;
    let image = make_image(&ff, folder.path());
    let id = seed_film(&server, 6000, &[&image]).await;
    let device = web_device(&server, token).await;
    let (status, played) =
        post(&server, &format!("/api/v2/items/{id}/playback"), token, &json!({ "device": device })).await;
    assert_eq!(status, 201, "{played}");
    let base = played["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
    let list = playlist_when(&server, &format!("{base}playlist.m3u8"), |t| t.contains("#EXT-X-ENDLIST")).await;
    let seconds = listed(&list);
    assert!((seconds - 6.0).abs() < 0.8, "both files, read out of the image: {seconds} s\n{list}");

    // A Blu-ray image is UDF only, and the host leaves reading it to a disc module. That is said, not guessed at.
    let udf = folder.path().join("Made Bluray.iso");
    std::fs::write(&udf, vec![0u8; 40 * 2048]).unwrap();
    let id = server
        .db
        .write({
            let path = udf.to_string_lossy().into_owned();
            move |tx| {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, runtime_ms, added_at, updated_at)
                     VALUES (1, 'movie', 'bd', 'Blu', 'blu', 5000, 0, 0)",
                    [],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1, 0)",
                    wms_db::rusqlite::params![id, path],
                )?;
                Ok::<_, wms_library::Error>(id)
            }
        })
        .await
        .unwrap();
    let (status, refused) =
        post(&server, &format!("/api/v2/items/{id}/playback"), token, &json!({ "device": device })).await;
    assert_eq!((status.as_u16(), refused["code"].as_str()), (422, Some("unsupported_disc")), "{refused}");
}

#[tokio::test]
async fn a_piece_being_sent_ends_when_the_sign_in_does() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
    let size = 40_000_000usize;
    let (song, _) = seed(&server, folder.path(), size).await;
    let mine = server.token("owner").await;
    let device = web_device(&server, mine.expose()).await;
    let played = start_with(&server, mine.expose(), song, &device).await;
    let url = played["url"].as_str().unwrap().to_owned();

    let mut socket = tokio::net::TcpStream::connect(server.address).await.unwrap();
    let request = format!("GET {url} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    socket.write_all(request.as_bytes()).await.unwrap();
    let mut got = 0usize;
    let mut buffer = vec![0u8; 64 * 1024];
    while got < 200_000 {
        got += socket.read(&mut buffer).await.unwrap();
    }
    // Signed out in the middle of it, and the server notices on its next look.
    let viewer = server.core.viewer(mine.expose()).await.unwrap().unwrap();
    server.core.sign_out(&viewer, viewer.session).await.unwrap();
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let rest = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            match socket.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(n) => got += n,
            }
        }
    });
    rest.await.expect("the answer ended");
    assert!(got < size / 2, "{got} of {size} bytes went out: it was cut where the sign-in ended");
}
