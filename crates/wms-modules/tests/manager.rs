// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The module manager against a store on this computer: this test program, started again as the module it installs.

#![allow(clippy::unwrap_used)]

use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

use axum::{Router, body::Body, extract::State, http::Uri, response::IntoResponse};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::{NamedTempFile, TempDir};
use witty_hostkit::catalog;
use witty_manifest::release::Release;
use wms_modules::{
    Actor, AfterUpdate, Channel, Due, Error, LOCAL, Layers, LocalStore, Modules, NewStore, OFFICIAL, Refusal, Risk,
    Setup, Situation, StepState, Store, WaitReason, Wanted,
};

/// The server the modules run on.
const SERVER: &str = "0.10.0-alpha";
const FITS: &str = ">=0.10.0-alpha";

/// Not a test: the module. Without the variable it does nothing. A package with a file `crash` ends at once.
#[tokio::test]
async fn child() {
    if std::env::var(witty_api::wire::env::PROCESS).is_err() {
        return;
    }
    assert!(!Path::new("crash").exists(), "this version doesn't work");
    let later = Path::new("crash-later").exists();
    assert!(!later || !witty::data().unwrap().join("upgraded").exists(), "this version worked only once");
    let upgraded = move |_, _| async move {
        if later {
            std::fs::write(witty::data().unwrap().join("upgraded"), "").unwrap();
            // Once the server has heard that it's ready.
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(300));
                std::process::exit(1);
            });
        }
        Ok(())
    };
    let m = witty::Module::new().routes(witty::web::Router::new()).upgrade(upgraded).migrate(|_, to| async move {
        let notes = witty::data().unwrap().join("notes/a.txt");
        let was = std::fs::read_to_string(&notes).unwrap();
        std::fs::write(&notes, "half").unwrap();
        if Path::new("cant-move").exists() {
            return Err(witty::Problem::new(500, "TEST", "It can't", "the disk is full"));
        }
        std::fs::write(&notes, format!("{was}, moved from {} to {}", to.from, to.to)).unwrap();
        Ok(())
    });
    let _ = m.run().await;
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A key that signs, as a file, and its public half.
struct Key(PathBuf, String);

impl Key {
    fn new(dir: &Path, name: &str) -> Key {
        let (private, public) = witty_engine::pack::keygen();
        let file = dir.join(name);
        std::fs::write(&file, private).unwrap();
        Key(file, public)
    }

    fn sign(&self, file: &Path) {
        let (line, _) = witty_engine::pack::sign_bytes(&std::fs::read(file).unwrap(), &self.0).unwrap();
        std::fs::write(format!("{}.sig", file.display()), line).unwrap();
    }
}

/// A version of a module.
#[derive(Clone)]
struct Made {
    id: &'static str,
    version: &'static str,
    server: &'static str,
    status: &'static str,
    asks: Vec<&'static str>,
    more: Value,
    /// A build for this system.
    here: bool,
    files: Vec<(&'static str, &'static str)>,
}

fn made(id: &'static str, version: &'static str) -> Made {
    Made { id, version, server: FITS, status: "stable", asks: vec!["data"], more: json!({}), here: true, files: vec![] }
}

impl Made {
    fn asks(mut self, asks: &[&'static str]) -> Made {
        self.asks = asks.to_vec();
        self
    }

    fn with(mut self, more: Value) -> Made {
        self.more = more;
        self
    }

    fn file(mut self, name: &'static str, text: &'static str) -> Made {
        self.files.push((name, text));
        self
    }

    /// Packs and signs it.
    fn pack(&self, to: &Path, key: &Key) {
        let asks: Vec<_> = self.asks.iter().map(|c| json!({"capability": c, "why": "The test needs it."})).collect();
        let mut manifest = json!({"id": self.id, "name": self.id.to_uppercase(), "version": self.version,
            "publisher": "someone", "license": "MIT", "status": self.status, "statusNote": "No sound yet.",
            "summary": "Does something.", "api": "7", "server": self.server, "permissions": asks,
            "processes": {"main": {"run": "always", "limits": {"memory": "100MB", "cpu": 1}}}});
        for (k, v) in self.more.as_object().unwrap() {
            manifest[k] = v.clone();
        }
        let program = format!("bin/{}/main{}", wms_modules::platform(), if cfg!(windows) { ".exe" } else { "" });
        let mut files = BTreeMap::from([
            (program, b"started from the test's own program".to_vec()),
            ("witty.json".to_owned(), manifest.to_string().into_bytes()),
        ]);
        files.extend(self.files.iter().map(|(n, t)| ((*n).to_owned(), t.as_bytes().to_vec())));
        let list: String = files.iter().map(|(n, b)| format!("{}  {n}\n", hex(b))).collect();
        files.insert("META-INF/DIGESTS".into(), list.into_bytes());
        let mut z = zip::ZipWriter::new(std::fs::File::create(to).unwrap());
        for (name, bytes) in &files {
            z.start_file(name.as_str(), zip::write::SimpleFileOptions::default().unix_permissions(0o755)).unwrap();
            z.write_all(bytes).unwrap();
        }
        z.finish().unwrap();
        witty_engine::pack::sign(to, &key.0).unwrap();
    }
}

/// A store on this computer, whose files are in a folder.
struct Shop {
    dir: TempDir,
    base: String,
    /// Signs the catalogue.
    key: Key,
    /// Signs the modules.
    maker: Key,
}

async fn file(State(dir): State<PathBuf>, uri: Uri) -> impl IntoResponse {
    match std::fs::read(dir.join(uri.path().trim_start_matches('/'))) {
        Ok(bytes) => (axum::http::StatusCode::OK, Body::from(bytes)),
        Err(_) => (axum::http::StatusCode::NOT_FOUND, Body::empty()),
    }
}

impl Shop {
    async fn open() -> Shop {
        let dir = tempfile::tempdir().unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let app = Router::new().fallback(file).with_state(dir.path().to_owned());
        tokio::spawn(async move { axum::serve(l, app).await });
        let (key, maker) = (Key::new(dir.path(), "store.key"), Key::new(dir.path(), "maker.key"));
        Shop { dir, base, key, maker }
    }

    fn url(&self) -> String {
        format!("{}/catalog.json", self.base)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Offers these versions, and nothing else. The newest of a module comes first.
    fn offer(&self, all: &[Made]) {
        let mut modules = BTreeMap::<&str, Vec<Value>>::new();
        for m in all {
            let name = format!("{}-{}.wmod", m.id, m.version);
            m.pack(&self.path(&name), &self.maker);
            let bytes = std::fs::read(self.path(&name)).unwrap();
            let release: Release = m.version.parse().unwrap();
            let mut version = json!({"version": m.version, "channel": release.channel(), "api": "7", "server": m.server,
                "status": m.status, "statusNote": "No sound yet.", "capabilities": m.asks,
                "published": "2026-12-01T10:00:00Z", "changelog": format!("What's new in {}", m.version),
                "packages": [{"platform": if m.here { wms_modules::platform() } else { "other-system".to_owned() }, "url": format!("{}/{name}", self.base),
                    "size": bytes.len(), "sha256": hex(&bytes)}]});
            // The release a build named by its date leads to, as its manifest says it.
            if let Some(line) = m.more.get("line") {
                version["line"] = line.clone();
            }
            modules.entry(m.id).or_default().push(version);
        }
        let modules: Vec<_> = modules
            .into_iter()
            .map(|(id, versions)| {
                json!({"id": id, "name": id.to_uppercase(), "summary": "Does something.", "publisher": self.maker.1,
                    "repo": "someone/modules", "categories": ["tests"], "versions": versions,
                    "withdrawn": format!("{}/{id}.withdrawn.json", self.base)})
            })
            .collect();
        let text = json!({"format": catalog::FORMAT, "modules": modules}).to_string();
        std::fs::write(self.path("catalog.json"), text).unwrap();
        self.key.sign(&self.path("catalog.json"));
    }

    /// Takes a version back.
    fn withdraw(&self, id: &str, version: &str, severity: &str) {
        let list = json!({"format": 1, "module": id, "withdrawn": [{"version": version, "severity": severity,
            "reason": "It loses things.", "at": "2026-12-02T10:00:00Z"}]});
        let file = self.path(&format!("{id}.withdrawn.json"));
        std::fs::write(&file, list.to_string()).unwrap();
        self.maker.sign(&file);
    }
}

/// A server with that store, and only that one.
struct Server {
    m: Modules,
    shop: Shop,
    store: String,
    data: TempDir,
    db: wms_db::Db,
}

fn by() -> Actor {
    Actor(Some("Ada".into()))
}

/// Every module of these tests runs in its box, as it would on the server.
fn launcher() -> Option<wms_modules::Launcher> {
    cfg!(any(unix, windows)).then(|| wms_modules::Launcher::new(env!("CARGO_BIN_EXE_wms-modules-launcher").into()))
}

async fn open(db: &wms_db::Db, data: &Path, version: &str) -> Modules {
    open_as(db, data, version, false).await
}

async fn open_as(db: &wms_db::Db, data: &Path, version: &str, no_forks: bool) -> Modules {
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let command = [&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec();
    let setup = Setup { launcher: launcher(), command: Some(command), no_forks, ..Setup::default() };
    let m = Modules::open_with(db.clone(), data, version, setup).await.unwrap();
    // These tests are about something else than what this system lacks.
    m.waive(&Layers::NAMES.map(Into::into), &by()).await.unwrap();
    m
}

impl Server {
    /// The publisher is one this server had a module of.
    async fn with(offer: &[Made]) -> Server {
        let s = Server::new(offer).await;
        let maker = s.shop.maker.1.clone();
        let sql =
            "INSERT INTO modules (id, version, signed_by, installed_at, removed) VALUES ('before', '1.0.0', ?1, 0, 1)";
        s.db.write(move |tx| Ok::<_, Error>(tx.execute(sql, [maker])?)).await.unwrap();
        s
    }

    async fn new(offer: &[Made]) -> Server {
        let (shop, data) = (Shop::open().await, tempfile::tempdir().unwrap());
        shop.offer(offer);
        let db = wms_db::Db::open(data.path()).unwrap();
        let m = open(&db, data.path(), SERVER).await;
        m.set_store(OFFICIAL, false, by()).await.unwrap();
        let store = m.add_store(new_store(&shop), by()).await.unwrap().id;
        Server { m, shop, store, data, db }
    }

    async fn install(&self, wanted: Wanted) -> Result<wms_modules::Installed, Error> {
        let plan = self.m.plan(wanted).await?;
        self.m.carry_out(plan, &by(), &|_, _| {}).await
    }

    /// Installs the newest version and turns it on.
    async fn install_on(&self, id: &str) {
        let got = self.install(want(id)).await.unwrap();
        let asks = got.asks.into_iter().map(|a| a.capability).collect();
        self.m.set(id, true, asks, &by()).await.unwrap();
    }

    async fn managed(&self, id: &str) -> wms_modules::Managed {
        self.m.managed().await.unwrap().into_iter().find(|(i, _)| i == id).unwrap().1
    }

    async fn version(&self, id: &str) -> String {
        self.m.get(id).await.unwrap().version
    }

    fn data_of(&self, id: &str) -> PathBuf {
        self.data.path().join("module-data").join(id)
    }

    async fn happened(&self, id: &str) -> Vec<String> {
        let lines = self.m.audit(Some(id.into()), None, 100).await.unwrap();
        lines.into_iter().rev().map(|l| l.what).collect()
    }
}

fn new_store(shop: &Shop) -> NewStore {
    NewStore { name: "The shop".into(), url: shop.url(), key: shop.key.1.clone(), private: true }
}

fn want(id: &str) -> Wanted {
    Wanted { module: id.into(), ..Wanted::default() }
}

fn want_version(id: &str, version: &str, accept: &[Risk]) -> Wanted {
    Wanted { version: Some(version.into()), accept: accept.iter().copied().collect(), ..want(id) }
}

fn risks(e: Error) -> Vec<Risk> {
    match e {
        Error::Risky(w) => w.into_iter().map(|w| w.risk).collect(),
        other => panic!("{other}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_store_is_looked_at_added_and_removed() {
    let shop = Shop::open().await;
    shop.offer(&[made("one", "1.0.0")]);
    let data = tempfile::tempdir().unwrap();
    let db = wms_db::Db::open(data.path()).unwrap();
    let m = open(&db, data.path(), SERVER).await;
    let official = m.stores().await.unwrap();
    assert!(official.len() == 1 && official[0].official() && official[0].enabled, "this project's own is there");
    assert!(matches!(m.remove_store(OFFICIAL, by()).await, Err(Error::Invalid(_))));
    assert!(!m.set_store(OFFICIAL, false, by()).await.unwrap().enabled);

    assert!(
        matches!(m.preview_store(&shop.url(), false).await, Err(Error::Invalid(_))),
        "not without saying it's at home"
    );
    let seen = m.preview_store(&shop.url(), true).await.unwrap();
    assert_eq!((seen.key.as_str(), seen.modules.as_slice()), (shop.key.1.as_str(), &["ONE".to_owned()][..]));
    assert_eq!(m.stores().await.unwrap().len(), 1, "looking adds nothing");

    let other = Key::new(data.path(), "other.key");
    let wrong = NewStore { key: other.1, ..new_store(&shop) };
    assert!(matches!(m.add_store(wrong, by()).await, Err(Error::Package(_))), "it's signed with another key");
    let added = m.add_store(new_store(&shop), by()).await.unwrap();
    assert_eq!(added.fingerprint(), seen.fingerprint);
    assert!(matches!(m.add_store(new_store(&shop), by()).await, Err(Error::Invalid(_))), "it's there already");
    let ids = |o: Vec<wms_modules::Offer>| o.into_iter().map(|o| o.id).collect::<Vec<_>>();
    assert_eq!(ids(m.offers().await.unwrap()), ["one"]);

    // A catalogue changed on the way isn't believed, and the last good one stays.
    std::fs::write(shop.path("catalog.json"), json!({"format": 7, "modules": []}).to_string()).unwrap();
    let look: Store = m.check_store(&added.id).await.unwrap();
    assert!(look.problem.unwrap().contains("signature"), "said why");
    assert_eq!(ids(m.offers().await.unwrap()), ["one"]);

    m.set_store(&added.id, false, by()).await.unwrap();
    assert!(m.offers().await.unwrap().is_empty(), "one that's off offers nothing");
    m.remove_store(&added.id, by()).await.unwrap();
    assert!(matches!(m.store(&added.id).await, Err(Error::NotFound(_))));
    assert!(!data.path().join("module-stores").join(&added.id).exists());
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_is_installed_from_a_store_updated_and_gone_back_from() {
    let icon = json!({"icon": "icon.png"});
    let first = made("one", "1.0.0").with(icon).file("icon.png", "a picture").file("LICENSE", "Do as you like.\n");
    let s = Server::with(std::slice::from_ref(&first)).await;
    let told = std::sync::Mutex::new(Vec::new());
    let plan = s.m.plan(want("one")).await.unwrap();
    assert_eq!(plan.title(), "ONE 1.0.0");
    let got = s.m.carry_out(plan, &by(), &|p, _| told.lock().unwrap().push(p)).await.unwrap();
    assert_eq!((got.version.as_str(), got.enabled), ("1.0.0", false), "installed off");
    assert!(told.lock().unwrap().contains(&Some(95)), "it said how far it was");
    s.m.set("one", true, vec!["data".into()], &by()).await.unwrap();
    assert_eq!(s.m.icon("one").await.unwrap(), Some(("image/png", b"a picture".to_vec())));
    assert_eq!(s.m.notices("one").await.unwrap().as_deref(), Some("Do as you like."));

    s.shop.offer(&[made("one", "1.2.0"), made("one", "1.1.0"), first]);
    assert_eq!(s.managed("one").await.latest, None, "not looked yet");
    s.m.check().await.unwrap();
    assert_eq!(s.managed("one").await.latest.as_deref(), Some("1.2.0"));
    let now = s.install(want("one")).await.unwrap();
    assert_eq!((now.version.as_str(), now.enabled), ("1.2.0", true), "it runs on, asking for nothing new");
    let after = s.managed("one").await;
    assert_eq!((after.previous.as_deref(), after.latest), (Some("1.0.0"), None));
    assert_eq!(s.m.icon("one").await.unwrap(), None);

    let back = s.m.go_back("one", &by()).await.unwrap();
    assert_eq!((back.version.as_str(), back.enabled), ("1.0.0", true));
    assert!(s.managed("one").await.pinned, "it stays there");
    assert!(!s.data.path().join("modules/one/1.2.0").exists());
    assert!(matches!(s.m.go_back("one", &by()).await, Err(Error::Invalid(_))), "nothing before that");
    assert_eq!(s.happened("one").await, ["installed", "turned-on", "updated", "went-back"]);
    let line = s.m.audit(Some("one".into()), None, 1).await.unwrap().remove(0);
    assert_eq!((line.actor.as_deref(), line.version.as_deref()), (Some("Ada"), Some("1.0.0")));

    // Taken off, its data stays unless it's told to go too.
    std::fs::create_dir_all(s.data_of("one")).unwrap();
    s.m.remove("one", true, &by()).await.unwrap();
    assert!(s.data_of("one").exists() && !s.data.path().join("modules/one").exists());
    s.install(want("one")).await.unwrap();
    s.m.remove("one", false, &by()).await.unwrap();
    assert!(!s.data_of("one").exists());
    assert!(matches!(s.m.get("one").await, Err(Error::NotFound(_))));
    s.m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_that_asks_for_more_waits() {
    let s = Server::with(&[made("one", "1.0.0")]).await;
    s.install_on("one").await;
    let more = made("one", "2.0.0").asks(&["data", "notify"]);
    s.shop.offer(&[more, made("one", "1.0.0")]);
    s.m.check().await.unwrap();
    for _ in 0..2 {
        let now = s.install(want("one")).await.unwrap();
        assert_eq!((now.version.as_str(), now.enabled), ("1.0.0", true), "the one agreed to runs on");
        let waits = s.managed("one").await.pending.unwrap();
        assert_eq!(s.m.waiting("one").await.unwrap().as_deref(), Some("2.0.0"));
        assert_eq!((waits.version.as_str(), waits.new), ("2.0.0", vec!["notify".to_owned()]));
        s.m.drop_pending("one", &by()).await.unwrap();
        assert!(s.managed("one").await.pending.is_none());
        assert!(!s.data.path().join("modules/one/2.0.0").exists());
    }
    s.install(want("one")).await.unwrap();
    assert!(matches!(s.m.agree("one", vec!["data".into()], &by()).await, Err(Error::Invalid(_))), "not all of it");
    let all = || vec!["data".into(), "notify".into()];
    assert!(matches!(s.m.agree_seen("one", all(), "0.0.1", &by()).await, Err(Error::Changed(_))), "another version");
    let now = s.m.agree("one", all(), &by()).await.unwrap();
    let shown = s.m.set_seen("one", true, all(), "0.0.1", &by()).await;
    assert!(matches!(shown, Err(Error::Changed(_))), "what another version asked for");
    s.m.set_seen("one", true, all(), &now.version, &by()).await.unwrap();
    assert_eq!((now.version.as_str(), now.enabled, now.grants.len()), ("2.0.0", true, 2));
    let back = s.m.go_back("one", &by()).await.unwrap();
    assert_eq!((back.version.as_str(), back.grants), ("1.0.0", vec!["data".to_owned()]), "nothing it doesn't ask for");
    s.m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn risks_have_to_be_accepted() {
    let unfinished = Made { status: "incomplete", ..made("one", "2.0.0") };
    let later = Made { server: ">=0.10.5", ..made("one", "3.0.0") };
    let s = Server::with(&[later, unfinished, made("one", "1.1.0"), made("one", "1.0.0")]).await;
    let offer = s.m.offers().await.unwrap().remove(0);
    let risk = |i: usize| offer.versions[i].warnings.iter().map(|w| w.risk).collect::<Vec<_>>();
    assert_eq!((risk(0), risk(1), risk(2)), (vec![Risk::Server], vec![Risk::Unfinished], vec![]));
    assert_eq!(s.install(want("one")).await.unwrap().version, "1.1.0", "the newest that needs no asking");

    assert_eq!(risks(s.m.plan(want_version("one", "2.0.0", &[])).await.unwrap_err()), [Risk::Unfinished]);
    assert_eq!(risks(s.m.plan(want_version("one", "1.0.0", &[])).await.unwrap_err()), [Risk::Older]);
    let old = s.install(want_version("one", "1.0.0", &[Risk::Older])).await.unwrap();
    assert_eq!(old.version, "1.0.0");
    assert!(s.managed("one").await.pinned, "a version chosen against advice stays");

    assert_eq!(risks(s.m.plan(want_version("one", "3.0.0", &[Risk::Older])).await.unwrap_err()), [Risk::Server]);
    let forced = s.install(want_version("one", "3.0.0", &[Risk::Server])).await.unwrap();
    assert_eq!(forced.version, "3.0.0");
    assert!(s.m.set("one", true, vec!["data".into()], &by()).await.unwrap().enabled, "it was accepted, so it may run");
    assert_eq!(s.managed("one").await.accepted, [Risk::Server]);
    assert_eq!(s.m.take_back("one", &by()).await.unwrap().version, "1.0.0");
    assert!(s.managed("one").await.accepted.is_empty());
    s.m.stop().await;
}

/// The newest has no build for this system, so what is asked about is the one before it.
#[tokio::test(flavor = "multi_thread")]
async fn an_older_build_for_this_system_is_offered() {
    let unfinished = |version| Made { status: "incomplete", ..made("one", version) };
    let s =
        Server::with(&[Made { here: false, ..unfinished("1.2.0") }, unfinished("1.1.0"), unfinished("1.0.0")]).await;
    assert_eq!(risks(s.m.plan(want("one")).await.unwrap_err()), [Risk::Unfinished]);
    let yes = Wanted { accept: [Risk::Unfinished].into(), ..want("one") };
    assert_eq!(s.install(yes).await.unwrap().version, "1.1.0");
    s.m.stop().await;

    let s = Server::with(&[Made { here: false, ..made("one", "1.0.0") }]).await;
    let e = s.m.plan(want("one")).await.unwrap_err().to_string();
    assert!(e.contains("no build for this system"), "{e}");
    s.m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn versions_that_were_taken_back() {
    let s = Server::with(&[made("one", "1.1.0"), made("one", "1.0.0"), made("two", "1.0.0")]).await;
    s.install_on("one").await;
    s.shop.withdraw("one", "1.1.0", "security");
    s.shop.withdraw("two", "1.0.0", "broken");
    assert_eq!(risks(s.m.plan(want("two")).await.unwrap_err()), [Risk::Broken]);
    s.m.check().await.unwrap();
    assert!(!s.m.get("one").await.unwrap().enabled, "an unsafe version is turned off");
    assert_eq!(s.managed("one").await.withdrawn.as_deref(), Some("It loses things."));
    assert_eq!(s.happened("one").await, ["installed", "turned-on", "unsafe"]);
    assert_eq!(s.m.offers().await.unwrap()[0].versions[0].refused, Some(Refusal::Withdrawn));
    let everything: BTreeSet<_> = Risk::ALL.into();
    let wanted = Wanted { accept: everything, version: Some("1.1.0".into()), ..want("one") };
    assert!(matches!(s.m.plan(wanted).await, Err(Error::Invalid(_))), "nothing makes up for that");
    s.m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_cant_start_makes_way_at_once() {
    let s = Server::with(&[made("one", "1.0.0")]).await;
    s.install_on("one").await;
    s.shop.offer(&[made("one", "1.1.0").file("crash", "yes"), made("one", "1.0.0")]);
    s.m.check().await.unwrap();
    let why = s.install(want("one")).await.unwrap_err().to_string();
    assert!(why.contains("ONE 1.1.0 couldn't start, so 1.0.0 runs again"), "{why}");
    let now = s.m.get("one").await.unwrap();
    assert_eq!((now.version.as_str(), now.enabled), ("1.0.0", true));
    assert_eq!(s.managed("one").await.failed[0].0, "1.1.0");
    assert_eq!(s.happened("one").await, ["installed", "turned-on", "updated", "failed", "went-back"]);
    s.m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_keeps_failing_makes_way() {
    let s = Server::with(&[made("one", "1.0.0")]).await;
    s.install_on("one").await;
    s.shop.offer(&[made("one", "1.1.0").file("crash-later", "yes"), made("one", "1.0.0")]);
    s.m.check().await.unwrap();
    s.install(want("one")).await.unwrap();
    let ann = administrator(&s.db).await;
    // Five crashes, with a pause after each that doubles from a second.
    let back = async {
        while s.version("one").await != "1.0.0" {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(120), back).await.expect("the version before runs again");
    let now = s.managed("one").await;
    assert_eq!((now.failed.len(), now.failed[0].0.as_str()), (1, "1.1.0"));
    assert_eq!(now.latest, None, "it isn't offered again by itself");
    assert_eq!(risks(s.m.plan(want_version("one", "1.1.0", &[])).await.unwrap_err()), [Risk::Failed]);
    assert_eq!(s.happened("one").await, ["installed", "turned-on", "updated", "failed", "went-back"]);
    let told = notes(&s.db, ann).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].0.ends_with("stopped working") && told[0].1.contains("so version 1.0.0 is back"), "{told:?}");
    s.m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pages_that_fail_are_counted_for_administrators_only() {
    let s = Server::with(&[made("one", "1.0.0")]).await;
    s.install_on("one").await;
    s.shop.offer(&[made("one", "1.1.0"), made("one", "1.0.0")]);
    s.m.check().await.unwrap();
    s.install(want("one")).await.unwrap();
    for _ in 0..5 {
        s.m.page_failed("one", "1.1.0", "it's blank", false, &Actor(Some("Sam".into()))).await.unwrap();
    }
    s.m.page_failed("one", "1.0.0", "an old page", true, &by()).await.unwrap();
    s.m.page_failed("one", "1.1.0", "it's blank", true, &by()).await.unwrap();
    s.m.page_failed("one", "1.1.0", "it's blank", true, &by()).await.unwrap();
    assert_eq!(s.version("one").await, "1.1.0");
    s.m.page_failed("one", "1.1.0", "it's blank", true, &by()).await.unwrap();
    assert_eq!(s.version("one").await, "1.0.0");
    s.m.stop().await;
}

async fn administrator(db: &wms_db::Db) -> i64 {
    let made = db.write(|tx| {
        tx.execute(
            "INSERT INTO accounts (name, name_key, role, password_hash, created_at) VALUES ('ann', 'ann', 'admin', '', 1)",
            [],
        )?;
        Ok::<_, Error>(tx.last_insert_rowid())
    });
    made.await.unwrap()
}

/// What an account was told about modules, newest first.
async fn notes(db: &wms_db::Db, account: i64) -> Vec<(String, String)> {
    let all = wms_notify::Notifications::new(db.clone()).list(account, 0, 100).await.unwrap();
    let all = all.into_iter().map(|n| n.said(&wms_words::Words::of("en")));
    all.filter(|n| n.kind == wms_notify::Kind::Modules).map(|n| (n.title, n.body)).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_module_is_updated_and_taken_back() {
    let s = Server::with(&[made("four", "1.0.0"), made("one", "1.0.0"), made("three", "1.0.0"), made("two", "1.0.0")])
        .await;
    for id in ["one", "two", "three", "four"] {
        s.install_on(id).await;
    }
    s.m.set_updates("three", Some(true), None, &by()).await.unwrap();
    s.m.set_updates("one", None, Some(true), &by()).await.unwrap();
    let more = made("two", "1.1.0").asks(&["data", "store"]);
    s.shop.offer(&[made("four", "1.1.0"), made("one", "1.1.0"), made("three", "1.1.0"), more]);
    std::fs::remove_file(s.shop.path("four-1.1.0.wmod")).unwrap();

    // By itself it updates only what may update itself, and says once what else there is.
    let ann = administrator(&s.db).await;
    s.m.look_once().await.unwrap();
    s.m.look_once().await.unwrap();
    let told = notes(&s.db, ann).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].0, "Updates for 2 modules");
    assert!(told[0].1.contains("1.1.0, ") && told[0].1.ends_with("1.1.0"), "{told:?}");
    assert_eq!((s.version("one").await, s.version("four").await), ("1.1.0".into(), "1.0.0".into()));
    let auto = s.m.last_run().await.unwrap().unwrap();
    assert_eq!(auto.steps.len(), 1);

    s.m.go_back("one", &by()).await.unwrap();
    s.m.set_updates("one", Some(false), None, &by()).await.unwrap();
    let run = s.m.update_all(false, &by(), &|_, _| {}).await.unwrap();
    let states: Vec<_> = run.steps.iter().map(|t| (t.module.as_str(), t.state)).collect();
    assert_eq!(
        states,
        [("four", StepState::Failed), ("one", StepState::Done), ("two", StepState::Waiting)],
        "three is pinned"
    );
    assert!(run.steps[0].detail.as_ref().unwrap().contains("has nothing at"));
    assert_eq!(s.m.last_run().await.unwrap(), Some(run));

    let undone = s.m.undo_run(&by()).await.unwrap();
    assert_eq!(undone.steps[1].state, StepState::Undone);
    assert_eq!(s.version("one").await, "1.0.0");
    s.m.forget_run().await.unwrap();
    assert!(s.m.last_run().await.unwrap().is_none());
    s.m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_the_server_stopped_in_ends_and_can_be_taken_back() {
    let s = Server::with(&[made("one", "1.0.0"), made("two", "1.0.0")]).await;
    for id in ["one", "two"] {
        s.install_on(id).await;
    }
    s.shop.offer(&[made("one", "1.1.0"), made("two", "1.1.0")]);
    s.m.check().await.unwrap();
    s.m.set_updates("two", Some(true), None, &by()).await.unwrap();
    let mut run = s.m.update_all(false, &by(), &|_, _| {}).await.unwrap();
    assert_eq!((run.steps.len(), run.steps[0].state), (1, StepState::Done));
    // As it is kept when the server stops after the first module got its version, before that was noted.
    let mut two = run.steps[0].clone();
    (two.module, two.state) = ("two".into(), StepState::Queued);
    run.steps[0].state = StepState::Working;
    run.steps.push(two);
    run.ended_at = None;
    let text = serde_json::to_string(&run).unwrap();
    let write =
        s.db.write(move |tx| Ok::<_, wms_db::Error>(tx.execute("UPDATE module_last_run SET run = ?1", [text])?));
    write.await.unwrap();
    s.m.stop().await;

    let m = open(&s.db, s.data.path(), SERVER).await;
    let ended = m.last_run().await.unwrap().unwrap();
    assert!(ended.ended_at.is_some());
    assert_eq!((ended.steps[0].state, ended.steps[1].state), (StepState::Done, StepState::Failed));
    let undone = m.undo_run(&by()).await.unwrap();
    assert_eq!(undone.steps[0].state, StepState::Undone, "{:?}", undone.steps[0].detail);
    assert_eq!(m.get("one").await.unwrap().version, "1.0.0");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_held_until_its_sender_decides() {
    let s = Server::with(&[made("one", "1.0.0")]).await;
    s.install_on("one").await;
    let send = |m: Made, key: &Key| {
        let f = NamedTempFile::new_in(s.data.path()).unwrap();
        m.pack(f.path(), key);
        f
    };
    let garbage = NamedTempFile::new().unwrap();
    std::fs::write(garbage.path(), "not a package").unwrap();
    assert!(matches!(s.m.hold(garbage).await, Err(Error::Package(_))));

    let held = s.m.hold(send(made("one", "1.1.0"), &s.shop.maker)).await.unwrap();
    assert!(held.warnings.is_empty());
    s.m.discard(&held.token).unwrap();
    assert!(
        matches!(s.m.install_held(&held.token, BTreeSet::new(), &by()).await, Err(Error::NotFound(_))),
        "it's gone"
    );

    let held = s.m.hold(send(made("one", "1.1.0"), &s.shop.maker)).await.unwrap();
    let now = s.m.install_held(&held.token, BTreeSet::new(), &by()).await.unwrap();
    assert_eq!((now.version.as_str(), now.enabled), ("1.1.0", true));

    let other = Key::new(s.data.path(), "other.key");
    let held = s.m.hold(send(made("one", "0.9.0"), &other)).await.unwrap();
    assert_eq!(held.warnings.iter().map(|w| w.risk).collect::<Vec<_>>(), [Risk::Older, Risk::Key]);
    let some = BTreeSet::from([Risk::Older]);
    assert_eq!(risks(s.m.install_held(&held.token, some, &by()).await.unwrap_err()), [Risk::Key]);
    let now = s.m.install_held(&held.token, BTreeSet::from([Risk::Older, Risk::Key]), &by()).await.unwrap();
    assert_eq!(
        (now.version.as_str(), now.enabled, now.grants.len()),
        ("0.9.0", false, 0),
        "another maker is agreed with anew"
    );
    let offer = s.m.offers().await.unwrap().remove(0);
    assert!(offer.other_maker);
    assert_eq!(s.managed("one").await.latest, None, "the first maker's versions don't update it");
    // Straight from a file, only its own maker's newer versions go in.
    let f = send(made("one", "2.0.0"), &s.shop.maker);
    assert!(matches!(s.m.install(f.path(), BTreeSet::new(), &by()).await, Err(Error::Package(_))));
    // Back to the first maker is agreed to the same way, and then its store counts again.
    let held = s.m.hold(send(made("one", "0.9.5"), &s.shop.maker)).await.unwrap();
    assert_eq!(held.warnings.iter().map(|w| w.risk).collect::<Vec<_>>(), [Risk::Key]);
    let now = s.m.install_held(&held.token, BTreeSet::from([Risk::Key]), &by()).await.unwrap();
    assert_eq!((now.version.as_str(), now.enabled), ("0.9.5", false));
    s.m.check().await.unwrap();
    assert!(!s.m.offers().await.unwrap()[0].other_maker);
    assert_eq!(s.managed("one").await.latest.as_deref(), Some("1.0.0"));
    s.m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn data_that_was_kept_is_for_its_maker() {
    let s = Server::with(&[made("one", "1.0.0")]).await;
    s.install_on("one").await;
    let save = |tx: &wms_db::rusqlite::Transaction<'_>| {
        Ok::<_, Error>(tx.execute("INSERT INTO module_store VALUES ('one', 'seen', '7', 1)", [])?)
    };
    s.db.write(save).await.unwrap();
    let count = async || {
        let sql = "SELECT count(*) FROM module_store";
        s.db.read(move |c| Ok::<i64, Error>(c.query_row(sql, [], |r| r.get(0))?)).await.unwrap()
    };
    s.m.remove("one", true, &by()).await.unwrap();
    assert!(s.m.list().await.unwrap().is_empty() && s.m.managed().await.unwrap().is_empty());
    assert_eq!((count().await, s.m.offers().await.unwrap()[0].installed.clone()), (1, None));
    // Another maker's module of the same name doesn't get it unasked.
    let other = Key::new(s.data.path(), "other.key");
    let f = NamedTempFile::new_in(s.data.path()).unwrap();
    made("one", "1.0.0").pack(f.path(), &other);
    assert!(matches!(s.m.install(f.path(), BTreeSet::new(), &by()).await, Err(Error::Package(_))));
    let held = s.m.hold(f).await.unwrap();
    assert_eq!(held.warnings.iter().map(|w| w.risk).collect::<Vec<_>>(), [Risk::Key]);

    let back = s.install(want("one")).await.unwrap();
    assert!(!back.enabled && back.grants.is_empty(), "it's agreed to anew");
    assert_eq!(count().await, 1, "what it stored is there again");
    s.m.remove("one", false, &by()).await.unwrap();
    assert_eq!(count().await, 0);
    s.m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_module_needs_comes_too() {
    let needs = made("one", "1.0.0").with(json!({"requires": {"two": "^1.0.0"}}));
    let s = Server::with(&[needs, made("two", "1.0.0")]).await;
    assert!(matches!(s.install(want("one")).await, Err(Error::Needs { needs, .. }) if needs == "two ^1.0.0"));
    assert!(s.m.list().await.unwrap().is_empty());
    s.install(Wanted { with_needed: true, ..want("one") }).await.unwrap();
    assert_eq!(s.m.list().await.unwrap().len(), 2);
    s.m.set("two", true, vec!["data".into()], &by()).await.unwrap();
    s.m.set("one", true, vec!["data".into()], &by()).await.unwrap();
    assert!(matches!(s.m.remove("two", true, &by()).await, Err(Error::Needed(_))));
    assert!(matches!(s.m.set("two", false, vec![], &by()).await, Err(Error::Needed(_))));
    s.m.set("one", false, vec![], &by()).await.unwrap();
    s.m.remove("two", true, &by()).await.unwrap();
    s.m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_that_libraries_need_stays() {
    let kinds = json!({"declares": {"libraryKinds": [{"id": "photos", "label": "Photos"}, {"id": "shorts", "label": "Shorts"}]}});
    let s = Server::with(&[made("one", "1.0.0").with(kinds)]).await;
    s.install_on("one").await;
    s.m.name_kind("photos", Some("Pictures".into())).await.unwrap();
    assert!(matches!(s.m.name_kind("shorts", Some("pictures".into())).await, Err(Error::Invalid(_))), "taken");
    assert!(matches!(s.m.name_kind("games", None).await, Err(Error::NotFound(_))));
    let labels: Vec<_> = s.m.kinds().await.unwrap().into_iter().map(|k| k.label).collect();
    assert_eq!(labels, ["Pictures", "Shorts"]);
    let add = |tx: &wms_db::rusqlite::Transaction<'_>| {
        tx.execute("INSERT INTO libraries (name, kind, created_at) VALUES ('Holidays', 'photos', 0)", [])?;
        Ok::<_, Error>(())
    };
    s.db.write(add).await.unwrap();
    for e in
        [s.m.remove("one", true, &by()).await.unwrap_err(), s.m.set("one", false, vec![], &by()).await.unwrap_err()]
    {
        assert!(matches!(&e, Error::Needed(w) if w.contains("Holidays")), "{e}");
    }
    let gone = |tx: &wms_db::rusqlite::Transaction<'_>| Ok::<_, Error>(tx.execute("DELETE FROM libraries", [])?);
    s.db.write(gone).await.unwrap();
    s.m.remove("one", true, &by()).await.unwrap();
    s.m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_server_leaves_a_module_for_the_older_one_off() {
    let old = Made { server: ">=0.10.0-alpha <0.10.5", ..made("one", "1.0.0") };
    let s = Server::with(std::slice::from_ref(&old)).await;
    s.install_on("one").await;
    assert!(s.m.turned_off_by("0.10.4").await.unwrap().is_empty());
    let row = |to: Option<&str>| vec![("one".to_owned(), "ONE".to_owned(), "1.0.0".to_owned(), to.map(str::to_owned))];
    assert_eq!(s.m.turned_off_by("0.10.5").await.unwrap(), row(None));
    s.shop.offer(&[Made { server: ">=0.10.5", ..made("one", "2.0.0") }, old]);
    s.m.check().await.unwrap();
    assert_eq!(s.m.turned_off_by("0.10.5").await.unwrap(), row(Some("2.0.0")));
    s.m.stop().await;

    let m = open(&s.db, s.data.path(), "0.10.5").await;
    let there = m.get("one").await.unwrap();
    assert!(there.enabled && there.state.is_none(), "it's on, and doesn't run");
    assert!(m.managed().await.unwrap()[0].1.needs_update);
    let ails = m.ailing().await.unwrap();
    assert!(ails.len() == 1 && ails[0].id == "one" && ails[0].newer && ails[0].why.contains("update"), "{ails:?}");
    assert!(matches!(m.set("one", true, vec!["data".into()], &by()).await, Err(Error::Invalid(_))));
    let plan = m.plan(want("one")).await.unwrap();
    let now = m.carry_out(plan, &by(), &|_, _| {}).await.unwrap();
    assert!(now.enabled && now.state.is_some(), "the version for this server runs");
    assert!(m.ailing().await.unwrap().is_empty());
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn data_is_moved_to_a_new_version_and_comes_back_with_the_old_one() {
    let format = |n: u32| json!({"data": {"format": n, "migrations": "main"}});
    let first = made("one", "1.0.0").with(format(1));
    let s = Server::with(std::slice::from_ref(&first)).await;
    s.install_on("one").await;
    let notes = s.data_of("one").join("notes/a.txt");
    let read = || std::fs::read_to_string(&notes).unwrap();
    std::fs::create_dir_all(notes.parent().unwrap()).unwrap();
    std::fs::write(&notes, "mine").unwrap();

    // One that can't move the data doesn't stay, and what it did to the data is undone.
    let bad = made("one", "1.1.0").with(format(2)).file("cant-move", "yes");
    s.shop.offer(&[bad.clone(), first.clone()]);
    s.m.check().await.unwrap();
    let e = s.install(want("one")).await.unwrap_err().to_string();
    assert!(e.contains("the disk is full") && e.contains("1.0.0 runs again"), "{e}");
    assert_eq!((s.version("one").await.as_str(), read().as_str()), ("1.0.0", "mine"));

    s.shop.offer(&[made("one", "2.0.0").with(format(2)), bad, first]);
    s.m.check().await.unwrap();
    let now = s.install(want("one")).await.unwrap();
    assert_eq!((now.version.as_str(), read().as_str()), ("2.0.0", "mine, moved from 1 to 2"));

    // Turned off and on, or started again, it isn't moved twice.
    s.m.set("one", true, vec!["data".into()], &by()).await.unwrap();
    assert_eq!(read(), "mine, moved from 1 to 2");
    s.m.go_back("one", &by()).await.unwrap();
    assert_eq!(read(), "mine");
    s.m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_that_was_cut_off_starts_over() {
    let format = |n: u32| json!({"data": {"format": n, "migrations": "main"}});
    let first = made("one", "1.0.0").with(format(1));
    let s = Server::with(std::slice::from_ref(&first)).await;
    s.install_on("one").await;
    let notes = s.data_of("one").join("notes/a.txt");
    std::fs::create_dir_all(notes.parent().unwrap()).unwrap();
    std::fs::write(&notes, "mine").unwrap();
    s.shop.offer(&[made("one", "2.0.0").with(format(2)), first]);
    s.m.check().await.unwrap();
    s.install(want("one")).await.unwrap();
    s.m.stop().await;
    // As if the power went while it was being moved.
    std::fs::write(&notes, "half").unwrap();
    let cut = |tx: &wms_db::rusqlite::Transaction<'_>| {
        Ok::<_, Error>(tx.execute("UPDATE module_data_format SET format = 1, moving = 1", [])?)
    };
    s.db.write(cut).await.unwrap();
    let m = open(&s.db, s.data.path(), SERVER).await;
    let runs = async {
        while m.get("one").await.unwrap().state.is_none() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), runs).await.unwrap();
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "mine, moved from 1 to 2");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_whose_files_are_gone_is_installed_again() {
    let s = Server::with(&[made("one", "1.0.0")]).await;
    s.install_on("one").await;
    s.m.stop().await;
    // As a backup that came back on another computer: what was chosen is there, the programs aren't.
    // Windows can hold a program's folder for a moment after it ended.
    let files = s.data.path().join("modules/one");
    for _ in 0..60 {
        if std::fs::remove_dir_all(&files).is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!files.exists());
    let m = open(&s.db, s.data.path(), SERVER).await;
    assert!(m.list().await.unwrap().is_empty());
    m.look_once().await.unwrap();
    let back = m.get("one").await.unwrap();
    assert!(back.enabled && back.state.is_some() && back.grants == ["data"]);
    assert_eq!(s.store, m.managed().await.unwrap()[0].1.store.clone().unwrap());
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_package_that_isnt_what_the_catalogue_says_is_refused() {
    let s = Server::with(&[made("one", "1.0.0")]).await;
    made("one", "1.0.0").file("extra", "something else").pack(&s.shop.path("one-1.0.0.wmod"), &s.shop.maker);
    let refused = s.install(want("one")).await.unwrap_err();
    assert!(refused.told().is_some_and(|words| words.contains("Nothing changed.")), "it says what to do: {refused}");
    assert!(s.m.list().await.unwrap().is_empty());
    let left: Vec<_> = std::fs::read_dir(s.data.path().join("modules")).unwrap().flatten().collect();
    assert!(left.is_empty(), "nothing is left behind: {left:?}");
    s.m.stop().await;
}

#[test]
fn a_failure_says_what_happened_and_what_to_do() {
    use std::io::{Error as Io, ErrorKind};
    let told = |e: Error| e.told().unwrap_or_default();
    assert!(told(Error::Network("shop.example: timed out".into())).starts_with("shop.example: timed out. Check that"));
    let needs = Error::Needs { module: "One".into(), needs: "Two".into() };
    assert_eq!(told(needs), "One needs other modules: Two. Install those first.");
    assert!(told(Error::Io(Io::from(ErrorKind::StorageFull))).starts_with("The disk is full. Free some space"));
    assert!(told(Error::Io(Io::from(ErrorKind::PermissionDenied))).contains("Let the server write"));
    // What only helps someone reading the log stays there.
    assert_eq!(Error::Io(Io::other("inode 7")).told(), None);
    assert_eq!(told(Error::Invalid("One has no versions yet.".into())), "One has no versions yet.");
}

#[tokio::test(flavor = "multi_thread")]
async fn with_no_server_running_modules_are_updated_and_nothing_is_started() {
    let old = |id| Made { server: ">=0.10.0-alpha <0.11.0", ..made(id, "1.0.0") };
    let new = |id| Made { server: ">=0.10.1", ..made(id, "2.0.0") };
    let s = Server::with(&[old("one"), old("two"), old("three")]).await;
    for id in ["one", "two", "three"] {
        s.install_on(id).await;
    }
    let calm = AfterUpdate::look(s.m.clone()).await.unwrap();
    assert!(!calm.waits().await && calm.standing().await.unwrap().choices.is_empty());
    s.m.stop().await;
    // One is ready for the new server, another asks for more than was agreed to, and the last isn't ready.
    s.shop.offer(&[new("one"), new("two").asks(&["data", "library.read"]), old("three")]);

    let m = Modules::open_still(s.db.clone(), s.data.path(), "0.11.0").await.unwrap();
    let after = AfterUpdate::look(m.clone()).await.unwrap();
    assert!(after.waits().await);
    m.check().await.unwrap();
    let now = after.standing().await.unwrap();
    assert_eq!(now.from.as_deref(), Some(SERVER));
    let seen: Vec<_> = now.choices.iter().map(|c| (c.id.as_str(), c.situation, c.offer.as_deref())).collect();
    assert_eq!(
        seen,
        [
            ("one", Situation::NeedsUpdate, Some("2.0.0")),
            ("three", Situation::NotReady, None),
            ("two", Situation::NeedsUpdate, Some("2.0.0")),
        ]
    );
    assert!(matches!(after.keep_off("one", &by()).await, Err(Error::Invalid(_))), "there's an update to install");

    let got = m.renew("one", &by()).await.unwrap();
    assert_eq!((got.version.as_str(), got.off), ("2.0.0", false));
    let got = m.renew("two", &by()).await.unwrap();
    assert_eq!((got.version.as_str(), got.off), ("2.0.0", true), "nobody agreed to what it asks for now");
    assert!(m.list().await.unwrap().iter().all(|m| m.state.is_none()), "nothing runs");
    let now = after.finish(&by()).await.unwrap();
    assert_eq!(now.left().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["three"]);
    assert_eq!(after.keep_off("three", &by()).await.unwrap().from, None);
    assert!(!after.waits().await);

    // The server starts: what is ready runs, and nothing waits any more, however often it starts.
    let m = open(&s.db, s.data.path(), "0.11.0").await;
    assert!(!AfterUpdate::look(m.clone()).await.unwrap().waits().await);
    assert!(m.get("one").await.unwrap().state.is_some());
    let two = m.get("two").await.unwrap();
    assert!(!two.enabled && two.state.is_none());
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_module_is_installed_again_with_no_server_running() {
    let s = Server::with(&[made("one", "1.0.0").file("LICENSE", "Do as you like.")]).await;
    s.install_on("one").await;
    s.m.stop().await;
    let manifest = s.data.path().join("modules/one/1.0.0/witty.json");
    std::fs::remove_file(&manifest).unwrap();
    let changed = s.data.path().join("modules/one/1.0.0/LICENSE");
    std::fs::write(&changed, "damaged").unwrap();
    let m = Modules::open_still(s.db.clone(), s.data.path(), SERVER).await.unwrap();
    let got = m.renew("one", &by()).await.unwrap();
    assert_eq!((got.version.as_str(), got.off), ("1.0.0", false));
    let now = m.get("one").await.unwrap();
    assert!(manifest.is_file() && now.enabled && now.state.is_none(), "it's whole, on as it was, and nothing runs");
    assert_eq!(std::fs::read_to_string(&changed).unwrap(), "Do as you like.");
    assert!(matches!(m.renew("nothing-here", &by()).await, Err(Error::Invalid(_))));
}

#[tokio::test(flavor = "multi_thread")]
async fn no_fork_gets_in_where_they_are_kept_out() {
    let s = Server::with(&[made("one", "1.0.0")]).await;
    s.install_on("one").await;
    let other = Key::new(s.data.path(), "other.key");
    let send = |version: &'static str, key: &Key| {
        let f = NamedTempFile::new_in(s.data.path()).unwrap();
        made("one", version).pack(f.path(), key);
        f
    };
    // Their store offers it too.
    let theirs = Shop { maker: Key::new(s.data.path(), "third.key"), ..Shop::open().await };
    theirs.offer(&[made("one", "3.0.0")]);
    let store = s.m.add_store(new_store(&theirs), by()).await.unwrap().id;
    let offered = async |m: &Modules| {
        let offer = m.offers().await.unwrap().into_iter().find(|o| o.store == store).unwrap();
        offer.versions[0].refused
    };
    assert_eq!(offered(&s.m).await, None, "a risk to accept, and no more");
    s.m.stop().await;

    let m = open_as(&s.db, s.data.path(), SERVER, true).await;
    assert_eq!(offered(&m).await, Some(Refusal::Fork));
    let everything: BTreeSet<_> = Risk::ALL.into();
    let wanted = Wanted { accept: everything.clone(), store: Some(store.clone()), ..want_version("one", "3.0.0", &[]) };
    assert!(m.plan(wanted).await.is_err(), "nothing makes up for that");
    let refused = m.hold(send("2.0.0", &other)).await.unwrap_err();
    assert!(refused.to_string().contains("someone else than the maker"), "{refused}");
    let held = m.hold(send("1.1.0", &s.shop.maker)).await.unwrap();
    assert_eq!(
        m.install_held(&held.token, everything, &by()).await.unwrap().version,
        "1.1.0",
        "its own maker's goes in"
    );
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn modules_follow_the_settings_for_looking_and_installing() {
    let one = |version| Made { server: ">=0.10.0-alpha <0.11.0", ..made("one", version) };
    let s = Server::with(&[one("1.0.0")]).await;
    s.install_on("one").await;
    let set = async |key: &'static str, value: &'static str| {
        let sql = "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
        s.db.write(move |tx| Ok::<_, Error>(tx.execute(sql, [key, value])?)).await.unwrap();
    };
    assert!(s.m.looks(true).await.unwrap() && !s.m.looks(false).await.unwrap(), "as the server does for its own");
    set("moduleUpdateCheck", "0").await;
    assert!(!s.m.looks(true).await.unwrap());
    set("moduleUpdateCheck", "1").await;
    assert!(s.m.looks(false).await.unwrap());

    s.shop.offer(&[one("1.1.0"), one("1.0.0")]);
    s.m.look_once().await.unwrap();
    assert_eq!(s.version("one").await, "1.0.0", "nobody asked for it");
    set("moduleAutoInstall", "1").await;
    s.m.set_updates("one", Some(true), None, &by()).await.unwrap();
    s.m.look_once().await.unwrap();
    assert_eq!(s.version("one").await, "1.0.0", "a version that was pinned stays");
    s.m.set_updates("one", Some(false), None, &by()).await.unwrap();
    s.m.look_once().await.unwrap();
    assert_eq!(s.version("one").await, "1.1.0");
    assert!(!s.m.waits_for_a_version().await.unwrap());
    s.m.stop().await;

    let m = open(&s.db, s.data.path(), "0.11.0").await;
    assert!(m.waits_for_a_version().await.unwrap(), "it isn't made for this server, and nothing newer is");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_runs_the_computer_can_keep_others_modules_out() {
    let s = Server::with(&[made("one", "1.0.0")]).await;
    s.install_on("one").await;
    s.m.stop().await;

    let setup =
        Setup { only_official: true, launcher: launcher(), command: Some(vec!["none".into()]), ..Setup::default() };
    let m = Modules::open_with(s.db.clone(), s.data.path(), SERVER, setup).await.unwrap();
    let refused = |e: Error| assert!(e.to_string().contains("only this project's own modules"), "{e}");
    // It is still there, for when that changes, and doesn't run.
    assert_eq!(m.get("one").await.unwrap().state, None);
    refused(m.set("one", true, vec!["data".into()], &by()).await.unwrap_err());
    refused(m.add_store(new_store(&s.shop), by()).await.unwrap_err());
    refused(m.preview_store(&s.shop.url(), true).await.unwrap_err());
    m.set_store(&s.store, false, by()).await.unwrap();
    refused(m.set_store(&s.store, true, by()).await.unwrap_err());
    assert!(m.offers().await.unwrap().is_empty());
    let file = tempfile::NamedTempFile::new().unwrap();
    made("two", "1.0.0").pack(file.path(), &s.shop.maker);
    refused(m.install(file.path(), BTreeSet::new(), &by()).await.unwrap_err());
    refused(m.hold(file).await.unwrap_err());
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn modules_follow_the_default_channel_or_their_own() {
    let versions = ["1.2.0-alpha", "1.1.0-beta", "1.0.0"];
    let offer: Vec<Made> = ["one", "two"].iter().flat_map(|id| versions.map(|v| made(id, v))).collect();
    let s = Server::with(&offer).await;
    s.install_on("one").await;
    s.install_on("two").await;
    let quiet = |_: Option<u8>, _: String| {};
    let to = |due: Vec<Due>| due.into_iter().map(|d| format!("{} {}", d.id, d.to)).collect::<Vec<_>>();
    let now = s.m.channels().await.unwrap();
    assert_eq!((now.default, now.modules[0].follows), (Channel::Alpha, Channel::Alpha), "the server's own");
    assert_eq!(s.version("one").await, "1.2.0-alpha");

    // One with its own channel doesn't move with the others.
    assert!(s.m.set_channel("two", Some(Channel::Alpha), &by()).await.unwrap().is_empty());
    assert_eq!(to(s.m.set_default_channel(Channel::Stable, &by()).await.unwrap()), ["one 1.0.0"]);
    let moved = s.m.move_due(&by(), &quiet).await.unwrap();
    assert_eq!(moved.done, [("ONE".to_owned(), "1.0.0".to_owned())]);
    assert_eq!((s.version("one").await.as_str(), s.version("two").await.as_str()), ("1.0.0", "1.2.0-alpha"));
    assert!(s.managed("one").await.latest.is_none(), "what is newer is on other channels");
    assert!(s.m.channels().await.unwrap().modules.iter().all(|m| m.waiting.is_none()));

    // One kept at its version stays when the default changes, and is let go when its own is chosen.
    s.m.set_updates("one", Some(true), None, &by()).await.unwrap();
    assert!(s.m.set_default_channel(Channel::Beta, &by()).await.unwrap().is_empty());
    assert_eq!(to(s.m.set_channel("one", Some(Channel::Alpha), &by()).await.unwrap()), ["one 1.2.0-alpha"]);
    assert!(!s.managed("one").await.pinned);
    // Without its own it follows the default again.
    assert_eq!(to(s.m.set_channel("one", None, &by()).await.unwrap()), ["one 1.1.0-beta"]);
    s.m.look_once().await.unwrap();
    assert_eq!(s.version("one").await, "1.1.0-beta", "it moves by itself");

    // A version is installed from a channel chosen with it, which the module then has.
    let wanted = Wanted { channel: Some(Channel::Stable), ..want("two") };
    assert_eq!(s.install(wanted).await.unwrap().version, "1.0.0");
    let two = s.m.channels().await.unwrap().modules.into_iter().find(|m| m.id == "two").unwrap();
    assert_eq!((two.channel, two.waiting), (Some(Channel::Stable), None));
    s.m.stop().await;
}

/// A build of work in progress, which leads to 1.3.
fn dated(id: &'static str, version: &'static str) -> Made {
    made(id, version).with(json!({"line": "1.3"}))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_catalogue_with_builds_named_by_their_date_is_read() {
    let offer = [
        made("one", "1.2.0-alpha"),
        dated("one", "2026.12.22-testing.2"),
        dated("one", "2026.12.22-testing.1"),
        dated("one", "2026.12.23-nightly.1"),
        made("two", "1.0.0"),
    ];
    let s = Server::with(&offer).await;
    let all = s.m.offers().await.unwrap();
    assert_eq!(all.len(), 2, "the other module is offered too");
    let one: Vec<_> = all[0].versions.iter().map(|v| (v.shown.as_str(), v.channel, v.warnings.len())).collect();
    let expected = [
        ("1.2.0-alpha", Channel::Alpha, 0),
        ("Testing 2026.12.22.2", Channel::Testing, 0),
        ("Testing 2026.12.22.1", Channel::Testing, 0),
        ("Nightly 2026.12.23.1", Channel::Nightly, 0),
    ];
    assert_eq!(one, expected);

    // A server on alpha gets the numbered one, and each of the others once its channel is chosen.
    s.install_on("one").await;
    assert_eq!(s.version("one").await, "1.2.0-alpha");
    for (channel, version) in [(Channel::Testing, "2026.12.22-testing.2"), (Channel::Nightly, "2026.12.23-nightly.1")] {
        let due = s.m.set_channel("one", Some(channel), &by()).await.unwrap();
        assert_eq!(due.iter().map(|d| d.to.as_str()).collect::<Vec<_>>(), [version]);
        s.m.move_due(&by(), &|_, _| {}).await.unwrap();
        assert_eq!(s.version("one").await, version);
    }
    s.m.stop().await;

    // A server that is named by its date itself runs what is made for its release line.
    let m = open(&s.db, s.data.path(), "2026.12.22-testing.1").await;
    assert!(m.get("one").await.unwrap().state.is_some() && !m.managed().await.unwrap()[0].1.needs_update);
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn modules_go_along_with_the_servers_own_channel_until_someone_chooses() {
    let offer: Vec<Made> = ["one", "two"]
        .iter()
        .flat_map(|id| [made(id, "1.2.0-alpha"), made(id, "1.0.0"), dated(id, "2026.12.22-testing.1")])
        .collect();
    let s = Server::with(&offer).await;
    s.install_on("one").await;
    s.install_on("two").await;
    AfterUpdate::look(s.m.clone()).await.unwrap();
    s.m.set_channel("two", Some(Channel::Alpha), &by()).await.unwrap();
    s.m.stop().await;

    let m = open(&s.db, s.data.path(), "2026.12.22-testing.1").await;
    let version = async |m: &Modules, id: &str| m.get(id).await.unwrap().version;
    AfterUpdate::look(m.clone()).await.unwrap();
    assert_eq!(m.channels().await.unwrap().default, Channel::Testing);
    m.move_asked().await.unwrap();
    assert_eq!(version(&m, "one").await, "1.2.0-alpha", "nobody asked for a download");
    m.look_once().await.unwrap();
    assert_eq!(version(&m, "one").await, "2026.12.22-testing.1");
    assert_eq!(version(&m, "two").await, "1.2.0-alpha", "it has a channel of its own");
    // Once a default is chosen, the server's own channel is the server's alone.
    m.set_default_channel(Channel::Testing, &by()).await.unwrap();
    m.stop().await;

    let m = open(&s.db, s.data.path(), SERVER).await;
    AfterUpdate::look(m.clone()).await.unwrap();
    m.look_once().await.unwrap();
    assert_eq!(m.channels().await.unwrap().default, Channel::Testing);
    assert_eq!(version(&m, "one").await, "2026.12.22-testing.1");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_channel_that_was_asked_for_is_tried_again_while_looking_is_off() {
    let s = Server::with(&[made("one", "1.2.0-alpha")]).await;
    s.install_on("one").await;
    assert!(s.m.set_channel("one", Some(Channel::Nightly), &by()).await.unwrap().is_empty());
    let one = s.m.channels().await.unwrap().modules.remove(0);
    assert_eq!(one.waiting.unwrap().1.why, WaitReason::NothingPublished);
    s.shop.offer(&[made("one", "1.3.0-alpha"), dated("one", "2026.12.23-nightly.1")]);
    s.m.move_asked().await.unwrap();
    assert_eq!(s.version("one").await, "2026.12.23-nightly.1");
    // It's there, so nothing is asked for any more.
    s.shop.offer(&[dated("one", "2026.12.24-nightly.1")]);
    s.m.move_asked().await.unwrap();
    assert_eq!(s.version("one").await, "2026.12.23-nightly.1");
    s.m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_waits_where_its_data_cant_go() {
    let format = |n: u32| json!({"data": {"format": n, "migrations": "main"}});
    let new = made("one", "1.1.0-alpha").with(format(2));
    let s = Server::with(&[new.clone(), made("one", "1.0.0").with(format(1))]).await;
    s.install_on("one").await;
    // The store doesn't say what the data has to be, so it's found out once.
    assert_eq!(s.m.set_channel("one", Some(Channel::Stable), &by()).await.unwrap().len(), 1);
    let moved = s.m.move_due(&by(), &|_, _| {}).await.unwrap();
    assert_eq!((moved.waiting, moved.failed.len()), (vec!["ONE".to_owned()], 0));
    assert_eq!(s.version("one").await, "1.1.0-alpha");
    let one = s.m.channels().await.unwrap().modules.remove(0);
    let (channel, wait) = one.waiting.unwrap();
    assert_eq!((one.follows, channel, wait.why), (Channel::Stable, Channel::Stable, WaitReason::NewerData));
    assert!(s.m.move_due(&by(), &|_, _| {}).await.unwrap().waiting.is_empty(), "it isn't tried twice");

    // It moves by itself once a build can open the data.
    s.shop.offer(&[new, made("one", "1.0.1").with(format(2))]);
    s.m.look_once().await.unwrap();
    assert_eq!(s.version("one").await, "1.0.1");
    s.m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_publisher_nobody_knows_is_asked_about_once() {
    let s = Server::new(&[made("one", "1.0.0"), made("two", "1.0.0"), made("three", "1.0.0")]).await;
    let print = wms_modules::fingerprint(&s.shop.maker.1);
    // From a store.
    for wanted in [want("one"), want_version("one", "1.0.0", &[])] {
        let refused = s.m.plan(wanted).await.unwrap_err();
        assert!(refused.to_string().contains(&print), "the key is there to compare: {refused}");
        assert_eq!(risks(refused), [Risk::Publisher]);
    }
    let offer = s.m.offers().await.unwrap().remove(0);
    assert_eq!(offer.versions[0].warnings[0].risk, Risk::Publisher);
    // From a file, either way in.
    let send = |id: &'static str, key: &Key| {
        let f = NamedTempFile::new_in(s.data.path()).unwrap();
        made(id, "1.0.0").pack(f.path(), key);
        f
    };
    let f = send("one", &s.shop.maker);
    assert_eq!(risks(s.m.install(f.path(), BTreeSet::new(), &by()).await.unwrap_err()), [Risk::Publisher]);
    let held = s.m.hold(f).await.unwrap();
    assert_eq!(held.warnings.iter().map(|w| w.risk).collect::<Vec<_>>(), [Risk::Publisher]);
    let refused = s.m.install_held(&held.token, BTreeSet::from([Risk::Key]), &by()).await.unwrap_err();
    assert_eq!(risks(refused), [Risk::Publisher]);
    assert!(s.m.list().await.unwrap().is_empty());

    s.install(want_version("one", "1.0.0", &[Risk::Publisher])).await.unwrap();
    let now = s.managed("one").await;
    assert!(now.accepted.is_empty() && !now.pinned, "it is about the publisher, not the version");
    let line = s.m.audit(Some("one".into()), None, 1).await.unwrap().remove(0);
    assert_eq!((line.what.as_str(), line.detail.as_deref()), ("installed", Some("publisher")));
    // Known from here on, on every way in, even once the module is gone.
    s.m.remove("one", true, &by()).await.unwrap();
    s.install(want("two")).await.unwrap();
    s.m.install(send("three", &s.shop.maker).path(), BTreeSet::new(), &by()).await.unwrap();
    let other = Key::new(s.data.path(), "other.key");
    let refused = s.m.install(send("four", &other).path(), BTreeSet::new(), &by()).await.unwrap_err();
    assert_eq!(risks(refused), [Risk::Publisher]);
    s.m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_was_accepted_is_accepted_for_what_the_module_needs() {
    let needs = made("one", "1.0.0").with(json!({"requires": {"two": "^1.0.0"}}));
    let s = Server::new(&[needs, made("two", "1.0.0")]).await;
    let wanted = Wanted { with_needed: true, ..want_version("one", "1.0.0", &[Risk::Publisher]) };
    s.install(wanted).await.unwrap();
    assert_eq!(s.m.list().await.unwrap().len(), 2);
    s.m.stop().await;
}

/// The same server, on a system with these parts of the box.
async fn on(s: &Server, layers: Layers) -> Modules {
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let command = [&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec();
    let setup = Setup { command: Some(command), layers: Some(layers), ..Setup::default() };
    Modules::open_with(s.db.clone(), s.data.path(), SERVER, setup).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn no_module_starts_without_a_part_of_the_box_nobody_let_go() {
    let s = Server::with(&[made("one", "1.0.0")]).await;
    s.install_on("one").await;
    s.m.waive(&[], &by()).await.unwrap();
    s.m.stop().await;

    let m = on(&s, Layers { sockets: false, packets: false, ..Layers::ALL }).await;
    let why = |i: wms_modules::Installed| i.state.unwrap().1;
    let told = why(m.get("one").await.unwrap());
    // On Windows only a module that uses the whole network needs the last two parts.
    let lacks = if cfg!(windows) { "without: sockets." } else { "sockets, packets" };
    assert!(told.contains(lacks), "on from before, it says why it doesn't run: {told}");
    let on = async || m.set("one", true, vec!["data".into()], &by()).await;
    assert!(matches!(on().await, Err(Error::Unboxed(_))));
    // Another part, or only one of them, doesn't do.
    m.waive(&["files".into(), if cfg!(windows) { "packets" } else { "sockets" }.into()], &by()).await.unwrap();
    let still = if cfg!(windows) { "without: sockets." } else { "without: packets." };
    assert!(matches!(on().await, Err(Error::Unboxed(w)) if w.ends_with(still)));
    assert!(matches!(m.waive(&["everything".into()], &by()).await, Err(Error::Invalid(_))));
    let now = m.waive(&["sockets".into(), "packets".into()], &by()).await.unwrap();
    assert!(now.starts() && now.waived().len() == 2);
    on().await.unwrap();
    let line = m.audit(None, None, 100).await.unwrap().into_iter().find(|l| l.what == "box-waived").unwrap();
    assert_eq!((line.actor.as_deref(), line.detail.as_deref()), (Some("Ada"), Some("sockets packets")));
    // Taken back, it stops at once.
    assert!(!m.waive(&[], &by()).await.unwrap().starts());
    assert!(why(m.get("one").await.unwrap()).contains("lacks parts of the box"));
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn where_there_is_no_box_others_modules_dont_run() {
    let s = Server::with(&[made("one", "1.0.0")]).await;
    s.install_on("one").await;
    s.m.stop().await;
    let m = on(&s, Layers::default()).await;
    assert!(m.box_state().await.unwrap().starts(), "every part was let go");
    let refused = m.set("one", true, vec!["data".into()], &by()).await.unwrap_err();
    assert!(refused.to_string().contains("only modules by this project itself"), "{refused}");
    m.stop().await;
}

#[cfg(any(unix, windows))]
#[tokio::test(flavor = "multi_thread")]
async fn a_module_whose_files_were_changed_isnt_started_until_its_installed_again() {
    let s = Server::with(&[made("one", "1.0.0").file("LICENSE", "Do as you like.")]).await;
    s.install_on("one").await;
    s.m.stop().await;
    // Of the same size, so only its digest tells.
    let changed = s.data.path().join("modules/one/1.0.0/LICENSE");
    std::fs::write(&changed, "Do as we like..").unwrap();
    let m = open(&s.db, s.data.path(), SERVER).await;
    let mut damaged = None;
    for _ in 0..200 {
        damaged = m.managed().await.unwrap().remove(0).1.damaged;
        if damaged.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(damaged.as_deref(), Some("LICENSE was changed"));
    assert!(matches!(m.set("one", true, vec!["data".into()], &by()).await, Err(Error::Damaged(_))));
    let plan = m.plan(want("one")).await.unwrap();
    m.carry_out(plan, &by(), &|_, _| {}).await.unwrap();
    assert_eq!(m.managed().await.unwrap()[0].1.damaged, None);
    let now = m.set("one", true, vec!["data".into()], &by()).await.unwrap();
    assert!(now.enabled && std::fs::read_to_string(&changed).unwrap() == "Do as you like.");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_store_that_goes_back_in_time_isnt_followed() {
    let s = Server::new(&[made("one", "1.1.0")]).await;
    let admin = administrator(&s.db).await;
    let dated = |date: &str| {
        let file = s.shop.path("catalog.json");
        let mut all: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        all["date"] = date.into();
        std::fs::write(&file, all.to_string()).unwrap();
        s.shop.key.sign(&file);
    };
    dated("2026-12-20T00:00:00Z");
    assert_eq!(s.m.check_store(&s.store).await.unwrap().problem, None);
    s.shop.offer(&[made("one", "1.0.0")]);
    dated("2026-12-19T00:00:00Z");
    for _ in 0..2 {
        let looked = s.m.check_store(&s.store).await.unwrap();
        assert!(looked.problem.unwrap().contains("older catalog"));
    }
    assert_eq!(s.m.offers().await.unwrap()[0].versions[0].version, "1.1.0", "the newer one is still used");
    let told = notes(&s.db, admin).await.into_iter().filter(|(title, _)| title.contains("back in time")).count();
    assert_eq!(told, 1, "administrators are told once");
    dated("2026-12-21T00:00:00Z");
    assert_eq!(s.m.check_store(&s.store).await.unwrap().problem, None);
    s.m.stop().await;
}

impl Shop {
    /// The same store as a folder: the catalogue names its packages with `before` in front of their names.
    fn in_folder(&self, before: &str) {
        let file = self.path("catalog.json");
        // The list of withdrawn versions keeps its address: a catalogue names it by a whole one.
        let here = format!("{}/", self.base);
        let text = std::fs::read_to_string(&file).unwrap();
        let parts: Vec<_> = text.split(&here).collect();
        let text = parts.iter().enumerate().fold(String::new(), |mut all, (n, part)| {
            if n > 0 {
                let name = part.split('"').next().unwrap_or_default();
                all.push_str(if name.ends_with(".withdrawn.json") { &here } else { before });
            }
            all.push_str(part);
            all
        });
        std::fs::write(&file, text).unwrap();
        self.key.sign(&file);
    }
}

/// A server told at its start of a store that is a folder, with no other store in use.
async fn open_local(db: &wms_db::Db, data: &Path, folder: &Shop) -> Modules {
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let command = [&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec();
    let local_store = Some(LocalStore { folder: folder.dir.path().to_owned(), key: Some(folder.key.1.clone()) });
    let setup = Setup { launcher: launcher(), command: Some(command), local_store, ..Setup::default() };
    let m = Modules::open_with(db.clone(), data, SERVER, setup).await.unwrap();
    m.set_store(OFFICIAL, false, by()).await.unwrap();
    m
}

fn offered(offers: Vec<wms_modules::Offer>) -> Vec<String> {
    offers.into_iter().map(|o| o.id).collect()
}

#[tokio::test]
async fn a_folder_named_at_the_start_is_a_store() {
    let (shop, data) = (Shop::open().await, tempfile::tempdir().unwrap());
    shop.offer(&[made("one", "1.0.0")]);
    shop.in_folder("");
    let db = wms_db::Db::open(data.path()).unwrap();
    let m = open_local(&db, data.path(), &shop).await;
    assert_eq!(offered(m.offers().await.unwrap()), ["one"]);
    assert_eq!(risks(m.plan(want("one")).await.unwrap_err()), [Risk::Publisher], "asked here as anywhere");
    let plan = m.plan(want_version("one", "1.0.0", &[Risk::Publisher])).await.unwrap();
    m.carry_out(plan, &by(), &|_, _| {}).await.unwrap();
    assert_eq!(m.get("one").await.unwrap().version, "1.0.0");
    assert!(matches!(m.remove_store(LOCAL, by()).await, Err(Error::Invalid(_))), "it's named where it starts");

    // Nobody can name a folder through the calls the web API has.
    let path = shop.dir.path().to_string_lossy().into_owned();
    let sneaked = NewStore { url: path.clone(), ..new_store(&shop) };
    assert!(matches!(m.add_store(sneaked, by()).await, Err(Error::Invalid(_))));
    assert!(matches!(m.preview_store(&path, true).await, Err(Error::Invalid(_))));
    drop(m);

    // Started without it, the store is gone and what came from it stays.
    let m = open(&db, data.path(), SERVER).await;
    assert!(m.stores().await.unwrap().iter().all(|s| s.id != LOCAL));
    assert_eq!(m.get("one").await.unwrap().version, "1.0.0");
}

#[tokio::test]
async fn a_folders_catalogue_and_packages_are_checked_like_any_other() {
    let (shop, data) = (Shop::open().await, tempfile::tempdir().unwrap());
    shop.offer(&[made("one", "1.0.0")]);
    // Named by an address, as `witty catalog add` writes them: the folder's own file is what is read.
    shop.in_folder("https://example.invalid/releases/");
    std::fs::remove_file(shop.path("catalog.json.sig")).unwrap();
    let db = wms_db::Db::open(data.path()).unwrap();
    let m = open_local(&db, data.path(), &shop).await;
    assert!(m.offers().await.unwrap().is_empty(), "an unsigned catalogue offers nothing");
    assert!(m.store(LOCAL).await.unwrap().problem.is_some());

    let other = Key::new(data.path(), "other.key");
    other.sign(&shop.path("catalog.json"));
    let look = m.check_store(LOCAL).await.unwrap();
    assert!(look.problem.is_some(), "signed with another key");
    assert!(m.offers().await.unwrap().is_empty());

    shop.key.sign(&shop.path("catalog.json"));
    assert_eq!(m.check_store(LOCAL).await.unwrap().problem, None);
    let package = shop.path("one-1.0.0.wmod");
    let mut bytes = std::fs::read(&package).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    std::fs::write(&package, bytes).unwrap();
    let plan = m.plan(want_version("one", "1.0.0", &[Risk::Publisher])).await.unwrap();
    let refused = m.carry_out(plan, &by(), &|_, _| {}).await;
    assert!(matches!(refused, Err(Error::Package(_))), "a changed package is refused");
    assert!(m.get("one").await.is_err());
}

#[tokio::test]
async fn a_folder_that_goes_back_in_time_isnt_followed() {
    let (shop, data) = (Shop::open().await, tempfile::tempdir().unwrap());
    let dated = |version: &'static str, date: &str| {
        shop.offer(&[made("one", version)]);
        shop.in_folder("");
        let file = shop.path("catalog.json");
        let mut all: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        all["date"] = date.into();
        std::fs::write(&file, all.to_string()).unwrap();
        shop.key.sign(&file);
    };
    dated("1.1.0", "2026-12-20T00:00:00Z");
    let db = wms_db::Db::open(data.path()).unwrap();
    let m = open_local(&db, data.path(), &shop).await;
    assert_eq!(m.store(LOCAL).await.unwrap().problem, None);
    dated("1.0.0", "2026-12-19T00:00:00Z");
    assert!(m.check_store(LOCAL).await.unwrap().problem.unwrap().contains("older catalog"));
    drop(m);
    // Nor when the server starts again.
    let m = open_local(&db, data.path(), &shop).await;
    assert!(m.store(LOCAL).await.unwrap().problem.unwrap().contains("older catalog"));
    assert_eq!(m.offers().await.unwrap()[0].versions[0].version, "1.1.0");
}

#[tokio::test]
async fn a_store_that_cant_be_reached_says_so_and_what_is_installed_stays() {
    let s = Server::with(&[made("one", "1.0.0")]).await;
    s.install_on("one").await;
    let list = s.shop.path("catalog.json");
    let kept = std::fs::read(&list).unwrap();
    std::fs::remove_file(&list).unwrap();
    let look = s.m.check_store(&s.store).await.unwrap();
    assert!(look.problem.unwrap().contains("has nothing at"), "the store answers 404, and that is said");
    assert_eq!(s.version("one").await, "1.0.0");
    s.managed("one").await;
    assert_eq!(offered(s.m.offers().await.unwrap()), ["one"], "the last catalogue read is still offered");

    // With none ever kept, the answer still lists what is installed.
    std::fs::remove_dir_all(s.data.path().join("module-stores").join(&s.store)).unwrap();
    assert!(s.m.offers().await.unwrap().is_empty());
    s.managed("one").await;
    assert!(s.m.stores().await.unwrap().iter().any(|x| x.id == s.store && x.problem.is_some()));

    std::fs::write(&list, kept).unwrap();
    assert_eq!(s.m.check_store(&s.store).await.unwrap().problem, None, "trying again reads it");
}
