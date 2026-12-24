// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What someone who may not see where things were recorded is sent of videos and songs, on every way out, with files
//! FFmpeg makes here and reads again. Nothing is ever played.

#![allow(clippy::unwrap_used)]

#[path = "../../wms-modules/tests/support/package.rs"]
mod package;
mod support;

use std::{collections::BTreeMap, path::Path, process::Command, sync::Arc, time::Duration};

use serde_json::{Value, json};
use support::{IntoSecret, PASSWORD, Server, people::People};
use witty_client_api::types::{LimitFeature, Limits, NewAccount, Role};
use wms_modules::{Answer, Found, Library, Place};

/// Not a test: the module's process. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    if std::env::var(witty_api::wire::env::PROCESS).is_ok() {
        let _ = witty::Module::new().run().await;
    }
}

struct Shelf(BTreeMap<String, Found>);

impl Library for Shelf {
    fn item<'a>(&'a self, id: &'a str, _: Option<&'a witty_api::module::Person>) -> Answer<'a, Option<Found>> {
        Box::pin(async move { Ok(self.0.get(id).cloned()) })
    }
}

const HERE: &str = "+52.1000+005.1000/";

fn run(program: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new(program).args(args).output().unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

/// What ffprobe reads of some bytes: its streams and every tag, as one lowercase text.
fn probed(ffprobe: &Path, bytes: &[u8]) -> (Vec<String>, String) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sent");
    std::fs::write(&file, bytes).unwrap();
    let said = run(ffprobe, &["-v", "error", "-of", "json", "-show_format", "-show_streams", file.to_str().unwrap()]);
    let said: Value = serde_json::from_slice(&said).unwrap();
    let streams = said["streams"].as_array().unwrap();
    let kinds = streams.iter().map(|s| s["codec_type"].as_str().unwrap().to_owned()).collect();
    (kinds, said.to_string().to_lowercase())
}

fn placed(bytes: &[u8]) -> bool {
    bytes.windows(4).any(|w| w == b"52.1")
}

/// A JPEG whose camera notes hold a GPS list.
fn photo() -> Vec<u8> {
    let mut plain = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(40, 24).write_to(&mut plain, image::ImageFormat::Jpeg).unwrap();
    let plain = plain.into_inner();
    let mut notes = b"II*\0\x08\0\0\0\x01\0".to_vec();
    notes.extend_from_slice(&[0x25, 0x88, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0, 1, 0]);
    notes.extend_from_slice(&[1, 0, 2, 0, 2, 0, 0, 0, b'N', 0, 0, 0, 0, 0, 0, 0]);
    let length = u16::try_from(notes.len() + 8).unwrap().to_be_bytes();
    [&plain[..2], &[0xFF, 0xE1], &length, b"Exif\0\0", &notes, &plain[2..]].concat()
}

fn has_gps(bytes: &[u8]) -> bool {
    bytes.windows(2).any(|w| w == [0x25, 0x88])
}

/// Turns a timed-text track into a track of GPS samples, as a camera writes one.
fn as_gps_track(path: &Path) {
    let mut bytes = std::fs::read(path).unwrap();
    for (from, to) in [(&b"sbtl"[..], &b"meta"[..]), (b"tx3g", b"gpmd")] {
        let at = bytes.windows(4).position(|w| w == from).expect("a text track");
        bytes[at..at + 4].copy_from_slice(to);
    }
    std::fs::write(path, bytes).unwrap();
}

async fn item(server: &Server, kind: &'static str, path: &Path, clip: Option<&Path>) -> i64 {
    let path = path.to_string_lossy().into_owned();
    let clip = clip.map(|c| c.to_string_lossy().into_owned());
    server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, runtime_ms, added_at, updated_at,
                                    extra)
                 VALUES (1, ?1, ?2, ?2, ?2, 0, 3000, 0, 0, ?3)",
                wms_db::rusqlite::params![kind, path, if clip.is_some() { r#"{"pair":"motion","parts":["picture","clip"]}"# } else { "{}" }],
            )?;
            let id = tx.last_insert_rowid();
            for (part, file) in std::iter::once(&path).chain(clip.as_ref()).enumerate() {
                let size = std::fs::metadata(file).map_or(0, |m| m.len() as i64);
                tx.execute(
                    "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, ?2, ?3, ?4, 0)",
                    wms_db::rusqlite::params![id, part as i64, file, size],
                )?;
            }
            Ok::<_, wms_db::Error>(id)
        })
        .await
        .unwrap()
}

struct Person<'s> {
    server: &'s Server,
    auth: String,
}

impl Person<'_> {
    async fn send(&self, method: &str, path: &str, body: Value) -> (u16, Vec<u8>) {
        let mut headers = vec![("authorization", self.auth.as_str())];
        let body = if body.is_null() { Vec::new() } else { body.to_string().into_bytes() };
        if !body.is_empty() {
            headers.push(("content-type", "application/json"));
        }
        let path = if path.starts_with("/api/") { path.to_owned() } else { format!("/api/v2{path}") };
        let (status, _, said) = self.server.bytes(method, &path, None, &headers, body.into()).await;
        (status.as_u16(), said.to_vec())
    }

    async fn get(&self, path: &str) -> Vec<u8> {
        let (status, body) = self.send("GET", path, Value::Null).await;
        assert_eq!(status, 200, "{path}: {}", String::from_utf8_lossy(&body));
        body
    }

    async fn json(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, body) = self.send(method, path, body).await;
        assert!(status < 300, "{path}: {status} {}", String::from_utf8_lossy(&body));
        serde_json::from_slice(&body).unwrap()
    }

    async fn play(&self, id: i64) -> Value {
        let profiles = self.json("GET", "/playback/profiles", Value::Null).await;
        let web = profiles["profiles"].as_array().unwrap().iter().find(|p| p["id"] == "web").unwrap()["device"].clone();
        self.json("POST", &format!("/items/{id}/playback"), json!({ "device": web })).await
    }

    /// The converted or remuxed stream of a playback, its pieces put together.
    async fn pieces(&self, played: &Value) -> Vec<u8> {
        let base = played["url"].as_str().unwrap().strip_suffix("master.m3u8").expect("a stream").to_owned();
        let list = String::from_utf8(self.get(&format!("{base}playlist.m3u8")).await).unwrap();
        let mut all = self.get(&format!("{base}segments/init.mp4")).await;
        for line in list.lines().filter(|l| l.ends_with(".m4s") && !l.starts_with('#')) {
            all.extend(self.get(&format!("{base}{line}")).await);
        }
        all
    }

    async fn copy(&self, id: i64) -> Vec<u8> {
        let sizes = self.json("GET", &format!("/offline/items/{id}"), Value::Null).await;
        let sizes = sizes["sizes"].as_array().unwrap();
        let size = sizes.iter().find(|s| s["quality"] != "original").expect("a smaller size")["quality"].clone();
        for _ in 0..600 {
            let made = self.json("POST", &format!("/offline/items/{id}"), json!({ "quality": size })).await;
            if made["state"] == "ready" {
                return self.get(made["url"].as_str().unwrap()).await;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the copy isn't made");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn no_way_out_of_the_server_tells_where_a_video_or_song_was_recorded() {
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let command = [&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec();
    let Some(server) = Server::start_media_modules(command).await else { return };
    let tools = wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap();
    let (ffmpeg, ffprobe) = (tools.ffmpeg.clone(), tools.ffprobe.clone());
    let owner = server.owner().await;
    let robin =
        NewAccount { name: "Robin".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    let robin = owner.create_account(&robin).await.unwrap();
    let limits = Limits { off: Some(vec![LimitFeature::SeePlaces]), ..Limits::default() };
    owner.set_limits(&robin.id, &limits).await.unwrap();
    let auth = async |name: &str| format!("Bearer {}", server.token(name).await.expose());
    let sam = Person { server: &server, auth: auth("owner").await };
    let token = server.token("Robin").await.expose().to_owned();
    let kim = Person { server: &server, auth: format!("Bearer {token}") };

    // The files, all with a place somewhere but the one plain recording.
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let text = |name: &str| at(name).to_str().unwrap().to_owned();
    std::fs::write(at("plain.srt"), "1\n00:00:00,500 --> 00:00:02,000\nA line of words\n").unwrap();
    std::fs::write(at("drone.srt"), "1\n00:00:00,500 --> 00:00:02,000\n[latitude: 52.1] [longitude: 5.1]\n").unwrap();
    std::fs::write(at("gps.srt"), "1\n00:00:00,500 --> 00:00:02,000\nGPS(5.1,52.1,0)\n").unwrap();
    std::fs::write(at("cover.jpg"), photo()).unwrap();
    let picture = ["-f", "lavfi", "-i", "testsrc=size=1280x720:rate=25:duration=3"];
    let sound = ["-f", "lavfi", "-i", "sine=duration=3"];
    let video = ["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"];
    let make = |extra: &[&str], coded: &[&str], name: &str| {
        let out = text(name);
        let args = [&["-v", "error", "-nostdin", "-y"][..], &picture, &sound, extra, coded, &[out.as_str()]].concat();
        run(&ffmpeg, &args);
        at(name)
    };
    let location = format!("location={HERE}");
    let apple = format!("com.apple.quicktime.location.ISO6709={HERE}");
    let tag = format!("LOCATION={HERE}");
    let walk = make(&[], &[&video[..], &["-metadata", &location]].concat(), "walk.mp4");
    let quick = [&video[..], &["-movflags", "use_metadata_tags", "-metadata", &apple, "-metadata", &location]].concat();
    let quick = make(&[], &quick, "walk.mov");
    let mkv = make(&[], &[&video[..], &["-metadata", &tag]].concat(), "walk.mkv");
    let ts = make(&[], &video, "plain.ts");
    let gps = text("gps.srt");
    let words = [&video[..], &["-c:s", "mov_text", "-metadata", &location]].concat();
    let plain = text("plain.srt");
    let ride = make(&["-i", &plain], &words, "ride.mp4");
    as_gps_track(&ride);
    let drone = make(&["-i", &gps], &[&video[..], &["-c:s", "mov_text"]].concat(), "drone.mp4");
    let drone_mkv = make(&["-i", &gps], &[&video[..], &["-c:s", "srt"]].concat(), "drone.mkv");
    let song = text("ride.m4a");
    let args = ["-v", "error", "-nostdin", "-y"];
    let timed = [&args[..], &sound, &["-i", &plain, "-c:a", "aac", "-c:s", "mov_text", "-metadata", &location]];
    run(&ffmpeg, &[&timed.concat()[..], &[song.as_str()]].concat());
    as_gps_track(Path::new(&song));
    let (tune, cover) = (text("tune.mp3"), text("cover.jpg"));
    let covered = ["-i", &cover, "-map", "0:a", "-map", "1:v", "-c:v", "copy", "-id3v2_version", "3", &tune];
    run(&ffmpeg, &[&args[..], &sound, &covered].concat());
    for file in [&walk, &quick, &mkv, &ride] {
        assert!(probed(&ffprobe, &std::fs::read(file).unwrap()).1.contains("52.1"), "{file:?} has a place to lose");
    }
    assert!(has_gps(&std::fs::read(&tune).unwrap()), "the cover has notes to lose");

    let inside = folder.path().to_string_lossy().into_owned();
    server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'P', 'photos', 0)", [])?;
            tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [inside])?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let walk_id = item(&server, "video", &walk, None).await;
    let quick_id = item(&server, "video", &quick, None).await;
    let mkv_id = item(&server, "video", &mkv, None).await;
    let ts_id = item(&server, "video", &ts, None).await;
    let ride_id = item(&server, "video", &ride, None).await;
    let drone_id = item(&server, "video", &drone, None).await;
    let drone_mkv_id = item(&server, "video", &drone_mkv, None).await;
    let song_id = item(&server, "track", Path::new(&song), None).await;
    let tune_id = item(&server, "track", Path::new(&tune), None).await;
    std::fs::copy(&quick, at("live.mov")).unwrap();
    std::fs::copy(at("cover.jpg"), at("live.jpg")).unwrap();
    let live_id = item(&server, "photo", &at("live.jpg"), Some(&at("live.mov"))).await;

    // The files as they are: blanked at the same length, and read by ffprobe as having no place.
    for id in [walk_id, quick_id, mkv_id] {
        for path in [
            format!("/items/{id}/file"),
            format!("/items/{id}/original"),
            format!("/offline/items/{id}/copies/original"),
        ] {
            let (theirs, sent) = (sam.get(&path).await, kim.get(&path).await);
            // An MP4 keeps the numbers as numbers: it is read, not searched.
            assert!(probed(&ffprobe, &theirs).1.contains("52.1"), "{path}");
            assert_eq!(sent.len(), theirs.len(), "{path}");
            let (kinds, said) = probed(&ffprobe, &sent);
            assert!(!placed(&sent) && !said.contains("52.1") && kinds == ["video", "audio"], "{path}: {said}");
        }
    }
    // A plain recording in a transport stream has nothing to hold back.
    for path in [format!("/items/{ts_id}/file"), format!("/items/{ts_id}/original")] {
        assert_eq!(kim.get(&path).await, std::fs::read(&ts).unwrap(), "{path}");
    }

    // A clip of a live photo.
    let photo_item = kim.json("GET", &format!("/items/{live_id}"), Value::Null).await;
    let clip = kim.get(photo_item["motion"].as_str().unwrap()).await;
    assert!(!placed(&clip) && !probed(&ffprobe, &clip).1.contains("52.1"));
    // A song with a picture whose notes say where.
    assert!(!has_gps(&kim.get(&format!("/items/{tune_id}/stream")).await));

    // A file that keeps places as it plays is not handed over, and plays as a remux without the track.
    for part in [
        format!("/items/{ride_id}/file"),
        format!("/items/{ride_id}/original"),
        format!("/offline/items/{ride_id}/copies/original"),
    ] {
        assert_eq!(kim.send("GET", &part, Value::Null).await.0, 403, "{part}");
    }
    let played = kim.play(ride_id).await;
    assert_eq!(played["method"], "remux", "{played}");
    let sent = kim.pieces(&played).await;
    let (kinds, said) = probed(&ffprobe, &sent);
    assert!(!placed(&sent) && !said.contains("52.1") && kinds == ["video", "audio"], "{said}");
    // A song with such a track plays from a copy of its sound alone, made without converting.
    let played = kim.play(song_id).await;
    let sent = kim.get(played["url"].as_str().unwrap()).await;
    let (kinds, said) = probed(&ffprobe, &sent);
    assert!(!placed(&sent) && !said.contains("52.1") && kinds == ["audio"], "{said}");

    // A drone's text: neither offered nor carried.
    for id in [drone_id, drone_mkv_id] {
        let theirs = sam.play(id).await;
        assert_eq!(theirs["subtitleTracks"].as_array().unwrap().len(), 1, "{theirs}");
        let played = kim.play(id).await;
        assert_eq!(played["subtitleTracks"], json!([]), "{played}");
        let sent = kim.pieces(&played).await;
        assert_eq!(probed(&ffprobe, &sent).0, ["video", "audio"]);
    }
    // Text files beside a video are told apart the same way.
    std::fs::copy(at("drone.srt"), at("walk.en.srt")).unwrap();
    std::fs::copy(at("plain.srt"), at("walk.nl.srt")).unwrap();
    let beside = [text("walk.en.srt"), text("walk.nl.srt")];
    server
        .db
        .write(move |tx| {
            for (path, language) in beside.iter().zip(["en", "nl"]) {
                tx.execute(
                    "INSERT INTO side_files (item_id, role, path, facts) VALUES (?1, 'subtitle', ?2, ?3)",
                    wms_db::rusqlite::params![walk_id, path, json!({ "language": language }).to_string()],
                )?;
            }
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    assert_eq!(sam.play(walk_id).await["subtitleTracks"].as_array().unwrap().len(), 2);
    let theirs = kim.play(walk_id).await;
    let tracks = theirs["subtitleTracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 1, "{theirs}");
    assert_eq!(tracks[0]["language"], "nl");

    // Copies for a device.
    for id in [walk_id, ride_id, drone_id] {
        let copy = kim.copy(id).await;
        let (kinds, said) = probed(&ffprobe, &copy);
        assert!(!placed(&copy) && !said.contains("52.1") && kinds == ["video", "audio"], "{id}: {kinds:?}");
    }

    // A module reading a title's bytes for them.
    let asks = [("media.read", false)];
    let manifest = package::manifest("reads", &asks, json!({}));
    let file = package::package(&server.data, &manifest, &[]);
    let by = wms_modules::Actor::default();
    server.modules.install_trusted(&file, &by).await.unwrap();
    server.modules.set("reads", true, vec!["media.read".into()], &by).await.unwrap();
    server.modules.set_server(Arc::new(People(server.core.clone()))).unwrap();
    let found = |id: &str, file: &Path| {
        let size = std::fs::metadata(file).unwrap().len() as i64;
        let listed = witty_api::host::ItemFile {
            folder: None,
            index: 0,
            name: "f".into(),
            path: "f".into(),
            size,
            mime: None,
            modified: None,
        };
        let item = witty_api::host::Item {
            id: id.into(),
            library: "1".into(),
            kind: "movie".into(),
            files: vec![listed],
            ..Default::default()
        };
        let places = vec![Place { path: file.to_owned(), offset: 0 }];
        (id.to_owned(), Found { item, own_kind: "movie".into(), places, ..Found::default() })
    };
    let shelf = BTreeMap::from([found("9", &walk), found("10", &ride)]);
    server.modules.set_library(Arc::new(Shelf(shelf))).unwrap();
    let viewer = server.core.viewer(&token).await.unwrap().unwrap();
    let person = wms_http::module_person(&viewer.account, &viewer.limits);
    let host = server.modules.host_client_in("reads", person, viewer.session).unwrap();
    let answer = host.read_item_file("9", 0, &Default::default(), Default::default()).await.unwrap();
    let sent = axum::body::to_bytes(answer.into_body(), 32 << 20).await.unwrap();
    assert_eq!(sent.len() as u64, std::fs::metadata(&walk).unwrap().len());
    assert!(!placed(&sent) && !probed(&ffprobe, &sent).1.contains("52.1"));
    let refused = host.read_item_file("10", 0, &Default::default(), Default::default()).await.unwrap_err();
    assert_eq!(refused.status, 403);
}
