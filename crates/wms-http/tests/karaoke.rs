// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Karaoke over HTTP: a scanned music folder, real FFmpeg, and a small program standing in for a separator.

#![allow(clippy::unwrap_used)]
#![cfg(unix)]

mod support;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use bytes::Bytes;
use http::StatusCode;
use serde_json::{Value, json};
use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::*;

fn ffmpeg(args: &[&str], out: &Path) {
    let status = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(args)
        .arg(out)
        .status()
        .unwrap();
    assert!(status.success(), "ffmpeg couldn't make {out:?}");
}

/// A stereo tone of `seconds`: one note in the middle and another on the left.
fn song(path: &Path, seconds: u32) {
    let graph = format!(
        "sine=frequency=440:sample_rate=44100:duration={seconds}[m];sine=frequency=660:sample_rate=44100:duration={seconds}[s];\
         [m]asplit[m1][m2];[m1][s]amix=inputs=2:normalize=0[l];[l][m2]join=inputs=2:channel_layout=stereo[out]"
    );
    ffmpeg(&["-filter_complex", &graph, "-map", "[out]"], path);
}

struct NoDownloads;

impl wms_karaoke::download::Downloader for NoDownloads {
    fn download<'a>(
        &'a self,
        _url: &'a str,
        _to: &'a Path,
        _max: u64,
        _progress: &'a wms_karaoke::download::OnBytes<'a>,
    ) -> std::pin::Pin<Box<dyn Future<Output = wms_karaoke::Result<()>> + Send + 'a>> {
        Box::pin(async { Err(wms_karaoke::Error::Install("no downloads in this test".into())) })
    }
}

struct Rig {
    server: Server,
    token: String,
    music: tempfile::TempDir,
    /// The scanned songs' numbers: `Lantern` has stems beside it, `Reef` has none.
    lantern: String,
    reef: String,
}

impl Rig {
    async fn call(&self, method: &str, path: &str, token: &str, body: Option<Value>) -> (StatusCode, Value) {
        let kind = [("content-type", "application/json")];
        let (headers, bytes): (&[(&str, &str)], Bytes) = match body {
            Some(body) => (&kind, body.to_string().into()),
            None => (&[], Bytes::new()),
        };
        let (status, _, answer) =
            self.server.bytes(method, &format!("/api/v2{path}"), Some(token), headers, bytes).await;
        (status, serde_json::from_slice(&answer).unwrap_or(Value::Null))
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call("GET", path, &self.token, None).await
    }

    async fn upload(&self, item: &str, stem: &str, body: Vec<u8>) -> (StatusCode, Value) {
        let path = format!("/api/v2/items/{item}/stems/{stem}");
        let kind = [("content-type", "application/octet-stream")];
        let (status, _, answer) = self.server.bytes("PUT", &path, Some(&self.token), &kind, body.into()).await;
        (status, serde_json::from_slice(&answer).unwrap_or(Value::Null))
    }

    /// Asks until the song has something to play, or gives up.
    async fn ready(&self, item: &str, quality: &str) -> Value {
        for _ in 0..600 {
            let (status, state) = self.get(&format!("/items/{item}/karaoke")).await;
            assert_eq!(status, StatusCode::OK, "{state}");
            if state["state"] == "ready" && state["quality"] == quality {
                return state;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("never {quality}");
    }
}

/// A server with karaoke and a scanned music folder. `command` gives the separator, in the test's own folder.
async fn rig(command: impl FnOnce(&Path) -> Option<String>) -> Rig {
    let server = Server::start_scanning().await;
    let music = tempfile::tempdir().unwrap();
    let album = music.path().join("Paper Band").join("Harbour");
    std::fs::create_dir_all(&album).unwrap();
    song(&album.join("01 Lantern.flac"), 4);
    song(&album.join("01 Lantern.vocals.flac"), 4);
    song(&album.join("01 Lantern.instrumental.flac"), 4);
    song(&album.join("02 Reef.flac"), 6);
    let data: PathBuf = server.data.clone();
    server.app.enable_karaoke(wms_http::KaraokeSetup {
        data_dir: data.clone(),
        extras_dir: data.join("media-extras"),
        work_dir: data.join("karaoke-work"),
        command: command(music.path()),
        tools: Some(wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap()),
        machine: wms_config::MachineClass::Roomy,
        memory_mb: 16_000,
        busy: Arc::new(|| false),
        search: wms_karaoke::Search::in_dirs(Vec::new()),
        downloader: Arc::new(NoDownloads),
    });
    let token = server.token("owner").await.expose().to_owned();
    let owner = server.sign_in("owner").await;
    let folders = vec![music.path().to_str().unwrap().to_owned()];
    let library =
        owner.create_library(&LibraryInput { name: "Music".into(), kind: LibraryKind::Music, folders }).await.unwrap();
    let mut rig = Rig { server, token, music, lantern: String::new(), reef: String::new() };
    // The stems beside a song are not songs of their own.
    let id = library.id.clone();
    let mut tracks = Vec::new();
    for _ in 0..600 {
        let done = !owner.get_scan(&id).await.unwrap().scanning;
        tracks = rig
            .server
            .db
            .read(|c| {
                let mut q = c.prepare("SELECT id, title FROM items WHERE kind = 'track' ORDER BY title")?;
                let rows = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
                Ok::<_, wms_db::Error>(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap();
        if done && tracks.len() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let [(lantern, first), (reef, second)] = tracks.as_slice() else { panic!("not exactly two songs: {tracks:?}") };
    assert!(first.ends_with("Lantern") && second.ends_with("Reef"), "{tracks:?}");
    (rig.lantern, rig.reef) = (lantern.to_string(), reef.to_string());
    rig
}

/// A separator that gives vocals and the rest, both made from the input.
fn fake_separator(dir: &Path) -> Option<String> {
    let script = dir.join("separator.sh");
    let body = "mkdir -p \"$2/model/song\"\n\
        ffmpeg -v error -nostdin -y -i \"$1\" \"$2/model/song/vocals.flac\" || exit 1\n\
        ffmpeg -v error -nostdin -y -i \"$1\" \"$2/model/song/no_vocals.flac\" || exit 1\n";
    std::fs::write(&script, body).unwrap();
    Some(format!("/bin/sh '{}' {{input}} {{output}}", script.display()))
}

fn names(list: &Value) -> Vec<&str> {
    list.as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn owners_stems_the_quick_version_uploads_and_ranges() {
    // Real sound is made and read here.
    if wms_media::Tools::locate(wms_media::Locate::from_env()).await.is_err() {
        eprintln!("skipped: no FFmpeg here");
        return;
    }
    let rig = rig(|_| None).await;
    let (lantern, reef) = (rig.lantern.clone(), rig.reef.clone());

    let state = rig.ready(&lantern, "stems").await;
    assert_eq!((state["mix"].as_str(), names(&state["stems"])), (Some("parts"), vec!["vocals", "instrumental"]));
    let (_, list) = rig.get(&format!("/items/{lantern}/stems")).await;
    assert_eq!(names(&list["stems"]), ["vocals", "instrumental"]);
    assert_eq!(list["stems"][0]["source"], "beside");
    assert_eq!(list["names"].as_array().unwrap().len(), 5);

    let (status, state) = rig.get(&format!("/items/{reef}/karaoke")).await;
    assert_eq!(
        (status, state["state"].as_str(), state["reason"].as_str()),
        (StatusCode::OK, Some("unavailable"), Some("not-made"))
    );
    let (status, _) = rig.call("POST", &format!("/items/{reef}/karaoke"), &rig.token, Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK);
    let state = rig.ready(&reef, "approximate").await;
    assert_eq!((state["mix"].as_str(), names(&state["stems"])), (Some("blend"), vec!["full", "instrumental"]));

    // Whole, and a piece.
    let path = format!("/api/v2/items/{reef}/stems/instrumental");
    let (status, headers, whole) = rig.server.fetch_bytes("GET", &path, &rig.token).await;
    assert_eq!((status, headers["content-type"].to_str().unwrap()), (StatusCode::OK, "audio/mp4"));
    let auth = format!("Bearer {}", rig.token);
    let asked = [("authorization", auth.as_str()), ("range", "bytes=10-19")];
    let (status, headers, piece) = rig.server.send_bytes("GET", &path, &asked).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(headers["content-range"].to_str().unwrap(), format!("bytes 10-19/{}", whole.len()));
    assert_eq!(piece.as_ref(), &whole[10..20]);
    assert_eq!(rig.get(&format!("/items/{reef}/stems/full")).await.0, StatusCode::OK);
    assert_eq!(rig.get(&format!("/items/{reef}/stems/drums")).await.0, StatusCode::NOT_FOUND);

    // Uploads: audio by its first bytes, a known name, and only an upload can be removed.
    let sound = std::fs::read(rig.music.path().join("Paper Band/Harbour/02 Reef.flac")).unwrap();
    let (status, stem) = rig.upload(&reef, "bass", sound.clone()).await;
    assert_eq!((status, stem["source"].as_str()), (StatusCode::OK, Some("upload")), "{stem}");
    assert_eq!(
        rig.upload(&reef, "drums", b"just words, no sound".to_vec()).await.0,
        StatusCode::UNSUPPORTED_MEDIA_TYPE
    );
    assert_eq!(rig.upload(&reef, "kazoo", sound).await.0, StatusCode::BAD_REQUEST);
    let remove = |item: &str, stem: &str| format!("/items/{item}/stems/{stem}");
    assert_eq!(rig.call("DELETE", &remove(&reef, "bass"), &rig.token, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(rig.call("DELETE", &remove(&reef, "bass"), &rig.token, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(rig.call("DELETE", &remove(&lantern, "vocals"), &rig.token, None).await.0, StatusCode::NOT_FOUND);

    let (status, said) = rig.get("/karaoke/status").await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!((said["songs"].as_i64(), said["approximate"].as_bool()), (Some(1), Some(true)));
    assert!(said["usedBytes"].as_i64().unwrap() > 0);
    assert_eq!(said["separator"]["available"], false);
}

#[tokio::test]
async fn who_may_what_and_the_settings() {
    // Real sound is made and read here.
    if wms_media::Tools::locate(wms_media::Locate::from_env()).await.is_err() {
        eprintln!("skipped: no FFmpeg here");
        return;
    }
    let rig = rig(|_| None).await;
    let reef = rig.reef.clone();
    let owner = rig.server.sign_in("owner").await;
    owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let kid = rig.server.token("Little").await.expose().to_owned();

    // Signed out is nobody; a kid makes and hears, but neither uploads, removes nor installs.
    let (status, _, _) =
        rig.server.bytes("GET", &format!("/api/v2/items/{reef}/karaoke"), None, &[], Bytes::new()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    for (method, path) in [
        ("DELETE", format!("/items/{reef}/stems/bass")),
        ("GET", "/karaoke/status".to_owned()),
        ("GET", "/karaoke/separator".to_owned()),
        ("DELETE", "/karaoke/separator".to_owned()),
    ] {
        assert_eq!(rig.call(method, &path, &kid, None).await.0, StatusCode::FORBIDDEN, "{method} {path}");
    }
    assert_eq!(rig.call("GET", "/items/999999/karaoke", &kid, None).await.0, StatusCode::NOT_FOUND);

    let change = |values: Value| rig.call("PATCH", "/settings", &rig.token, Some(json!({ "values": values })));
    for bad in [
        json!({ "karaokeAuto": "sometimes" }),
        json!({ "karaokeCacheMB": 99 }),
        json!({ "karaokeCacheMB": 1000001 }),
        json!({ "karaokeLibrary": "always" }),
        json!({ "karaokeDevice": "abacus" }),
    ] {
        assert_eq!(change(bad.clone()).await.0, StatusCode::BAD_REQUEST, "{bad}");
    }
    let (status, settings) = change(json!({ "karaokeAuto": "admin", "karaokeCacheMB": 100 })).await;
    assert_eq!(status, StatusCode::OK, "{settings}");
    assert_eq!(
        (
            &settings["values"]["karaokeAuto"],
            &settings["values"]["karaokeCacheMB"],
            &settings["values"]["karaokeLibrary"],
            &settings["values"]["karaokeDevice"]
        ),
        (&json!("admin"), &json!(100), &json!("off"), &json!("auto"))
    );
    let prepare = format!("/items/{reef}/karaoke");
    let (_, state) = rig.call("POST", &prepare, &kid, Some(json!({}))).await;
    assert_eq!(state["reason"], "admin-only", "{state}");
    change(json!({ "karaokeAuto": "never" })).await;
    let (_, state) = rig.call("POST", &prepare, &rig.token, Some(json!({}))).await;
    assert_eq!(state["reason"], "off", "{state}");

    // An install that can't fetch anything ends with why, in the state and among the tasks.
    let (status, state) = rig.call("POST", "/karaoke/separator/install", &rig.token, Some(json!({}))).await;
    if status == StatusCode::ACCEPTED {
        let mut failed = String::new();
        for _ in 0..600 {
            let (_, state) = rig.get("/karaoke/separator").await;
            if state["install"]["running"] == false {
                failed = state["install"]["failed"].as_str().unwrap_or_default().to_owned();
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(failed.contains("no downloads in this test"), "{failed}");
        assert_eq!(rig.call("DELETE", "/karaoke/separator", &rig.token, None).await.0, StatusCode::OK);
    } else {
        assert_eq!(status, StatusCode::CONFLICT, "{state}");
    }
}

#[tokio::test]
async fn a_separator_makes_real_stems_also_for_the_whole_library() {
    // Real sound is made and read here.
    if wms_media::Tools::locate(wms_media::Locate::from_env()).await.is_err() {
        eprintln!("skipped: no FFmpeg here");
        return;
    }
    let rig = rig(fake_separator).await;
    let reef = rig.reef.clone();
    let idle = json!({ "values": { "karaokeLibrary": "idle" } });
    let (_, settings) = rig.call("PATCH", "/settings", &rig.token, Some(idle)).await;
    assert_eq!(settings["values"]["karaokeLibrary"], "idle", "{settings}");
    rig.server.app.karaoke_library_step().await.unwrap();
    let state = rig.ready(&reef, "stems").await;
    assert_eq!(names(&state["stems"]), ["vocals", "instrumental"]);
    let (_, list) = rig.get(&format!("/items/{reef}/stems")).await;
    assert_eq!(list["stems"][0]["source"], "separated", "{list}");
    let (_, said) = rig.get("/karaoke/status?look=true").await;
    assert_eq!(said["separator"]["source"], "config", "{said}");
}

/// Scans the library and gives the number `Reef` has now.
async fn scanned_reef(rig: &Rig, library: &str) -> String {
    let owner = rig.server.sign_in("owner").await;
    for _ in 0..600 {
        let done = !owner.get_scan(library).await.unwrap().scanning;
        let found = rig
            .server
            .db
            .read(|c| {
                let mut q = c.prepare("SELECT id FROM items WHERE kind = 'track' AND title LIKE '%Reef'")?;
                let rows = q.query_map([], |r| r.get::<_, i64>(0))?;
                Ok::<_, wms_db::Error>(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap();
        if let (true, [id]) = (done, found.as_slice()) {
            return id.to_string();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the scan never finished");
}

/// An unplugged drive and a deleted library cost no upload: added again, the song has its stem back.
/// Forgetting the one title removes it.
#[tokio::test]
async fn uploads_outlive_their_library_and_go_with_a_forgotten_title() {
    // Real sound is made and read here.
    if wms_media::Tools::locate(wms_media::Locate::from_env()).await.is_err() {
        eprintln!("skipped: no FFmpeg here");
        return;
    }
    let rig = rig(|_| None).await;
    let album = rig.music.path().join("Paper Band");
    let reef_file = album.join("Harbour/02 Reef.flac");
    let sound = std::fs::read(&reef_file).unwrap();
    assert_eq!(rig.upload(&rig.reef, "bass", sound).await.0, StatusCode::OK);
    let extras = rig.server.data.join("media-extras");
    let uploads = || {
        std::fs::read_dir(&extras)
            .map_or(0, |d| d.filter(|e| e.as_ref().unwrap().path().join("stems/bass.flac").is_file()).count())
    };

    let away = rig.music.path().with_extension("away");
    std::fs::rename(&album, &away).unwrap();
    let owner = rig.server.sign_in("owner").await;
    let library = owner.list_libraries().await.unwrap().libraries.remove(0).id;
    owner.start_scan(&library, &ScanRequest::default()).await.unwrap();
    for _ in 0..600 {
        if !owner.get_scan(&library).await.unwrap().scanning {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    rig.server.app.karaoke_sweep().await;
    assert_eq!(uploads(), 1, "the file is missing, the song is not deleted");
    std::fs::rename(&away, &album).unwrap();

    owner.delete_library(&library).await.unwrap();
    assert_eq!(uploads(), 1, "a library is often deleted only to be scanned again");
    let folders = vec![rig.music.path().to_str().unwrap().to_owned()];
    let again =
        owner.create_library(&LibraryInput { name: "Music".into(), kind: LibraryKind::Music, folders }).await.unwrap();
    let reef = scanned_reef(&rig, &again.id).await;
    let (status, list) = rig.get(&format!("/items/{reef}/stems")).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(names(&list["stems"]), ["bass"], "{list}");

    std::fs::remove_file(&reef_file).unwrap();
    owner.start_scan(&again.id, &ScanRequest::default()).await.unwrap();
    for _ in 0..600 {
        if !owner.get_scan(&again.id).await.unwrap().scanning {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let forget = json!({ "action": "forget", "target": "item", "id": reef });
    let (status, answer) = rig.call("POST", "/health/library/fix", &rig.token, Some(forget)).await;
    assert!(status.is_success(), "{status} {answer}");
    assert_eq!(uploads(), 0);
}

/// A MIDI song has no singing to take out; it says so, and a stem someone uploads for it plays with the song's sound.
#[tokio::test]
async fn a_midi_song_says_why_it_has_no_karaoke() {
    // Real sound is made and read here.
    if wms_media::Tools::locate(wms_media::Locate::from_env()).await.is_err() {
        eprintln!("skipped: no FFmpeg here");
        return;
    }
    let rig = rig(|_| None).await;
    rig.server.app.enable_midi(rig.server.data.join("midi-cache"));
    // One note, a second long.
    let midi = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk\0\0\0\x0d\0\x90\x3c\x64\x81\x40\x80\x3c\0\0\xff\x2f\0";
    let file = rig.music.path().join("Paper Band/Harbour/03 Shoal.mid");
    std::fs::write(&file, midi).unwrap();
    let owner = rig.server.sign_in("owner").await;
    let library = owner.list_libraries().await.unwrap().libraries.remove(0).id;
    owner.start_scan(&library, &ScanRequest::default()).await.unwrap();
    let mut song = String::new();
    for _ in 0..600 {
        let done = !owner.get_scan(&library).await.unwrap().scanning;
        let found = rig
            .server
            .db
            .read(|c| {
                let mut q = c.prepare("SELECT id FROM items WHERE kind = 'track' AND title LIKE '%Shoal'")?;
                let rows = q.query_map([], |r| r.get::<_, i64>(0))?;
                Ok::<_, wms_db::Error>(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap();
        if let (true, [id]) = (done, found.as_slice()) {
            song = id.to_string();
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let (status, state) = rig.get(&format!("/items/{song}/karaoke")).await;
    assert_eq!(status, StatusCode::OK, "{state}");
    assert_eq!((state["state"].as_str(), state["reason"].as_str()), (Some("unavailable"), Some("no-voice")), "{state}");
    let (status, state) = rig.call("POST", &format!("/items/{song}/karaoke"), &rig.token, Some(json!({}))).await;
    assert_eq!((status, state["reason"].as_str()), (StatusCode::OK, Some("no-voice")), "{state}");

    let sound = std::fs::read(rig.music.path().join("Paper Band/Harbour/02 Reef.flac")).unwrap();
    assert_eq!(rig.upload(&song, "instrumental", sound).await.0, StatusCode::OK);
    let (_, state) = rig.get(&format!("/items/{song}/karaoke")).await;
    assert_eq!((state["state"].as_str(), state["mix"].as_str()), (Some("ready"), Some("blend")), "{state}");
    assert_eq!(state["stems"][0]["mime"], "audio/wav", "{state}");
    let path = format!("/api/v2/items/{song}/stems/full");
    let (status, headers, wav) = rig.server.bytes("GET", &path, Some(&rig.token), &[], Bytes::new()).await;
    assert_eq!((status, headers["content-type"].to_str().unwrap()), (StatusCode::OK, "audio/wav"));
    assert_eq!(&wav[..4], b"RIFF");
}

/// The whole-library work gives a song added again its uploads before it decides the song needs separating.
#[tokio::test]
async fn the_library_work_does_not_separate_a_song_whose_uploads_are_waiting() {
    // Real sound is made and read here.
    if wms_media::Tools::locate(wms_media::Locate::from_env()).await.is_err() {
        eprintln!("skipped: no FFmpeg here");
        return;
    }
    let rig = rig(fake_separator).await;
    let sound = std::fs::read(rig.music.path().join("Paper Band/Harbour/02 Reef.flac")).unwrap();
    for stem in ["vocals", "instrumental"] {
        assert_eq!(rig.upload(&rig.reef, stem, sound.clone()).await.0, StatusCode::OK);
    }
    let owner = rig.server.sign_in("owner").await;
    let library = owner.list_libraries().await.unwrap().libraries.remove(0).id;
    owner.delete_library(&library).await.unwrap();
    let folders = vec![rig.music.path().to_str().unwrap().to_owned()];
    let again =
        owner.create_library(&LibraryInput { name: "Music".into(), kind: LibraryKind::Music, folders }).await.unwrap();
    let reef = scanned_reef(&rig, &again.id).await;

    let idle = json!({ "values": { "karaokeLibrary": "idle" } });
    let (_, settings) = rig.call("PATCH", "/settings", &rig.token, Some(idle)).await;
    assert_eq!(settings["values"]["karaokeLibrary"], "idle", "{settings}");
    // The other song has stems beside it, so there is nothing to make.
    rig.server.app.karaoke_library_step().await.unwrap();
    let (_, list) = rig.get(&format!("/items/{reef}/stems")).await;
    assert_eq!(names(&list["stems"]), ["vocals", "instrumental"], "{list}");
    let made = std::fs::read_dir(rig.server.data.join("media-extras"))
        .unwrap()
        .filter(|e| e.as_ref().unwrap().path().join("separated").exists())
        .count();
    let (_, status) = rig.get("/karaoke/status").await;
    assert_eq!((made, status["songs"].as_u64()), (0, Some(0)), "{status}");
}
