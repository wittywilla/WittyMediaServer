// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's side of rooms, with rooms that only say they are there. The module is this test program, started again.

#![allow(clippy::unwrap_used)]

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use axum::{body::Body, http::Request};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::Semaphore,
};

#[allow(dead_code, reason = "each test program uses what it needs")]
#[path = "support/run.rs"]
mod run;
#[path = "support/package.rs"]
mod support;

use run::{House, code, until};
use support::{manifest, package};
use witty::{
    Cx, Module, Problem,
    web::{Json, Router, get},
};
use witty_api::{
    host::{
        HostClient, ItemFile, ListStoreParams, NativeFile, PutStoreParams, RoomEnded, RoomEndedWhy, RoomRead,
        RoomStart, RoomStarted, RoomSupport, RoomWrite, StorePut,
    },
    module::{Event, Person},
};
use wms_modules::{
    Actor, Answer, Found, Library, Modules, Place, Setup,
    host_api::Item,
    rooms::{Doing, Ended, Facts, Find, Finder, MOST_ROOMS, Making, Owner, Rooms},
};

/// Not a test: the module. It keeps each end of a room it hears of in its store.
#[tokio::test]
async fn child() {
    if std::env::var(witty_api::wire::env::PROCESS).is_err() {
        return;
    }
    async fn record(cx: Cx, e: Event) -> Result<(), Problem> {
        let key = format!("got/{}", e.id);
        cx.host().put_store(&key, &PutStoreParams::default(), &StorePut { value: e.data }).await?;
        Ok(())
    }
    async fn hello(cx: Cx) -> Json<Value> {
        let name = cx.person().map(|p| p.name.clone()).unwrap_or_default();
        if name == "crash" {
            std::process::exit(3);
        }
        Json(match name.strip_prefix("open ") {
            Some(channel) => json!(talk(channel).await),
            None => json!({}),
        })
    }
    let _ = Module::new().routes(Router::new().route("/hello", get(hello))).event("room.ended", record).run().await;
}

/// What a room answers to `hello` on its channel, and whether anything can be made beside the channel.
async fn talk(channel: &str) -> (String, bool) {
    let beside = Path::new(channel).with_extension("other");
    let made = std::fs::write(&beside, "x").is_ok();
    #[cfg(unix)]
    let made = made || std::os::unix::net::UnixListener::bind(&beside).is_ok();
    let said = async {
        let mut c = witty_api::socket::connect(channel).await?;
        c.write_all(b"hello").await?;
        c.shutdown().await?;
        let mut said = String::new();
        c.read_to_string(&mut said).await.map(|_| said)
    };
    (said.await.unwrap_or_else(|e| format!("{e}")), made)
}

/// Rooms that only say they are there. Each start looks for what it names, and waits for a turn.
struct Fake {
    dir: PathBuf,
    ended: Ended,
    /// Each room that is there, by its id: its module, and what is known of it.
    there: Mutex<BTreeMap<String, (String, Facts)>>,
    made: Mutex<usize>,
    /// What each start found.
    found: Mutex<Vec<PathBuf>>,
    turns: Semaphore,
}

impl Fake {
    fn over(&self, id: &str, why: RoomEndedWhy) {
        let module = self.there.lock().unwrap().remove(id);
        if let Some((module, _)) = module {
            (self.ended)(&module, RoomEnded { id: id.into(), why, ..Default::default() });
        }
    }

    fn there(&self) -> Vec<String> {
        self.there.lock().unwrap().keys().cloned().collect()
    }
}

impl Rooms for Fake {
    fn support(&self) -> Doing<'_, RoomSupport> {
        Box::pin(async { RoomSupport { available: true, ..Default::default() } })
    }

    fn start<'a>(&'a self, o: &'a Owner, find: &'a Finder, b: RoomStart) -> Doing<'a, Result<RoomStarted, Problem>> {
        Box::pin(async move {
            assert!(o.rooms.contains_key(&b.room) && o.package.join("witty.json").is_file());
            for r in &b.read {
                let path = match (&r.item, &r.native) {
                    (Some(item), _) => find.item(item, r.file.unwrap_or(0)).await?,
                    (_, Some(name)) => {
                        let (path, sum) = find.native(name).await?;
                        assert_eq!(sum[..], Sha256::digest(std::fs::read(&path).unwrap())[..]);
                        path
                    }
                    _ => continue,
                };
                self.found.lock().unwrap().push(path);
            }
            self.turns.acquire().await.unwrap().forget();
            let id = {
                let mut made = self.made.lock().unwrap();
                *made += 1;
                format!("room-{made}")
            };
            let listed = &o.rooms[&b.room];
            let most = |asked: Option<i64>, listed: u64| asked.map_or(listed, |a| u64::try_from(a).unwrap());
            let facts = Facts {
                id: id.clone(),
                since: jiff::Timestamp::now(),
                memory_mb: most(b.memory_mb, listed.memory_mb),
                seconds: most(b.seconds, listed.seconds),
                gpu: b.gpu == Some(true),
            };
            self.there.lock().unwrap().insert(id.clone(), (o.module.clone(), facts));
            if b.args.iter().any(|a| a == "at-once") {
                self.over(&id, RoomEndedWhy::Ended);
            }
            Ok(RoomStarted { id, ..Default::default() })
        })
    }

    fn stop<'a>(&'a self, module: &'a str, id: &'a str) -> Doing<'a, Result<(), Problem>> {
        Box::pin(async move {
            if self.there.lock().unwrap().get(id).is_none_or(|(m, _)| m != module) {
                return Err(Problem::new(404, "WM4001", "It isn't there", "there is no such room"));
            }
            self.over(id, RoomEndedWhy::Stopped);
            Ok(())
        })
    }

    fn list(&self) -> Vec<Facts> {
        self.there.lock().unwrap().values().map(|(_, facts)| facts.clone()).collect()
    }

    fn end<'a>(&'a self, module: &'a str) -> Doing<'a, ()> {
        Box::pin(async move {
            let its: Vec<String> =
                self.there.lock().unwrap().iter().filter(|(_, (m, _))| m == module).map(|(id, _)| id.clone()).collect();
            its.iter().for_each(|id| self.over(id, RoomEndedWhy::Module));
        })
    }

    fn folder(&self, module: &str) -> std::io::Result<PathBuf> {
        let folder = self.dir.join(module);
        std::fs::create_dir_all(&folder)?;
        Ok(folder)
    }
}

/// Modules with such rooms, with `turns` for starts.
async fn open(dir: &Path, turns: usize) -> (Modules, Arc<Fake>) {
    let db = wms_db::Db::open(&dir.join("data")).unwrap();
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let command = [&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec();
    let made: Arc<Mutex<Option<Arc<Fake>>>> = Arc::default();
    let keeps = made.clone();
    let rooms = Making::new(move |dir, ended| {
        let fake = Arc::new(Fake {
            dir,
            ended,
            there: Mutex::default(),
            made: Mutex::default(),
            found: Mutex::default(),
            turns: Semaphore::new(turns),
        });
        *keeps.lock().unwrap() = Some(fake.clone());
        fake
    });
    let setup = Setup { command: Some(command), rooms, ..Setup::default() };
    let m = Modules::open_with(db, &dir.join("data"), "0.10.0-alpha", setup).await.unwrap();
    let fake = made.lock().unwrap().clone().unwrap();
    (m, fake)
}

const ASKS: [(&str, bool); 5] =
    [("store", true), ("rooms.run", true), ("data", true), ("media.read", true), ("native.run", true)];

/// A module with a room, on and running, with these permissions.
async fn on(m: &Modules, dir: &Path, id: &str, grants: &[&str], native: &[u8]) -> HostClient {
    with(m, dir, id, grants, native, json!({"package": "main"})).await
}

/// The same, with this program in the room.
async fn with(m: &Modules, dir: &Path, id: &str, grants: &[&str], native: &[u8], program: Value) -> HostClient {
    let sum: String = Sha256::digest(native).iter().map(|b| format!("{b:02x}")).collect();
    let list = json!([{"name": "core", "sha256": sum, "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
        "kind": "program", "size": native.len()}]);
    let room = json!({"program": program, "atOnce": 16, "memoryMb": 512, "seconds": 60,
        "why": "It reads files nobody can vouch for."});
    let more = json!({"rooms": {"decoder": room}, "native": "native.json",
        "events": {"subscribe": [{"type": "room.ended"}]}, "extends": {"scan": {"libraryKinds": ["movies"], "process": "main"}}});
    m.install_trusted(&package(dir, &manifest(id, &ASKS, more), &[("native.json", list)]), &Actor::default())
        .await
        .unwrap();
    grant(m, id, grants).await
}

async fn grant(m: &Modules, id: &str, grants: &[&str]) -> HostClient {
    m.set(id, true, grants.iter().map(|g| (*g).to_owned()).collect(), &Actor::default()).await.unwrap();
    // Asked for something, it runs.
    ask(m, id, "sam").await.unwrap();
    m.host_client(id, None).unwrap()
}

async fn ask(m: &Modules, id: &str, name: &str) -> Result<(), Problem> {
    let who = Person { id: "2".into(), name: name.into(), ..Default::default() };
    m.request(id, Some(who), None, Request::get("/hello").body(Body::empty()).unwrap()).await.map(drop)
}

fn start() -> RoomStart {
    RoomStart { room: "decoder".into(), ..Default::default() }
}

fn reads(r: RoomRead) -> RoomStart {
    RoomStart { read: vec![r], ..start() }
}

/// The ends of rooms the module heard of.
async fn heard(h: &HostClient) -> Vec<(String, String)> {
    let q = ListStoreParams { prefix: Some("got/".into()), cursor: None };
    let all = h.list_store(&q).await.unwrap().entries;
    let word = |v: &Value, k: &str| v[k].as_str().unwrap().to_owned();
    let mut all: Vec<_> = all.iter().map(|e| (word(&e.value, "id"), word(&e.value, "why"))).collect();
    all.sort();
    all
}

async fn hears(h: &HostClient, n: usize) -> Vec<(String, String)> {
    until("the module to hear of it", || async { Some(heard(h).await).filter(|a| a.len() >= n) }).await
}

fn pair(id: &str, why: &str) -> (String, String) {
    (id.into(), why.into())
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_permission_nothing_starts() {
    let dir = tempfile::tempdir().unwrap();
    let (m, fake) = open(dir.path(), 100).await;
    let h = on(&m, dir.path(), "player", &["data"], b"core").await;
    assert_eq!(code(h.get_room_support().await), "WM2003");
    assert_eq!(code(h.start_room(&start()).await), "WM2003");
    assert_eq!(code(h.stop_room("room-1").await), "WM2003");
    assert!(fake.there().is_empty());
    m.stop().await;
}

/// The host kit's own rooms, and a module in its box: it talks to a program of its native files through the channel, and
/// has no other way into the folder that is in.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_module_in_its_box_talks_to_a_program_in_a_closed_room() {
    let dir = tempfile::tempdir().unwrap();
    let base = dunce::canonicalize(dir.path()).unwrap();
    let (_, m) = run::open(&base).await;
    let cat = std::fs::read("/bin/cat").unwrap();
    let program = json!({"native": "core"});
    let h = with(&m, &base, "player", &["rooms.run", "store", "data", "native.run"], &cat, program).await;
    let support = h.get_room_support().await.unwrap();
    assert_eq!(support.available, support.missing.is_empty());
    assert_eq!(code(h.start_room(&start()).await), "WM4067", "not accepted yet");
    let folder = base.join("data/module-data/player");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("core"), &cat).unwrap();
    h.verify_native(&NativeFile { file: "core".into() }).await.unwrap();
    let started = h.start_room(&start()).await;
    // Where a part is missing nothing starts. A Mac ends a copy of its own programs, so only Linux has one that runs.
    if !support.available {
        assert_eq!(code(started), "WM4066");
        assert!(m.rooms().is_empty());
    } else if cfg!(target_os = "linux") {
        let room = started.unwrap();
        assert_eq!(m.rooms().len(), 1);
        let who = Person { id: "2".into(), name: format!("open {}", room.channel), ..Default::default() };
        let asked = Request::get("/hello").body(Body::empty()).unwrap();
        let answer = m.request("player", Some(who), None, asked).await.unwrap();
        let body = axum::body::to_bytes(Body::new(answer.into_body()), 4096).await.unwrap();
        let (said, made): (String, bool) = serde_json::from_slice(&body).unwrap();
        assert_eq!((said.as_str(), made), ("hello", false));
        assert_eq!(hears(&h, 1).await, [pair(&room.id, "ended")]);
        assert!(m.rooms().is_empty());
    }
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_stops_only_its_own_rooms_and_hears_of_each_end_once() {
    let dir = tempfile::tempdir().unwrap();
    let (m, fake) = open(dir.path(), 100).await;
    let one = on(&m, dir.path(), "one", &["rooms.run", "store"], b"core").await;
    let two = on(&m, dir.path(), "two", &["rooms.run", "store"], b"core").await;
    let first = one.start_room(&RoomStart { seconds: Some(5), ..start() }).await.unwrap().id;
    let second = two.start_room(&start()).await.unwrap().id;
    let seen: Vec<_> = m.rooms().into_iter().map(|r| (r.module, r.room, r.memory_mb, r.seconds)).collect();
    assert_eq!(seen, [("one".into(), "decoder".into(), 512, 5), ("two".into(), "decoder".into(), 512, 60)]);

    assert_eq!(two.stop_room(&first).await.unwrap_err().status, 404, "another module's");
    assert_eq!(fake.there().len(), 2);
    one.stop_room(&first).await.unwrap();
    assert_eq!(one.stop_room(&first).await.unwrap_err().status, 404, "gone");
    assert_eq!(hears(&one, 1).await, [pair(&first, "stopped")]);
    // Said again, it is nothing new.
    (fake.ended)("one", RoomEnded { id: first.clone(), ..Default::default() });

    assert!(!m.end_room(&first, &Actor::default()).await.unwrap());
    assert!(m.end_room(&second, &Actor(Some("ada".into()))).await.unwrap());
    assert_eq!(hears(&two, 1).await, [pair(&second, "stopped")]);

    // One that ends before its start is answered.
    let quick = one.start_room(&RoomStart { args: vec!["at-once".into()], ..start() }).await.unwrap().id;
    assert_eq!(hears(&one, 2).await, [pair(&first, "stopped"), pair(&quick, "ended")]);
    assert!(m.rooms().is_empty());
    assert_eq!((heard(&one).await.len(), heard(&two).await.len()), (2, 1), "each its own, and once");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rooms_end_with_the_module_its_process_and_the_permission() {
    let dir = tempfile::tempdir().unwrap();
    let (m, fake) = open(dir.path(), 100).await;
    let h = on(&m, dir.path(), "player", &["rooms.run", "store"], b"core").await;
    let other = on(&m, dir.path(), "other", &["rooms.run", "store"], b"core").await;
    let stays = other.start_room(&start()).await.unwrap().id;

    // Turned off.
    let first = h.start_room(&start()).await.unwrap().id;
    m.set("player", false, vec!["rooms.run".into()], &Actor::default()).await.unwrap();
    assert_eq!(fake.there(), [stays.clone()], "gone before the module counts as off");
    assert_eq!(m.rooms().len(), 1);
    // It hears of it when it is on again.
    let h = grant(&m, "player", &["rooms.run", "store"]).await;
    assert_eq!(hears(&h, 1).await, [pair(&first, "module")]);

    // Its process stops by itself.
    let second = h.start_room(&start()).await.unwrap().id;
    assert!(ask(&m, "player", "crash").await.is_err());
    until("the room to end", || async { (!fake.there().contains(&second)).then_some(()) }).await;
    until("the module to run again", || async { ask(&m, "player", "sam").await.ok() }).await;
    assert_eq!(hears(&h, 2).await, [pair(&first, "module"), pair(&second, "module")]);

    // The permission is taken away.
    h.start_room(&start()).await.unwrap();
    let h = grant(&m, "player", &[]).await;
    assert_eq!(fake.there(), [stays]);
    assert_eq!(code(h.start_room(&start()).await), "WM2003");

    // The server stops.
    m.stop().await;
    assert!(fake.there().is_empty() && m.rooms().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_room_begun_for_a_module_that_stops_meanwhile_is_ended() {
    let dir = tempfile::tempdir().unwrap();
    let (m, fake) = open(dir.path(), 0).await;
    let h = on(&m, dir.path(), "player", &["rooms.run", "store"], b"core").await;
    let starting = tokio::spawn(async move { h.start_room(&start()).await });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let (off, by) = (m.clone(), Actor::default());
    let stopping = tokio::spawn(async move { off.set("player", false, vec![], &by).await.map(drop) });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    fake.turns.add_permits(1);
    assert!(starting.await.unwrap().is_err());
    stopping.await.unwrap().unwrap();
    assert_eq!(*fake.made.lock().unwrap(), 1, "it was started");
    assert!(fake.there().is_empty() && m.rooms().is_empty(), "and ended again");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn all_modules_share_one_most_and_a_failed_start_gives_its_place_back() {
    let dir = tempfile::tempdir().unwrap();
    let (m, fake) = open(dir.path(), 1000).await;
    let one = on(&m, dir.path(), "one", &["rooms.run", "store"], b"core").await;
    let two = on(&m, dir.path(), "two", &["rooms.run", "store"], b"core").await;
    for _ in 0..MOST_ROOMS + 1 {
        let bad = reads(RoomRead { item: Some("1".into()), ..Default::default() });
        assert_eq!(code(one.start_room(&bad).await), "WM4067", "without media.read");
    }
    let all: Vec<_> = (0..MOST_ROOMS + 8)
        .map(|n| {
            let h = if n % 2 == 0 { one.clone() } else { two.clone() };
            tokio::spawn(async move { h.start_room(&start()).await })
        })
        .collect();
    let mut refused = Vec::new();
    for started in all {
        refused.extend(started.await.unwrap().err().map(|p| (p.status, p.code)));
    }
    assert_eq!(refused, vec![(409, "WM4068".to_owned()); 8]);
    assert_eq!((fake.there().len(), m.rooms().len()), (MOST_ROOMS, MOST_ROOMS));
    m.stop().await;
}

/// Items by their id: a film, one inside an image, and one that is somewhere else.
struct Shelf(PathBuf);

impl Library for Shelf {
    fn item<'a>(&'a self, id: &'a str, person: Option<&'a Person>) -> Answer<'a, Option<Found>> {
        let place = match id {
            "1" => Some(Place { path: self.0.join("films/one.mkv"), offset: 0 }),
            "2" => Some(Place { path: self.0.join("films/one.mkv"), offset: 2048 }),
            "3" => Some(Place { path: self.0.join("secret"), offset: 0 }),
            _ => None,
        };
        // Whoever has limits sees none of them.
        let place = place.filter(|_| !person.is_some_and(|p| p.limited));
        let item = Item { id: id.into(), library: "1".into(), files: vec![ItemFile::default()], ..Default::default() };
        Box::pin(async move { Ok(place.map(|p| Found { item, places: vec![p], ..Default::default() })) })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_room_gets_only_files_the_module_may_have_itself() {
    let dir = tempfile::tempdir().unwrap();
    let base = dunce::canonicalize(dir.path()).unwrap();
    std::fs::create_dir_all(base.join("films")).unwrap();
    std::fs::write(base.join("films/one.mkv"), "film").unwrap();
    std::fs::write(base.join("secret"), "secret").unwrap();
    let (m, fake) = open(&base, 100).await;
    let films = Mutex::new(Some(base.join("films").to_string_lossy().into_owned()));
    m.set_server(Arc::new(House { films, ..House::default() })).unwrap();
    m.set_library(Arc::new(Shelf(base.clone()))).unwrap();
    let h = on(&m, &base, "player", &["rooms.run", "data", "media.read", "native.run"], b"core").await;
    let item = |id: &str, file: Option<i64>| reads(RoomRead { item: Some(id.into()), file, ..Default::default() });
    let native = |name: &str| reads(RoomRead { native: Some(name.into()), ..Default::default() });
    let data = || reads(RoomRead { data: Some("a".into()), ..Default::default() });

    h.start_room(&item("1", None)).await.unwrap();
    assert_eq!(fake.found.lock().unwrap().pop(), Some(base.join("films").join("one.mkv")));
    for (bad, why) in [
        (item("1", Some(1)), "no such file"),
        (item("2", None), "inside an image"),
        (item("3", None), "outside the module's libraries"),
        (item("4", None), "no such item"),
        (native("core"), "not accepted yet"),
        (native("../core"), "no name"),
    ] {
        assert_eq!(code(h.start_room(&bad).await), "WM4067", "{why}");
    }
    let kept = Person { id: "2".into(), name: "sam".into(), limited: true, ..Default::default() };
    let for_sam = m.host_client("player", Some(kept)).unwrap();
    assert_eq!(code(for_sam.start_room(&item("1", None)).await), "WM4067", "the person may not see it");

    let folder = base.join("data/module-data/player");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("core"), "core").unwrap();
    h.verify_native(&NativeFile { file: "core".into() }).await.unwrap();
    h.start_room(&native("core")).await.unwrap();
    h.start_room(&data()).await.unwrap();

    // Without the permissions for them, none of it, whatever is still there.
    let h = grant(&m, "player", &["rooms.run", "store"]).await;
    let write = RoomStart { write: Some(RoomWrite { data: "a".into() }), ..start() };
    for bad in [item("1", None), native("core"), data(), write] {
        assert_eq!(code(h.start_room(&bad).await), "WM4067");
    }
    m.stop().await;
}
