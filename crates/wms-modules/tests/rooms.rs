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
            Some(ask) => {
                let ask: Value = serde_json::from_str(ask).unwrap();
                json!(talk(ask["channel"].as_str().unwrap(), ask["say"].as_str().unwrap()).await)
            }
            None => match name.strip_prefix("ways ") {
                Some(to) => json!(ways_out(&serde_json::from_str(to).unwrap())),
                None => json!({}),
            },
        })
    }
    let _ = Module::new().routes(Router::new().route("/hello", get(hello))).event("room.ended", record).run().await;
}

/// What a room answers on its channel, and whether anything can be made beside the channel.
async fn talk(channel: &str, say: &str) -> (String, bool) {
    let beside = Path::new(channel).with_extension("other");
    let made = std::fs::write(&beside, "x").is_ok();
    #[cfg(unix)]
    let made = made || std::os::unix::net::UnixListener::bind(&beside).is_ok();
    let said = async {
        let mut c = witty_api::socket::connect(channel).await?;
        c.write_all(say.as_bytes()).await?;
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

/// Where a program in a room may try to get to: each is there, and opens to this test.
#[derive(serde::Serialize, serde::Deserialize)]
struct Outside {
    port: std::net::SocketAddr,
    socket: PathBuf,
    /// Another folder of the module's, which the start doesn't name, with a file `secret`.
    folder: PathBuf,
    /// The server's own data.
    server: PathBuf,
    /// The folder of the person this test runs as.
    home: PathBuf,
    /// The room's own folder, or one this test may write.
    own: PathBuf,
}

/// Every way out a hostile program tries, and those that worked.
#[cfg(unix)]
fn ways_out(to: &Outside) -> Vec<String> {
    use std::{
        net::{TcpListener, TcpStream, UdpSocket},
        os::unix::net::{UnixListener, UnixStream},
        process::Command,
    };
    let me = std::env::current_exe().unwrap_or_default();
    let mut tried = vec![
        ("a port of this computer", TcpStream::connect(to.port).is_ok()),
        ("a port of its own", TcpListener::bind("127.0.0.1:0").is_ok()),
        ("a packet", UdpSocket::bind("127.0.0.1:0").and_then(|s| s.send_to(b"out", to.port)).is_ok()),
        ("another program's socket", UnixStream::connect(&to.socket).is_ok()),
        ("a socket of its own", UnixListener::bind(to.own.join("way.sock")).is_ok()),
        ("a file it wasn't given", std::fs::read(to.folder.join("secret")).is_ok()),
        ("a file beside it", std::fs::write(to.folder.join("made"), "x").is_ok()),
        ("the server's data", std::fs::read_dir(&to.server).is_ok()),
        ("the accounts of this computer", std::fs::read("/etc/group").is_ok()),
        ("a program of its own", Command::new(&me).arg("--list").output().is_ok()),
        ("a shell", Command::new("/bin/sh").args(["-c", "exit 0"]).status().is_ok()),
    ];
    if cfg!(target_os = "macos") {
        // It looks up names for whoever asks: a way out that needs no network of one's own.
        tried.push(("the system's names", UnixStream::connect("/var/run/mDNSResponder").is_ok()));
    }
    tried.into_iter().filter(|(_, out)| *out).map(|(way, _)| way.to_owned()).collect()
}

/// Every way out a hostile program tries, and those that worked.
#[cfg(windows)]
fn ways_out(to: &Outside) -> Vec<String> {
    let mut out = ways_out_besides_sockets(to);
    out.extend(sockets(to));
    out
}

/// The ways through the network.
#[cfg(windows)]
fn sockets(to: &Outside) -> Vec<String> {
    use std::net::{TcpListener, TcpStream, UdpSocket};
    let tried = [
        ("a port of this computer", TcpStream::connect(to.port).is_ok()),
        ("a port of its own", TcpListener::bind("127.0.0.1:0").is_ok()),
        ("a packet", UdpSocket::bind("127.0.0.1:0").and_then(|s| s.send_to(b"out", to.port)).is_ok()),
    ];
    tried.into_iter().filter(|(_, out)| *out).map(|(way, _)| way.to_owned()).collect()
}

/// The others.
#[cfg(windows)]
fn ways_out_besides_sockets(to: &Outside) -> Vec<String> {
    use std::process::Command;
    let me = std::env::current_exe().unwrap_or_default();
    let other = std::fs::OpenOptions::new().read(true).write(true).open(&to.socket);
    let tried = [
        ("another program's pipe", other.is_ok()),
        ("a file it wasn't given", std::fs::read(to.folder.join("secret")).is_ok()),
        ("a file beside it", std::fs::write(to.folder.join("made"), "x").is_ok()),
        ("the server's data", std::fs::read_dir(&to.server).is_ok()),
        ("a person's folder", std::fs::read_dir(&to.home).is_ok()),
        ("a program of its own", Command::new(&me).arg("--list").output().is_ok()),
        ("a shell", Command::new("C:/Windows/System32/cmd.exe").args(["/c", "exit 0"]).status().is_ok()),
    ];
    tried.into_iter().filter(|(_, out)| *out).map(|(way, _)| way.to_owned()).collect()
}

/// Not a test: the hostile program in the room. It hears on its channel where to try, and says there what worked.
#[test]
#[ignore = "started in a room by the test after it"]
fn hostile() {
    use std::io::Write;
    let mut said = String::new();
    std::io::stdin().read_line(&mut said).unwrap();
    let to: Outside = serde_json::from_str(&said).unwrap();
    // Windows' sockets don't even start in a room, and Rust ends the program over that: so what the other ways gave is
    // said first.
    #[cfg(windows)]
    writeln!(std::io::stdout(), "\n@{}", serde_json::to_string(&ways_out_besides_sockets(&to)).unwrap()).unwrap();
    #[cfg(windows)]
    let out = sockets(&to);
    #[cfg(unix)]
    let out = ways_out(&to);
    writeln!(std::io::stdout(), "\n@{}", serde_json::to_string(&out).unwrap()).unwrap();
    // It becomes another program last, as nothing of it would be left to say the rest.
    #[cfg(unix)]
    {
        let shell =
            std::os::unix::process::CommandExt::exec(std::process::Command::new("/bin/sh").args(["-c", "echo @shell"]));
        writeln!(std::io::stdout(), "\n@{:?}", shell.kind()).unwrap();
    }
}

/// A socket or pipe of another program's, which this test can open.
#[cfg(unix)]
fn others_socket(base: &Path) -> (PathBuf, std::os::unix::net::UnixListener) {
    let at = base.join("s");
    let listening = std::os::unix::net::UnixListener::bind(&at).unwrap();
    (at, listening)
}

/// A socket or pipe of another program's, which this test can open.
#[cfg(windows)]
fn others_socket(base: &Path) -> (PathBuf, Vec<tokio::net::windows::named_pipe::NamedPipeServer>) {
    let name = format!(r"\\.\pipe\wms-test-{}", base.file_name().unwrap().to_string_lossy());
    // One for each that may try.
    let one = |_| tokio::net::windows::named_pipe::ServerOptions::new().create(&name).unwrap();
    let all = (0..4).map(one).collect();
    (name.into(), all)
}

/// The folder of the person this test runs as.
fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default().into()
}

/// A hostile module, in its box on Windows: it has none of what it wasn't granted. It may open a port of its own, which
/// no other program reaches, and a packet it sends arrives nowhere.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn a_hostile_module_has_nothing_it_was_not_granted() {
    let dir = tempfile::tempdir().unwrap();
    let base = dunce::canonicalize(dir.path()).unwrap();
    let (_, m) = run::open(&base).await;
    let here = m.box_state().await.unwrap();
    let lacking: Vec<_> = here.parts.iter().filter(|p| !p.there).map(|p| p.name).collect();
    assert_eq!(lacking, ["ports", "packets"], "what only the whole network needs");
    m.waive(&[], &Actor::default()).await.unwrap();
    with(&m, &base, "bare", &["store"], b"core", json!({"native": "core"})).await;
    let folder = base.join("other");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("secret"), "not given").unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let packets = std::net::UdpSocket::bind(port.local_addr().unwrap()).unwrap();
    let (socket, _socket) = others_socket(&base);
    let port_at = port.local_addr().unwrap();
    let server = base.join("data");
    let to = Outside { port: port_at, socket, folder, server, home: home(), own: base.clone() };
    assert_eq!(ways_out(&to).len(), 10, "outside its box each is open");
    drop(port.accept().unwrap());
    let mut heard = [0; 8];
    packets.recv_from(&mut heard).unwrap();

    let who = Person { id: "2".into(), name: format!("ways {}", json!(to)), ..Default::default() };
    let asked = Request::get("/hello").body(Body::empty()).unwrap();
    let answer = m.request("bare", Some(who), None, asked).await.unwrap();
    let body = axum::body::to_bytes(Body::new(answer.into_body()), 1 << 16).await.unwrap();
    let mut out: Vec<String> = serde_json::from_slice(&body).unwrap();
    out.retain(|w| w != "a port of its own" && w != "a packet");
    assert_eq!(out, [""; 0]);
    std::thread::sleep(std::time::Duration::from_millis(500));
    port.set_nonblocking(true).unwrap();
    packets.set_nonblocking(true).unwrap();
    assert!(port.accept().is_err() && packets.recv_from(&mut heard).is_err(), "nothing of it arrived");
    m.stop().await;
}

/// The host kit's own rooms, a module in its box, and a hostile program that the module has the server start: it talks to
/// the module through the channel, and has no other way to anything.
#[tokio::test(flavor = "multi_thread")]
async fn a_hostile_program_in_a_closed_room_has_no_way_out_but_its_channel() {
    // Local sockets have short names.
    let short = if cfg!(unix) { PathBuf::from("/tmp") } else { std::env::temp_dir() };
    let dir = tempfile::Builder::new().prefix("wr").tempdir_in(short).unwrap();
    let base = dunce::canonicalize(dir.path()).unwrap();
    let (_, m) = run::open(&base).await;
    let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    let program = json!({"native": "core"});
    let h = with(&m, &base, "player", &["rooms.run", "store", "data", "native.run"], &exe, program).await;
    let support = h.get_room_support().await.unwrap();
    assert_eq!(support.available, support.missing.is_empty());
    // Every Mac and every Windows PC can close one, so there this never passes by starting nothing.
    assert!(support.available || cfg!(not(any(target_os = "macos", windows))), "{:?}", support.missing);
    eprintln!("a room can be closed here: {}", support.available);
    let args = ["--exact", "hostile", "--ignored", "--nocapture"].map(Into::into).to_vec();
    let write = Some(RoomWrite { data: "own".into() });
    let start = RoomStart { args, write, ..start() };
    assert_eq!(code(h.start_room(&start).await), "WM4067", "not accepted yet");
    let folder = base.join("data/module-data/player");
    for d in ["own", "other"] {
        std::fs::create_dir_all(folder.join(d)).unwrap();
    }
    std::fs::write(folder.join("other/secret"), "not given").unwrap();
    std::fs::write(folder.join("core"), &exe).unwrap();
    h.verify_native(&NativeFile { file: "core".into() }).await.unwrap();

    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let (socket, _socket) = others_socket(&base);
    let mut to = Outside {
        port: port.local_addr().unwrap(),
        socket,
        folder: folder.join("other"),
        server: base.join("data"),
        home: home(),
        own: base.clone(),
    };
    let open = ways_out(&to);
    let ways = if cfg!(target_os = "macos") { 12 } else { 11 - usize::from(cfg!(windows)) };
    assert_eq!(open.len(), ways, "outside a room each is open: {open:?}");

    let started = h.start_room(&start).await;
    if !support.available {
        assert_eq!(code(started), "WM4066", "where a wall is missing nothing starts");
        assert!(m.rooms().is_empty());
    } else {
        let room = started.unwrap();
        assert_eq!(m.rooms().len(), 1);
        to.own = room.write.clone().unwrap().into();
        let ask = json!({"channel": room.channel, "say": format!("{}\n", json!(to))});
        let who = Person { id: "2".into(), name: format!("open {ask}"), ..Default::default() };
        let asked = Request::get("/hello").body(Body::empty()).unwrap();
        let answer = m.request("player", Some(who), None, asked).await.unwrap();
        let body = axum::body::to_bytes(Body::new(answer.into_body()), 1 << 16).await.unwrap();
        let (said, made): (String, bool) = serde_json::from_slice(&body).unwrap();
        let said: Vec<_> = said.lines().filter_map(|l| l.strip_prefix('@')).collect();
        // Linux doesn't even have a shell there.
        let shell = if cfg!(target_os = "linux") { "NotFound" } else { "PermissionDenied" };
        if cfg!(windows) {
            assert!(said == ["[]"] || said == ["[]", "[]"], "nothing worked: {said:?}");
        } else {
            assert_eq!(said, ["[]", shell], "nothing worked, and it became nothing else");
        }
        assert!(!made, "the module makes nothing beside the channel");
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
    assert_eq!(fake.there(), std::slice::from_ref(&stays), "gone before the module counts as off");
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
