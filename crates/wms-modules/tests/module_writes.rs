// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The Host API's calls that write: files in a module's library, tasks, reports of its own version, and what it is
//! refused. The module is this test program, started again.

#![allow(clippy::unwrap_used)]

use axum::body::{Body, Bytes};
use rusqlite::params;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[path = "support/run.rs"]
mod run;
#[path = "support/package.rs"]
mod support;

use run::{House, code, count, open};
use support::{manifest, package};
use witty::Module;
use witty_api::host::{
    HostClient, ItemPatch, ItemWatched, Library, LibraryEntry, LibraryNew, PutLibraryFileParams, RatingValue, TaskNew,
    TaskPatch, TaskPatchState, VersionReport,
};
use wms_modules::{Answer, Catalogue, FacetCounts, ItemsAsked, LibraryPlace, Modules, Person};

/// Not a test: the module.
#[tokio::test]
async fn child() {
    if std::env::var(witty_api::wire::env::PROCESS).is_ok() {
        let _ = Module::new().run().await;
    }
}

/// A catalogue that only keeps libraries and their folders, and is told what items to answer with.
struct Folders {
    data: PathBuf,
    all: Mutex<Vec<(i64, Option<String>)>>,
    read_only: Mutex<bool>,
    /// What the library answers with, whatever is asked.
    told: Mutex<Vec<witty_api::host::Item>>,
    /// The ratings files were given.
    rated: Mutex<Vec<(PathBuf, Option<RatingValue>)>>,
}

fn unused<T: Send + 'static>() -> Answer<'static, T> {
    Box::pin(async { Err(witty_api::Problem::mismatch("the test doesn't do this")) })
}

impl Catalogue for Folders {
    fn items(&self, _: ItemsAsked) -> Answer<'_, Vec<witty_api::host::Item>> {
        let told = self.told.lock().unwrap().clone();
        Box::pin(async move { Ok(told) })
    }
    fn facets(&self, _: ItemsAsked, _: Vec<String>) -> Answer<'_, FacetCounts> {
        unused()
    }
    fn reactions(&self, _: i64, _: Vec<String>) -> Answer<'_, Vec<i64>> {
        unused()
    }
    fn set_reaction(&self, _: i64, _: String, _: i64) -> Answer<'_, ()> {
        unused()
    }
    fn watched(&self, _: Vec<String>, _: Vec<i64>) -> Answer<'_, Vec<Vec<ItemWatched>>> {
        unused()
    }
    fn set_watched(&self, _: i64, _: String, _: Option<f64>, _: Option<bool>) -> Answer<'_, ()> {
        unused()
    }
    fn change_item(&self, _: String, _: ItemPatch) -> Answer<'_, ()> {
        unused()
    }
    fn set_play_route(&self, _: String, _: Option<String>, _: String, _: bool) -> Answer<'_, bool> {
        unused()
    }
    fn delete_item(&self, _: String) -> Answer<'_, ()> {
        unused()
    }
    fn picture(&self, _: String, _: String) -> Answer<'_, Option<PathBuf>> {
        unused()
    }
    fn set_picture(&self, _: String, _: String, _: Option<(&'static str, Bytes)>) -> Answer<'_, bool> {
        unused()
    }
    fn create_library(&self, name: String, kind: String, folder: Option<String>) -> Answer<'_, Library> {
        Box::pin(async move {
            let c = rusqlite::Connection::open(self.data.join(wms_db::FILE)).unwrap();
            let sql = "INSERT INTO libraries (name, kind, created_at) VALUES (?1, ?2, 0)";
            c.execute(sql, params![name, kind]).unwrap();
            let id = c.last_insert_rowid();
            self.all.lock().unwrap().push((id, folder));
            Ok(Library { id: id.to_string(), name, kind, ..Default::default() })
        })
    }
    fn empty_library(&self, _: String, _: String, _: Option<String>, _: Vec<i64>) -> Answer<'_, Option<Library>> {
        Box::pin(async { Ok(None) })
    }
    fn place(&self, library: i64) -> Answer<'_, Option<LibraryPlace>> {
        let found = self.all.lock().unwrap().iter().find(|(id, _)| *id == library).map(|(_, folder)| LibraryPlace {
            folders: folder.clone().into_iter().collect(),
            read_only: *self.read_only.lock().unwrap(),
        });
        Box::pin(async move { Ok(found) })
    }
    fn item_at(&self, _: PathBuf) -> Answer<'_, Option<String>> {
        Box::pin(async { Ok(None) })
    }
    fn rate_file(&self, file: PathBuf, rating: Option<RatingValue>) -> Answer<'_, ()> {
        assert!(!file.exists(), "a file is rated before it is there");
        self.rated.lock().unwrap().push((file, rating));
        Box::pin(async { Ok(()) })
    }
    fn take_out_at(&self, _: PathBuf) -> Answer<'_, ()> {
        Box::pin(async { Ok(()) })
    }
    fn location(&self, _: String) -> Answer<'_, Option<PathBuf>> {
        unused()
    }
    fn beside_put(&self, _: String, _: Vec<String>, _: String, _: String, _: Vec<u8>) -> Answer<'_, ()> {
        unused()
    }
    fn beside_get(&self, _: String, _: Vec<String>, _: String, _: String) -> Answer<'_, Vec<u8>> {
        unused()
    }
    fn beside_delete(&self, _: String, _: Vec<String>, _: String, _: String) -> Answer<'_, ()> {
        unused()
    }
    fn rename_library(&self, _: String, _: String) -> Answer<'_, Library> {
        unused()
    }
    fn delete_library(&self, _: String) -> Answer<'_, ()> {
        unused()
    }
    fn put_items(&self, _: String, _: String, _: Vec<LibraryEntry>) -> Answer<'_, Vec<String>> {
        unused()
    }
}

/// Installs a module and turns it on, agreeing to all it asks for.
async fn on(m: &Modules, dir: &Path, manifest: &Value) -> HostClient {
    m.install_trusted(&package(dir, manifest, &[]), &wms_modules::Actor::default()).await.unwrap();
    let id = manifest["id"].as_str().unwrap();
    let asks = manifest["permissions"].as_array().unwrap();
    let all = asks.iter().map(|p| p["capability"].as_str().unwrap().to_owned()).collect();
    m.set(id, true, all, &wms_modules::Actor::default()).await.unwrap();
    m.host_client(id, None).unwrap()
}

async fn put(h: &HostClient, library: &str, path: &str, data: &'static str) -> Result<(), witty_api::Problem> {
    h.put_library_file(library, path, &Default::default(), data.len() as u64, Body::from(data)).await.map(drop)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_writes_into_its_own_library_and_deletes_only_what_it_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let shelves = Arc::new(Folders {
        data: dir.path().join("data"),
        all: Mutex::default(),
        read_only: Mutex::default(),
        told: Mutex::default(),
        rated: Mutex::default(),
    });
    m.set_catalogue(shelves.clone()).unwrap();
    let asks = [("library.write", false), ("library.files.write", false)];
    let small = json!({"libraryFiles": {"maxBytes": 8}});
    let h = on(&m, dir.path(), &manifest("pod", &asks, small)).await;
    let other = on(&m, dir.path(), &manifest("ear", &asks, json!({}))).await;
    let new = |folder| LibraryNew { name: "Shows".into(), kind: "podcasts".into(), folder };

    let made = h.create_library(&new(Some(true))).await.unwrap();
    assert!(made.paths.is_empty(), "a module is shown no folder");
    let root = PathBuf::from(shelves.all.lock().unwrap()[0].1.clone().unwrap());
    assert!(root.is_dir());
    put(&h, &made.id, "show/one.mp3", "one").await.unwrap();
    // Its rating is known before it is there. Half of one is none, and says so.
    let says = |system: &str, rating: &str| PutLibraryFileParams {
        rating_system: Some(system.into()),
        rating: Some(rating.into()),
    };
    let rated = async |q: PutLibraryFileParams| h.put_library_file(&made.id, "r.mp3", &q, 1, Body::from("r")).await;
    for bad in [
        PutLibraryFileParams { rating: Some("TV-MA".into()), ..Default::default() },
        PutLibraryFileParams { rating_system: Some("us-tv".into()), ..Default::default() },
        says(" ", "TV-MA"),
        says("us-tv", &"x".repeat(33)),
    ] {
        assert_eq!(rated(bad).await.map(drop).unwrap_err().status, 400);
        assert!(!root.join("r.mp3").exists());
    }
    rated(says("us-tv", " TV-MA ")).await.unwrap();
    let last = shelves.rated.lock().unwrap().last().cloned().unwrap();
    assert_eq!(last, (root.join("r.mp3"), Some(RatingValue { system: "us-tv".into(), value: "TV-MA".into() })));
    assert_eq!(std::fs::read(root.join("show/one.mp3")).unwrap(), b"one");

    assert_eq!(code(put(&h, &made.id, "show/one.mp3", "two").await), "WM4043", "never replaced");
    assert_eq!(code(put(&h, &made.id, "../out.mp3", "x").await), "WM4010");
    assert_eq!(code(put(&h, &made.id, "big.mp3", "123456789").await), "WM4046");
    assert_eq!(code(put(&h, "9999", "a.mp3", "x").await), "WM4001");
    assert_eq!(code(put(&other, &made.id, "a.mp3", "x").await), "WM4048", "another module's library");
    assert_eq!(code(other.delete_library_file(&made.id, "show/one.mp3").await), "WM4048");
    let bare = h.create_library(&new(None)).await.unwrap();
    assert_eq!(code(put(&h, &bare.id, "a.mp3", "x").await), "WM4044", "no folder");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path(), root.join("away")).unwrap();
        assert_eq!(code(put(&h, &made.id, "away/a.mp3", "x").await), "WM4010");
    }

    *shelves.read_only.lock().unwrap() = true;
    assert_eq!(code(put(&h, &made.id, "b.mp3", "x").await), "WM4044");
    assert_eq!(code(h.delete_library_file(&made.id, "show/one.mp3").await), "WM4044");
    *shelves.read_only.lock().unwrap() = false;

    std::fs::write(root.join("theirs.mp3"), b"theirs").unwrap();
    assert_eq!(code(h.delete_library_file(&made.id, "theirs.mp3").await), "WM4001");
    assert!(root.join("theirs.mp3").exists());
    h.delete_library_file(&made.id, "show/one.mp3").await.unwrap();
    assert!(!root.join("show/one.mp3").exists());
    assert_eq!(code(h.delete_library_file(&made.id, "show/one.mp3").await), "WM4001");
    let noted = "SELECT count(*) FROM module_audit WHERE module = 'pod' AND what IN ('file-written', 'file-deleted')";
    assert_eq!(count(dir.path(), noted), 3);

    let plain = on(&m, dir.path(), &manifest("tv", &[], json!({}))).await;
    assert_eq!(code(put(&plain, &made.id, "a.mp3", "x").await), "WM2003", "without the capability");
}

#[tokio::test(flavor = "multi_thread")]
async fn no_module_is_named_when_who_asks_cannot_be_looked_up() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let shelves = Arc::new(Folders {
        data: dir.path().join("data"),
        all: Mutex::default(),
        read_only: Mutex::default(),
        told: Mutex::default(),
        rated: Mutex::default(),
    });
    m.set_catalogue(shelves.clone()).unwrap();
    let _ = m.set_server(Arc::new(House::default()));
    on(&m, dir.path(), &manifest("asks", &[("library.read", false)], json!({}))).await;
    *shelves.told.lock().unwrap() = vec![witty_api::host::Item {
        id: "5".into(),
        library: "1".into(),
        kind: "video".into(),
        module: Some("asks".into()),
        module_kind: Some("clip".into()),
        title: "Kite".into(),
        play_route: Some("/play/clips/asks/5".into()),
        fields: [("asks.shape".to_owned(), json!("round"))].into(),
        ..Default::default()
    }];
    let named = async |id: &str| {
        let who = Person { id: id.into(), name: "someone".into(), ..Default::default() };
        let mut page = m.host_client("asks", Some(who)).unwrap().list_items(&Default::default()).await.unwrap();
        let i = page.items.remove(0);
        (i.module.is_some(), i.module_kind.is_some(), i.play_route.is_some(), i.fields.len())
    };
    assert_eq!(named("1").await, (true, true, true, 1));
    // The house knows nobody of this number: what they are kept from can't be worked out.
    assert_eq!(named("99").await, (false, false, false, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_is_the_modules_own_and_three_reports_of_failure_are_counted() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let house = Arc::new(House::default());
    m.set_server(house.clone()).unwrap();
    let h = on(&m, dir.path(), &manifest("pod", &[("tasks", false)], json!({}))).await;
    let other = on(&m, dir.path(), &manifest("ear", &[("tasks", false)], json!({}))).await;
    let new = |title: &str| TaskNew { title: title.into(), ..Default::default() };

    assert_eq!(code(h.create_task(&new("")).await), "WM3002");
    let task = h.create_task(&new("Saving")).await.unwrap().id;
    assert_eq!(house.shown.lock().unwrap().len(), 1);
    let half = TaskPatch { progress: Some(0.5), ..Default::default() };
    assert_eq!(code(other.patch_task(&task, &half).await), "WM4001", "another module's");
    let too_far = TaskPatch { progress: Some(2.0), ..Default::default() };
    assert_eq!(code(h.patch_task(&task, &too_far).await), "WM3002");
    h.patch_task(&task, &half).await.unwrap();
    let done = TaskPatch { state: Some(TaskPatchState::Done), ..Default::default() };
    h.patch_task(&task, &done).await.unwrap();
    assert!(house.shown.lock().unwrap().is_empty());
    assert_eq!(code(h.patch_task(&task, &half).await), "WM4001", "it ended");
    for i in 0..wms_modules::MOST_TASKS {
        h.create_task(&new(&format!("Job {i}"))).await.unwrap();
    }
    assert_eq!(code(h.create_task(&new("One more")).await), "WM4033");

    let fails = VersionReport { works: false, reason: Some("It can't open its data.".into()) };
    let silent = VersionReport { works: false, reason: None };
    assert_eq!(code(h.report_version(&silent).await), "WM3002");
    h.report_version(&fails).await.unwrap();
    h.report_version(&fails).await.unwrap();
    let kept = "SELECT count(*) FROM module_reports WHERE module = 'pod'";
    assert_eq!(count(dir.path(), kept), 2);
    h.report_version(&VersionReport { works: true, reason: None }).await.unwrap();
    assert_eq!(count(dir.path(), kept), 0, "what worked clears what failed before it");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_entry_names_only_a_file_the_module_wrote_there() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let shelves = Arc::new(Folders {
        data: dir.path().join("data"),
        all: Mutex::default(),
        read_only: Mutex::default(),
        told: Mutex::default(),
        rated: Mutex::default(),
    });
    m.set_catalogue(shelves.clone()).unwrap();
    let asks = [("library.write", false), ("library.files.write", false)];
    let h = on(&m, dir.path(), &manifest("pod", &asks, json!({}))).await;
    let new = LibraryNew { name: "Shows".into(), kind: "podcasts".into(), folder: Some(true) };
    let made = h.create_library(&new).await.unwrap();
    let root = PathBuf::from(shelves.all.lock().unwrap()[0].1.clone().unwrap());
    put(&h, &made.id, "one.mp3", "one").await.unwrap();
    std::fs::write(root.join("theirs.mp3"), b"theirs").unwrap();

    let entry = |path: &str, file: &str| LibraryEntry {
        path: path.into(),
        kind: "program".into(),
        title: "One".into(),
        file: Some(file.into()),
        ..LibraryEntry::default()
    };
    for file in ["theirs.mp3", "gone.mp3", "../one.mp3", "/etc/hostname", ""] {
        let got = h.put_library_items(&made.id, &vec![entry("pod://1", file)]).await;
        assert_eq!(code(got), "WM4059", "{file:?}");
    }
    let twice = vec![entry("pod://1", "one.mp3"), entry("pod://2", "one.mp3")];
    assert_eq!(code(h.put_library_items(&made.id, &twice).await), "WM3002");
    std::fs::remove_file(root.join("one.mp3")).unwrap();
    let got = h.put_library_items(&made.id, &vec![entry("pod://1", "one.mp3")]).await;
    assert_eq!(code(got), "WM4059", "taken away since");
    m.stop().await;
}
