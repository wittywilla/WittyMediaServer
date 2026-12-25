// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Downloading special features: only what the source says is free now, only from the source's own hosts, carried on
//! after a lost connection or a stop, and never written into a read-only library. Everything here is made up, and no
//! test uses the network.

#![allow(clippy::unwrap_used)]

mod support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use support::Server;
use url::Url;
use witty_client_api::types::*;
use wms_metadata::pull::{Chunks, Pull, Pulled};
use wms_metadata::fetch::BoxFuture;
use wms_metadata::{FetchError, FixtureFetch, Response};

const FREE: &str = "https://creativecommons.org/licenses/by/4.0/";

/// What the sources' file hosts answer with.
#[derive(Default)]
struct Host {
    file: Vec<u8>,
    /// Sends a redirect to there instead.
    elsewhere: Option<String>,
    /// The connection is lost after this many bytes, once.
    cut_after: Mutex<Option<usize>>,
    /// The addresses asked, with where each started.
    asked: Mutex<Vec<(String, u64)>>,
}

struct Pieces(Vec<Result<Vec<u8>, FetchError>>);

impl Chunks for Pieces {
    fn next(&mut self) -> BoxFuture<'_, Result<Option<Vec<u8>>, FetchError>> {
        Box::pin(async move { (!self.0.is_empty()).then(|| self.0.remove(0)).transpose() })
    }
}

impl Pull for Host {
    fn pull<'a>(&'a self, url: &'a Url, from: u64, _: Option<&'a str>) -> BoxFuture<'a, Result<Pulled, FetchError>> {
        Box::pin(async move {
            self.asked.lock().unwrap().push((url.to_string(), from));
            if let Some(to) = &self.elsewhere {
                let headers = vec![("location".into(), to.clone())];
                return Ok(Pulled { status: 302, headers, body: Box::new(Pieces(Vec::new())) });
            }
            let at = usize::try_from(from).unwrap();
            let rest = self.file[at..].to_vec();
            let mut headers = vec![
                ("content-type".into(), "video/mp4".into()),
                ("content-length".into(), rest.len().to_string()),
                ("etag".into(), "\"one\"".into()),
            ];
            if from > 0 {
                let total = self.file.len();
                headers.push(("content-range".into(), format!("bytes {from}-{}/{total}", total - 1)));
            }
            let pieces = match self.cut_after.lock().unwrap().take() {
                Some(cut) => vec![Ok(rest[..cut].to_vec()), Err(FetchError::Network("gone".into()))],
                None => vec![Ok(rest)],
            };
            Ok(Pulled { status: if from > 0 { 206 } else { 200 }, headers, body: Box::new(Pieces(pieces)) })
        })
    }
}

/// The Archive as it describes one made-up title, under the license `license` holds now.
fn archive(license: Arc<Mutex<Option<&'static str>>>, size: usize) -> Arc<FixtureFetch> {
    Arc::new(FixtureFetch::new().reply(None, "archive.org/metadata/harbor", move |_| {
        let mut about = json!({ "title": "Harbor Lights trailer", "creator": "A. Maker" });
        if let Some(license) = *license.lock().unwrap() {
            about["licenseurl"] = json!(license);
        }
        let files = json!([{ "name": "clip.mp4", "source": "original", "size": size.to_string() }]);
        Ok(Response::ok(json!({ "metadata": about, "files": files }).to_string()))
    }))
}

struct World {
    server: Server,
    token: String,
    movie: i64,
    folder: tempfile::TempDir,
}

/// A server with one movie in a library that may only be read, and the Archive turned on.
async fn world(fetch: Arc<FixtureFetch>, host: Arc<Host>, tools: Option<wms_media::Tools>) -> World {
    let server = Server::start_downloading(fetch, host, tools).await;
    let owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("keep.txt"), "as it was").unwrap();
    let input = LibraryInput {
        name: "Movies".into(),
        kind: LibraryKind::Movies,
        folders: vec![folder.path().to_string_lossy().into_owned()],
    };
    let library = owner.create_library(&input).await.unwrap().id;
    for _ in 0..200 {
        let scan = owner.get_scan(&library).await.unwrap();
        if !scan.scanning && scan.result.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let library: i64 = library.parse().unwrap();
    let file = folder.path().join("Harbor Lights.mkv").to_string_lossy().into_owned();
    let movie = server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, year, added_at, updated_at)
                 VALUES (?1, 'movie', 'harbor', 'Harbor Lights', 'harbor lights', 1999, 0, 0)",
                [library],
            )?;
            let movie = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1, 0)",
                (movie, file),
            )?;
            tx.execute("INSERT OR IGNORE INTO library_options (library_id) VALUES (?1)", [library])?;
            tx.execute(
                "UPDATE library_options SET options = json_set(options, '$.readOnly', json('true')) WHERE library_id = ?1",
                [library],
            )?;
            Ok::<_, wms_library::Error>(movie)
        })
        .await
        .unwrap();
    let token = server.token("owner").await.expose().to_owned();
    let on = r#"{"values":{"specialsArchive":true}}"#;
    let (status, _, text) =
        server.raw("PATCH", "/api/v2/settings", Some(&token), Some(("application/json", on))).await;
    assert!(status.is_success(), "{text}");
    World { server, token, movie, folder }
}

const WANTED: &str = r#"{"source":"internet-archive","ref":"harbor","file":"clip.mp4"}"#;

impl World {
    async fn ask(&self, method: &str, path: &str, body: Option<&str>) -> (u16, Value) {
        let body = body.map(|b| ("application/json", b));
        let (status, _, text) = self.server.raw(method, path, Some(&self.token), body).await;
        (status.as_u16(), serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    async fn want(&self, body: &str) -> (u16, Value) {
        self.ask("POST", &format!("/api/v2/items/{}/specials/downloads", self.movie), Some(body)).await
    }

    async fn queue(&self) -> Vec<Value> {
        self.ask("GET", "/api/v2/specials/downloads", None).await.1["downloads"].as_array().unwrap().clone()
    }

    fn data(&self) -> PathBuf {
        self.server.data_folder().join("special-features")
    }

    fn library_untouched(&self) {
        let names: Vec<_> =
            std::fs::read_dir(self.folder.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["keep.txt"]);
    }
}

fn files_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(folder) else { return Vec::new() };
    read.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect()
}

#[tokio::test]
async fn what_isnt_stated_free_is_never_queued_whatever_the_client_says() {
    for license in [None, Some("https://example.test/licenses/by/4.0/")] {
        let license = Arc::new(Mutex::new(license));
        let host = Arc::new(Host::default());
        let w = world(archive(license, 7), host.clone(), None).await;
        let (status, said) = w.want(WANTED).await;
        assert_eq!((status, said["code"].as_str()), (403, Some("not_free")), "{said}");
        let claims = r#"{"source":"internet-archive","ref":"harbor","file":"clip.mp4","downloadable":true,
            "url":"https://archive.org/x.mp4","license":"cc-by"}"#;
        assert_eq!(w.want(claims).await.0, 400);
        let other = r#"{"source":"internet-archive","ref":"harbor","file":"../secret.mp4"}"#;
        assert_eq!(w.want(other).await.0, 409);
        assert!(w.queue().await.is_empty());
        assert!(!w.server.app.download_specials_step().await);
        assert!(host.asked.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn the_license_is_read_again_when_its_turn_comes() {
    let license = Arc::new(Mutex::new(Some(FREE)));
    let host = Arc::new(Host::default());
    let w = world(archive(license.clone(), 7), host.clone(), None).await;
    let (status, said) = w.want(WANTED).await;
    assert_eq!(status, 201, "{said}");
    assert_eq!(w.want(WANTED).await.0, 409, "not twice");
    *license.lock().unwrap() = None;
    assert!(w.server.app.download_specials_step().await);
    let queue = w.queue().await;
    assert_eq!(queue[0]["state"], "failed", "{queue:?}");
    assert!(host.asked.lock().unwrap().is_empty(), "nothing is asked of its file");
}

#[tokio::test]
async fn a_redirect_out_of_the_sources_hosts_is_not_followed() {
    for to in ["https://example.test/clip.mp4", "http://archive.org/clip.mp4", "https://192.168.0.1/clip.mp4"] {
        let license = Arc::new(Mutex::new(Some(FREE)));
        let host = Arc::new(Host { elsewhere: Some(to.into()), ..Host::default() });
        let w = world(archive(license, 7), host.clone(), None).await;
        assert_eq!(w.want(WANTED).await.0, 201);
        assert!(w.server.app.download_specials_step().await);
        let queue = w.queue().await;
        assert_eq!(queue[0]["state"], "failed", "{queue:?}");
        let asked = host.asked.lock().unwrap().clone();
        assert_eq!(asked, [("https://archive.org/download/harbor/clip.mp4".to_owned(), 0)], "{to}");
        w.library_untouched();
    }
}

#[tokio::test]
async fn a_download_carries_on_after_a_lost_connection_and_a_stop_and_keeps_its_credit() {
    let Ok(tools) = wms_media::Tools::locate(wms_media::Locate::from_env()).await else { return };
    let made = tempfile::tempdir().unwrap();
    let clip = made.path().join("made.mp4");
    let ran = std::process::Command::new(&tools.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc=duration=2:size=160x90:rate=10", "-pix_fmt", "yuv420p"])
        .arg(&clip)
        .status()
        .unwrap();
    assert!(ran.success());
    let file = std::fs::read(&clip).unwrap();
    let half = file.len() / 2;
    let license = Arc::new(Mutex::new(Some(FREE)));
    let host = Arc::new(Host { file: file.clone(), cut_after: Mutex::new(Some(half)), ..Host::default() });
    let w = world(archive(license, file.len()), host.clone(), Some(tools)).await;
    let (status, said) = w.want(WANTED).await;
    assert_eq!(status, 201, "{said}");
    let one = format!("/api/v2/specials/downloads/{}", said["id"].as_str().unwrap());

    assert!(w.server.app.download_specials_step().await);
    let queue = w.queue().await;
    assert_eq!((queue[0]["state"].as_str(), queue[0]["gotBytes"].as_u64()), (Some("failed"), Some(half as u64)));
    let part = files_in(&w.data().join(".downloads"));
    assert_eq!(std::fs::metadata(&part[0]).unwrap().len(), half as u64);

    // Paused, it waits; and as if the server stopped in the middle, it is taken up again when the server starts.
    assert_eq!(w.ask("PUT", &one, Some(r#"{"action":"retry"}"#)).await.0, 204);
    assert_eq!(w.ask("PUT", &one, Some(r#"{"action":"pause"}"#)).await.0, 204);
    assert!(!w.server.app.download_specials_step().await);
    w.server
        .db
        .write(|tx| {
            tx.execute("UPDATE special_downloads SET state = 'running'", [])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let worker = tokio::spawn(w.server.app.clone().download_specials());
    let mut state = String::new();
    for _ in 0..500 {
        state = w.queue().await[0]["state"].as_str().unwrap().to_owned();
        if state == "done" || state == "failed" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    worker.abort();
    assert_eq!(state, "done", "{:?}", w.queue().await);
    let from: Vec<u64> = host.asked.lock().unwrap().iter().map(|a| a.1).collect();
    assert_eq!(from, [0, half as u64]);

    let kept = files_in(&w.data());
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(std::fs::read(&kept[0]).unwrap(), file);
    let name = kept[0].file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("trailer-") && name.ends_with(".mp4"), "the server names it: {name}");
    assert!(files_in(&w.data().join(".downloads")).is_empty());
    w.library_untouched();

    let (_, listed) = w.ask("GET", &format!("/api/v2/items/{}/specials", w.movie), None).await;
    let special = &listed["specials"][0];
    assert_eq!(
        (special["how"].as_str(), special["license"].as_str(), special["credit"].as_str()),
        (Some("download"), Some("cc-by"), Some("A. Maker")),
        "{listed}"
    );
    assert_eq!(special["pageUrl"], "https://archive.org/details/harbor");

    // Taking it off deletes the copy the server made.
    let id = special["id"].as_str().unwrap();
    assert_eq!(w.ask("DELETE", &format!("/api/v2/specials/{id}"), None).await.0, 204);
    assert!(files_in(&w.data()).is_empty());
}

#[tokio::test]
async fn what_isnt_a_video_is_thrown_away_and_cancel_leaves_nothing() {
    let Ok(tools) = wms_media::Tools::locate(wms_media::Locate::from_env()).await else { return };
    let license = Arc::new(Mutex::new(Some(FREE)));
    let host = Arc::new(Host { file: b"not a video at all".to_vec(), ..Host::default() });
    let w = world(archive(license, 18), host, Some(tools)).await;
    let (_, said) = w.want(WANTED).await;
    assert!(w.server.app.download_specials_step().await);
    let queue = w.queue().await;
    assert_eq!(queue[0]["state"], "failed", "{queue:?}");
    assert!(files_in(&w.data()).is_empty() && files_in(&w.data().join(".downloads")).is_empty());
    let one = format!("/api/v2/specials/downloads/{}", said["id"].as_str().unwrap());
    assert_eq!(w.ask("DELETE", &one, None).await.0, 204);
    assert!(w.queue().await.is_empty());
    w.library_untouched();
}
