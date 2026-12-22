// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The module manager's operations, against a store on this computer. Nothing here reaches the internet.

#![allow(clippy::unwrap_used)]

mod support;

use std::{collections::BTreeMap, io::Write, path::Path, time::Duration};

use axum::{Router, extract::State, http::Uri};
use bytes::Bytes;
use http::StatusCode;
use serde_json::{Value, json};
use support::{IntoSecret, PASSWORD, Server, Wire};
use tempfile::TempDir;
use witty_client_api::{Client, Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result.unwrap_err() {
        Error::Problem(problem) => problem.code,
        other => panic!("not a problem: {other:?}"),
    }
}

/// Which risks an answer asks to accept.
fn asked<T: std::fmt::Debug>(result: Result<T, Error>) -> Vec<String> {
    match result.unwrap_err() {
        Error::Problem(p) if p.code == "risky" => p.errors.unwrap().into_iter().map(|e| e.field).collect(),
        other => panic!("nothing to accept: {other:?}"),
    }
}

/// A module without programs, packed and signed.
fn pack(to: &Path, key: &Path, version: &str, status: &str) {
    let manifest = json!({"id": "one", "name": "One", "version": version, "publisher": "someone", "license": "MIT",
        "summary": "Does something.", "api": "7", "server": ">=0.10.0-alpha", "status": status,
        "statusNote": "No sound yet.", "icon": "icon.svg",
        "permissions": [{"capability": "library.read", "why": "To show it.", "optional": true}]});
    let mut files = BTreeMap::from([
        ("LICENSE".to_owned(), "Do as you like.".to_owned()),
        ("icon.svg".to_owned(), "<svg xmlns='http://www.w3.org/2000/svg'/>".to_owned()),
        ("witty.json".to_owned(), manifest.to_string()),
    ]);
    let line = |(n, b): (&String, &String)| format!("{}  {n}\n", wms_update::verify::sha256_hex(b.as_bytes()));
    let list: String = files.iter().map(line).collect();
    files.insert("META-INF/DIGESTS".into(), list);
    let mut z = zip::ZipWriter::new(std::fs::File::create(to).unwrap());
    for (name, text) in &files {
        z.start_file(name.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(text.as_bytes()).unwrap();
    }
    z.finish().unwrap();
    witty_engine::pack::sign(to, key).unwrap();
}

/// A store whose files are in a folder.
struct Shop {
    dir: TempDir,
    base: String,
    public: String,
}

impl Shop {
    async fn open() -> Shop {
        let dir = tempfile::tempdir().unwrap();
        let (private, public) = witty_engine::pack::keygen();
        std::fs::write(dir.path().join("key"), private).unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let file = async |State(dir): State<std::path::PathBuf>, uri: Uri| {
            std::fs::read(dir.join(uri.path().trim_start_matches('/'))).map_err(|_| StatusCode::NOT_FOUND)
        };
        let app = Router::new().fallback(file).with_state(dir.path().to_owned());
        tokio::spawn(async move { axum::serve(l, app).await });
        Shop { dir, base, public }
    }

    fn key(&self) -> std::path::PathBuf {
        self.dir.path().join("key")
    }

    fn offer(&self, versions: &[(&str, &str)]) {
        let version = |(version, status): &(&str, &str)| -> Value {
            let name = format!("{version}.wmod");
            let file = self.dir.path().join(&name);
            pack(&file, &self.key(), version, status);
            let bytes = std::fs::read(&file).unwrap();
            let release: witty_manifest::release::Release = version.parse().unwrap();
            json!({"version": version, "channel": release.channel(), "api": "7", "server": ">=0.10.0-alpha", "status": status,
                "capabilities": ["library.read"], "published": "2026-12-01T10:00:00Z",
                "packages": [{"platform": "any-any", "url": format!("{}/{name}", self.base), "size": bytes.len(),
                    "sha256": wms_update::verify::sha256_hex(&bytes)}]})
        };
        let versions: Vec<_> = versions.iter().map(version).collect();
        let text = json!({"format": 7, "modules": [{"id": "one", "name": "One", "summary": "Does something.",
            "publisher": self.public, "repo": "someone/one", "categories": [], "versions": versions}]})
        .to_string();
        let file = self.dir.path().join("catalog.json");
        std::fs::write(&file, &text).unwrap();
        let (line, _) = witty_engine::pack::sign_bytes(text.as_bytes(), &self.key()).unwrap();
        std::fs::write(self.dir.path().join("catalog.json.sig"), line).unwrap();
    }
}

async fn done(owner: &Client<Wire>, started: Task) -> Task {
    for _ in 0..400 {
        let now = owner.get_task(&started.id).await.unwrap();
        if now.state != TaskState::Running {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("it never ended")
}

fn wanted(version: Option<&str>, accept: &[ModuleRisk]) -> StoreInstall {
    StoreInstall {
        store: None,
        version: version.map(Into::into),
        channel: None,
        accept: Some(accept.to_vec()),
        with_needed: None,
    }
}

#[tokio::test]
async fn a_module_comes_from_a_store_and_goes() {
    let (server, shop) = (Server::start().await, Shop::open().await);
    let owner = server.owner().await;
    shop.offer(&[("1.0.0", "stable")]);

    // This project's own store is there, and can only be turned off.
    let official = owner.list_module_stores().await.unwrap().stores.remove(0);
    assert!(official.official && official.enabled);
    assert_eq!(code(owner.remove_module_store(&official.id).await), "invalid");
    owner.set_module_store(&official.id, &ModuleStoreChange { enabled: false }).await.unwrap();

    let at = ModuleStoreAddress { url: format!("{}/catalog.json", shop.base), private: Some(true) };
    assert_eq!(code(owner.preview_module_store(&at).await), "confirm_needed");
    owner.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    let seen = owner.preview_module_store(&at).await.unwrap();
    assert_eq!(seen.modules, ["One"]);
    let new = NewModuleStore { name: "Shop".into(), url: at.url, key: seen.key, private: Some(true) };
    let store = owner.add_module_store(&new).await.unwrap();
    assert_eq!(store.fingerprint, seen.fingerprint);
    assert!(owner.check_module_store(&store.id).await.unwrap().problem.is_none());

    let offered = owner.get_store().await.unwrap().modules.remove(0);
    assert_eq!((offered.store, offered.versions.len(), offered.installed), (store.id.clone(), 1, None));
    let ended = done(&owner, owner.install_from_store("one", &wanted(None, &[])).await.unwrap()).await;
    assert_eq!((ended.state, ended.detail.as_deref()), (TaskState::Done, Some("One 1.0.0 is installed.")));
    let there = owner.list_modules().await.unwrap().modules.remove(0);
    assert!(!there.enabled && !there.asks[0].means.is_empty(), "a permission is said in plain words");

    shop.offer(&[("2.0.0", "incomplete"), ("1.1.0", "stable"), ("1.0.0", "stable")]);
    owner.check_module_store(&store.id).await.unwrap();
    assert_eq!(owner.get_store().await.unwrap().installed[0].latest.as_deref(), Some("1.1.0"));
    assert_eq!(done(&owner, owner.update_all_modules().await.unwrap()).await.state, TaskState::Done);
    let run = owner.get_update_run().await.unwrap().run.unwrap();
    assert_eq!((run.steps[0].to.as_str(), run.steps[0].state), ("1.1.0", UpdateStepState::Done));
    done(&owner, owner.undo_update_run().await.unwrap()).await;
    assert_eq!(owner.list_modules().await.unwrap().modules[0].version, "1.0.0");
    owner.forget_update_run().await.unwrap();
    assert_eq!(code(owner.undo_update_run().await), "not_found");

    assert_eq!(asked(owner.install_from_store("one", &wanted(Some("2.0.0"), &[])).await), ["/accept/unfinished"]);
    let task = owner.install_from_store("one", &wanted(Some("2.0.0"), &[ModuleRisk::Unfinished])).await.unwrap();
    assert_eq!(done(&owner, task).await.state, TaskState::Done);
    assert_eq!(owner.roll_back_module("one").await.unwrap().version, "1.0.0");
    let change = ModuleUpdatesChange { pinned: Some(false), auto_update: Some(true) };
    let now = owner.set_module_updates("one", &change).await.unwrap();
    assert!(!now.pinned && now.auto_update);

    assert_eq!(owner.get_module_notices("one").await.unwrap().text, "Do as you like.");
    let token = server.token("owner").await;
    let icon = server.raw("GET", "/api/v2/store/installed/one/icon", Some(token.expose()), None).await;
    assert_eq!((icon.0, icon.1["content-type"].to_str().unwrap()), (StatusCode::OK, "image/svg+xml"));
    assert!(icon.1["content-security-policy"].to_str().unwrap().contains("sandbox"));

    owner.remove_module("one", &RemoveModuleQuery { keep_data: Some(false) }).await.unwrap();
    owner.remove_module_store(&store.id).await.unwrap();
    let query = ListModuleEventsQuery { module: Some("one".into()), before: None, limit: None };
    let events = owner.list_module_events(&query).await.unwrap().events;
    assert_eq!((events[0].what.as_str(), events[0].actor.as_deref()), ("removed", Some("owner")));
}

/// The store that is a folder counts as this project's own when its key is, so nobody may make or change one from here.
#[tokio::test]
async fn the_folder_store_is_only_turned_on_and_off_through_the_api() {
    let shop = Shop::open().await;
    shop.offer(&[("1.0.0", "stable")]);
    let server = Server::start_with_store(shop.dir.path(), None).await;
    let owner = server.owner().await;
    owner.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    let token = server.token("owner").await;
    let local = async || {
        let all = owner.list_module_stores().await.unwrap().stores;
        all.into_iter().find(|s| s.id == wms_modules::LOCAL).unwrap()
    };
    let before = local().await;
    let at = "/api/v2/store/stores";
    let one = format!("{at}/{}", wms_modules::LOCAL);
    let url = format!("{}/catalog.json", shop.base);

    // What would change it, or give another store its id, isn't something these calls take.
    let whole = json!({"name": "Shop", "url": url, "key": shop.public, "private": true});
    for (method, path, more) in [
        ("POST", at, json!({"id": "local"})),
        ("POST", at, json!({"storeId": "local"})),
        ("PUT", &one, json!({"enabled": true, "url": url})),
        ("PUT", &one, json!({"enabled": true, "key": shop.public})),
        ("PUT", &one, json!({"enabled": true, "keys": [shop.public]})),
        ("PUT", &one, json!({"enabled": true, "name": "Shop"})),
    ] {
        let mut body = if method == "POST" { whole.clone() } else { json!({}) };
        body.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let sent = body.to_string();
        let (status, ..) = server.raw(method, path, Some(token.expose()), Some(("application/json", &sent))).await;
        assert!(status.is_client_error(), "{method} {body}: {status}");
    }
    assert_eq!(local().await, before);

    // Neither takes a folder for an address, and what is added gets an id of its own.
    for folder in [shop.dir.path().to_string_lossy().into_owned(), format!("file://{}", shop.dir.path().display())] {
        let asked = ModuleStoreAddress { url: folder.clone(), private: Some(true) };
        assert_eq!(code(owner.preview_module_store(&asked).await), "invalid");
        let new = NewModuleStore { name: "local".into(), url: folder, key: shop.public.clone(), private: Some(true) };
        assert_eq!(code(owner.add_module_store(&new).await), "invalid");
    }
    let new = NewModuleStore { name: "local".into(), url, key: shop.public.clone(), private: Some(true) };
    let added = owner.add_module_store(&new).await.unwrap();
    assert!(added.id != wms_modules::LOCAL && !added.official);
    assert_eq!(local().await, before);

    assert_eq!(code(owner.remove_module_store(wms_modules::LOCAL).await), "invalid");
    for enabled in [false, true] {
        let now = owner.set_module_store(wms_modules::LOCAL, &ModuleStoreChange { enabled }).await.unwrap();
        assert_eq!(now, ModuleStore { enabled, ..before.clone() }, "and nothing else about it changes");
    }
}

#[tokio::test]
async fn a_package_is_sent_looked_at_and_installed() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let dir = tempfile::tempdir().unwrap();
    let make = |version: &str, name: &str| {
        let (key, file) = (dir.path().join(name), dir.path().join("package"));
        if !key.exists() {
            std::fs::write(&key, witty_engine::pack::keygen().0).unwrap();
        }
        pack(&file, &key, version, "stable");
        Bytes::from(std::fs::read(&file).unwrap())
    };
    let token = server.token("owner").await;
    let send = async |token: Option<&str>, body: Bytes| {
        let (status, _, body) = server.bytes("POST", "/api/v2/store/uploads", token, &[], body).await;
        (status, serde_json::from_slice::<Value>(&body).unwrap())
    };
    assert_eq!(send(None, make("1.0.0", "a")).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(send(Some(token.expose()), Bytes::from_static(b"no")).await.1["code"], "package");

    let install = |accept: &[ModuleRisk]| UploadInstall { accept: Some(accept.to_vec()) };
    let (status, held) = send(Some(token.expose()), make("1.0.0", "a")).await;
    assert_eq!((status, held["warnings"].as_array().unwrap().len()), (StatusCode::CREATED, 0));
    let held: ModuleUpload = serde_json::from_value(held).unwrap();
    assert_eq!(owner.install_upload(&held.token, &install(&[])).await.unwrap().version, "1.0.0");
    assert_eq!(code(owner.discard_upload(&held.token).await), "not_found", "it's used");

    // Someone else's version of it takes the password again.
    let held: ModuleUpload = serde_json::from_value(send(Some(token.expose()), make("1.1.0", "b")).await.1).unwrap();
    assert_eq!(asked(owner.install_upload(&held.token, &install(&[])).await), ["/accept/key"]);
    assert_eq!(code(owner.install_upload(&held.token, &install(&[ModuleRisk::Key])).await), "confirm_needed");
    owner.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    let now = owner.install_upload(&held.token, &install(&[ModuleRisk::Key])).await.unwrap();
    assert_eq!((now.version.as_str(), now.enabled), ("1.1.0", false));

    let held: ModuleUpload = serde_json::from_value(send(Some(token.expose()), make("1.2.0", "b")).await.1).unwrap();
    owner.discard_upload(&held.token).await.unwrap();
    assert_eq!(code(owner.install_upload(&held.token, &install(&[])).await), "not_found");
}

/// Runs a page, or a command on it, as this person's app would.
async fn screen(server: &Server, token: &str, path: &str, body: Value) -> (StatusCode, String) {
    let auth = format!("Bearer {token}");
    let (status, _, body) = server.json(path, &[("authorization", &auth)], &body.to_string()).await;
    (status, body)
}

fn page(item: Option<&str>) -> Value {
    let params = item.map_or_else(|| json!({}), |i| json!({"item": i}));
    json!({"platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100,
        "locale": "en-GB", "params": params})
}

#[tokio::test]
async fn only_administrators_see_and_choose_module_channels_on_the_pages() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let dir = tempfile::tempdir().unwrap();
    let (key, file) = (dir.path().join("key"), dir.path().join("package"));
    std::fs::write(&key, witty_engine::pack::keygen().0).unwrap();
    pack(&file, &key, "1.0.0", "stable");
    let token = server.token("owner").await;
    let bytes = Bytes::from(std::fs::read(&file).unwrap());
    let (_, _, held) = server.bytes("POST", "/api/v2/store/uploads", Some(token.expose()), &[], bytes).await;
    let held: ModuleUpload = serde_json::from_slice(&held).unwrap();
    owner.install_upload(&held.token, &UploadInstall { accept: None }).await.unwrap();
    let new =
        NewAccount { name: "Aunt".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&new).await.unwrap();
    let aunt = server.token("Aunt").await;

    let (all, one) = ("/api/v2/screens/manage-channels", "/api/v2/screens/manage-channel");
    let for_all = |to: &str| json!({"screen": "manage-channels", "params": {"channel": to}});
    let for_one = |to: &str| json!({"screen": "manage-channel", "item": "one", "params": {"channel": to}});
    let default = async || owner.get_module_channels().await.unwrap();
    let was = default().await.default;

    // Someone else gets no rows, and neither command runs, whatever page it is said to be on.
    for (path, item) in [(all, None), (one, Some("one"))] {
        let (status, body) = screen(&server, aunt.expose(), path, page(item)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        for told in ["channel-", "mod-one", "module.channel", "modules.channel"] {
            assert!(!body.contains(told), "{told} is told: {body}");
        }
    }
    for (op, said) in [("modules.channel", for_all("nightly")), ("module.channel", for_one("nightly"))] {
        let (status, body) = screen(&server, aunt.expose(), &format!("/api/v2/commands/{op}"), said).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{op}: {body}");
    }
    let now = default().await;
    assert_eq!((now.default, now.modules[0].channel), (was, None), "nothing changed");

    // An administrator gets them all, and each command does what its operation does.
    let (_, body) = screen(&server, token.expose(), all, page(None)).await;
    assert!(body.contains("mod-one") && body.contains("Nothing published yet"), "{body}");
    assert!(body.contains("follows this choice and changes with it"), "the question says who goes along: {body}");
    let (status, body) = screen(&server, token.expose(), "/api/v2/commands/modules.channel", for_all("nightly")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(default().await.default, ModuleChannel::Nightly);
    let (_, body) = screen(&server, token.expose(), one, page(Some("one"))).await;
    assert!(body.contains("channel-default") && body.contains("module.channel"), "{body}");
    let (status, body) = screen(&server, token.expose(), "/api/v2/commands/module.channel", for_one("beta")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(default().await.modules[0].channel, Some(ModuleChannel::Beta));
    let follow = json!({"screen": "manage-channel", "item": "one", "params": {}});
    screen(&server, token.expose(), one, page(Some("one"))).await;
    let (status, body) = screen(&server, token.expose(), "/api/v2/commands/module.channel", follow).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(default().await.modules[0].channel, None);
    let (_, body) = screen(&server, token.expose(), one, page(Some("one"))).await;
    let wrong = json!({"screen": "manage-channel", "item": "one", "params": {"channel": "canary"}});
    let (status, _) = screen(&server, token.expose(), "/api/v2/commands/module.channel", wrong).await;
    assert!(status.is_client_error(), "{body}");
}

#[tokio::test]
async fn a_stores_pictures_are_for_administrators_and_only_the_catalogues() {
    let server = Server::start().await;
    server.owner().await;
    let token = server.token("owner").await;
    for path in ["/api/v2/store/pictures/nothing/0", "/api/v2/store/pictures/nothing/first"] {
        let (status, _, _) = server.raw("GET", path, Some(token.expose()), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    let (status, _, _) = server.raw("GET", "/api/v2/store/pictures/nothing/0", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
