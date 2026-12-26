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
    // These bytes are no real song, and one that can't be looked into goes only to who may see where it was recorded.
    let mut limits = Limits { time: Some(time), ..owner.get_limits(&kid.id).await.unwrap() };
    limits.off.iter_mut().for_each(|off| off.retain(|f| *f != LimitFeature::SeePlaces));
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
        let mut command = std::process::Command::new(ffmpeg);
        command.args(["-v", "error", "-y"]).args(args);
        let out = support::run_timed(command, 60);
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
    logged();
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
    assert_eq!(status, 200, "{}", logged());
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

/// A Flash movie goes as the file it is, FFmpeg or none, and is let and refused as any film is.
#[tokio::test]
async fn a_flash_movie_plays_as_itself_and_is_kept_like_any_film() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
    let (_, film) = seed(&server, folder.path(), 100).await;
    let flash = folder.path().join("made here.swf");
    std::fs::write(&flash, pattern(0, 100)).unwrap();
    let path = flash.to_string_lossy().into_owned();
    server
        .db
        .write(move |tx| {
            tx.execute("UPDATE media_files SET path = ?1 WHERE item_id = ?2", wms_db::rusqlite::params![path, film])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let kid = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let mut limits = owner.get_limits(&kid.id).await.unwrap();
    limits.off.iter_mut().for_each(|off| off.retain(|f| *f != LimitFeature::SeePlaces));
    let device = json!({ "containers": [], "video": [], "audio": [], "subtitles": [], "hls": true });
    let ask = json!({ "device": device });
    let play = format!("/api/v2/items/{film}/playback");

    // A film with no rating isn't for a child's age rules: there is no such title.
    owner.set_limits(&kid.id, &limits).await.unwrap();
    let token = server.token("Little").await;
    let (status, refused) = post(&server, &play, token.expose(), &ask).await;
    assert_eq!(status.as_u16(), 404, "{refused}");

    let time = TimeRules { school_day_minutes: Some(1), weekend_minutes: Some(1), ..TimeRules::default() };
    let limits = Limits { ages: None, kinds: None, time: Some(time), ..limits };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    let token = server.token("Little").await;
    let (status, played) = post(&server, &play, token.expose(), &ask).await;
    assert_eq!(status.as_u16(), 201, "{played}");
    assert_eq!(played["mimeType"], "application/x-shockwave-flash");
    assert_eq!(played["method"], "direct");
    let url = played["url"].as_str().unwrap();
    let (status, headers, body) = server.raw("GET", url, Some(token.expose()), None).await;
    assert_eq!((status.as_u16(), body), (200, pattern(0, 100)));
    assert_eq!(headers["content-type"], "application/x-shockwave-flash");

    let viewer = server.core.viewer(token.expose()).await.unwrap().unwrap();
    for seconds in [30, 40] {
        server.core.turn_screen_clock(Duration::from_secs(seconds));
        server.core.still_watching(&viewer).await;
    }
    let (status, refused) = post(&server, &play, token.expose(), &ask).await;
    assert_eq!((status.as_u16(), refused["code"].as_str()), (403, Some("screen_time")), "{refused}");
}

/// A stream that is running is cut at the moment the account's screen time runs out, without anyone asking for
/// anything more (LIB-139).
#[tokio::test]
async fn a_running_stream_is_cut_when_the_accounts_time_runs_out() {
    let Some(server) = Server::start_media().await else { return };
    let owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
    let ffmpeg = wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap().ffmpeg;
    let (song_file, film_file) = make_media(&ffmpeg, folder.path());
    let srt = folder.path().join("test film.en.srt");
    std::fs::write(&srt, "1\n00:00:00,500 --> 00:00:02,000\nA line of words\n").unwrap();
    let (_, film, _) = seed_media(&server, &song_file, &film_file, &srt).await;
    let viewer_account = owner
        .create_account(&NewAccount {
            name: "Viewer".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let time = TimeRules { school_day_minutes: Some(1), weekend_minutes: Some(1), ..TimeRules::default() };
    let limits = Limits { time: Some(time), ..owner.get_limits(&viewer_account.id).await.unwrap() };
    owner.set_limits(&viewer_account.id, &limits).await.unwrap();
    let token = server.token("Viewer").await;
    let token = token.expose();
    let device = web_device(&server, token).await;
    let mut events = server.app.playback_events();
    let (status, played) = post(
        &server,
        &format!("/api/v2/items/{film}/playback"),
        token,
        &json!({ "device": device, "forceTranscode": true }),
    )
    .await;
    assert_eq!(status, 201, "{played}");
    let base = played["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
    let playlist = format!("{base}playlist.m3u8");
    let (status, ..) = server.send("GET", &playlist, &[]).await;
    assert_eq!(status, 200, "time is left");
    assert!(events.try_recv().unwrap().started);
    assert!(events.try_recv().is_err(), "nothing else yet");
    // The minute is used up, as the player reports where it is.
    let viewer = server.core.viewer(token).await.unwrap().unwrap();
    for seconds in [40, 40] {
        server.core.turn_screen_clock(Duration::from_secs(seconds));
        server.core.still_watching(&viewer).await;
    }
    // Nobody asks for anything: the stream is cut by itself.
    let mut gone = false;
    for _ in 0..100 {
        let (status, ..) = server.send("GET", &playlist, &[]).await;
        if status != 200 {
            assert_eq!(status, 403, "it says the time is up");
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(gone, "the stream goes on after the time is up");
    // Modules are told it stopped, once, when the time ran out.
    let stopped = tokio::time::timeout(Duration::from_secs(5), events.recv()).await.unwrap().unwrap();
    assert_eq!((stopped.started, stopped.item), (false, film));
    assert!(events.try_recv().is_err(), "told once");
}

#[tokio::test]
async fn modules_are_told_once_when_a_title_starts_and_stops_and_not_when_the_start_is_refused() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ffmpeg = wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap().ffmpeg;
    let (song_file, film_file) = make_media(&ffmpeg, folder.path());
    let srt = folder.path().join("test film.en.srt");
    std::fs::write(&srt, "1\n00:00:00,500 --> 00:00:02,000\nA line of words\n").unwrap();
    let (song, ..) = seed_media(&server, &song_file, &film_file, &srt).await;
    let device = web_device(&server, token).await;
    let mut events = server.app.playback_events();
    // A title that isn't there is refused, and nobody is told.
    let (status, _) = post(&server, "/api/v2/items/999999/playback", token, &json!({ "device": device })).await;
    assert_eq!(status, 404);
    assert!(events.try_recv().is_err());
    let (status, played) =
        post(&server, &format!("/api/v2/items/{song}/playback"), token, &json!({ "device": device })).await;
    assert_eq!(status, 201, "{played}");
    let started = events.try_recv().unwrap();
    assert_eq!((started.started, started.item), (true, song));
    let (status, ..) =
        server.raw("DELETE", &format!("/api/v2/playbacks/{}", played["id"].as_str().unwrap()), Some(token), None).await;
    assert_eq!(status, 204);
    let stopped = tokio::time::timeout(Duration::from_secs(5), events.recv()).await.unwrap().unwrap();
    assert_eq!((stopped.started, stopped.item, stopped.user), (false, song, started.user));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(events.try_recv().is_err(), "one start and one stop");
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

/// Nobody has to use an address again for a sign-in's playback to stop.
#[tokio::test]
async fn signing_out_stops_what_was_playing() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let (song_file, film_file) = make_media(&ffmpeg_path().await, folder.path());
    let srt = folder.path().join("test film.en.srt");
    std::fs::write(&srt, "1\n00:00:00,500 --> 00:00:02,000\nA line of words\n").unwrap();
    let (song, ..) = seed_media(&server, &song_file, &film_file, &srt).await;
    let device = web_device(&server, token.expose()).await;
    start_with(&server, token.expose(), song, &device).await;
    assert_eq!(server.core.playing_now(), 1);
    let viewer = server.core.viewer(token.expose()).await.unwrap().unwrap();
    server.core.sign_out(&viewer, viewer.session).await.unwrap();
    for _ in 0..100 {
        if server.core.playing_now() == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(server.core.playing_now(), 0);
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
    let mut command = std::process::Command::new(ffmpeg);
    command.args(["-v", "error", "-y"]).args(args);
    let out = support::run_timed(command, 60);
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
        assert!(status == 200 || status == 503, "{url}: {status} {text} {}", logged());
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
    logged();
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
    let mut command = std::process::Command::new(ff);
    command.args(["-hide_banner", "-filters"]);
    let out = support::run_timed(command, 30);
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

    // The words beside a film are converted in the background as it starts, before anyone asks for them (LIB-073).
    assert_eq!(server.app.cached_subtitles(), 0);
    let (status, played) = post(&server, &url(with_sidecar), token, &json!({ "device": device })).await;
    assert_eq!(status, 201, "{played}");
    for _ in 0..100 {
        if server.app.cached_subtitles() > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(server.app.cached_subtitles(), 1);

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
    // The file beside it is converted by the server (LIB-070) and moved earlier when asked (LIB-071): the cue that began
    // half a second in begins at the start, and what ended before it is gone.
    assert!(vtt.contains("00:00:00.500 --> 00:00:02.500"), "{vtt}");
    let (_, _, moved) = server.raw("GET", &format!("{base}subtitles/0.vtt?shiftMs=1000"), None, None).await;
    assert!(moved.contains("00:00:00.000 --> 00:00:01.500"), "{moved}");
    let (_, _, gone) = server.raw("GET", &format!("{base}subtitles/0.vtt?shiftMs=5000"), None, None).await;
    assert!(!gone.contains("A line of words"), "{gone}");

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
    // It is in the list of tasks while it plays.
    let task = conversions_when(&server, token, |t| t.len() == 1).await;
    assert_eq!(task[0]["title"], "Converting Made Film");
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

#[tokio::test]
async fn a_stalled_answer_ends_when_its_playback_goes_idle() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let Some(server) = Server::start_media_idle(Duration::from_secs(3)).await else { return };
    let _owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
    let size = 40_000_000usize;
    let (song, _) = seed(&server, folder.path(), size).await;
    let token = server.token("owner").await;
    let device = web_device(&server, token.expose()).await;
    let played = start_with(&server, token.expose(), song, &device).await;
    let url = played["url"].as_str().unwrap().to_owned();
    let mut socket = tokio::net::TcpStream::connect(server.address).await.unwrap();
    let request = format!("GET {url} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    socket.write_all(request.as_bytes()).await.unwrap();
    let mut got = 0usize;
    let mut buffer = vec![0u8; 64 * 1024];
    while got < 200_000 {
        got += socket.read(&mut buffer).await.unwrap();
    }
    // The player stops reading, and nothing asks for the playback for longer than it may go unused.
    tokio::time::sleep(Duration::from_millis(4500)).await;
    let (status, ..) = server.send("GET", &url, &[("range", "bytes=0-1")]).await;
    assert_eq!(status, 404, "gone after being idle");
    let rest = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            match socket.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(n) => got += n,
            }
        }
    });
    rest.await.expect("the answer ended");
    assert!(got < size / 2, "{got} of {size} bytes went out");
}

#[tokio::test]
async fn a_title_a_module_plays_is_not_played_here() {
    let Some(server) = Server::start_media_diag().await else { return };
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let disc = make_disc(&ffmpeg_path().await, folder.path());
    let id = seed_film(&server, 6000, &[&disc]).await;
    server
        .db
        .write(move |tx| {
            tx.execute(
                "UPDATE items SET identified_by = 'wittydvd', play_route = '/play/disc/wittydvd/1?mode=title' WHERE id = ?1",
                [id],
            )?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let device = web_device(&server, token).await;
    let (status, played) =
        post(&server, &format!("/api/v2/items/{id}/playback"), token, &json!({ "device": device })).await;
    assert_eq!(status, 201, "{played}");
    assert_eq!(played["route"], "/play/disc/wittydvd/1?mode=title");
    assert_eq!(played["kind"], "film");
    // Nor is it listed as watched: the module's own stream is what lists it, once.
    let (_, _, now) = server.raw("GET", "/api/v2/system/metrics/now?sections=streams", Some(token), None).await;
    let now: Value = serde_json::from_str(&now).unwrap();
    assert_eq!(now["streams"], json!([]), "{now}");
    // Nothing was started here, so there is nothing at the playback's addresses.
    let (status, ..) =
        server.send("GET", &format!("/api/v2/playbacks/{}/master.m3u8", played["id"].as_str().unwrap()), &[]).await;
    assert_eq!(status, 404);

    // Someone whose time is up is refused here as for a file.
    let kid = owner
        .create_account(&NewAccount {
            name: "Viewer".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let time = TimeRules { school_day_minutes: Some(1), weekend_minutes: Some(1), ..TimeRules::default() };
    let limits = Limits { time: Some(time), ..owner.get_limits(&kid.id).await.unwrap() };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    let kid = server.token("Viewer").await;
    let viewer = server.core.viewer(kid.expose()).await.unwrap().unwrap();
    server.core.start_playing(&viewer).await.unwrap();
    for seconds in [30, 40] {
        server.core.turn_screen_clock(Duration::from_secs(seconds));
        server.core.still_watching(&viewer).await;
    }
    let (status, refused) =
        post(&server, &format!("/api/v2/items/{id}/playback"), kid.expose(), &json!({ "device": device })).await;
    assert_eq!((status.as_u16(), refused["code"].as_str()), (403, Some("screen_time")), "{refused}");
}

/// A disc module's plan for a Blu-ray title, run by the host: the extents are 192-byte source packets of one file.
#[tokio::test]
async fn a_module_plan_runs_as_a_playback_of_the_sign_in() {
    logged();
    let Some(server) = Server::start_media().await else { return };
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let ff = ffmpeg_path().await;
    let ts = folder.path().join("plain.ts");
    ffmpeg(
        &ff,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=5:size=320x180:rate=25",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=stereo",
            "-t",
            "5",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "ac3",
            "-f",
            "mpegts",
            ts.to_str().unwrap(),
        ],
    );
    // A Blu-ray's source packets: four bytes of time stamp before each 188-byte packet.
    let plain = std::fs::read(&ts).unwrap();
    let mut clip = Vec::with_capacity(plain.len() / 188 * 192);
    for (n, packet) in plain.as_chunks::<188>().0.iter().enumerate() {
        clip.extend_from_slice(&((n as u32) * 100).to_be_bytes());
        clip.extend_from_slice(packet);
    }
    let path = folder.path().join("00001.m2ts");
    std::fs::write(&path, &clip).unwrap();
    let media = wms_play::disc::Media {
        kind: "clip".into(),
        token: "made".into(),
        container: "mpegts".into(),
        files: vec!["00001.m2ts".into()],
        extents: vec![[0, 0, clip.len() as i64]],
        audio_first: true,
        duration_sec: 5.0,
        ..wms_play::disc::Media::default()
    };
    let listed = [wms_play::disc::ListedFile { name: "00001.m2ts".into(), path }];
    let viewer = server.core.viewer(token.expose()).await.unwrap().unwrap();
    let started = server.app.start_disc_plan(&viewer, &media, &listed, 0.0).await.unwrap();
    assert!(started.url.starts_with("/api/v2/playbacks/v-") && started.url.ends_with("/master.m3u8"), "{started:?}");
    let base = started.url.strip_suffix("master.m3u8").unwrap().to_owned();
    let list = playlist_when(&server, &format!("{base}playlist.m3u8"), |t| t.contains("#EXT-X-ENDLIST")).await;
    assert!((listed_secs(&list) - 5.0).abs() < 1.0, "{list}");
    let (status, ..) = server.raw("GET", &format!("{base}segments/0.m4s"), None, None).await;
    assert_eq!(status, 200);
    // It is the sign-in's: another account can't stop it, and it ends with the sign-in.
    let (status, ..) =
        server.raw("DELETE", &format!("/api/v2/playbacks/{}", started.id), Some(token.expose()), None).await;
    assert_eq!(status, 204);
    let (status, ..) = server.raw("GET", &format!("{base}segments/0.m4s"), None, None).await;
    assert_eq!(status, 404);

    // The owner's limit for everyone and their quality hold for a disc as well.
    let change = PlaybackSettingsChange {
        max_height: Some(120),
        max_kbps: Some(700),
        quality_mode: Some(QualityMode::Advanced),
        crf: Some(29),
        ..Default::default()
    };
    choose(&owner, change).await;
    let media = wms_play::disc::Media { video: 0x100, ..media };
    server.app.start_disc_plan(&viewer, &media, &listed, 0.0).await.unwrap();
    let command = last_command(&server);
    for wanted in ["min(ih,120)", "-crf 29", "-maxrate 572k", "-b:a 128k"] {
        assert!(command.contains(wanted), "no {wanted:?} in {command}");
    }
}

fn listed_secs(text: &str) -> f64 {
    listed(text)
}

#[tokio::test]
async fn an_address_ends_when_its_accounts_limits_change() {
    let Some(server) = Server::start_media().await else { return };
    let owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
    let (song, _) = seed(&server, folder.path(), 4000).await;
    let kid = owner
        .create_account(&NewAccount {
            name: "Viewer".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let token = server.token("Viewer").await;
    let token = token.expose();
    let device = web_device(&server, token).await;
    let url = start_with(&server, token, song, &device).await["url"].as_str().unwrap().to_owned();
    let range = [("range", "bytes=0-1")];
    assert_eq!(server.send("GET", &url, &range).await.0, 206);
    let limits = Limits { library_ids: Some(Default::default()), ..owner.get_limits(&kid.id).await.unwrap() };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    assert_eq!(server.send("GET", &url, &range).await.0, 404);
}

#[tokio::test]
async fn starting_a_song_says_what_plays_after_it() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let (song, _) = seed(&server, folder.path(), 4000).await;
    // The song is the first of an album of two.
    let second = server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, runtime_ms, added_at, updated_at)
                 VALUES (1, 'album', 'Record', 'Record', 'record', 0, 0, 0)",
                [],
            )?;
            let album = tx.last_insert_rowid();
            tx.execute("UPDATE items SET parent_id = ?1, number = 1 WHERE id = ?2", wms_db::rusqlite::params![album, song])?;
            tx.execute(
                "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, number, runtime_ms, added_at, updated_at)
                 VALUES (1, ?1, 'track', 'Second Song', 'Second Song', 'second song', 2, 1000, 0, 0)",
                [album],
            )?;
            Ok::<_, wms_library::Error>(tx.last_insert_rowid())
        })
        .await
        .unwrap();
    let device = web_device(&server, token.expose()).await;
    let played = start_with(&server, token.expose(), song, &device).await;
    let next = &played["next"];
    assert_eq!(next["itemId"], second.to_string(), "{played}");
    assert_eq!(next["title"], "Second Song");
    assert_eq!(next["reason"], "album");
    assert_eq!(next["autoplay"], true);
    assert_eq!(next["countdownSec"], 0);
    // The last one has nothing after it.
    let (status, last) =
        post(&server, &format!("/api/v2/items/{second}/playback"), token.expose(), &json!({ "device": device })).await;
    assert!(status == 201 || status == 404 || status == 422, "{status} {last}");
    if status == 201 {
        assert!(last.get("next").is_none_or(Value::is_null), "{last}");
    }
}

/// A part whose name has a line break would add a line to the list that joins the parts: it is refused.
#[cfg(unix)]
#[tokio::test]
async fn a_part_with_a_line_break_in_its_name_is_refused() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let ff = ffmpeg_path().await;
    let first = folder.path().join("part one.mkv");
    let second = folder.path().join("part\nfile 'x'.mkv");
    for part in [&first, &second] {
        ffmpeg(
            &ff,
            &["-f", "lavfi", "-i", "testsrc=duration=1:size=160x90:rate=10", "-c:v", "libx264", part.to_str().unwrap()],
        );
    }
    let id = seed_film(&server, 2000, &[&first, &second]).await;
    let device = web_device(&server, token.expose()).await;
    let (status, body) =
        post(&server, &format!("/api/v2/items/{id}/playback"), token.expose(), &json!({ "device": device })).await;
    assert_eq!(status, 422, "{body}");
}

#[tokio::test]
async fn a_title_says_its_intro_and_credits_and_offers_the_next_at_the_credits() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let (song, _) = seed(&server, folder.path(), 4000).await;
    let second = server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, runtime_ms, added_at, updated_at)
                 VALUES (1, 'album', 'Record', 'Record', 'record', 0, 0, 0)",
                [],
            )
            .unwrap();
            let album = tx.last_insert_rowid();
            tx.execute("UPDATE items SET parent_id = ?1, number = 1 WHERE id = ?2", wms_db::rusqlite::params![album, song]).unwrap();
            tx.execute(
                "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, number, runtime_ms, added_at, updated_at)
                 VALUES (1, ?1, 'track', 'Second Song', 'Second Song', 'second song', 2, 1000, 0, 0)",
                [album],
            )
            .unwrap();
            for (kind, source, start, end) in [("intro", "file", 100, 400), ("credits", "detected", 700, 1000), ("other", "file", 5, 6)] {
                tx.execute(
                    "INSERT INTO markers (item_id, kind, source, start_ms, end_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
                    wms_db::rusqlite::params![song, kind, source, start, end],
                )
                .unwrap();
            }
            Ok::<_, wms_library::Error>(tx.last_insert_rowid())
        })
        .await
        .unwrap();
    let device = web_device(&server, token.expose()).await;
    let played = start_with(&server, token.expose(), song, &device).await;
    let segments = played["segments"].as_array().unwrap();
    assert_eq!(segments.len(), 2, "{played}");
    assert_eq!((segments[0]["kind"].as_str(), segments[0]["startMs"].as_i64()), (Some("intro"), Some(100)));
    assert_eq!((segments[1]["kind"].as_str(), segments[1]["endMs"].as_i64()), (Some("credits"), Some(1000)));
    // The next title is offered from where the credits start.
    assert_eq!(played["next"]["itemId"], second.to_string(), "{played}");
    assert_eq!(played["next"]["showAtMs"], 700);
    // One with no markers has none to show.
    server
        .db
        .write(|tx| {
            tx.execute("DELETE FROM markers", []).unwrap();
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let again = start_with(&server, token.expose(), song, &device).await;
    assert_eq!(again["segments"], json!([]));
    assert!(again.get("stereo3d").is_none_or(Value::is_null));
}

/// Two more titles after the song, in a collection of the owner's.
async fn seed_collection(server: &Server, song: i64) -> (i64, i64, i64) {
    server
        .db
        .write(move |tx| {
            let add = |title: &str| -> i64 {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, runtime_ms, added_at, updated_at)
                     VALUES (1, 'movie', ?1, ?1, lower(?1), 1000, 0, 0)",
                    [title],
                )
                .unwrap();
                tx.last_insert_rowid()
            };
            let (a, b) = (add("Collected One"), add("Collected Two"));
            tx.execute(
                "INSERT INTO collections (owner_id, name, kind, created_at, updated_at) VALUES (1, 'Evening', 'manual', 0, 0)",
                [],
            )
            .unwrap();
            let list = tx.last_insert_rowid();
            for (n, item) in [song, a, b].into_iter().enumerate() {
                tx.execute(
                    "INSERT INTO collection_items (collection_id, item_id, added_at) VALUES (?1, ?2, ?3)",
                    wms_db::rusqlite::params![list, item, n as i64],
                )
                .unwrap();
            }
            Ok::<_, wms_library::Error>((list, a, b))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn playing_through_a_collection_says_what_comes_next_in_it() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let (song, _) = seed(&server, folder.path(), 4000).await;
    let (list, first, _) = seed_collection(&server, song).await;
    let device = web_device(&server, token.expose()).await;
    let (status, played) = post(
        &server,
        &format!("/api/v2/items/{song}/playback"),
        token.expose(),
        &json!({ "device": device, "collection": list.to_string() }),
    )
    .await;
    assert_eq!(status, 201, "{played}");
    assert_eq!(played["next"]["itemId"], first.to_string(), "{played}");
    assert_eq!(played["next"]["reason"], "collection");
    assert_eq!(played["next"]["title"], "Collected One");
    // Without the collection it is not offered.
    let alone = start_with(&server, token.expose(), song, &device).await;
    assert!(alone.get("next").is_none_or(Value::is_null), "{alone}");
}

#[tokio::test]
async fn the_queue_comes_before_a_collection_and_names_its_entry() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let (song, _) = seed(&server, folder.path(), 4000).await;
    let (list, first, second) = seed_collection(&server, song).await;
    let device = web_device(&server, token.expose()).await;
    // The queue holds the song, then the collection's second title.
    let (status, _, text) = server
        .raw(
            "PUT",
            "/api/v2/queue?version=0",
            Some(token.expose()),
            Some(("application/json", &json!({ "items": [song.to_string(), second.to_string()] }).to_string())),
        )
        .await;
    assert_eq!(status, 200, "{text}");
    let (status, played) = post(
        &server,
        &format!("/api/v2/items/{song}/playback"),
        token.expose(),
        &json!({ "device": device, "collection": list.to_string() }),
    )
    .await;
    assert_eq!(status, 201, "{played}");
    let next = &played["next"];
    assert_eq!(next["itemId"], second.to_string(), "the queue first, not {first}: {played}");
    assert_eq!(next["reason"], "queue");
    assert!(next["entryId"].is_string(), "{played}");
}

fn codes(played: &Value) -> Vec<String> {
    played["reasons"].as_array().unwrap().iter().map(|r| r["code"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn the_plan_follows_the_owners_rules_and_the_viewers_choice() {
    let Some(server) = Server::start_media().await else { return };
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ffmpeg = wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap().ffmpeg;
    let (song_file, film_file) = make_media(&ffmpeg, folder.path());
    let srt = folder.path().join("test film.en.srt");
    std::fs::write(&srt, "1\n00:00:00,500 --> 00:00:02,000\nA line\n").unwrap();
    let (_, film, _) = seed_media(&server, &song_file, &film_file, &srt).await;
    let device = web_device(&server, token).await;
    let start = |body: Value| {
        let (server, path) = (&server, format!("/api/v2/items/{film}/playback"));
        async move { post(server, &path, token, &body).await }
    };

    // As it is, when nothing says otherwise.
    let (status, played) = start(json!({ "device": device })).await;
    assert_eq!((status.as_u16(), played["method"].as_str()), (201, Some("direct")), "{played}");

    // The owner turned Direct Play off (LIB2-001, LIB2-002).
    choose(&owner, PlaybackSettingsChange { direct_play: Some(false), ..Default::default() }).await;
    let (_, played) = start(json!({ "device": device })).await;
    assert_ne!(played["method"], "direct", "{played}");
    assert!(codes(&played).contains(&"direct-play-off".to_owned()), "{played}");

    // A limit of the server below the picture's height converts it (LIB2-001, LIB2-002, LIB2-026).
    let lines = |n| PlaybackSettingsChange { direct_play: Some(true), max_height: Some(n), ..Default::default() };
    choose(&owner, lines(48)).await;
    let (_, played) = start(json!({ "device": device })).await;
    assert_eq!(played["method"], "transcode", "{played}");
    assert!(codes(&played).contains(&"video-height".to_owned()), "{played}");
    // A viewer can't raise it (SET-083).
    for quality in ["original", "h1080"] {
        let (_, played) = start(json!({ "device": device, "quality": quality })).await;
        assert_eq!(played["method"], "transcode", "{quality}: {played}");
    }
    choose(&owner, lines(0)).await;

    // What one account may stream holds for that account alone, whatever its player asks for.
    let me = owner.get_me().await.unwrap().id;
    owner.set_stream_limits(&me, &StreamLimits { max_height: 48, max_kbps: 0 }).await.unwrap();
    let (_, played) = start(json!({ "device": device, "quality": "original" })).await;
    assert_eq!(played["method"], "transcode", "{played}");
    assert!(codes(&played).contains(&"video-height".to_owned()), "{played}");
    owner.set_stream_limits(&me, &StreamLimits { max_height: 0, max_kbps: 0 }).await.unwrap();

    // The viewer's own choice, written as the header was (LIB2-018, LIB2-022), and 3D shown flat.
    let (_, played) = start(json!({ "device": device, "quality": "original" })).await;
    assert_eq!(played["method"], "direct", "{played}");
    let (status, played) = start(json!({ "device": device, "quality": "h144-b200", "flatten3d": true })).await;
    assert_eq!(status, 201, "{played}");
    // A device that says absurd things is held to a sane range (LIB2-013).
    let mut wild = device.clone();
    wild["video"][0]["modes"] = json!([{ "width": 99999, "height": 99999 }]);
    let (status, played) = start(json!({ "device": wild })).await;
    assert_eq!(status, 201, "{played}");
}

#[tokio::test]
async fn the_servers_languages_and_top_speed_are_for_whoever_did_not_choose() {
    let Some(server) = Server::start_media().await else { return };
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let film = folder.path().join("two languages.mp4");
    let ff = ffmpeg_path().await;
    let two = [
        "-map",
        "0:v",
        "-map",
        "1:a",
        "-map",
        "1:a",
        "-metadata:s:a:0",
        "language=jpn",
        "-metadata:s:a:1",
        "language=ger",
    ];
    make_film(&ff, &film, "320x180", "2", &two);
    std::fs::write(film.with_extension("en.srt"), "1\n00:00:00,500 --> 00:00:01,000\nA line\n").unwrap();
    let id = seed_film(&server, 2000, &[&film]).await;
    let srt = film.with_extension("en.srt").to_string_lossy().into_owned();
    server
        .db
        .write(move |tx| {
            let sql = "INSERT INTO side_files (item_id, role, path, facts) VALUES (?1, 'subtitle', ?2, '{\"language\":\"en\"}')";
            tx.execute(sql, wms_db::rusqlite::params![id, srt]).map_err(wms_db::Error::from)
        })
        .await
        .unwrap();
    let device = web_device(&server, token).await;
    let start = async |body: Value| {
        let (status, played) = post(&server, &format!("/api/v2/items/{id}/playback"), token, &body).await;
        assert_eq!(status, 201, "{played}");
        (played["audioTrack"].as_i64(), played["subtitleTrack"].as_i64(), played["maxSpeedPercent"].as_i64())
    };
    let plain = json!({ "device": device });
    assert_eq!(start(plain.clone()).await, (Some(0), None, Some(400)));

    let set = |audio: &str, subtitles: &str| PlaybackSettingsChange {
        audio_language: Some(audio.into()),
        subtitle_language: Some(subtitles.into()),
        max_speed_percent: Some(200),
        ..Default::default()
    };
    choose(&owner, set("de", "en")).await;
    assert_eq!(start(plain.clone()).await, (Some(1), Some(0), Some(200)), "sound in German, so English is shown");
    // What the viewer asks for comes first.
    let asked = json!({ "device": device, "audioLanguage": "ja", "subtitleTrack": -1 });
    assert_eq!(start(asked).await, (Some(0), None, Some(200)));
    // Nobody needs subtitles in the language they hear.
    choose(&owner, set("de", "de")).await;
    assert_eq!(start(plain).await, (Some(1), None, Some(200)));
}

/// Changes the playback settings through the API, as the settings page does.
async fn choose(owner: &witty_client_api::Client<support::Wire>, change: PlaybackSettingsChange) {
    owner.change_settings(&SettingsChange { playback: Some(change), ..Default::default() }).await.unwrap();
}

/// Starts a playback from away from home: a request that was passed on.
async fn post_away(server: &Server, path: &str, token: &str, body: &Value) -> Value {
    let headers =
        [("x-forwarded-for", "192.0.2.1"), ("x-forwarded-proto", "https"), ("content-type", "application/json")];
    let (status, _, bytes) = server.bytes("POST", path, Some(token), &headers, body.to_string().into()).await;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    assert_eq!(status, 201, "{text}");
    serde_json::from_str(&text).unwrap()
}

/// The command FFmpeg was started with for this playback, which is asked for its first piece here.
async fn command_of(server: &Server, played: &Value) -> String {
    let base = played["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap().to_owned();
    let (status, ..) = server.raw("GET", &format!("{base}segments/init.mp4"), None, None).await;
    assert_eq!(status, 200, "{}", logged());
    last_command(server)
}

/// The last command FFmpeg was started with on this server, from the log that every test here shares.
fn last_command(server: &Server) -> String {
    let folder = server.data.to_string_lossy().into_owned();
    let log = logged();
    log.lines().rfind(|l| l.contains("ffmpeg command") && l.contains(&folder)).expect("FFmpeg was started").to_owned()
}

/// A film of noise, which takes several Mbit/s.
async fn noisy_film(server: &Server, folder: &Path, size: &str) -> i64 {
    let film = folder.join("noisy film.mp4");
    make_film(&ffmpeg_path().await, &film, size, "3", &["-vf", "noise=alls=60:allf=t"]);
    seed_film(server, 3000, &[&film]).await
}

/// The owner's limits: one for everyone, and one for viewers away from home alone (SET-083).
#[tokio::test]
async fn the_owners_limits_hold_viewers_away_from_home() {
    logged();
    let Some(server) = Server::start_media_roomy().await else { return };
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let film = noisy_film(&server, folder.path(), "640x360").await;
    let device = web_device(&server, token).await;
    let path = format!("/api/v2/items/{film}/playback");
    let body = json!({ "device": device });
    let home = || async { post(&server, &path, token, &body).await.1 };

    assert_eq!(home().await["method"], "direct");
    assert_eq!(post_away(&server, &path, token, &body).await["method"], "direct", "nothing is limited yet");

    // A height for viewers away from home.
    choose(&owner, PlaybackSettingsChange { remote_max_height: Some(240), ..Default::default() }).await;
    assert_eq!(home().await["method"], "direct", "at home nothing changed");
    let played = post_away(&server, &path, token, &body).await;
    assert_eq!(played["method"], "transcode", "{played}");
    assert!(codes(&played).contains(&"remote-limit".to_owned()), "{played}");
    let command = command_of(&server, &played).await;
    assert!(command.contains("min(ih,240)"), "{command}");

    // A rate for them: picture and sound together, so the picture gets what the sound leaves.
    let rate = PlaybackSettingsChange { remote_max_height: Some(0), remote_max_kbps: Some(517), ..Default::default() };
    choose(&owner, rate).await;
    assert_eq!(home().await["method"], "direct");
    let played = post_away(&server, &path, token, &body).await;
    assert!(codes(&played).contains(&"remote-limit".to_owned()), "{played}");
    let command = command_of(&server, &played).await;
    assert!(command.contains("-maxrate 389k"), "{command}");

    // A rate for everyone.
    let rate = PlaybackSettingsChange { remote_max_kbps: Some(0), max_kbps: Some(600), ..Default::default() };
    choose(&owner, rate).await;
    let played = home().await;
    assert!(codes(&played).contains(&"video-bitrate".to_owned()), "{played}");
    let command = command_of(&server, &played).await;
    assert!(command.contains("-maxrate 472k"), "{command}");
}

/// What an administrator lets one account stream holds that account and nobody else.
#[tokio::test]
async fn an_accounts_own_limits_hold_only_that_account() {
    logged();
    let Some(server) = Server::start_media_roomy().await else { return };
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let film = noisy_film(&server, folder.path(), "640x360").await;
    let device = web_device(&server, token).await;
    let path = format!("/api/v2/items/{film}/playback");
    let body = json!({ "device": device });
    let me = owner.get_me().await.unwrap().id;
    assert_eq!(post(&server, &path, token, &body).await.1["method"], "direct");

    let low = witty_client_api::types::StreamLimits { max_height: 240, max_kbps: 0 };
    let sure = witty_client_api::types::Confirmation { password: PASSWORD.into_secret(), code: None };
    owner.confirm_me(&sure).await.unwrap();
    owner.set_stream_limits(&me, &low).await.unwrap();
    let played = post(&server, &path, token, &body).await.1;
    assert_eq!(played["method"], "transcode", "{played}");
    let command = command_of(&server, &played).await;
    assert!(command.contains("min(ih,240)"), "{command}");

    // The lower of the server's limit and the account's own holds.
    choose(&owner, PlaybackSettingsChange { max_height: Some(144), ..Default::default() }).await;
    let command = command_of(&server, &post(&server, &path, token, &body).await.1).await;
    assert!(command.contains("min(ih,144)"), "{command}");
    choose(&owner, PlaybackSettingsChange { max_height: Some(0), ..Default::default() }).await;

    let other = witty_client_api::types::NewAccount {
        name: "other".into(),
        password: Some(PASSWORD.into_secret()),
        role: witty_client_api::types::Role::Admin,
        picture: None,
    };
    owner.create_account(&other).await.unwrap();
    let theirs = server.token("other").await;
    let device = web_device(&server, theirs.expose()).await;
    let body = json!({ "device": device });
    assert_eq!(post(&server, &path, theirs.expose(), &body).await.1["method"], "direct");
}

/// What a person chose for home and for away is what plays, unless the player's own menu says otherwise. Away from
/// home, remote access's limits hold over both.
#[tokio::test]
async fn a_persons_own_streaming_choices_are_played() {
    use witty_client_api::types::{StreamingChoice, StreamingChoiceMode, StreamingPrefs};
    logged();
    let Some(server) = Server::start_media_roomy().await else { return };
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let film = noisy_film(&server, folder.path(), "640x360").await;
    let device = web_device(&server, token).await;
    let path = format!("/api/v2/items/{film}/playback");
    let body = json!({ "device": device });
    let choice = |lines| StreamingChoice {
        mode: StreamingChoiceMode::Limits,
        max_height: Some(lines),
        max_kbps: None,
        video_codec: None,
        audio_kbps: None,
        audio_channels: None,
    };
    let prefs = StreamingPrefs { home: Some(choice(240)), away: Some(choice(180)) };
    owner.set_my_streaming(&prefs).await.unwrap();
    let played = post(&server, &path, token, &body).await.1;
    let command = command_of(&server, &played).await;
    assert!(command.contains("min(ih,240)"), "{command}");

    let menu = json!({ "device": device, "quality": "original" });
    assert_eq!(post(&server, &path, token, &menu).await.1["method"], "direct", "the menu goes before the choice kept");
    let menu = json!({ "device": device, "quality": "h144" });
    let command = command_of(&server, &post(&server, &path, token, &menu).await.1).await;
    assert!(command.contains("min(ih,144)"), "{command}");

    let command = command_of(&server, &post_away(&server, &path, token, &body).await).await;
    assert!(command.contains("min(ih,180)"), "{command}");
    server.set_setting("remoteAccess", r#"{"maxHeight":160}"#).await;
    let menu = json!({ "device": device, "quality": "original" });
    let command = command_of(&server, &post_away(&server, &path, token, &menu).await).await;
    assert!(command.contains("min(ih,160)"), "{command}");
}

/// The server's robust mode gives viewers away from home a ladder; at home, and where the device chose for itself, it
/// changes nothing (SET-160).
#[tokio::test]
async fn the_servers_robust_mode_gives_viewers_away_from_home_a_ladder() {
    logged();
    let Some(server) = Server::start_media_roomy().await else { return };
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let film = noisy_film(&server, folder.path(), "1280x720").await;
    let device = web_device(&server, token).await;
    let path = format!("/api/v2/items/{film}/playback");
    let body = json!({ "device": device, "measuredKbps": 3000 });
    assert_eq!(post_away(&server, &path, token, &body).await["method"], "direct", "standard at first");

    let robust = SettingsChange { remote_streaming: Some(RemoteStreaming::Robust), ..Default::default() };
    owner.change_settings(&robust).await.unwrap();
    let played = post_away(&server, &path, token, &body).await;
    assert_eq!(played["method"], "transcode", "{played}");
    assert!(codes(&played).contains(&"robust-stream".to_owned()), "{played}");
    let (status, _, master) = server.raw("GET", played["url"].as_str().unwrap(), None, None).await;
    assert_eq!(status, 200, "{master}");
    assert!(master.matches("#EXT-X-STREAM-INF").count() > 1, "a ladder: {master}");

    assert_eq!(post(&server, &path, token, &body).await.1["method"], "direct", "at home");
    let own = json!({ "device": device, "measuredKbps": 3000, "streaming": "standard" });
    assert_eq!(post_away(&server, &path, token, &own).await["method"], "direct", "the device's own choice wins");
}

/// How video is converted: the easy profiles, the advanced values and the expert options, each in FFmpeg's own command
/// from the next playback on (LIB2-072, SET-095, SET-112 to SET-119).
#[tokio::test]
async fn the_owners_quality_settings_reach_ffmpeg() {
    logged();
    let Some(server) = Server::start_media_roomy().await else { return };
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let film = folder.path().join("plain film.mp4");
    // Its sound is one no browser plays, so it is converted too.
    make_film(&ffmpeg_path().await, &film, "320x180", "2", &["-c:a", "ac3"]);
    let film = seed_film(&server, 2000, &[&film]).await;
    let device = web_device(&server, token).await;
    let path = format!("/api/v2/items/{film}/playback");
    let body = json!({ "device": device, "forceTranscode": true });
    let command = async |change: PlaybackSettingsChange| {
        choose(&owner, change).await;
        let (status, played) = post(&server, &path, token, &body).await;
        assert_eq!(status, 201, "{played}");
        command_of(&server, &played).await
    };
    let has = |command: &str, wanted: &[&str]| {
        for w in wanted {
            assert!(command.contains(w), "no {w:?} in {command}");
        }
    };

    has(&command(PlaybackSettingsChange::default()).await, &["-preset veryfast -crf 21", "-c:a aac", "-b:a 192k"]);
    let low = |on| PlaybackSettingsChange { low_power: Some(on), ..Default::default() };
    has(&command(low(true)).await, &["-preset ultrafast -crf 23", "-b:a 160k", "min(ih,720)"]);
    command(low(false)).await;
    let profile = |p| PlaybackSettingsChange { quality_profile: Some(p), ..Default::default() };
    has(&command(profile(QualityProfile::Speed)).await, &["-preset superfast -crf 23", "-b:a 160k"]);
    has(&command(profile(QualityProfile::Quality)).await, &["-preset medium -crf 19", "-b:a 256k"]);

    let advanced = PlaybackSettingsChange {
        quality_mode: Some(QualityMode::Advanced),
        preset: Some(EncoderPreset::Faster),
        crf: Some(27),
        video_max_kbps: Some(1234),
        audio_kbps: Some(96),
        // Kept, and not used until the mode is expert.
        video_args: Some("-preset slow -crf 33 -tune film".into()),
        output_args: Some("-max_muxing_queue_size 777".into()),
        ..Default::default()
    };
    let line = command(advanced).await;
    has(&line, &["-preset faster -crf 27", "-maxrate 1234k -bufsize 1234k", "-b:a 96k"]);
    assert!(!line.contains("-tune film") && !line.contains("-max_muxing_queue_size"), "{line}");

    let expert = PlaybackSettingsChange { quality_mode: Some(QualityMode::Expert), ..Default::default() };
    let line = command(expert).await;
    has(&line, &["-c:v libx264", "-preset slow -crf 33 -tune film", "-max_muxing_queue_size 777"]);
    assert!(!line.contains("-crf 27"), "the owner's options replace the server's: {line}");
    // The limits still hold over the owner's options.
    let line = command(PlaybackSettingsChange { max_kbps: Some(900), ..Default::default() }).await;
    has(&line, &["-preset slow -crf 33 -tune film -maxrate 804k"]);

    let back = PlaybackSettingsChange {
        quality_mode: Some(QualityMode::Easy),
        quality_profile: Some(QualityProfile::Balanced),
        max_kbps: Some(0),
        gpu_paths_off: Some(vec!["pipeline:cuda".into(), "tonemap:libplacebo".into()]),
        ..Default::default()
    };
    has(&command(back).await, &["-preset veryfast -crf 21", "-c:a aac"]);
    // FFmpeg takes it, and what comes out is what was asked for.
    let (_, played) = post(&server, &path, token, &body).await;
    let base = played["url"].as_str().unwrap().strip_suffix("master.m3u8").unwrap();
    let mut made = Vec::new();
    for piece in ["init.mp4", "0.m4s"] {
        let (status, _, bytes) = server.send_bytes("GET", &format!("{base}segments/{piece}"), &[]).await;
        assert_eq!(status, 200, "{piece}: {}", logged());
        made.extend_from_slice(&bytes);
    }
    let file = folder.path().join("made.mp4");
    std::fs::write(&file, made).unwrap();
    let tools = wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap();
    let info = tools.probe(&file).await.unwrap();
    assert_eq!(info.audio().next().map(|a| a.codec.as_str()), Some("aac"));
    // The chip's paths that are off (SET-110).
    assert_eq!(server.app.gpu_paths_off(), ["pipeline:cuda", "tonemap:libplacebo"]);
    command(PlaybackSettingsChange { gpu_paths_off: Some(Vec::new()), ..Default::default() }).await;
    assert!(server.app.gpu_paths_off().is_empty());

    // Options that came into the database some other way are checked again, and left out.
    server.set_setting("playback", r#"{"qualityMode":"expert","crf":24,"videoArgs":"-vf movie=other.mp4"}"#).await;
    let line = command(PlaybackSettingsChange::default()).await;
    assert!(line.contains("-preset veryfast -crf 24") && !line.contains("other.mp4"), "{line}");
}

#[tokio::test]
async fn what_the_titles_wittyinfo_says_is_in_the_playback() {
    use witty_format::{Package, WITTYINFO};
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ffmpeg = wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap().ffmpeg;
    let (song_file, film_file) = make_media(&ffmpeg, folder.path());
    let srt = folder.path().join("test film.en.srt");
    std::fs::write(&srt, "1\n00:00:00,500 --> 00:00:02,000\nA line\n").unwrap();
    let (_, film, _) = seed_media(&server, &song_file, &film_file, &srt).await;
    let device = web_device(&server, token).await;
    // The server found a credits stretch and an intro; the title's own file knows the intro better.
    server
        .db
        .write(move |tx| {
            for (kind, source, start, end) in [("intro", "detected", 100, 300), ("credits", "detected", 2000, 3000)] {
                tx.execute(
                    "INSERT INTO markers (item_id, kind, source, start_ms, end_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
                    wms_db::rusqlite::params![film, kind, source, start, end],
                )
                .unwrap();
            }
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let mut file = Package::new(&WITTYINFO);
    let manifest = json!({
        "segments": [{"id": "s1", "type": "intro", "start": 0.2, "end": 0.6}],
        "chapters": [{"title": "One", "start": 0, "thumbnailAt": 0.4}, {"title": "Two", "start": 1}],
        "filters": [{"category": "violence", "level": 2, "start": 1, "end": 2, "action": "mute"}],
        "playback": {"startAt": 1, "volumeDb": -3, "subtitleMode": "always", "subtitleLanguage": "eng"}
    });
    file.change(|m| m.extend(manifest.as_object().cloned().unwrap_or_default())).unwrap();
    assert_eq!(file.doc.report.problems, vec![]);
    server
        .library
        .info_save(wms_library::InfoTarget::Item(film), file, "1", "2026-12-18T10:00:00Z", true)
        .await
        .unwrap();

    let (status, played) =
        post(&server, &format!("/api/v2/items/{film}/playback"), token, &json!({ "device": device })).await;
    assert_eq!(status, 201, "{played}");
    // Each stretch comes from the most trusted source that has it.
    let segments = played["segments"].as_array().unwrap();
    let find = |kind: &str| segments.iter().find(|s| s["kind"] == kind).unwrap_or_else(|| panic!("{kind} in {played}"));
    assert_eq!((find("intro")["source"].as_str(), find("intro")["startMs"].as_i64()), (Some("wittyinfo"), Some(200)));
    assert_eq!(
        (find("credits")["source"].as_str(), find("credits")["action"].as_str()),
        (Some("detected"), Some("button"))
    );
    // The file's chapters are the chapters, its filters are listed, and the first time it starts where the file says.
    let chapters = played["chapters"].as_array().unwrap();
    assert_eq!(
        (chapters.len(), chapters[1]["title"].as_str(), chapters[1]["startMs"].as_i64()),
        (2, Some("Two"), Some(1000))
    );
    // A chapter is pictured by the moment its file says, else where it starts.
    assert_eq!((chapters[0]["thumbnailMs"].as_i64(), chapters[1]["thumbnailMs"].as_i64()), (Some(400), Some(1000)));
    // Each has a picture to ask for: one frame, small, made once and kept.
    let address = format!("/api/v2/pictures/{}?w=160", chapters[0]["picture"].as_str().unwrap());
    assert_eq!(chapters[0]["picture"], format!("{film}-chapter-0"));
    let (status, headers, first) = server.bytes("GET", &address, Some(token), &[], bytes::Bytes::new()).await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&first));
    assert_eq!(headers["content-type"], "image/jpeg");
    assert!(first.starts_with(&[0xff, 0xd8]));
    let (_, _, again) = server.bytes("GET", &address, Some(token), &[], bytes::Bytes::new()).await;
    assert_eq!(first, again);
    let (status, ..) = server
        .bytes("GET", &format!("/api/v2/pictures/{film}-chapter-9?w=160"), Some(token), &[], bytes::Bytes::new())
        .await;
    assert_eq!(status, 404);
    assert_eq!(played["filters"][0]["action"], "mute", "{played}");
    assert_eq!(played["positionMs"], 1000, "{played}");
    // How loud it plays, and the subtitles it asks to be shown with, when nobody picked a track.
    assert_eq!(
        (played["volumeMilliDb"].as_i64(), played["subtitleTrack"].as_i64()),
        (Some(-3000), Some(0)),
        "{played}"
    );
    // Next time, where this account got to counts instead.
    let (status, _, text) = server
        .raw(
            "PUT",
            &format!("/api/v2/items/{film}/progress"),
            Some(token),
            Some(("application/json", &json!({ "positionMs": 2200 }).to_string())),
        )
        .await;
    assert!(status.is_success(), "{status} {text}");
    let (_, again) =
        post(&server, &format!("/api/v2/items/{film}/playback"), token, &json!({ "device": device })).await;
    assert_ne!(again["positionMs"], 1000, "{again}");
}

// ---- canvases: a short looping clip cut from a title's own video ----

/// Asks for a canvas and waits for its task to end; the task's final answer.
async fn canvas_task(server: &Server, token: &str, item: i64, body: &Value) -> Value {
    let (status, task) = post(server, &format!("/api/v2/items/{item}/canvas"), token, body).await;
    assert_eq!(status, 201, "{task}");
    let id = task["id"].as_str().unwrap().to_owned();
    for _ in 0..600 {
        let (_, _, text) = server.raw("GET", &format!("/api/v2/tasks/{id}"), Some(token), None).await;
        let task: Value = serde_json::from_str(&text).unwrap();
        if task["state"] != "running" {
            return task;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the canvas task never ended");
}

#[tokio::test]
async fn a_canvas_is_cut_from_the_video_loops_and_goes_with_its_title() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ff = ffmpeg_path().await;
    let film_file = folder.path().join("long film.mp4");
    make_film(&ff, &film_file, "320x180", "12", &[]);
    let film = seed_film(&server, 12_000, &[&film_file]).await;
    let canvas = format!("/api/v2/items/{film}/canvas");

    let (status, _, text) = server.raw("GET", &canvas, Some(token), None).await;
    assert_eq!(
        (status.as_u16(), serde_json::from_str::<Value>(&text).unwrap()["available"].clone()),
        (200, json!(false))
    );
    // A clip that doesn't fit inside the video, and a length that can't be made, are refused.
    let (status, refused) = post(&server, &canvas, token, &json!({ "startMs": 11_000, "durationMs": 3000 })).await;
    assert_eq!((status.as_u16(), refused["code"].as_str()), (400, Some("invalid")), "{refused}");
    let (status, _) = post(&server, &canvas, token, &json!({ "durationMs": 500 })).await;
    assert_eq!(status.as_u16(), 400);

    let task = canvas_task(&server, token, film, &json!({ "startMs": 2000, "durationMs": 3000 })).await;
    assert_eq!(task["state"], "done", "{task} {}", logged());
    let (status, _, text) = server.raw("GET", &canvas, Some(token), None).await;
    assert_eq!(status, 200, "{text}");
    let info: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(info["available"], true, "{info}");
    // The length asked for, and small: the size of the picture it came from, never bigger.
    let length = info["durationMs"].as_i64().unwrap();
    assert!((2800..=3300).contains(&length), "{info}");
    assert_eq!((info["width"].as_i64(), info["height"].as_i64()), (Some(320), Some(180)), "{info}");
    let clip = server.data.join("canvases").join(format!("{film}.mp4"));
    // It loops: the first and the last picture are the same size, and there is no sound.
    let (first, last) = (folder.path().join("first.png"), folder.path().join("last.png"));
    ffmpeg(&ff, &["-i", clip.to_str().unwrap(), "-frames:v", "1", first.to_str().unwrap()]);
    ffmpeg(&ff, &["-sseof", "-0.2", "-i", clip.to_str().unwrap(), "-update", "1", last.to_str().unwrap()]);
    assert_eq!(image::image_dimensions(&first).unwrap(), image::image_dimensions(&last).unwrap());
    let probe = wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap().probe(&clip).await.unwrap();
    assert_eq!(probe.audio().count(), 0, "a canvas has no sound");

    // Served in pieces and kept by the device.
    let url = info["url"].as_str().unwrap();
    let (status, headers, body) =
        server.bytes("GET", url, Some(token), &[("range", "bytes=0-9")], bytes::Bytes::new()).await;
    assert_eq!((status.as_u16(), body.len()), (206, 10));
    assert_eq!(headers["content-type"], "video/mp4");
    let tag = headers["etag"].to_str().unwrap().to_owned();
    let (status, ..) = server.bytes("GET", url, Some(token), &[("if-none-match", &tag)], bytes::Bytes::new()).await;
    assert_eq!(status.as_u16(), 304);

    // It goes with its title.
    server
        .db
        .write(move |tx| Ok::<_, wms_library::Error>(tx.execute("DELETE FROM items WHERE id = ?1", [film])?))
        .await
        .unwrap();
    server.library.removals().notify_one();
    for _ in 0..100 {
        if !clip.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!clip.exists(), "the canvas stays after its title is gone");
}

#[tokio::test]
async fn a_canvas_task_reports_progress_and_can_be_cancelled() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ff = ffmpeg_path().await;
    // Big enough that cutting the most that can be asked for takes a while.
    let film_file = folder.path().join("big film.mp4");
    make_film(&ff, &film_file, "3840x2160", "20", &["-preset", "ultrafast"]);
    let film = seed_film(&server, 20_000, &[&film_file]).await;
    let (status, task) = post(
        &server,
        &format!("/api/v2/items/{film}/canvas"),
        token,
        &json!({ "startMs": 1000, "durationMs": 15_000 }),
    )
    .await;
    assert_eq!(status, 201, "{task}");
    let id = task["id"].as_str().unwrap().to_owned();
    let mut seen = None;
    for _ in 0..3000 {
        let (_, _, text) = server.raw("GET", &format!("/api/v2/tasks/{id}"), Some(token), None).await;
        let task: Value = serde_json::from_str(&text).unwrap();
        assert_ne!(task["state"], "failed", "{task} {}", logged());
        if task["state"] != "running" {
            break;
        }
        if task["percent"].as_i64().is_some_and(|p| p > 0) {
            seen = task["percent"].as_i64();
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(seen.is_some(), "it told how far it was");
    let (status, ..) = server.raw("POST", &format!("/api/v2/tasks/{id}/cancel"), Some(token), None).await;
    assert!(status.as_u16() == 204 || status.as_u16() == 200, "{status}");
    for _ in 0..200 {
        let (_, _, text) = server.raw("GET", &format!("/api/v2/tasks/{id}"), Some(token), None).await;
        if serde_json::from_str::<Value>(&text).unwrap()["state"] != "running" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (_, _, text) = server.raw("GET", &format!("/api/v2/tasks/{id}"), Some(token), None).await;
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["state"], "cancelled", "{text}");
    let (_, _, text) = server.raw("GET", &format!("/api/v2/items/{film}/canvas"), Some(token), None).await;
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["available"], false, "nothing is kept: {text}");
}

/// Starts a converted stream of `film` for a browser that reads subtitles from the playlist, and says where its files are.
async fn converted(server: &Server, film: i64, token: &str, extra: Value) -> String {
    let mut device = web_device(server, token).await;
    device["hls"] = json!(true);
    device["subtitles"] = json!([{ "format": "webvtt", "hls": true }]);
    let mut body = json!({ "device": device, "forceTranscode": true });
    body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let (status, played) = post(server, &format!("/api/v2/items/{film}/playback"), token, &body).await;
    assert_eq!(status, 201, "{played}");
    let url = played["url"].as_str().unwrap();
    url.rsplit_once('/').unwrap().0.to_owned() + "/"
}

#[tokio::test]
async fn a_subtitle_file_the_server_cannot_read_itself_is_converted_too() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let film = folder.path().join("styled film.mp4");
    make_film(&ffmpeg_path().await, &film, "320x180", "3", &[]);
    // A byte that is not UTF-8, as older files have.
    let ass = folder.path().join("styled film.en.ass");
    let mut text = b"[Script Info]\nScriptType: v4.00+\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:00.50,0:00:02.00,Default,,0,0,0,,Caf".to_vec();
    text.extend(b"\xE9 words\n");
    std::fs::write(&ass, text).unwrap();
    let id = seed_film(&server, 3000, &[&film]).await;
    let path = ass.to_string_lossy().into_owned();
    server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO side_files (item_id, role, path, facts) VALUES (?1, 'subtitle', ?2, '{\"language\":\"en\"}')",
                wms_db::rusqlite::params![id, path],
            )?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let base = converted(&server, id, token.expose(), json!({ "subtitleTrack": 0 })).await;
    let (status, _, vtt) = server.raw("GET", &format!("{base}subtitles/0.vtt"), None, None).await;
    assert!(status == 200 && vtt.starts_with("WEBVTT") && vtt.contains("Caf\u{e9} words"), "{status} {vtt}");
}

#[tokio::test]
async fn starting_a_film_again_ends_that_viewers_other_conversion() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let (first_sign_in, other_sign_in) = (server.token("owner").await, server.token("owner").await);
    let folder = tempfile::tempdir().unwrap();
    let film = folder.path().join("twice film.mp4");
    make_film(&ffmpeg_path().await, &film, "320x180", "3", &[]);
    let id = seed_film(&server, 3000, &[&film]).await;
    let status = |base: &str| {
        let url = format!("{base}master.m3u8");
        let server = &server;
        async move { server.raw("GET", &url, None, None).await.0 }
    };
    let one = converted(&server, id, first_sign_in.expose(), json!({})).await;
    let elsewhere = converted(&server, id, other_sign_in.expose(), json!({})).await;
    assert_eq!(status(&one).await, 200);
    let two = converted(&server, id, first_sign_in.expose(), json!({})).await;
    assert_eq!(status(&one).await, 404, "the stream it changed from is gone");
    assert_eq!(status(&two).await, 200);
    assert_eq!(status(&elsewhere).await, 200, "another sign-in keeps its own");
}

#[tokio::test]
async fn a_small_machine_converts_a_4k_film_to_720_lines() {
    let Some(server) = Server::start_media_small().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let film = folder.path().join("large film.mp4");
    make_film(&ffmpeg_path().await, &film, "3840x2160", "1", &["-preset", "ultrafast"]);
    let id = seed_film(&server, 1000, &[&film]).await;
    let base = converted(&server, id, token.expose(), json!({})).await;
    let (status, _, master) = server.raw("GET", &format!("{base}master.m3u8"), None, None).await;
    assert!(status == 200 && master.contains("RESOLUTION=1280x720"), "{status} {master}");
    assert!(master.contains("CODECS=\"avc1.640028,mp4a.40.2\"") && master.contains("VIDEO-RANGE=SDR"), "{master}");
}

#[tokio::test]
async fn a_3d_film_is_flattened_to_one_eye_when_asked() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let ff = ffmpeg_path().await;
    // Two 320x180 pictures side by side, said so by its name.
    let film = folder.path().join("deep film.3D.SBS.mp4");
    make_film(&ff, &film, "640x180", "1", &[]);
    let id = seed_film(&server, 1000, &[&film]).await;
    let base = converted(&server, id, token.expose(), json!({ "flatten3d": true })).await;
    let mut made = Vec::new();
    for part in ["segments/init.mp4", "segments/0.m4s"] {
        let url = format!("{base}{part}");
        let mut got = server.send_bytes("GET", &url, &[]).await;
        for _ in 0..200 {
            if got.0 != 503 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
            got = server.send_bytes("GET", &url, &[]).await;
        }
        assert_eq!(got.0, 200, "{part}: {}", logged());
        made.extend_from_slice(&got.2);
    }
    let out = folder.path().join("made.mp4");
    std::fs::write(&out, made).unwrap();
    let tools = wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap();
    let info = tools.probe(&out).await.unwrap();
    let picture = info.video().unwrap().video.as_ref().unwrap();
    assert_eq!((picture.width, picture.height), (320, 180));
}

/// Says where the library's folder is, so files beside the media count.
async fn library_folder(server: &Server, folder: &Path) {
    let folder = folder.to_string_lossy().into_owned();
    server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [folder])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
}

/// A short silent clip.
fn make_clip(ff: &Path, to: &Path, size: &str, seconds: &str) {
    let source = format!("testsrc=size={size}:rate=10");
    let codec: &[&str] = if to.extension().is_some_and(|e| e == "webm") {
        &["-c:v", "libvpx", "-f", "webm"]
    } else {
        &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-f", "mp4"]
    };
    let mut args = vec!["-f", "lavfi", "-i", &source, "-t", seconds, "-an"];
    args.extend(codec);
    args.push(to.to_str().unwrap());
    ffmpeg(ff, &args);
}

async fn json_of(server: &Server, method: &str, path: &str, token: &str) -> (u16, Value) {
    let (status, _, text) = server.raw(method, path, Some(token), None).await;
    (status.as_u16(), serde_json::from_str(&text).unwrap_or(Value::Null))
}

async fn send_file(server: &Server, method: &str, path: &str, token: &str, file: &Path) -> (u16, Value) {
    let body = bytes::Bytes::from(std::fs::read(file).unwrap());
    let kind = [("content-type", "application/octet-stream")];
    let (status, _, body) = server.bytes(method, path, Some(token), &kind, body).await;
    (status.as_u16(), serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[tokio::test]
async fn a_canvas_is_found_beside_the_media_then_in_the_metadata_folder_and_one_that_was_sent_comes_first() {
    let Some(server) = Server::start_media().await else { return };
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ff = ffmpeg_path().await;
    let film_file = folder.path().join("films").join("long film.mp4");
    std::fs::create_dir_all(film_file.parent().unwrap()).unwrap();
    make_film(&ff, &film_file, "320x180", "12", &[]);
    let film = seed_film(&server, 12_000, &[&film_file]).await;
    library_folder(&server, folder.path()).await;
    let canvas = format!("/api/v2/items/{film}/canvas");

    // One put in the metadata folder by hand, known by the title's number.
    let dir = film_file.parent().unwrap();
    let by_hand = server.data.join("metadata").join(wms_scan::metafolder::folder::DIR_NAME).join("Films");
    std::fs::create_dir_all(&by_hand).unwrap();
    make_clip(&ff, &by_hand.join(format!("Long film [item-{film}]-canvas.mp4")), "120x68", "2");
    let (_, info) = json_of(&server, "GET", &canvas, token).await;
    assert_eq!((info["source"].as_str(), info["width"].as_i64()), (Some("folder"), Some(120)), "{info}");

    // The clip of the media's folder counts before that one, and the film's own before both.
    make_clip(&ff, &dir.join("canvas.mp4"), "160x90", "2");
    let (_, info) = json_of(&server, "GET", &canvas, token).await;
    assert_eq!((info["source"].as_str(), info["width"].as_i64()), (Some("beside"), Some(160)), "{info}");
    make_clip(&ff, &dir.join("long film.canvas.webm"), "200x100", "2");
    let (_, info) = json_of(&server, "GET", &canvas, token).await;
    assert_eq!((info["mime"].as_str(), info["width"].as_i64()), (Some("video/webm"), Some(200)), "{info}");
    let (status, headers, body) =
        server.bytes("GET", info["url"].as_str().unwrap(), Some(token), &[], bytes::Bytes::new()).await;
    assert_eq!((status.as_u16(), headers["content-type"].to_str().unwrap()), (200, "video/webm"));
    assert_eq!(body.len() as i64, info["sizeBytes"].as_i64().unwrap());

    // Away from home, where the owner limits what is sent, the app is told to do without it.
    assert_eq!(info.get("limited"), None);
    let rate = PlaybackSettingsChange { remote_max_kbps: Some(4000), ..Default::default() };
    owner.change_settings(&SettingsChange { playback: Some(rate), ..Default::default() }).await.unwrap();
    let away = server.away().with_token(server.token("owner").await).get_canvas(&film.to_string()).await.unwrap();
    assert!(away.available && away.limited == Some(true));
    let (_, info) = json_of(&server, "GET", &canvas, token).await;
    assert_eq!(info.get("limited"), None, "{info}");

    // One the server doesn't keep isn't the server's to remove.
    assert_eq!(json_of(&server, "DELETE", &canvas, token).await.0, 404);
    assert!(dir.join("long film.canvas.webm").exists());

    // One that is sent comes first; removing it shows the one beside the media again.
    let own = folder.path().join("own.mp4");
    make_clip(&ff, &own, "240x136", "3");
    let (status, info) = send_file(&server, "PUT", &canvas, token, &own).await;
    assert_eq!((status, info["source"].as_str(), info["width"].as_i64()), (200, Some("uploaded"), Some(240)), "{info}");
    assert_eq!(json_of(&server, "DELETE", &canvas, token).await.0, 204);
    let (_, info) = json_of(&server, "GET", &canvas, token).await;
    assert_eq!(info["source"], "beside", "{info}");
    // What isn't a video is refused by what it holds, whatever it's called, and nothing of it stays.
    let text = folder.path().join("notes.mp4");
    std::fs::write(&text, "not a video").unwrap();
    assert_eq!(send_file(&server, "PUT", &canvas, token, &text).await.0, 415);
    // The ready copy of the clip beside the film may be there; what was sent may not.
    let names = std::fs::read_dir(server.data.join("canvases")).unwrap().map(|f| f.unwrap().file_name());
    let sent: Vec<_> = names.filter(|n| n.to_string_lossy().starts_with(&format!("{film}."))).collect();
    assert!(sent.is_empty(), "a refused upload leaves nothing: {sent:?}");
    // A longer one isn't a canvas.
    let long = folder.path().join("long.mp4");
    make_clip(&ff, &long, "64x36", "61");
    let (status, refused) = send_file(&server, "PUT", &canvas, token, &long).await;
    assert_eq!((status, refused["code"].as_str()), (400, Some("too_long")), "{refused}");

    // A long clip beside the media is found, refused, said so, and never sent.
    std::fs::remove_file(dir.join("long film.canvas.webm")).unwrap();
    std::fs::copy(&long, dir.join("long film.canvas.mp4")).unwrap();
    let (_, info) = json_of(&server, "GET", &canvas, token).await;
    assert_eq!((info["available"].as_bool(), info["refused"].as_str()), (Some(false), Some("tooLong")), "{info}");
    assert_eq!(json_of(&server, "GET", &format!("{canvas}/file"), token).await.0, 404);
}

#[cfg(unix)]
#[tokio::test]
async fn a_canvas_over_a_minute_is_not_shown_and_the_answer_says_why() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ff = ffmpeg_path().await;
    let film_file = folder.path().join("films").join("long film.mp4");
    std::fs::create_dir_all(film_file.parent().unwrap()).unwrap();
    make_film(&ff, &film_file, "320x180", "12", &[]);
    let film = seed_film(&server, 12_000, &[&film_file]).await;
    library_folder(&server, folder.path()).await;
    let canvas = format!("/api/v2/items/{film}/canvas");
    let beside = film_file.with_file_name("long film.canvas.mp4");
    make_clip(&ff, &beside, "160x90", "61");
    let (_, info) = json_of(&server, "GET", &canvas, token).await;
    assert_eq!((&info["available"], &info["refused"]), (&json!(false), &json!("tooLong")), "{info}");
    assert_eq!(json_of(&server, "GET", &format!("{canvas}/file"), token).await.0, 404);
    make_clip(&ff, &beside, "128x72", "2");
    let (_, info) = json_of(&server, "GET", &canvas, token).await;
    assert_eq!((&info["available"], &info["width"]), (&json!(true), &json!(128)), "{info}");
}

/// On Windows making a link takes a right that a test does not have.
#[cfg(unix)]
#[tokio::test]
async fn a_canvas_that_leads_out_of_the_library_is_not_shown() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let (folder, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let ff = ffmpeg_path().await;
    let film_file = folder.path().join("film.mp4");
    make_film(&ff, &film_file, "64x36", "3", &[]);
    let film = seed_film(&server, 3000, &[&film_file]).await;
    library_folder(&server, folder.path()).await;
    let private = outside.path().join("private.mp4");
    make_clip(&ff, &private, "64x36", "2");
    std::os::unix::fs::symlink(&private, folder.path().join("film.canvas.mp4")).unwrap();
    std::os::unix::fs::symlink(outside.path(), folder.path().join(".canvas")).unwrap();
    std::fs::copy(&private, outside.path().join("film.mp4")).unwrap();
    let (_, info) = json_of(&server, "GET", &format!("/api/v2/items/{film}/canvas"), token.expose()).await;
    assert_eq!(info["available"], false, "{info}");
}

#[tokio::test]
async fn a_canvas_is_cut_from_another_title_or_a_video_that_is_sent_and_loops_where_it_is_told() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ff = ffmpeg_path().await;
    let (song, film) = seed(&server, folder.path(), 100).await;
    let canvas = format!("/api/v2/items/{song}/canvas");
    // A song has no picture of its own to cut from; a video of the library, named, will do.
    let (status, refused) = post(&server, &canvas, token, &json!({})).await;
    assert_eq!((status.as_u16(), refused["code"].as_str()), (409, Some("no_video")), "{refused}");
    let film_file = folder.path().join("a film.mp4");
    make_film(&ff, &film_file, "320x180", "8", &[]);
    let made = film_file.to_string_lossy().into_owned();
    server
        .db
        .write(move |tx| {
            tx.execute("UPDATE items SET runtime_ms = 8000 WHERE id = ?1", [film])?;
            tx.execute("UPDATE media_files SET path = ?2 WHERE item_id = ?1", wms_db::rusqlite::params![film, made])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let task = canvas_task(&server, token, song, &json!({ "fromId": film.to_string(), "durationMs": 2000 })).await;
    assert_eq!(task["state"], "done", "{task} {}", logged());
    let (_, info) = json_of(&server, "GET", &canvas, token).await;
    assert_eq!((info["source"].as_str(), info["width"].as_i64()), (Some("made"), Some(320)), "{info}");
    assert_eq!(json_of(&server, "DELETE", &canvas, token).await.0, 204);
    // There is nothing to loop yet.
    let part = format!("{canvas}/loop");
    let put = async |body: Value| {
        let (status, _, text) =
            server.raw("PUT", &part, Some(token), Some(("application/json", &body.to_string()))).await;
        (status.as_u16(), serde_json::from_str::<Value>(&text).unwrap_or(Value::Null))
    };
    assert_eq!(put(json!({ "startMs": 0, "endMs": 1000 })).await.0, 404);

    let phone = folder.path().join("phone.mp4");
    make_film(&ff, &phone, "320x180", "8", &[]);
    let (status, task) =
        send_file(&server, "POST", &format!("{canvas}/source?startMs=1000&durationMs=3000"), token, &phone).await;
    assert_eq!(status, 201, "{task}");
    let id = task["id"].as_str().unwrap().to_owned();
    let mut done = Value::Null;
    for _ in 0..600 {
        done = json_of(&server, "GET", &format!("/api/v2/tasks/{id}"), token).await.1;
        if done["state"] != "running" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(done["state"], "done", "{done} {}", logged());
    let (_, info) = json_of(&server, "GET", &canvas, token).await;
    assert_eq!((info["source"].as_str(), info["canMake"].as_bool()), (Some("made"), Some(true)), "{info}");
    // The video that was sent is gone; only the canvas is kept.
    let kept: Vec<_> =
        std::fs::read_dir(server.data.join("canvases")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(kept, [std::ffi::OsString::from(format!("{song}.mp4"))]);

    let (status, info) = put(json!({ "startMs": 500, "endMs": 2000 })).await;
    assert_eq!((status, info["loopStartMs"].as_i64(), info["loopEndMs"].as_i64()), (200, Some(500), Some(2000)));
    assert_eq!(put(json!({ "startMs": 500, "endMs": 800 })).await.0, 400, "too short");
    assert_eq!(put(json!({ "startMs": 500, "endMs": 60_000 })).await.0, 400, "past the end");
    // The part belongs to that clip: another one loops whole.
    let own = folder.path().join("own.mp4");
    make_clip(&ff, &own, "240x136", "3");
    let (_, info) = send_file(&server, "PUT", &canvas, token, &own).await;
    assert_eq!((info["source"].as_str(), info.get("loopStartMs")), (Some("uploaded"), None), "{info}");
    put(json!({ "startMs": 0, "endMs": 1000 })).await;
    let (status, info) = json_of(&server, "DELETE", &part, token).await;
    assert_eq!((status, info.get("loopEndMs")), (200, None), "{info}");
}

#[tokio::test]
async fn markers_come_from_the_most_trusted_source_and_an_administrator_can_set_them() {
    let Some(server) = Server::start_media().await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let film_file = folder.path().join("film.mkv");
    std::fs::write(&film_file, "x").unwrap();
    let film = seed_film(&server, 1_000_000, &[&film_file]).await;
    let markers = format!("/api/v2/items/{film}/markers");
    let said = |v: &Value| -> Vec<(String, i64, i64, String)> {
        let text = |s: &Value| s.as_str().unwrap().to_owned();
        let list = v["segments"].as_array().unwrap();
        list.iter()
            .map(|s| {
                (text(&s["kind"]), s["startMs"].as_i64().unwrap(), s["endMs"].as_i64().unwrap(), text(&s["source"]))
            })
            .collect()
    };
    let one = |k: &str, a: i64, b: i64, s: &str| (k.to_owned(), a, b, s.to_owned());
    server
        .db
        .write(move |tx| {
            for (kind, source, start, end) in
                [("intro", "chapters", 1000, 2000), ("credits", "detected", 800_000, 900_000)]
            {
                tx.execute(
                    "INSERT INTO markers (item_id, kind, source, start_ms, end_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
                    wms_db::rusqlite::params![film, kind, source, start, end],
                )?;
            }
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    // An edit list is trusted over chapters, a skip file over an edit list.
    std::fs::write(folder.path().join("film.edl"), "10 20 3 intro\n100 160 3\n").unwrap();
    let (_, got) = json_of(&server, "GET", &markers, token).await;
    let advert = one("commercial", 100_000, 160_000, "edl");
    let credits = one("credits", 800_000, 900_000, "detected");
    assert_eq!(said(&got), [one("intro", 10_000, 20_000, "edl"), advert.clone(), credits.clone()]);
    assert_eq!(got["manual"], false);
    std::fs::write(folder.path().join("film.mkv.skip.json"), r#"{"intro":{"start":30,"end":40}}"#).unwrap();
    let (_, got) = json_of(&server, "GET", &markers, token).await;
    assert_eq!(said(&got)[0], one("intro", 30_000, 40_000, "skip.json"));

    // What a person sets comes before them all, with its name and what the player does; the rest still speaks.
    let put = async |body: Value| {
        let (status, _, text) =
            server.raw("PUT", &markers, Some(token), Some(("application/json", &body.to_string()))).await;
        (status.as_u16(), serde_json::from_str::<Value>(&text).unwrap_or(Value::Null))
    };
    let (status, got) = put(json!({ "segments": [
        { "kind": "intro", "startMs": 5000, "endMs": 9000, "action": "auto", "label": "Opening" },
        { "kind": "credits", "startMs": 950_000 },
    ] }))
    .await;
    assert_eq!(status, 200, "{got}");
    let mine = one("intro", 5000, 9000, "manual");
    assert_eq!(said(&got), [mine.clone(), advert, one("credits", 950_000, 1_000_000, "manual")]);
    assert_eq!(
        (got["segments"][0]["action"].as_str(), got["segments"][0]["label"].as_str()),
        (Some("auto"), Some("Opening"))
    );
    // What makes no sense is refused and changes nothing.
    for bad in [
        json!([{ "kind": "intro", "startMs": 9000, "endMs": 5000 }]),
        json!([{ "kind": "intro", "startMs": 2_000_000 }]),
        json!([{ "kind": "intro", "startMs": 1, "endMs": 2 }, { "kind": "intro", "startMs": 3, "endMs": 4 }]),
    ] {
        assert_eq!(put(json!({ "segments": bad })).await.0, 400);
    }
    let (_, got) = json_of(&server, "GET", &markers, token).await;
    assert_eq!(said(&got)[0], mine);
    // Forgetting them lets the others speak again.
    let (status, got) = json_of(&server, "DELETE", &markers, token).await;
    assert_eq!((status, got["manual"].as_bool()), (200, Some(false)));
    assert_eq!(said(&got).last(), Some(&credits));
}

/// The conversions that are in the list of tasks for whoever signed in with this token.
async fn conversions(server: &Server, token: &str) -> Vec<Value> {
    let (status, _, text) = server.raw("GET", "/api/v2/tasks", Some(token), None).await;
    assert_eq!(status, 200, "{text}");
    let all: Value = serde_json::from_str(&text).unwrap();
    all["tasks"].as_array().unwrap().iter().filter(|t| t["kind"] == "transcode").cloned().collect()
}

/// The same, asked again until `right` likes them.
async fn conversions_when(server: &Server, token: &str, right: impl Fn(&[Value]) -> bool) -> Vec<Value> {
    let mut last = Vec::new();
    for _ in 0..400 {
        last = conversions(server, token).await;
        if right(&last) {
            return last;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the tasks never were right: {last:?} {}", logged());
}

async fn see_tasks(owner: &witty_client_api::Client<support::Wire>, who: ActivityViewers) {
    let change = SettingsChange { activity_viewers: Some(who), ..Default::default() };
    assert_eq!(owner.change_settings(&change).await.unwrap().activity_viewers, who);
}

/// RT4-078: what is converted while it plays is a task, for administrators and the viewer it belongs to.
#[tokio::test]
async fn a_running_conversion_is_a_task_of_its_viewer_and_stopping_it_ends_the_playback() {
    let Some(server) = Server::start_media().await else { return };
    let owner = server.owner().await;
    for name in ["viewer", "other"] {
        adult(&owner, name).await;
    }
    let (admin, viewer, other) =
        (server.token("owner").await, server.token("viewer").await, server.token("other").await);
    // Without this only administrators see tasks.
    let (status, ..) = server.raw("GET", "/api/v2/tasks", Some(viewer.expose()), None).await;
    assert_eq!(status, 403);
    see_tasks(&owner, ActivityViewers::Adults).await;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("made film.mp4");
    make_film(&ffmpeg_path().await, &file, "320x180", "20", &[]);
    let film = seed_film(&server, 20_000, &[&file]).await;

    // Played as it is, it is no conversion.
    let device = web_device(&server, viewer.expose()).await;
    assert_eq!(start_with(&server, viewer.expose(), film, &device).await["method"], "direct");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(conversions(&server, admin.expose()).await.is_empty());

    let base = converted(&server, film, viewer.expose(), json!({})).await;
    let listed = conversions_when(&server, viewer.expose(), |t| t.len() == 1).await;
    let id = listed[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        (&listed[0]["title"], &listed[0]["adminOnly"], &listed[0]["canRetry"], &listed[0]["state"]),
        (&json!("Converting Made Film"), &json!(false), &json!(false), &json!("running"))
    );
    // It goes as far as the pieces are made, and says what makes them.
    let (status, ..) = server.raw("GET", &format!("{base}segments/0.m4s"), None, None).await;
    assert_eq!(status, 200, "{}", logged());
    let told = conversions_when(&server, admin.expose(), |t| {
        t.len() == 1 && t[0]["done"].as_i64().is_some_and(|n| n > 0) && t[0]["detail"] != Value::Null
    })
    .await;
    assert_eq!((told[0]["id"].as_str(), &told[0]["unit"]), (Some(&*id), &json!("pieces")));
    assert_eq!(told[0]["total"], 10, "20 seconds in pieces of 2: {told:?}");
    let ready = conversions_when(&server, viewer.expose(), |t| t[0]["detail"] == "Converted to the end").await;
    assert_eq!(ready[0]["percent"], 100);
    let me = server.raw("GET", "/api/v2/me", Some(viewer.expose()), None).await.2;
    assert_eq!(ready[0]["by"], serde_json::from_str::<Value>(&me).unwrap()["id"], "whose it is");

    // Someone else sees nothing of it. Only administrators stop tasks: a viewer stops their playback.
    assert!(conversions(&server, other.expose()).await.is_empty());
    let cancel = format!("/api/v2/tasks/{id}/cancel");
    assert_eq!(server.raw("GET", &format!("/api/v2/tasks/{id}"), Some(other.expose()), None).await.0, 404);
    for token in [&viewer, &other] {
        assert_eq!(server.raw("POST", &cancel, Some(token.expose()), None).await.0, 403);
    }

    // The setting is taken back, and with it the viewer's look at their own.
    see_tasks(&owner, ActivityViewers::Admins).await;
    assert_eq!(server.raw("GET", "/api/v2/tasks", Some(viewer.expose()), None).await.0, 403);
    assert_eq!(server.raw("GET", &format!("/api/v2/tasks/{id}"), Some(viewer.expose()), None).await.0, 404);

    // An administrator stops it: the playback is over, and so is the task, which leaves no history.
    logged();
    assert_eq!(server.raw("POST", &cancel, Some(admin.expose()), None).await.0, 204);
    assert!(logged().contains(&format!("a task was asked to stop task={id} by=")), "who stopped it is in the log");
    conversions_when(&server, admin.expose(), <[Value]>::is_empty).await;
    assert_eq!(server.raw("GET", &format!("{base}master.m3u8"), None, None).await.0, 404);

    let (_, _, history) = server.raw("GET", "/api/v2/tasks/history?kind=transcode", Some(admin.expose()), None).await;
    assert_eq!(serde_json::from_str::<Value>(&history).unwrap()["tasks"], json!([]), "{history}");

    // A playback that is stopped takes its task along.
    let base = converted(&server, film, viewer.expose(), json!({})).await;
    conversions_when(&server, admin.expose(), |t| t.len() == 1).await;
    let playback = base.trim_end_matches('/').to_owned();
    assert_eq!(server.raw("DELETE", &playback, Some(viewer.expose()), None).await.0, 204);
    conversions_when(&server, admin.expose(), <[Value]>::is_empty).await;
}

/// A conversion nobody asks for any more ends by itself, and its task with it.
#[tokio::test]
async fn the_task_of_a_conversion_nobody_asks_for_ends_with_it() {
    let Some(server) = Server::start_media_idle(Duration::from_secs(2)).await else { return };
    let _owner = server.owner().await;
    let token = server.token("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("made film.mp4");
    make_film(&ffmpeg_path().await, &file, "320x180", "3", &[]);
    let film = seed_film(&server, 3000, &[&file]).await;
    let base = converted(&server, film, token.expose(), json!({})).await;
    conversions_when(&server, token.expose(), |t| t.len() == 1).await;
    // Nothing asks for the playback here: only the list of tasks is read.
    conversions_when(&server, token.expose(), <[Value]>::is_empty).await;
    assert_eq!(server.raw("GET", &format!("{base}master.m3u8"), None, None).await.0, 404);
}

/// A disc's titles keep their own places: only the person's own, only for a disc they may see, within bounds.
#[tokio::test]
async fn a_discs_titles_keep_their_own_places() {
    let Some(server) = Server::start_media().await else { return };
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let disc = make_disc(&ffmpeg_path().await, folder.path());
    let id = seed_film(&server, 6000, &[&disc]).await;
    let path = format!("/api/v2/items/{id}/disc-titles");
    let put = async |token: &str, title: i64, body: Value| {
        let kind = Some(("application/json", body.to_string()));
        let kind = kind.as_ref().map(|(k, b)| (*k, b.as_str()));
        server.raw("PUT", &format!("{path}/{title}"), Some(token), kind).await.0.as_u16()
    };
    let list = async |token: &str| {
        let (status, _, text) = server.raw("GET", &path, Some(token), None).await;
        (status.as_u16(), serde_json::from_str::<Value>(&text).unwrap_or(Value::Null))
    };
    let at = |position: i64| json!({ "positionMs": position, "runtimeMs": 1_000_000, "episodes": [2, 3] });

    // Only a title a module plays keeps them.
    assert_eq!(put(token, 2, at(100_000)).await, 400);
    server
        .db
        .write(move |tx| {
            tx.execute("UPDATE items SET play_route = '/play/disc/wittydvd/1' WHERE id = ?1", [id])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();

    assert_eq!(put(token, 2, at(100_000)).await, 204);
    let (status, kept) = list(token).await;
    assert_eq!(status, 200, "{kept}");
    assert_eq!(kept["route"], "/play/disc/wittydvd/1");
    assert_eq!((&kept["titles"][0]["positionMs"], &kept["titles"][1]["watched"]), (&json!(100_000), &json!(false)));

    // Numbers and values out of bounds are refused.
    assert_eq!(put(token, 4, at(0)).await, 400, "not one of the episodes");
    assert_eq!(put(token, 100_000, at(0)).await, 400);
    assert_eq!(put(token, 2, at(-1)).await, 400);
    let many = json!({ "positionMs": 0, "runtimeMs": 1000, "episodes": (0..100).collect::<Vec<_>>() });
    assert_eq!(put(token, 2, many).await, 400);

    // Another account sees none of them and writes none into them.
    let kid = owner
        .create_account(&NewAccount {
            name: "Viewer".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let other = server.token("Viewer").await;
    let other = other.expose();
    assert_eq!(list(other).await.1["titles"], json!([]));
    assert_eq!(put(other, 3, at(200_000)).await, 204);
    assert_eq!(list(token).await.1["titles"][1]["positionMs"], json!(0));

    // Every episode seen marks the disc watched.
    let watched = async || {
        let (_, _, text) = server.raw("GET", &format!("/api/v2/items/{id}/progress"), Some(token), None).await;
        serde_json::from_str::<Value>(&text).unwrap()["watched"].clone()
    };
    assert_eq!(put(token, 2, at(990_000)).await, 204);
    assert_eq!(watched().await, json!(false));
    assert_eq!(put(token, 3, at(990_000)).await, 204);
    assert_eq!(watched().await, json!(true));

    // A started episode lists the disc in Continue watching, and Play goes on with the next one wherever it is asked.
    let named = id.to_string();
    let first = |v: &Value| v["id"] == named.as_str();
    let (_, _, text) = server.raw("GET", "/api/v2/me/continue-watching", Some(other), None).await;
    let shelf: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    assert!(shelf["items"].as_array().is_some_and(|i| i.iter().any(first)), "{shelf}");
    let device = web_device(&server, other).await;
    let played = start_with(&server, other, id, &device).await;
    assert_eq!(played["route"], "/play/disc/wittydvd/1?ttn=3&t=200", "{played}");

    // A seen mark outlives a disc that is ranked differently.
    let fewer = json!({ "positionMs": 1000, "runtimeMs": 1_000_000, "episodes": [3] });
    assert_eq!(put(token, 3, fewer).await, 204);
    assert_eq!(list(token).await.1["titles"].as_array().map(Vec::len), Some(1));
    assert_eq!(put(token, 2, at(1_000)).await, 204);
    assert_eq!(list(token).await.1["titles"][0]["watched"], json!(true));

    // Ids out of range and huge bodies are refused.
    for item in ["0", "-1", "99999999999999999999", "x"] {
        let (status, ..) = server.raw("GET", &format!("/api/v2/items/{item}/disc-titles"), Some(token), None).await;
        assert!(status.is_client_error(), "{item}: {status}");
    }
    assert_eq!(put(token, -1, at(0)).await, 400);
    let huge = json!({ "positionMs": 0, "runtimeMs": 1000, "episodes": [2], "pad": "x".repeat(100_000) });
    assert_eq!(put(token, 2, huge).await, 413);

    // Thousands of saves of changing lists keep the rows bounded.
    for n in 0..300 {
        let one = json!({ "positionMs": 999_000, "runtimeMs": 1_000_000, "episodes": [n] });
        assert_eq!(put(token, n, one).await, 204);
    }
    let rows: i64 = server
        .db
        .write(|tx| Ok::<_, wms_library::Error>(tx.query_row("SELECT count(*) FROM disc_titles", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert!(rows <= 99 + 1 + 2, "{rows}");

    // A disc hidden from the person is neither read nor written.
    let limits = Limits { library_ids: Some(Default::default()), ..owner.get_limits(&kid.id).await.unwrap() };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    assert_eq!(list(other).await.0, 404);
    assert_eq!(put(other, 2, at(100_000)).await, 404);
}

/// A film in a library of its own folder, so a `.wittyinfo` can be written beside it.
async fn film_in_a_folder(server: &Server, folder: &Path) -> i64 {
    let film = folder.join("test film.mp4");
    make_film(&ffmpeg_path().await, &film, "320x180", "3", &[]);
    let id = seed_film(server, 3000, &[&film]).await;
    let root = folder.to_string_lossy().into_owned();
    server
        .db
        .write(move |tx| {
            tx.execute("DELETE FROM library_folders WHERE library_id = 1", [])?;
            tx.execute("INSERT INTO library_folders (library_id, path, position) VALUES (1, ?1, 0)", [root])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    id
}

async fn put_words(server: &Server, film: i64, token: &str) -> (http::StatusCode, Value) {
    let path = format!("/api/v2/wittyinfo/item/{film}/subtitles/words.de.srt?language=de&forced=true");
    let srt = "1\n00:00:00,500 --> 00:00:02,500\nEin paar Worte\n";
    let (status, _, text) = server.raw("PUT", &path, Some(token), Some(("application/octet-stream", srt))).await;
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

#[tokio::test]
async fn a_subtitle_added_to_the_wittyinfo_is_a_track_and_can_be_changed_and_removed() {
    let Some(server) = Server::start_media().await else { return };
    let owner = server.owner().await;
    adult(&owner, "Grown").await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let film = film_in_a_folder(&server, folder.path()).await;
    let device = web_device(&server, token).await;
    let play = format!("/api/v2/items/{film}/playback");
    let base = format!("/api/v2/wittyinfo/item/{film}/subtitles");

    let (status, added) = put_words(&server, film, token).await;
    assert_eq!(status, 200, "{added}");
    assert!(added.get("keptBecause").is_none() && added["origin"] == "file", "{added}");

    let (status, played) = post(&server, &play, token, &json!({ "device": device })).await;
    assert_eq!(status, 201, "{played}");
    let tracks = played["subtitleTracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 1, "{played}");
    assert_eq!((tracks[0]["language"].as_str(), tracks[0]["forced"].as_bool()), (Some("de"), Some(true)));
    // Unnamed, so the player names it by its language: never by a temporary file's name.
    assert!(tracks[0]["title"].as_str().is_none_or(|t| !t.ends_with(".srt") || t == "words.de.srt"), "{played}");
    assert!(tracks[0]["title"].as_str().is_none_or(|t| !t.starts_with("0.")), "{played}");
    let (status, _, vtt) = server.send("GET", tracks[0]["url"].as_str().unwrap(), &[]).await;
    assert!(status == 200 && vtt.starts_with("WEBVTT") && vtt.contains("Ein paar Worte"), "{vtt}");

    // Only an administrator sees the list or the file, or changes them.
    let grown = server.token("Grown").await;
    for (method, path) in [("GET", base.clone()), ("GET", format!("{base}/words.de.srt"))] {
        let (status, ..) = server.raw(method, &path, Some(grown.expose()), None).await;
        assert_eq!(status, 403, "{method} {path}");
    }
    let (status, ..) = server.raw("DELETE", &format!("{base}/words.de.srt"), Some(grown.expose()), None).await;
    assert_eq!(status, 403);

    let change = json!({ "language": "nl", "kind": "sdh", "label": "Woorden" }).to_string();
    let (status, _, text) =
        server.raw("PATCH", &format!("{base}/words.de.srt"), Some(token), Some(("application/json", &change))).await;
    assert_eq!(status, 200, "{text}");
    let (status, _, text) = server.raw("GET", &base, Some(token), None).await;
    assert_eq!(status, 200, "{text}");
    let listed: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(listed["otherCut"], false);
    let one = &listed["subtitles"][0];
    assert_eq!(
        (one["from"].as_str(), one["language"].as_str(), one["kind"].as_str(), one["label"].as_str()),
        (Some("info"), Some("nl"), Some("sdh"), Some("Woorden")),
        "{listed}"
    );
    let (status, headers, file) = server.raw("GET", &format!("{base}/words.de.srt"), Some(token), None).await;
    assert!(status == 200 && file.contains("Ein paar Worte"), "{file}");
    assert!(headers["content-disposition"].to_str().unwrap().contains("words.de.srt"));

    let (status, ..) = server.raw("DELETE", &format!("{base}/words.de.srt"), Some(token), None).await;
    assert_eq!(status, 200);
    let (status, ..) = server.raw("DELETE", &format!("{base}/words.de.srt"), Some(token), None).await;
    assert_eq!(status, 404);
    let (_, played) = post(&server, &play, token, &json!({ "device": device })).await;
    assert_eq!(played["subtitleTracks"].as_array().unwrap().len(), 0, "{played}");
}

#[tokio::test]
async fn a_subtitle_the_folder_cannot_take_is_kept_by_the_server_and_says_why() {
    let Some(server) = Server::start_media().await else { return };
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let film = film_in_a_folder(&server, folder.path()).await;
    let device = web_device(&server, token).await;
    let beside = folder.path().join("test film.wittyinfo");

    owner.set_library_read_only("1", &ReadOnlyChoice { read_only: true }).await.unwrap();
    let (status, added) = put_words(&server, film, token).await;
    assert_eq!(status, 200, "{added}");
    assert_eq!((added["keptBecause"].as_str(), added["origin"].as_str()), (Some("readOnlyLibrary"), Some("stored")));
    assert!(!beside.exists(), "a read-only library is never written to");
    owner.set_library_read_only("1", &ReadOnlyChoice { read_only: false }).await.unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |m| std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o555);
        // Someone who may write anywhere (root) has no folder they can't write to.
        let barred = std::fs::write(folder.path().join("probe"), "x").is_err();
        if barred {
            let (status, added) = put_words(&server, film, token).await;
            assert_eq!(status, 200, "{added}");
            assert_eq!((added["keptBecause"].as_str(), added["origin"].as_str()), (Some("folder"), Some("stored")));
            let (_, played) =
                post(&server, &format!("/api/v2/items/{film}/playback"), token, &json!({ "device": device })).await;
            assert_eq!(played["subtitleTracks"].as_array().unwrap().len(), 1, "{played}");
            let remove = format!("/api/v2/wittyinfo/item/{film}/subtitles/words.de.srt");
            let (status, _, text) = server.raw("DELETE", &remove, Some(token), None).await;
            assert!(status == 200 && text.contains("\"keptBecause\":\"folder\""), "{text}");
        }
        mode(0o755);
    }
}

#[tokio::test]
async fn a_file_for_several_cuts_plays_with_the_times_of_the_one_there_is() {
    use witty_format::{Package, WITTYINFO};
    let Some(server) = Server::start_media().await else { return };
    let folder = tempfile::tempdir().unwrap();
    let media = folder.path().join("long cut.mkv");
    std::fs::write(&media, b"film").unwrap();
    let film = seed_film(&server, 700_000, &[&media]).await;
    let mut file = Package::new(&WITTYINFO);
    let manifest = json!({
        "cuts": [{"id": "short", "duration": 600},
                 {"id": "long", "duration": 700, "pieces": [{"start": 0, "end": 300, "baseStart": 0},
                                                            {"start": 400, "end": 700, "baseStart": 300}]}],
        "segments": [{"type": "intro", "start": 10, "end": 20}, {"type": "credits", "start": 500, "end": 590}],
        "chapters": [{"title": "One", "start": 0}, {"title": "Two", "start": 350}]
    });
    file.change(|m| m.extend(manifest.as_object().cloned().unwrap_or_default())).unwrap();
    let target = wms_library::InfoTarget::Item(film);
    server.library.info_save(target, file, "1", "2026-12-26T00:00:00Z", false).await.unwrap();
    let plays = server.library.wittyinfo_playback(film).await.unwrap();
    assert_eq!(plays.fit.unwrap().cut.as_deref(), Some("long"));
    let times: Vec<_> = plays.segments[0].markers.iter().map(|m| (m.start_ms, m.end_ms)).collect();
    assert_eq!(times, [(10_000, 20_000), (600_000, 690_000)]);
    assert_eq!(plays.scenes.iter().map(|s| s.start_ms).collect::<Vec<_>>(), [0, 450_000]);
}

#[tokio::test]
async fn a_titles_translations_are_shown_in_the_readers_language_to_whoever_may_see_it() {
    use witty_format::{Package, WITTYINFO};
    let Some(server) = Server::start_media().await else { return };
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let token = token.expose();
    let folder = tempfile::tempdir().unwrap();
    let ffmpeg = wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap().ffmpeg;
    let (song_file, film_file) = make_media(&ffmpeg, folder.path());
    let srt = folder.path().join("test film.en.srt");
    std::fs::write(&srt, "1\n00:00:00,500 --> 00:00:02,000\nA line\n").unwrap();
    let (_, film, _) = seed_media(&server, &song_file, &film_file, &srt).await;
    let device = web_device(&server, token).await;
    let mut file = Package::new(&WITTYINFO);
    let manifest = json!({
        "language": "en",
        "segments": [{"id": "s1", "type": "custom", "start": 0.2, "end": 0.6, "label": "Dream"}],
        "chapters": [{"id": "c1", "title": "The gate", "start": 0}, {"id": "c2", "title": "Rain", "start": 1}],
        "translations": {"de": {
            "details": {"title": "Laternenberg", "tagline": "Ein Licht", "overview": "Ein Berg."},
            "entries": {"s1": {"label": "Traum"}, "c1": {"title": "Das Tor"}}
        }}
    });
    file.change(|m| m.extend(manifest.as_object().cloned().unwrap_or_default())).unwrap();
    assert_eq!(file.doc.report.problems, vec![]);
    server
        .library
        .info_save(wms_library::InfoTarget::Item(film), file, "1", "2026-12-24T10:00:00Z", true)
        .await
        .unwrap();

    let item = format!("/api/v2/items/{film}");
    let play = format!("{item}/playback");
    let bearer = format!("Bearer {token}");
    for (reads, title, dream, gate) in [
        ("de-AT,en;q=0.5", "Laternenberg", "Traum", "Das Tor"),
        ("fr,en;q=0.5,de;q=0.1", "Test Film", "Dream", "The gate"),
    ] {
        let headers = [("authorization", bearer.as_str()), ("accept-language", reads)];
        let (status, _, body) = server.send("GET", &item, &headers).await;
        assert_eq!(status, 200, "{body}");
        let shown: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(shown["title"], title, "{reads}");

        let (status, _, body) =
            server.send_json("POST", &play, &headers, &json!({ "device": device }).to_string()).await;
        assert_eq!(status, 201, "{body}");
        let played: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            (played["segments"][0]["label"].as_str(), played["chapters"][0]["title"].as_str()),
            (Some(dream), Some(gate))
        );
        // What the translation leaves out stays as it is.
        assert_eq!(played["chapters"][1]["title"], "Rain");
    }
    // The title's page, in the language the device says it is in.
    for (locale, there, not) in [("de-DE", "Ein Berg.", "Test Film"), ("en-GB", "Test Film", "Ein Berg.")] {
        let asked = json!({"platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100,
            "locale": locale, "params": {"item": film.to_string()}});
        let (status, page) = post(&server, "/api/v2/screens/detail", token, &asked).await;
        assert_eq!(status, 200, "{page}");
        let page = page.to_string();
        assert!(page.contains(there) && !page.contains(not), "{locale}: {page}");
    }
    // Someone who may not see the title gets none of its words, in any language.
    let kid = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let limits = Limits { library_ids: Some(Vec::new()), ..owner.get_limits(&kid.id).await.unwrap() };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    let other = server.token("Little").await;
    let other = format!("Bearer {}", other.expose());
    let headers = [("authorization", other.as_str()), ("accept-language", "de")];
    let (status, _, body) = server.send("GET", &item, &headers).await;
    assert_eq!(status, 404, "{body}");
    let (status, _, body) = server.send_json("POST", &play, &headers, &json!({ "device": device }).to_string()).await;
    assert!(status == 404 && !body.contains("Traum"), "{status} {body}");
}
