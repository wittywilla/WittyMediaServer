// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! After an update to a new minor version: who is let in, and what administrators do about modules made for the older one.

#![allow(clippy::unwrap_used)]

mod support;

use std::{collections::BTreeMap, io::Write, path::Path};

use http::StatusCode;
use serde_json::json;
use support::{IntoSecret, PASSWORD, Server};
use tempfile::TempDir;
use witty_client_api::{Error, types::*};
use wms_modules::{Actor, AfterUpdate, Modules};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result.unwrap_err() {
        Error::Problem(problem) => problem.code,
        other => panic!("not a problem: {other:?}"),
    }
}

/// A module without programs, for servers before 0.11.
fn pack(dir: &Path, key: &Path, id: &str) -> std::path::PathBuf {
    let manifest = json!({"id": id, "name": id.to_uppercase(), "version": "1.0.0", "publisher": "someone",
        "license": "MIT", "summary": "Does something.", "api": "7", "server": ">=0.10.0-alpha <0.11.0",
        "status": "stable", "permissions": []});
    let mut files = BTreeMap::from([("witty.json".to_owned(), manifest.to_string())]);
    let line = |(n, b): (&String, &String)| format!("{}  {n}\n", wms_update::verify::sha256_hex(b.as_bytes()));
    let list: String = files.iter().map(line).collect();
    files.insert("META-INF/DIGESTS".into(), list);
    let to = dir.join(format!("{id}.wmod"));
    let mut z = zip::ZipWriter::new(std::fs::File::create(&to).unwrap());
    for (name, text) in &files {
        z.start_file(name.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(text.as_bytes()).unwrap();
    }
    z.finish().unwrap();
    witty_engine::pack::sign(&to, key).unwrap();
    to
}

/// The modules of a server that ran 0.10 with these on, and runs 0.11 now. Its store is off, so nothing is asked.
async fn updated(ids: &[&str]) -> (TempDir, Modules, AfterUpdate) {
    let dir = tempfile::tempdir().unwrap();
    let key = dir.path().join("key");
    std::fs::write(&key, witty_engine::pack::keygen().0).unwrap();
    let db = wms_db::Db::open(dir.path()).unwrap();
    let before = Modules::open(db.clone(), dir.path(), "0.10.4").await.unwrap();
    before.set_store(wms_modules::OFFICIAL, false, Actor::default()).await.unwrap();
    for id in ids {
        before.install_trusted(&pack(dir.path(), &key, id), &Actor::default()).await.unwrap();
        before.set(id, true, Vec::new(), &Actor::default()).await.unwrap();
    }
    assert!(!AfterUpdate::look(before.clone()).await.unwrap().waits().await, "a new server waits for nobody");
    before.stop().await;
    let now = Modules::open(db, dir.path(), "0.11.0").await.unwrap();
    let after = AfterUpdate::look(now.clone()).await.unwrap();
    (dir, now, after)
}

async fn start(modules: Modules, after: AfterUpdate) -> Server {
    // Nothing answers there: the updates page needs an updater, and no news.
    let nowhere = wms_update::Fetcher::for_development("test", "http://127.0.0.1:9").unwrap();
    let updater = wms_update::Updater::new("0.11.0", Path::new("/nowhere"), &[], nowhere);
    Server::start_built(move |app| app.modules(modules).after_update(after).updater(updater).server_screens()).await
}

#[tokio::test]
async fn only_administrators_get_in_until_every_module_had_its_choice() {
    let (_dir, modules, after) = updated(&["one", "two"]).await;
    let server = start(modules, after).await;
    let owner = server.owner().await;
    let ann =
        NewAccount { name: "ann".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&ann).await.unwrap();
    let ann = server.sign_in("ann").await;

    assert_eq!(server.client().get_server().await.unwrap().after_update, Some(true), "a sign-in page can say so");
    assert_eq!(ann.get_me().await.unwrap().name, "ann", "who this is, so that the app knows what to show");
    assert_eq!(code(ann.list_libraries().await), "after_update");
    owner.list_libraries().await.unwrap();
    assert_eq!(code(ann.get_after_update().await), "forbidden");

    let now = owner.get_after_update().await.unwrap();
    assert_eq!((now.waiting, now.from.as_deref(), now.left), (true, Some("0.10.4"), 2));
    assert!(now.modules.iter().all(|m| m.situation == UnfitSituation::NotReady && !m.kept_off));
    assert_eq!(code(owner.finish_after_update().await), "modules_left");
    assert_eq!(code(owner.remove_unfit_module("three").await), "invalid");

    let now = owner.keep_module_off("one").await.unwrap();
    assert_eq!((now.waiting, now.left), (true, 1));
    assert!(now.modules.iter().any(|m| m.id == "one" && m.kept_off));
    assert!(owner.remove_unfit_module("two").await.unwrap().waiting.is_empty(), "no library needs it");

    let now = owner.get_after_update().await.unwrap();
    assert_eq!((now.waiting, now.from, now.modules.len()), (false, None, 1), "the last choice lets everyone in");
    ann.list_libraries().await.unwrap();
    assert_eq!(ann.get_server().await.unwrap().after_update, None);
    assert_eq!(owner.finish_after_update().await.unwrap().left, 0, "nothing is left to finish");
}

#[tokio::test]
async fn the_page_offers_what_can_be_done_and_does_it() {
    let (_dir, modules, after) = updated(&["one", "two"]).await;
    let server = start(modules, after).await;
    server.owner().await;
    let token = format!("Bearer {}", server.token("owner").await.expose());
    let web = r#"{"platform":"web","formFactor":"web","width":1280,"height":800,"scalePercent":100,"locale":"en-GB"}"#;
    let page_of = async |id: &str| {
        let headers = [("authorization", token.as_str())];
        let (status, _, body) = server.json(&format!("/api/v2/screens/admin%2F{id}"), &headers, web).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    };
    let page = async || page_of("after-update").await;
    assert!(page_of("update").await.contains("Modules made for the older version"), "a way there");
    let body = page().await;
    for words in
        ["2 modules need your choice", "ONE 1.0.0", "no version of it for this server yet", "Keep it off for now"]
    {
        assert!(body.contains(words), "{words}: {body}");
    }
    let press = async |op: &str, module: &str| {
        let ask = json!({"screen": "admin/after-update", "params": {"module": module}}).to_string();
        let path = format!("/api/v2/commands/{op}");
        let (status, _, body) = server.json(&path, &[("authorization", token.as_str())], &ask).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    };
    press("admin.afterUpdate.keepOff", "one").await;
    assert!(page().await.contains("1 module needs your choice"));
    press("admin.afterUpdate.remove", "two").await;
    let body = page().await;
    assert!(body.contains("Nothing is waiting") && body.contains("off for now"), "{body}");
}
