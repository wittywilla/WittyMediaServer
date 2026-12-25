// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Getting special features for new titles by itself: off unless turned on, only sure and free finds, each title once.
//! Everything here is made up, and no test uses the network.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use support::Server;
use url::Url;
use witty_client_api::types::*;
use wms_metadata::fetch::BoxFuture;
use wms_metadata::pull::{Pull, Pulled};
use wms_metadata::{FetchError, FixtureFetch, Response};

/// Nothing is downloaded in these tests.
struct NoHost;

impl Pull for NoHost {
    fn pull<'a>(&'a self, _: &'a Url, _: u64, _: Option<&'a str>) -> BoxFuture<'a, Result<Pulled, FetchError>> {
        Box::pin(async { Err(FetchError::Refused) })
    }
}

/// The Archive with four made-up finds of "Harbor Lights": two sure and free, one sure with no license, and one free
/// that only may be its. Every search is written down.
fn archive(searches: Arc<Mutex<Vec<String>>>) -> Arc<FixtureFetch> {
    let item = |title: &str, free: bool| {
        let mut about = json!({ "title": title });
        if free {
            about["licenseurl"] = json!("https://creativecommons.org/publicdomain/zero/1.0/");
        }
        json!({ "metadata": about, "files": [{ "name": "clip.mp4", "source": "original", "size": "7" }] }).to_string()
    };
    let finds = [
        ("trailer", "Harbor Lights 1999 trailer", true),
        ("interview", "Harbor Lights 1999 interview", true),
        ("unstated", "Harbor Lights 1999 deleted scene", false),
        ("maybe", "Harbor Lights 1999 puppet trailer", true),
    ];
    let docs: Vec<Value> = finds.iter().map(|f| json!({ "identifier": f.0, "title": f.1 })).collect();
    let answer = json!({ "response": { "docs": docs } }).to_string();
    let mut fetch = FixtureFetch::new().reply(None, "advancedsearch.php", move |request| {
        searches.lock().unwrap().push(request.url.clone());
        Ok(Response::ok(answer.clone()))
    });
    for (id, title, free) in finds {
        let body = item(title, free);
        fetch = fetch.reply(None, &format!("archive.org/metadata/{id}"), move |_| Ok(Response::ok(body.clone())));
    }
    Arc::new(fetch)
}

struct World {
    server: Server,
    token: String,
    library: i64,
    searches: Arc<Mutex<Vec<String>>>,
    _folder: tempfile::TempDir,
}

async fn world() -> World {
    let searches = Arc::new(Mutex::new(Vec::new()));
    let server = Server::start_downloading(archive(searches.clone()), Arc::new(NoHost), None).await;
    let owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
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
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let library = library.parse().unwrap();
    let token = server.token("owner").await.expose().to_owned();
    World { server, token, library, searches, _folder: folder }
}

impl World {
    async fn ask(&self, method: &str, path: &str, body: Option<&str>) -> (u16, Value) {
        let body = body.map(|b| ("application/json", b));
        let (status, _, text) = self.server.raw(method, path, Some(&self.token), body).await;
        (status.as_u16(), serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    async fn source(&self, on: bool) {
        let body = json!({ "values": { "specialsArchive": on } }).to_string();
        assert_eq!(self.ask("PATCH", "/api/v2/settings", Some(&body)).await.0, 200);
    }

    async fn choose(&self, on: bool) {
        let path = format!("/api/v2/libraries/{}/auto-specials", self.library);
        assert_eq!(self.ask("PUT", &path, Some(&json!({ "on": on }).to_string())).await.0, 204);
    }

    async fn chosen(&self) -> bool {
        let path = format!("/api/v2/libraries/{}/switches", self.library);
        self.ask("GET", &path, None).await.1["autoSpecials"].as_bool().unwrap()
    }

    async fn movie(&self, key: &'static str, year: Option<i64>) -> i64 {
        let library = self.library;
        self.server
            .db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, year, added_at, updated_at)
                     VALUES (?1, 'movie', ?2, 'Harbor Lights', 'harbor lights', ?3, 0, 0)",
                    (library, key, year),
                )?;
                Ok::<_, wms_library::Error>(tx.last_insert_rowid())
            })
            .await
            .unwrap()
    }

    async fn queue(&self) -> Vec<Value> {
        self.ask("GET", "/api/v2/specials/downloads", None).await.1["downloads"].as_array().unwrap().clone()
    }

    async fn run(&self) -> usize {
        self.server.app.find_new_specials_step().await
    }

    fn searched(&self) -> usize {
        self.searches.lock().unwrap().len()
    }
}

#[tokio::test]
async fn it_is_off_at_first_and_needs_a_source() {
    let w = world().await;
    assert!(!w.chosen().await);
    w.source(true).await;
    w.movie("one", Some(1999)).await;
    assert_eq!((w.run().await, w.searched()), (0, 0), "off");

    w.source(false).await;
    w.choose(true).await;
    assert!(w.chosen().await);
    w.movie("two", Some(1999)).await;
    assert_eq!((w.run().await, w.searched()), (0, 0), "no source is on");
    assert!(w.queue().await.is_empty());
}

#[tokio::test]
async fn only_new_titles_are_searched_once_and_only_sure_free_finds_are_queued() {
    let w = world().await;
    w.source(true).await;
    w.movie("old", Some(1999)).await;
    w.choose(true).await;
    let new = w.movie("new", Some(1999)).await;
    w.movie("undated", None).await;

    assert_eq!(w.run().await, 1);
    assert_eq!(w.searched(), 1);
    let queue = w.queue().await;
    let mut refs: Vec<&str> = queue.iter().map(|d| d["ref"].as_str().unwrap()).collect();
    refs.sort_unstable();
    assert_eq!(refs, ["interview", "trailer"], "{queue:?}");
    assert!(queue.iter().all(|d| d["onId"].as_str() == Some(new.to_string().as_str())), "{queue:?}");

    // Taken out of the queue, it still isn't searched again.
    for d in &queue {
        let one = format!("/api/v2/specials/downloads/{}", d["id"].as_str().unwrap());
        assert_eq!(w.ask("DELETE", &one, None).await.0, 204);
    }
    assert_eq!((w.run().await, w.searched()), (0, 1));
}

#[tokio::test]
async fn a_title_with_special_features_is_left_alone() {
    let w = world().await;
    w.source(true).await;
    w.choose(true).await;
    let movie = w.movie("has", Some(1999)).await;
    let library = w.library;
    w.server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, added_at, updated_at)
                 VALUES (?1, ?2, 'extra', 'has-extra', 'Trailer', 'trailer', 0, 0)",
                (library, movie),
            )?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    assert_eq!((w.run().await, w.searched()), (0, 0));
}

#[tokio::test]
async fn a_run_is_small_and_turning_it_off_removes_what_waits() {
    let w = world().await;
    w.source(true).await;
    w.choose(true).await;
    for key in ["a", "b", "c", "d", "e", "f", "g"] {
        w.movie(key, Some(1999)).await;
    }
    // A person's own download stays whatever is chosen.
    let own = w.movie("own", Some(1999)).await;
    let wanted = r#"{"source":"internet-archive","ref":"trailer","file":"clip.mp4"}"#;
    let path = format!("/api/v2/items/{own}/specials/downloads");
    assert_eq!(w.ask("POST", &path, Some(wanted)).await.0, 201);

    assert_eq!(w.run().await, 5, "five titles in a run");
    assert_eq!(w.queue().await.len(), 11, "ten of its own at most, beside the person's");
    assert_eq!((w.run().await, w.searched()), (0, 5), "full: nothing more is searched");

    w.choose(false).await;
    assert!(!w.chosen().await);
    let queue = w.queue().await;
    assert_eq!(queue.len(), 1, "{queue:?}");
    assert_eq!(queue[0]["onId"].as_str(), Some(own.to_string().as_str()));
    assert_eq!((w.run().await, w.searched()), (0, 5));
}
