// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The Host API's calls that are about the module itself: wakes, activities, shared features, native files and tools,
//! tickets, sockets between its processes and its audit notes. The module is this test program, started again.

#![allow(clippy::unwrap_used)]

use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::Arc, time::Duration};

#[path = "support/run.rs"]
mod run;
#[path = "support/package.rs"]
mod support;

use run::{House, code, count, open, until};
use support::{manifest, package};
use witty::{
    Cx, HostSockets, Message, Module, Problem,
    web::{Json, Router, get},
};
use witty_api::{
    host::{
        ActivityPut, AllowedRequest, AuditEntry, GetStatsHistoryParams, GetStatsNowParams, HostClient, ListAuditParams,
        ListFolderParams, ListStoreParams, NativeFile, PlayChange, PlayChangeState, PlayStart, PlayStartKind,
        PutStoreParams, RatingValue, RatingsAllowedRequest, SettingsPut, StorePut, TicketRequest, WakePut,
    },
    module::{Event, Person, PersonKindsOff},
};
use wms_modules::{Came, Modules, Reached};

/// Not a test: the module. Every module and every process of these tests runs it.
#[tokio::test]
async fn child() {
    let Ok(me) = std::env::var(witty_api::wire::env::PROCESS) else { return };
    /// Says who asks; a person called crash ends the process. It also tries what the query names, `<what>=<path>`: to
    /// read a file, to write one, or to run one.
    async fn hello(cx: Cx, uri: axum::http::Uri) -> Json<Value> {
        let tried: serde_json::Map<String, Value> = uri
            .query()
            .unwrap_or_default()
            .split('&')
            .filter_map(|q| q.split_once('='))
            .map(|(what, path)| {
                let done = match what {
                    "read" => std::fs::read(path).is_ok(),
                    "write" => std::fs::write(path, b"mine").is_ok(),
                    _ => std::process::Command::new(path).status().is_ok_and(|s| s.success()),
                };
                (what.to_owned(), json!(done))
            })
            .collect();
        if cx.person().is_some_and(|p| p.name == "crash") {
            std::process::exit(3);
        }
        let native = std::env::var(witty_api::wire::env::NATIVE).ok();
        Json(json!({ "person": cx.person().map(|p| p.name.clone()), "native": native,
            "process": std::env::var(witty_api::wire::env::PROCESS).ok(), "tried": tried }))
    }
    /// Keeps each event it hears in its store, as `got/<type>/<id>`.
    async fn record(cx: Cx, e: Event) -> Result<(), Problem> {
        let key = format!("got/{}/{}", e.r#type, e.id);
        cx.host().put_store(&key, &PutStoreParams::default(), &StorePut { value: e.data }).await?;
        Ok(())
    }
    /// Adds two numbers, and says whom for; it gives a wrong answer when asked to.
    async fn add(cx: Cx, q: Value) -> Result<Value, Problem> {
        if q["a"] == 13 {
            return Ok(json!({ "sum": "thirteen" }));
        }
        let sum = q["a"].as_i64().unwrap_or(0) + q["b"].as_i64().unwrap_or(0);
        let off = cx.person().map(|p| p.limits.clone()).unwrap_or_default();
        Ok(json!({ "sum": sum, "for": cx.person().map_or("nobody", |p| p.id.as_str()), "off": off }))
    }
    /// Says what it was told of the request, and whether a password came with it.
    async fn told(cx: Cx, headers: axum::http::HeaderMap) -> Json<Value> {
        let leaked = headers.keys().any(|k| k.as_str().starts_with("x-wms-confirm-"));
        let reached = cx.reached().map(|r| json!([r.host, r.port]));
        Json(json!({ "kind": cx.kind(), "confirmed": cx.confirmed(), "away": cx.away(), "signIn": cx.sign_in(),
            "leaked": leaked, "reached": reached }))
    }
    let m = Module::new()
        .routes(
            Router::new()
                .route("/told", get(told))
                .route("/told/confirm", get(told))
                .route("/hello", get(hello))
                .route("/hls/{*file}", get(hello)),
        )
        .backup(|_| async { Ok(witty_api::module::BackupPrepared { extra: vec!["named".into()] }) })
        .backed_up(|cx, over| async move {
            let kept = StorePut { value: json!(over.worked) };
            cx.host().put_store("backed-up", &PutStoreParams::default(), &kept).await?;
            Ok(())
        })
        .restoring(|cx| async move {
            // One that was told that a backup failed isn't ready.
            if cx.host().get_store("backed-up").await.is_ok_and(|e| e.value == json!(false)) {
                return Err(witty_api::rt::Failure::Off.into());
            }
            Ok(())
        })
        .restore(|cx| async move {
            cx.host().put_store("restored", &PutStoreParams::default(), &StorePut { value: json!(true) }).await?;
            Ok(())
        })
        .export(|_| async { Ok(Body::from("all it keeps")) })
        .event("wake.due", record)
        .event("session.stopped", record)
        .feature("maths.add", "add", add)
        .socket("peer", move |cx: Cx, mut s| {
            let me = me.clone();
            async move {
                while let Some(Message::Text(t)) = s.recv().await {
                    if t == "how" {
                        let at = cx.reached().map(|r| format!("{}:{}", r.host, r.port)).unwrap_or_default();
                        s.send(format!("{} {at}", cx.away())).await?;
                        continue;
                    }
                    s.send(format!("{me} heard {t} from {}", s.path("id").unwrap_or("nobody"))).await?;
                }
                Ok(())
            }
        });
    let _ = m.run().await;
}

/// Installs a module and turns it on, agreeing to all it asks for.
async fn on(m: &Modules, dir: &Path, manifest: &Value, files: &[(&str, Value)]) -> HostClient {
    m.install_trusted(&package(dir, manifest, files), &wms_modules::Actor::default()).await.unwrap();
    let id = manifest["id"].as_str().unwrap();
    let asks = manifest["permissions"].as_array().unwrap();
    let all = asks.iter().map(|p| p["capability"].as_str().unwrap().to_owned()).collect();
    m.set(id, true, all, &wms_modules::Actor::default()).await.unwrap();
    m.host_client(id, None).unwrap()
}

/// A permission with something of its own beside the capability.
fn ask(capability: &str, more: Value) -> Value {
    let mut p = json!({"capability": capability, "why": "The test needs it."});
    p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    p
}

fn ada() -> Person {
    Person { id: "1".into(), name: "ada".into(), admin: true, ..Default::default() }
}

fn sam() -> Person {
    Person { id: "2".into(), name: "sam".into(), ..Default::default() }
}

fn people(dir: &Path) {
    let c = rusqlite::Connection::open(dir.join("data").join(wms_db::FILE)).unwrap();
    for (name, role) in [("ada", "admin"), ("sam", "adult")] {
        let sql = "INSERT INTO accounts (name, name_key, role, password_hash, created_at) VALUES (?1, ?1, ?2, '', 1)";
        c.execute(sql, [name, role]).unwrap();
    }
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// The keys of the wakes the module heard, in the order of their time.
async fn woken(h: &HostClient) -> Vec<(i64, String)> {
    let q = ListStoreParams { prefix: Some("got/wake.due/".into()), cursor: None };
    let all = h.list_store(&q).await.unwrap().entries;
    let mut all: Vec<_> =
        all.iter().map(|e| (e.value["at"].as_i64().unwrap(), e.value["key"].as_str().unwrap().to_owned())).collect();
    all.sort_unstable();
    all
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wake_starts_its_module_on_time_and_a_missed_one_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let hears = json!({"events": {"subscribe": [{"type": "wake.due", "wake": true}]}});
    let h = on(&m, dir.path(), &manifest("tv", &[("jobs", false), ("store", false)], hears), &[]).await;
    let at = |at: i64| WakePut { at, process: None };

    for bad in [now() - 1, now() + 367 * 86_400] {
        assert_eq!(code(h.put_wake("late", &at(bad)).await), "WM3002", "{bad}");
    }
    assert_eq!(code(h.put_wake("No_Such", &at(now() + 60)).await), "WM3002", "a key");
    let elsewhere = WakePut { at: now() + 60, process: Some("tuner".into()) };
    assert_eq!(code(h.put_wake("tuner", &elsewhere).await), "WM1005");
    let ear = on(&m, dir.path(), &manifest("ear", &[("store", false)], json!({})), &[]).await;
    assert_eq!(code(ear.put_wake("one", &at(now() + 60)).await), "WM2003", "without the capability");

    // At most 64; one that is there already may still be moved.
    for i in 0..64 {
        h.put_wake(&format!("w-{i}"), &at(now() + 3600)).await.unwrap();
    }
    assert_eq!(code(h.put_wake("one-more", &at(now() + 60)).await), "WM4022");
    h.put_wake("w-1", &at(now() + 7200)).await.unwrap();
    for i in 0..64 {
        h.delete_wake(&format!("w-{i}")).await.unwrap();
    }
    assert_eq!(code(h.delete_wake("w-1").await), "WM4001");

    // The module isn't running, and is started for it. A later one doesn't hide a sooner one set after it.
    let (soon, later) = (now() + 2, now() + 3600);
    h.put_wake("later", &at(later)).await.unwrap();
    h.put_wake("soon", &at(soon)).await.unwrap();
    let got = until("the wake", || async { Some(woken(&h).await).filter(|w| !w.is_empty()) }).await;
    assert_eq!(got, [(soon, "soon".to_owned())]);
    assert!(now() >= soon);
    assert_eq!(m.get("tv").await.unwrap().state.unwrap().0, wms_modules::State::Running);
    until("its row to go", || async { (count(dir.path(), "SELECT count(*) FROM module_wakes") == 1).then_some(()) })
        .await;

    // Off while one comes due: it fires once the module is on again, and so after a restart of the server.
    let missed = now() + 1;
    h.put_wake("missed", &at(missed)).await.unwrap();
    m.stop().await;
    drop(m);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let (_, m) = open(dir.path()).await;
    let h = m.host_client("tv", None).unwrap();
    let got = until("the missed wake", || async { Some(woken(&h).await).filter(|w| w.len() > 1) }).await;
    assert_eq!(got, [(soon, "soon".to_owned()), (missed, "missed".to_owned())]);
    m.remove("tv", false, &wms_modules::Actor::default()).await.unwrap();
    assert_eq!(count(dir.path(), "SELECT count(*) FROM module_wakes"), 0, "they go with the module");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_activity_is_shown_while_the_process_that_set_it_runs() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    on(&m, dir.path(), &manifest("tv", &[("jobs", false)], json!({})), &[]).await;
    m.stop().await;
    drop(m);
    // Started again: it was turned on before, so nothing has started its process.
    let (_, m) = open(dir.path()).await;
    let house = Arc::new(House::default());
    m.set_server(house.clone()).unwrap();
    let h = m.host_client("tv", None).unwrap();
    let doing = |title: &str| ActivityPut { title: title.into(), ..Default::default() };
    assert_eq!(h.get_activity().await.unwrap().playing, 3, "which needs no capability");

    assert_eq!(code(h.put_activity("rec", &doing("Recording")).await), "WM5004", "its process doesn't run");
    let hello = |person: Person| Request::builder().uri("/hello").extension(person).body(Body::empty()).unwrap();
    m.request("tv", Some(sam()), None, hello(sam())).await.unwrap();
    for bad in [
        doing(""),
        doing(&"t".repeat(101)),
        ActivityPut { progress: Some(1.5), ..doing("Recording") },
        ActivityPut { detail: Some("d".repeat(201)), ..doing("Recording") },
    ] {
        assert_eq!(code(h.put_activity("rec", &bad).await), "WM3002", "{bad:?}");
    }
    for i in 0..16 {
        h.put_activity(&format!("a-{i}"), &doing("Recording")).await.unwrap();
    }
    assert_eq!(code(h.put_activity("one-more", &doing("Recording")).await), "WM4023");
    h.put_activity("a-0", &ActivityPut { progress: Some(0.5), ..doing("Half way") }).await.unwrap();
    assert_eq!(house.shown.lock().unwrap()["tv/a-0"].title, "Half way");
    h.delete_activity("a-1").await.unwrap();
    h.delete_activity("a-1").await.unwrap();
    assert_eq!(house.shown.lock().unwrap().len(), 15);

    // What it was doing when it crashed is kept as failed; what ends with a process that was stopped isn't.
    let crash = Person { name: "crash".into(), ..sam() };
    let p = m.request("tv", Some(crash.clone()), None, hello(crash)).await.unwrap_err();
    assert_eq!(wms_modules::Failure::of(&p), wms_modules::Failure::Crashed, "not that it was slow: {p}");
    until("the crash", || async { house.shown.lock().unwrap().is_empty().then_some(()) }).await;
    let failed = std::mem::take(&mut *house.failed.lock().unwrap());
    assert_eq!(failed.len(), 15);
    assert!(failed.iter().any(|(at, why)| at == "tv/a-0" && !why.is_empty()), "{failed:?}");
    until("it runs again", || async { m.request("tv", Some(sam()), None, hello(sam())).await.ok() }).await;
    h.put_activity("rec", &doing("Recording")).await.unwrap();
    m.set("tv", false, vec!["jobs".into()], &wms_modules::Actor::default()).await.unwrap();
    assert!(house.shown.lock().unwrap().is_empty(), "gone with the process");
    assert!(house.failed.lock().unwrap().is_empty());
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shared_feature_is_called_within_its_contract() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    m.set_server(Arc::new(House::default())).unwrap();
    let number = json!({"type": "integer"});
    let contract = json!({"$schema": "https://schemas.wittymediaserver.com/module/7/feature.json",
        "name": "maths.add", "title": "Adding", "version": "1.2.0", "calls": [{"name": "add",
        "request": {"type": "object", "required": ["a", "b"], "properties": {"a": number, "b": number}},
        "response": {"type": "object", "required": ["sum"], "properties": {"sum": number, "for": {"type": "string"},
            "off": {"type": "array", "items": {"type": "string"}}}},
        "examples": [{"request": {"a": 1, "b": 2}, "response": {"sum": 3}}]}]});
    let user = |id: &str, range: &str| {
        let permissions = [ask("features.use", json!({"features": ["maths.add"]}))];
        manifest(
            id,
            &[],
            json!({"permissions": permissions, "uses": [{"name": "maths.add", "range": range, "optional": true}]}),
        )
    };
    let tv = on(&m, dir.path(), &user("tv", "^1.0.0"), &[]).await;
    assert_eq!(code(tv.get_feature("maths.add").await), "WM4001", "nobody offers it yet");
    let gives = json!({"permissions": [ask("features.provide", json!({"features": ["maths.add"]}))],
        "provides": [{"name": "maths.add", "version": "1.2.0", "contract": "add.json"}]});
    let maths = on(&m, dir.path(), &manifest("maths", &[], gives), &[("add.json", contract)]).await;

    let f = tv.get_feature("maths.add").await.unwrap();
    assert_eq!((f.name.as_str(), f.version.as_str(), f.provider.as_str()), ("maths.add", "1.2.0", "maths"));
    let sum = |a: Value, b: Value| json!({"a": a, "b": b});
    let got = tv.call_feature("maths.add", "add", &sum(json!(2), json!(3))).await.unwrap();
    assert_eq!(got, json!({"sum": 5, "for": "nobody", "off": []}));
    // The calling module was told of its own switches at most; the provider hears of its own all the same.
    let as_sam = m.host_client("tv", Some(sam())).unwrap();
    let got = as_sam.call_feature("maths.add", "add", &sum(json!(2), json!(3))).await.unwrap();
    assert_eq!(got["for"], "2", "the provider acts for whoever the caller does");
    assert_eq!(got["off"], json!(["maths.add"]), "its own switches, and no other module's");
    let gone = m.host_client("tv", Some(Person { id: "3".into(), ..sam() })).unwrap();
    let got = gone.call_feature("maths.add", "add", &sum(json!(2), json!(3))).await;
    assert_eq!(code(got), "WM4001", "someone the server can't tell of is not somebody with nothing off");
    assert_eq!(code(tv.call_feature("maths.add", "add", &sum(json!("2"), json!(3))).await), "WM3002", "the request");
    assert_eq!(code(tv.call_feature("maths.add", "add", &sum(json!(13), json!(0))).await), "WM3006", "the answer");
    assert_eq!(code(tv.call_feature("maths.add", "minus", &sum(json!(1), json!(0))).await), "WM4001");
    assert_eq!(code(tv.get_feature("maths.minus").await), "WM2003", "not one it says it uses");
    assert_eq!(code(maths.get_feature("maths.add").await), "WM2003", "without the capability");
    let newer = on(&m, dir.path(), &user("newer", "^2.0.0"), &[]).await;
    assert_eq!(code(newer.get_feature("maths.add").await), "WM4001", "a version it can't use");
    m.set("maths", false, vec!["features.provide".into()], &wms_modules::Actor::default()).await.unwrap();
    assert_eq!(code(tv.get_feature("maths.add").await), "WM4001", "turned off");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_waits_for_the_feature_it_needs_and_only_one_offers_it() {
    use wms_modules::State;
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let object = json!({"type": "object"});
    let contract = json!({"$schema": "https://schemas.wittymediaserver.com/module/7/feature.json",
        "name": "maths.add", "title": "Adding", "version": "1.2.0", "calls": [{"name": "add",
        "request": object, "response": object, "examples": [{"request": {}, "response": {}}]}]});
    let gives = json!({"permissions": [ask("features.provide", json!({"features": ["maths.add"]}))],
        "provides": [{"name": "maths.add", "version": "1.2.0", "contract": "add.json"}]});
    let needs = json!({"permissions": [ask("features.use", json!({"features": ["maths.add"]}))],
        "uses": [{"name": "maths.add", "range": "^1.0.0"}]});
    let add = [("add.json", contract)];
    for (manifest, files) in [
        (manifest("tv", &[], needs), &[][..]),
        (manifest("maths", &[], gives.clone()), &add),
        (manifest("other", &[], gives), &add),
    ] {
        m.install_trusted(&package(dir.path(), &manifest, files), &wms_modules::Actor::default()).await.unwrap();
    }
    let (uses, provides) = (vec!["features.use".to_owned()], vec!["features.provide".to_owned()]);
    let waits = Some((State::Stopped, "needs maths.add ^1.0.0, which no module in use offers".to_owned()));

    let tv = m.set("tv", true, uses, &wms_modules::Actor::default()).await.unwrap();
    assert!(tv.enabled);
    assert_eq!(tv.state, waits, "on, but nothing offers what it needs");
    assert!(m.host_client("tv", None).is_err(), "it doesn't run");

    m.set("maths", true, provides.clone(), &wms_modules::Actor::default()).await.unwrap();
    assert_ne!(m.get("tv").await.unwrap().state, waits);
    assert!(m.host_client("tv", None).is_ok(), "it started by itself");
    let refused = m.set("other", true, provides.clone(), &wms_modules::Actor::default()).await.unwrap_err().to_string();
    assert!(refused.contains("offers maths.add, and only one module can"), "{refused}");
    assert!(!m.get("other").await.unwrap().enabled, "it stays off");

    m.set("maths", false, provides.clone(), &wms_modules::Actor::default()).await.unwrap();
    assert_eq!(m.get("tv").await.unwrap().state, waits, "stopped with what it needs");
    m.set("other", true, provides, &wms_modules::Actor::default()).await.unwrap();
    assert!(m.host_client("tv", None).is_ok(), "another may offer it now");
    m.remove("other", false, &wms_modules::Actor::default()).await.unwrap();
    assert_eq!(m.get("tv").await.unwrap().state, waits);
    m.stop().await;
}

/// A program that does nothing, as the module has it.
const TRUE: &str = if cfg!(windows) { "true.exe" } else { "true" };

#[tokio::test(flavor = "multi_thread")]
async fn only_listed_native_files_are_made_runnable_and_only_named_tools_are_told() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let sum = |b: &[u8]| Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect::<String>();
    let entry = |name: &str, os: &str, bytes: &[u8]| {
        json!({"name": name, "sha256": sum(bytes), "os": os,
        "arch": std::env::consts::ARCH, "kind": "program", "size": bytes.len()})
    };
    let here = std::env::consts::OS;
    // A program every such computer has, as one it downloaded.
    let real = ["/usr/bin/true", "/bin/true", "C:/Windows/System32/whoami.exe"]
        .iter()
        .find_map(|p| std::fs::read(p).ok())
        .unwrap_or_default();
    let list = json!([
        entry("core", here, b"good"),
        entry("other", here, b"good"),
        entry("alien", "plan9", b"good"),
        entry(TRUE, here, &real)
    ]);
    // The one tool every computer that runs these tests has on its path.
    let tool = if cfg!(windows) { "cmd" } else { "sh" };
    let programs = [format!("tool:{tool}"), "tool:no-such-tool-anywhere".into(), "main".into(), "not-packed".into()];
    let more = json!({"native": "native.json", "permissions": [ask("native.run", json!({})), ask("data", json!({})),
        ask("programs", json!({"programs": programs}))]});
    let games = manifest("games", &[], more);
    let h = on(&m, dir.path(), &games, &[("native.json", list)]).await;
    let data = dir.path().join("data/module-data/games");
    std::fs::create_dir_all(data.join("down")).unwrap();
    let put = |name: &str, bytes: &[u8]| std::fs::write(data.join(name), bytes).unwrap();
    let check = |file: &str| {
        let (h, file) = (h.clone(), NativeFile { file: file.into() });
        async move { h.verify_native(&file).await }
    };

    for (name, bytes) in [("down/core", b"good"), ("other", b"evil"), ("alien", b"good"), ("stray", b"good")] {
        put(name, bytes);
    }
    let kept = check("down/core").await.unwrap().path;
    assert_eq!(std::fs::read(&kept).unwrap(), b"good");
    assert_eq!(Path::new(&kept), dir.path().join("data/module-native/games/core"));
    assert!(!data.join("down/core").exists(), "it moved");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o755);
    }
    assert_eq!(code(check("other").await), "WM4031", "the hash");
    put("other", b"longer than it says");
    assert_eq!(code(check("other").await), "WM4031", "the size");
    assert!(data.join("other").exists(), "a refused file stays");
    assert_eq!(code(check("alien").await), "WM4030", "for another system");
    assert_eq!(code(check("stray").await), "WM4030", "not listed");
    for outside in ["", "/etc/passwd", "../games/other", "down", "nope", "a\\b"] {
        assert_eq!(code(check(outside).await), "WM4032", "{outside}");
    }
    let r = Request::builder().uri("/hello").body(Body::empty()).unwrap();
    let (_, seen) = read(m.request("games", Some(sam()), None, r).await).await;
    // Compared as paths: Windows writes them with either slash.
    assert_eq!(Path::new(seen["native"].as_str().unwrap()), dir.path().join("data/module-native/games"));

    {
        put(TRUE, &real);
        #[cfg(unix)]
        std::fs::set_permissions(data.join(TRUE), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let tries = |path: String| {
            let r = Request::get(format!("/hello?run={path}").replace('\\', "/")).body(Body::empty()).unwrap();
            async { read(m.request("games", Some(sam()), None, r).await).await.1["tried"]["run"].clone() }
        };
        // Windows has no folder that a program may write in and run nothing from.
        #[cfg(unix)]
        assert_eq!(tries(data.join(TRUE).to_string_lossy().into_owned()).await, false, "nobody checked it");
        let checked = check(TRUE).await.unwrap().path;
        assert_eq!(tries(checked).await, true, "the server did");
    }

    let tools = h.list_tools().await.unwrap().tools;
    let mut names: Vec<_> = tools.iter().map(|t| t.name.as_str()).collect();
    names.sort_unstable();
    let mut both = [tool, "main"];
    both.sort_unstable();
    assert_eq!(names, both, "what this computer has, and what the package brought");
    assert!(tools.iter().all(|t| Path::new(&t.path).is_file()));

    assert_eq!(code(h.remove_native("..").await), "WM3002");
    h.remove_native("core").await.unwrap();
    h.remove_native("core").await.unwrap();
    assert!(!Path::new(&kept).exists());

    // A version that doesn't list a file any more doesn't keep it.
    put("core", b"good");
    let kept = check("core").await.unwrap().path;
    let mut newer = games.clone();
    newer["version"] = json!("1.0.1");
    on(&m, dir.path(), &newer, &[("native.json", json!([]))]).await;
    assert!(!Path::new(&kept).exists(), "the new package doesn't list it");
    let bare = on(&m, dir.path(), &manifest("bare", &[("data", false)], json!({})), &[]).await;
    assert_eq!(code(bare.verify_native(&NativeFile { file: "x".into() }).await), "WM2003");
    assert_eq!(code(bare.list_tools().await), "WM2003");
    m.stop().await;
}

async fn read(a: Result<axum::response::Response, Problem>) -> (u16, Value) {
    match a {
        Ok(a) => {
            let status = a.status().as_u16();
            (status, serde_json::from_slice(&to_bytes(a.into_body(), 1 << 20).await.unwrap()).unwrap_or(Value::Null))
        }
        Err(p) => (p.status, json!(p.code)),
    }
}

/// Routes that a ticket opens, one another process answers, and a socket to that process.
fn routes() -> Value {
    let named = |name: &str| json!([{"name": name, "in": "path", "required": true, "schema": {"type": "string"}}]);
    let op = |id: &str, auth: &str, more: Value| {
        let mut op = json!({"operationId": id, "x-witty-auth": auth, "responses": {"200": {}}});
        op.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({ "get": op })
    };
    json!({"openapi": "3.1.0", "info": {"title": "T", "version": "1"}, "paths": {
        "/hello": op("hello", "user", json!({"x-witty-process": "helper"})),
        "/hls/{file}": op("hls", "ticket", json!({"parameters": named("file")})),
        "/peer/{id}": op("peer", "user", json!({"x-witty-socket": true, "x-witty-process": "helper", "parameters": named("id")})),
        "/self": op("self", "user", json!({"x-witty-socket": true})),
        "/told": op("told", "user", json!({})),
        "/told/confirm": op("confirm", "user", json!({"x-witty-confirm": true})),
    }})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ticket_opens_the_routes_it_was_made_for_and_a_socket_joins_two_processes() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    m.set_server(Arc::new(House::default())).unwrap();
    let limits = json!({"memory": "100MB", "cpu": 1});
    let more = json!({"processes": {"main": {"limits": limits}, "helper": {"entry": "main", "limits": limits}}});
    let h = on(&m, dir.path(), &manifest("tv", &[], more), &[("api.json", routes())]).await;
    let get = |path: String| {
        let m = m.clone();
        async move { read(m.request("tv", None, None, Request::get(path).body(Body::empty()).unwrap()).await).await }
    };

    let want = |path: &str, ttl, person: Option<&str>| TicketRequest {
        path: path.into(),
        ttl,
        person: person.map(Into::into),
    };
    for bad in [
        want("hls", 60, None),
        want("/hls/../x", 60, None),
        want("/hls?x", 60, None),
        want("/hls", 0, None),
        want("/hls", 21_601, None),
    ] {
        assert_eq!(code(h.create_ticket(&bad).await), "WM3002", "{bad:?}");
    }
    let t = h.create_ticket(&want("/hls/news", 60, None)).await.unwrap();
    assert_eq!(t.query, format!("ticket={}", t.ticket));
    let (status, seen) = get(format!("/hls/news?{}", t.query)).await;
    assert_eq!((status, &seen["person"], &seen["process"]), (200, &Value::Null, &json!("main")));
    assert_eq!(get(format!("/hls/newsroom?{}", t.query)).await.0, 401, "not under the prefix");
    assert_eq!(get("/hls/news".into()).await.0, 401, "without it");
    assert_eq!(get(format!("/hello?{}", t.query)).await.0, 401, "a route for people");
    // For a person: as they are now, and only for who the call may name.
    let t = h.create_ticket(&want("/hls/", 60, Some("2"))).await.unwrap();
    assert_eq!(get(format!("/hls/x?{}", t.query)).await.1["person"], "sam");
    for nobody in ["9", "ada", "02", ""] {
        assert_eq!(code(h.create_ticket(&want("/hls", 60, Some(nobody))).await), "WM4001", "{nobody:?}");
    }
    let as_sam = m.host_client("tv", Some(sam())).unwrap();
    assert_eq!(code(as_sam.create_ticket(&want("/hls", 60, Some("1"))).await), "WM2003", "someone else");
    let t = as_sam.create_ticket(&want("/hls", 60, None)).await.unwrap();
    assert_eq!(get(format!("/hls/x?{}", t.query)).await.1["person"], "sam");
    let ear = on(&m, dir.path(), &manifest("ear", &[], json!({})), &[]).await;
    let t = ear.create_ticket(&want("/hls", 60, None)).await.unwrap();
    assert_eq!(get(format!("/hls/x?{}", t.query)).await.0, 401, "another module's");

    // A route another process answers, and a socket to it.
    let r = Request::get("/hello").body(Body::empty()).unwrap();
    assert_eq!(read(m.request("tv", Some(ada()), None, r).await).await.1["process"], "helper");
    let mut s = h.socket("peer", &[("id", "main")], &[]).await.unwrap();
    for said in ["hi", "again"] {
        s.send(said).await.unwrap();
        assert_eq!(s.recv().await, Some(Message::Text(format!("helper heard {said} from main"))));
    }
    // Opened for a person's request, the other process hears how that request came; opened for nobody, nothing.
    s.send("how").await.unwrap();
    assert_eq!(s.recv().await, Some(Message::Text("false ".into())));
    let reached = Some(Reached { host: "fd00::2".into(), port: 9797 });
    let far = Came { session: Some(7), away: Some(true), reached, confirmed: true, ..Came::default() };
    let theirs = m.host_client_from("tv", sam(), far).unwrap();
    let mut theirs = theirs.socket("peer", &[("id", "main")], &[]).await.unwrap();
    theirs.send("how").await.unwrap();
    assert_eq!(theirs.recv().await, Some(Message::Text("true fd00::2:9797".into())));
    assert_eq!(code(h.socket("self", &[], &[]).await.map(drop)), "WM3002", "to itself");
    assert_eq!(code(h.socket("hello", &[], &[]).await.map(drop)), "WM3002", "not a socket");
    assert_eq!(code(h.socket("nope", &[], &[]).await.map(drop)), "WM3007");
    assert_eq!(code(h.socket("peer", &[], &[]).await.map(drop)), "WM3002", "id is missing");
    drop(s);
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_about_games_does_nothing_for_who_may_not_play_them() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let house = Arc::new(House::default());
    m.set_server(house.clone()).unwrap();
    let limits = json!({"memory": "100MB", "cpu": 1});
    let contract = json!({"$schema": "https://schemas.wittymediaserver.com/module/7/feature.json",
        "name": "maths.add", "title": "Adding", "version": "1.2.0", "calls": [{"name": "add",
        "request": {"type": "object"}, "response": {"type": "object"},
        "examples": [{"request": {"a": 1, "b": 2}, "response": {"sum": 3}}]}]});
    let arcade = json!({"categories": ["games"],
        "processes": {"main": {"limits": limits}, "helper": {"entry": "main", "limits": limits}},
        "permissions": [ask("sessions", json!({})), ask("features.provide", json!({"features": ["maths.add"]}))],
        "provides": [{"name": "maths.add", "version": "1.2.0", "contract": "add.json"}]});
    let files = [("api.json", routes()), ("add.json", contract)];
    let h = on(&m, dir.path(), &manifest("arcade", &[], arcade), &files).await;
    let user = json!({"permissions": [ask("features.use", json!({"features": ["maths.add"]}))],
        "uses": [{"name": "maths.add", "range": "^1.0.0", "optional": true}]});
    on(&m, dir.path(), &manifest("tv", &[], user), &[]).await;
    let (tv, as_sam) = (m.host_client("tv", Some(sam())).unwrap(), m.host_client("arcade", Some(sam())).unwrap());

    let ticket = TicketRequest { path: "/hls/".into(), ttl: 60, person: Some("2".into()) };
    let ticket = h.create_ticket(&ticket).await.unwrap().query;
    let by_ticket = async || {
        let r = Request::get(format!("/hls/x?{ticket}")).body(Body::empty()).unwrap();
        read(m.request("arcade", None, None, r).await).await
    };
    let add = async || tv.call_feature("maths.add", "add", &json!({"a": 2, "b": 3})).await;
    // It says it plays a video.
    let play = PlayStart { kind: PlayStartKind::Video, item: None, title: "Blocks".into(), person: "2".into() };
    assert_eq!(by_ticket().await.0, 200);
    assert_eq!(add().await.unwrap()["sum"], 5);
    h.start_session(&play).await.unwrap();
    let mut socket = as_sam.socket("peer", &[("id", "main")], &[]).await.unwrap();
    socket.send("hi").await.unwrap();
    assert!(socket.recv().await.is_some());

    // Games are turned off for Sam: what is open ends, and nothing new starts.
    house.kinds_off.lock().unwrap().push(PersonKindsOff::Game);
    m.person_changed(2);
    until("the play to end", || async { m.now_playing().is_empty().then_some(()) }).await;
    let closed = tokio::time::timeout(Duration::from_secs(10), socket.recv()).await.expect("closed");
    assert!(!matches!(closed, Some(Message::Text(_))), "{closed:?}");
    assert_eq!(by_ticket().await, (404, json!("WM5004")));
    assert_eq!(code(add().await), "WM4001");
    assert_eq!(code(h.start_session(&play).await), "WM4013");

    // Ada still may, and a call with nobody behind it isn't held to anyone's limits.
    h.start_session(&PlayStart { person: "1".into(), ..play }).await.unwrap();
    let nobody = m.host_client("tv", None).unwrap();
    assert_eq!(nobody.call_feature("maths.add", "add", &json!({"a": 2, "b": 3})).await.unwrap()["sum"], 5);
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_route_hears_how_a_request_came() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    m.set_server(Arc::new(House::default())).unwrap();
    let limits = json!({"memory": "100MB", "cpu": 1});
    let more = json!({"processes": {"main": {"limits": limits}, "helper": {"entry": "main", "limits": limits}}});
    on(&m, dir.path(), &manifest("tv", &[], more), &[("api.json", routes())]).await;
    let asks = |id: &str, who: Option<Person>, path: &str| {
        m.asks_password(id, who.as_ref(), "GET", &path.parse().unwrap()).map_err(|p| p.code)
    };
    assert_eq!(asks("tv", Some(ada()), "/told/confirm"), Ok(true));
    assert_eq!(asks("tv", Some(ada()), "/told"), Ok(false));
    assert_eq!(asks("tv", None, "/told/confirm"), Err("WM2006".into()), "who may call it comes first");
    assert_eq!(asks("nope", Some(ada()), "/told/confirm"), Err("WM5004".into()));
    let ask = async |path: &str, person: Person, came: Came| {
        let r = Request::get(path).header("x-wms-confirm-password", "x").body(Body::empty()).unwrap();
        let (status, told) = read(m.request("tv", Some(person), came, r).await).await;
        assert!([200, 403].contains(&status), "{told}");
        told
    };
    let reached = Some(Reached { host: "nas".into(), port: 80 });
    let came = Came { session: Some(7), away: Some(true), reached, confirmed: true, ..Came::default() };
    let kid = Person { profile: Some("kids".into()), ..sam() };
    let all = json!({"kind": "kids", "confirmed": true, "away": true, "signIn": "signin-7", "leaked": false,
        "reached": ["nas", 80]});
    assert_eq!(ask("/told/confirm", kid.clone(), came.clone()).await, all);
    assert_eq!(ask("/told", kid, came).await["confirmed"], false, "the route doesn't ask for a password");
    let nothing = json!({"kind": "adult", "confirmed": false, "away": false, "signIn": null, "leaked": false,
        "reached": null});
    assert_eq!(ask("/told", ada(), Came::default()).await, nothing);
    let refused = ask("/told/confirm", ada(), Came::default()).await;
    assert_eq!(refused, "WM4062", "a header alone says nothing, and the module isn't called: {refused}");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_is_told_of_backups_and_restores_and_gives_what_it_keeps() {
    let dir = tempfile::tempdir().unwrap();
    let (db, m) = open(dir.path()).await;
    let with = |backup: &str, export: bool| json!({"data": {"backup": backup, "export": export}});
    let h = on(&m, dir.path(), &manifest("tv", &[("store", false)], with("settings", true)), &[]).await;
    on(&m, dir.path(), &manifest("ear", &[("store", false)], with("none", false)), &[]).await;
    let told = m.before_backup().await;
    let told: Vec<_> = told.iter().map(|p| (p.module.as_str(), p.also.clone())).collect();
    assert_eq!(told, [("tv", vec!["named".to_owned()])], "the other's data is not for backups");

    m.after_backup(true).await;
    assert_eq!(h.get_store("backed-up").await.unwrap().value, json!(true));
    assert_eq!(m.before_restore().await, Ok(()));
    m.after_backup(false).await;
    let no = m.before_restore().await.unwrap_err();
    assert!(no.contains("turned off"), "in the server's own words: {no}");

    let zip = to_bytes(m.export("tv").await.unwrap().into_body(), 1 << 20).await.unwrap();
    assert_eq!(&zip[..], b"all it keeps");
    assert_eq!(code(m.export("ear").await.map(drop)), "WM3007", "its manifest doesn't say that it can");
    assert_eq!(code(m.export("nope").await.map(drop)), "WM5004");
    assert!(m.get("tv").await.unwrap().exports_data && !m.get("ear").await.unwrap().exports_data);
    assert_eq!(code(h.get_store("restored").await), "WM4001", "nothing was restored yet");

    // A restore marks the module; it hears of it once, when it next starts.
    db.write(|tx| Ok::<_, wms_db::Error>(tx.execute("UPDATE module_told SET restored = 1 WHERE module = 'tv'", [])?))
        .await
        .unwrap();
    m.stop().await;
    drop((h, m, db));
    let (_db, m) = open(dir.path()).await;
    let h = m.host_client("tv", None).unwrap();
    until("the module to hear of it", || async { h.get_store("restored").await.ok() }).await;
    until("it to be noted", || async {
        (count(dir.path(), "SELECT count(*) FROM module_told WHERE restored = 1") == 0).then_some(())
    })
    .await;
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_container_engine_is_looked_for_only_with_the_permission() {
    let dir = tempfile::tempdir().unwrap();
    let (_db, m) = open(dir.path()).await;
    let mut may = manifest("tv", &[("store", false)], json!({}));
    let asks = ask("containers", json!({"images": ["registry.example.org/a:1.0.0"], "engines": ["podman"]}));
    may["permissions"].as_array_mut().unwrap().push(asks);
    let h = on(&m, dir.path(), &may, &[]).await;
    let other = on(&m, dir.path(), &manifest("ear", &[("store", false)], json!({})), &[]).await;
    assert_eq!(code(other.get_container_engine().await), "WM2003");
    // This computer may have one or not; either way the module hears which, or why not.
    let found = h.get_container_engine().await.unwrap();
    assert_eq!((found.address.is_some(), found.why.is_some()), (found.there, !found.there), "{found:?}");
    m.stop().await;
}

/// Scans that only remember who asked for them.
#[derive(Default)]
struct Notebook(std::sync::Mutex<Vec<(i64, wms_modules::ScanAsker)>>);

impl wms_modules::Scans for Notebook {
    fn start(&self, library: i64, asker: wms_modules::ScanAsker) -> wms_modules::Answer<'_, i64> {
        let mut all = self.0.lock().unwrap();
        all.push((library, asker));
        let task = 40 + all.len() as i64;
        Box::pin(async move { Ok(task) })
    }

    fn now(&self, library: i64) -> witty_api::host::LibraryScan {
        let running = self.0.lock().unwrap().iter().any(|(l, _)| *l == library);
        witty_api::host::LibraryScan { running, ..Default::default() }
    }

    fn cancel(&self, library: i64) -> bool {
        let mut all = self.0.lock().unwrap();
        let before = all.len();
        all.retain(|(l, _)| *l != library);
        all.len() < before
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_scans_only_what_it_and_whoever_it_acts_for_may() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    people(dir.path());
    m.set_server(Arc::new(House::default())).unwrap();
    let asks = [("library.read", false), ("library.write", false)];
    let h = on(&m, dir.path(), &manifest("tv", &asks, json!({})), &[]).await;
    let reads = on(&m, dir.path(), &manifest("ear", &[("library.read", false)], json!({})), &[]).await;
    assert_eq!(code(h.rescan_library("1").await), "WM5004", "the server isn't ready for it");
    let scans = Arc::new(Notebook::default());
    m.set_scans(scans.clone()).unwrap();

    assert_eq!(code(reads.rescan_library("1").await), "WM2003", "it may only read");
    let as_sam = m.host_client("tv", Some(sam())).unwrap();
    assert_eq!(code(as_sam.rescan_library("1").await), "WM2003", "sam isn't an administrator");
    assert_eq!(code(as_sam.get_library_scan("2").await), "WM4001", "sam may not open that library");
    assert_eq!(code(h.rescan_library("9").await), "WM4001");
    assert_eq!(code(h.rescan_library("x").await), "WM4001");
    assert!(scans.0.lock().unwrap().is_empty(), "nothing started for any of them");

    assert_eq!(h.rescan_library("1").await.unwrap().task, "41");
    let as_ada = m.host_client("tv", Some(ada())).unwrap();
    assert_eq!(as_ada.rescan_library("2").await.unwrap().task, "42");
    let asked: Vec<_> = scans.0.lock().unwrap().iter().map(|(l, a)| (*l, a.module.clone(), a.person)).collect();
    assert_eq!(asked, [(1, "tv".into(), None), (2, "tv".into(), Some(1))]);
    assert!(as_sam.get_library_scan("1").await.unwrap().running);
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_notes_who_did_what_and_reads_only_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    people(dir.path());
    m.set_server(Arc::new(House::default())).unwrap();
    let h = on(&m, dir.path(), &manifest("tv", &[("audit", false)], json!({})), &[]).await;
    let ear = on(&m, dir.path(), &manifest("ear", &[("audit", false)], json!({})), &[]).await;
    let note = |action: &str| AuditEntry { action: action.into(), ..Default::default() };
    for bad in [
        note("Channel Record"),
        AuditEntry { target: Some("t".repeat(257)), ..note("a") },
        AuditEntry { detail: Some("d".repeat(2049)), ..note("a") },
    ] {
        assert_eq!(code(h.add_audit(&bad).await), "WM3002");
    }
    let as_sam = m.host_client("tv", Some(sam())).unwrap();
    as_sam.add_audit(&AuditEntry { target: Some("news".into()), ..note("channel.record") }).await.unwrap();
    assert_eq!(
        code(as_sam.add_audit(&AuditEntry { person: Some("1".into()), ..note("a") }).await),
        "WM2003",
        "someone else"
    );
    h.add_audit(&AuditEntry { person: Some("1".into()), ..note("channel.stop") }).await.unwrap();
    assert_eq!(code(h.add_audit(&AuditEntry { person: Some("9".into()), ..note("a") }).await), "WM4001");
    h.add_audit(&note("tidy")).await.unwrap();

    let page = |limit, cursor| ListAuditParams { limit: Some(limit), cursor };
    let first = h.list_audit(&page(2, None)).await.unwrap();
    let seen = |rows: &[witty_api::host::AuditRow]| {
        rows.iter().map(|r| (r.action.clone(), r.person.clone())).collect::<Vec<_>>()
    };
    assert_eq!(seen(&first.rows), [("tidy".to_owned(), None), ("channel.stop".to_owned(), Some("1".to_owned()))]);
    let rest = h.list_audit(&page(2, first.next)).await.unwrap();
    assert_eq!(seen(&rest.rows), [("channel.record".to_owned(), Some("2".to_owned()))]);
    assert_eq!((rest.rows[0].target.as_deref(), rest.next), (Some("news"), None));
    assert_eq!(code(h.list_audit(&page(1, Some("x".into()))).await), "WM3002");
    assert!(ear.list_audit(&page(50, None)).await.unwrap().rows.is_empty(), "each its own");

    // They name people and what they did: for an administrator, and for nobody else.
    let of = |id: &str| Person { id: id.into(), name: id.into(), ..Default::default() };
    let sams = m.host_client("tv", Some(of("2"))).unwrap();
    assert_eq!(code(sams.list_audit(&page(50, None)).await), "WM2003");
    let adas = m.host_client("tv", Some(of("1"))).unwrap();
    assert_eq!(adas.list_audit(&page(50, None)).await.unwrap().rows.len(), 3);

    // What was done stays when who did it goes, and only the newest 10,000 are kept.
    let c = rusqlite::Connection::open(dir.path().join("data").join(wms_db::FILE)).unwrap();
    c.pragma_update(None, "foreign_keys", true).unwrap();
    c.execute("DELETE FROM accounts WHERE id = 2", []).unwrap();
    let last = h.list_audit(&page(50, None)).await.unwrap().rows.pop().unwrap();
    assert_eq!((last.action.as_str(), &last.person), ("channel.record", &None));
    c.execute(
        "INSERT INTO module_notes (module, time, action) WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n
         WHERE i < 10050) SELECT 'tv', i, 'many' FROM n",
        [],
    )
    .unwrap();
    h.add_audit(&note("last")).await.unwrap();
    assert_eq!(count(dir.path(), "SELECT count(*) FROM module_notes WHERE module = 'tv'"), 10_000);
    assert_eq!(h.list_audit(&page(1, None)).await.unwrap().rows[0].action, "last");
    m.stop().await;
}

/// The reasons the module heard its plays were ended for, by the play.
async fn stopped(h: &HostClient) -> std::collections::BTreeMap<String, String> {
    let q = ListStoreParams { prefix: Some("got/session.stopped/".into()), cursor: None };
    let all = h.list_store(&q).await.unwrap().entries;
    let word = |v: &Value| v.as_str().unwrap().to_owned();
    all.iter().map(|e| (word(&e.value["session"]), word(&e.value["reason"]))).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_play_goes_on_only_while_its_person_may() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let hears = json!({"events": {"subscribe": [{"type": "session.stopped", "wake": true}]}});
    let games = manifest("games", &[("sessions", false), ("store", false)], hears);
    on(&m, dir.path(), &games, &[]).await;
    m.stop().await;
    drop(m);
    // Started again: it was turned on before, so nothing has started its process.
    let (_, m) = open(dir.path()).await;
    let house = Arc::new(House::default());
    m.set_server(house.clone()).unwrap();
    let h = m.host_client("games", None).unwrap();
    let play = |title: &str, person: i64| PlayStart {
        kind: PlayStartKind::Game,
        item: None,
        title: title.into(),
        person: person.to_string(),
    };
    assert_eq!(code(h.start_session(&play("Blocks", 2)).await), "WM5004", "its process doesn't run");
    let hello = Request::get("/hello").body(Body::empty()).unwrap();
    m.request("games", Some(sam()), None, hello).await.unwrap();

    for title in ["", " ", &"t".repeat(201)] {
        assert_eq!(code(h.start_session(&play(title, 2)).await), "WM3002");
    }
    assert_eq!(code(h.start_session(&play("Blocks", 9)).await), "WM4001", "nobody");
    let as_sam = m.host_client("games", Some(sam())).unwrap();
    assert_eq!(code(as_sam.start_session(&play("Blocks", 1)).await), "WM2003", "someone else");
    for refused in ["WM4012", "WM4013", "WM4014"] {
        *house.no_play.lock().unwrap() = Some(refused);
        assert_eq!(code(h.start_session(&play("Blocks", 2)).await), refused);
    }
    *house.no_play.lock().unwrap() = None;

    let first = as_sam.start_session(&play("Blocks", 2)).await.unwrap().session;
    let adas = h.start_session(&play("Maze", 1)).await.unwrap().session;
    let change = PlayChange { position: Some(12.5), state: Some(PlayChangeState::Paused), ..Default::default() };
    h.change_session(&first, &change).await.unwrap();
    assert_eq!(code(as_sam.change_session(&adas, &change).await), "WM4001", "not theirs to change");
    assert_eq!(code(as_sam.end_session(&adas).await), "WM4001", "nor to end");
    let long = "t".repeat(201);
    for bad in [
        PlayChange { position: Some(-1.0), ..Default::default() },
        PlayChange { title: Some(" ".into()), ..Default::default() },
        PlayChange { subtitle: Some(long), ..Default::default() },
        PlayChange { picture: Some("https://elsewhere.example/a.png".into()), ..Default::default() },
    ] {
        assert_eq!(code(h.change_session(&first, &bad).await), "WM3002", "{bad:?}");
    }
    let now = m.now_playing().into_iter().find(|p| p.session == first).unwrap();
    assert_eq!((now.person, now.title.as_str(), now.position, now.paused), (2, "Blocks", Some(12.5), true));
    let named = |title: &str| PlayChange { title: Some(title.into()), ..PlayChange::default() };
    assert_eq!(code(h.change_session(&first, &named(" ")).await), "WM3002");
    h.change_session(&first, &named("Blocks, level 2")).await.unwrap();
    let now = m.now_playing().into_iter().find(|p| p.session == first).unwrap();
    assert_eq!((now.title.as_str(), now.position, now.paused), ("Blocks, level 2", Some(12.5), true), "the rest stays");

    // Someone changes what Sam may do: nothing against it, and it goes on; games are turned off, and it ends.
    m.person_changed(2);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(m.now_playing().len(), 2);
    *house.no_play.lock().unwrap() = Some("WM4013");
    m.person_changed(2);
    let got = until("it to stop", || async { Some(stopped(&h).await).filter(|s| !s.is_empty()) }).await;
    assert_eq!(got, [(first.clone(), "kind-off".to_owned())].into());
    assert_eq!(code(h.end_session(&first).await), "WM4001", "it's over");
    assert_eq!(m.now_playing().len(), 1, "Ada's goes on");

    // Time runs out.
    *house.no_play.lock().unwrap() = Some("WM4012");
    house.time_up.notify_waiters();
    let got = until("the time", || async { Some(stopped(&h).await).filter(|s| s.len() == 2) }).await;
    assert_eq!(got[&adas], "screen-time");

    // What was started in an app session ends with it; what was ended by the module isn't told back to it.
    *house.no_play.lock().unwrap() = None;
    let on_tv = m.host_client_in("games", sam(), 7).unwrap();
    let bound = on_tv.start_session(&play("Blocks", 2)).await.unwrap().session;
    let own = h.start_session(&play("Blocks", 2)).await.unwrap().session;
    m.session_ended(7).await;
    let got = until("the sign-out", || async { Some(stopped(&h).await).filter(|s| s.len() == 3) }).await;
    assert_eq!(got[&bound], "signed-out");
    h.end_session(&own).await.unwrap();
    assert!(m.now_playing().is_empty());

    // And everything a process plays goes with the process.
    h.start_session(&play("Blocks", 2)).await.unwrap();
    m.set("games", false, vec!["sessions".into(), "store".into()], &wms_modules::Actor::default()).await.unwrap();
    assert!(m.now_playing().is_empty());
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_an_administrator_browses_and_a_module_writes_only_where_it_may() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    m.set_server(Arc::new(House::default())).unwrap();
    let schema = json!({"type": "object", "additionalProperties": false, "properties": {
        "into": {"type": "string", "format": "folder", "x-witty-access": "write"},
        "from": {"type": "string", "format": "folder"}, "word": {"type": "string"}}});
    let more = json!({"settings": "settings.json"});
    let asks = [("files.browse", false), ("files.read", false), ("files.write", false)];
    let h = on(&m, dir.path(), &manifest("tv", &asks, more), &[("settings.json", schema)]).await;
    let kept = dir.path().join("kept");
    std::fs::create_dir_all(kept.join("in")).unwrap();
    let at = ListFolderParams { path: kept.to_string_lossy().into_owned(), ..Default::default() };

    let as_ada = m.host_client("tv", Some(ada())).unwrap();
    let as_sam = m.host_client("tv", Some(sam())).unwrap();
    assert_eq!(as_ada.list_folder(&at).await.unwrap().entries[0].name, "in");
    as_ada.list_places().await.unwrap();
    for other in [&h, &as_sam] {
        assert_eq!(code(other.list_folder(&at).await), "WM4004");
        assert_eq!(code(other.list_places().await), "WM4004");
    }
    let bare = on(&m, dir.path(), &manifest("bare", &[("store", false)], json!({})), &[]).await;
    assert_eq!(code(bare.list_places().await), "WM2003", "without the capability");
    assert_eq!(code(bare.get_folder_space("into").await), "WM2003");

    let set = |k: &str, v: String| SettingsPut { values: [(k.to_owned(), json!(v))].into() };
    assert_eq!(code(h.get_folder_space("into").await), "WM4001", "not set yet");
    assert_eq!(code(h.get_folder_space("word").await), "WM3002", "not a folder");
    let own = dir.path().join("data/modules").to_string_lossy().into_owned();
    for bad in ["/etc/tv", "/srv/films/tv", "/srv", &own] {
        assert_eq!(code(as_ada.put_settings(&set("into", bad.into())).await), "WM4020", "{bad}");
    }
    let films = dir.path().join("films");
    std::fs::create_dir(&films).unwrap();
    std::fs::write(films.join("a"), b"x").unwrap();
    let (films, kept) = (films.to_string_lossy().into_owned(), kept.to_string_lossy().into_owned());
    assert_eq!(code(as_ada.put_settings(&set("from", own.clone())).await), "WM4020", "the server's own");
    for k in ["from", "into"] {
        assert_eq!(code(h.put_settings(&set(k, films.clone())).await), "WM2007", "a module picks no folder itself");
    }
    // Its program tries, in its box: it gets to a folder once it was picked, and no longer than that.
    let tries = {
        let m = &m;
        let ask = format!("/hello?read={films}/a&write={kept}/b").replace('\\', "/");
        move |want: Value| {
            let ask = ask.clone();
            async move {
                until(&format!("{want}"), || async {
                    let r = Request::get(&ask).body(Body::empty()).unwrap();
                    let answer = m.request("tv", Some(sam()), None, r).await.ok()?;
                    let (_, seen) = read(Ok(answer)).await;
                    (seen["tried"] == want).then_some(())
                })
                .await;
            }
        }
    };
    tries(json!({"read": false, "write": false})).await;
    as_ada.put_settings(&set("from", films.clone())).await.unwrap();
    tries(json!({"read": true, "write": false})).await;
    let as_ada = m.host_client("tv", Some(ada())).unwrap();
    as_ada.put_settings(&set("into", kept.clone())).await.unwrap();
    tries(json!({"read": true, "write": true})).await;
    let as_ada = m.host_client("tv", Some(ada())).unwrap();
    as_ada.put_settings(&set("from", String::new())).await.unwrap();
    tries(json!({"read": false, "write": true})).await;
    let h = m.host_client("tv", None).unwrap();
    let room = h.get_folder_space("into").await.unwrap();
    assert!(room.total > 0 && room.free <= room.total);
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn statistics_and_limits_are_told_only_to_who_may_know() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let house = Arc::new(House::default());
    m.set_server(house.clone()).unwrap();
    let asks = [("stats.read", false), ("users.read", false), ("library.read", false)];
    let h = on(&m, dir.path(), &manifest("stats", &asks, json!({})), &[]).await;
    let as_ada = m.host_client("stats", Some(ada())).unwrap();
    let as_sam = m.host_client("stats", Some(sam())).unwrap();
    let now = GetStatsNowParams { sections: Some("cpu, memory".into()) };
    let past = GetStatsHistoryParams { range: "1h".into(), series: Some("cpu".into()) };

    assert_eq!(code(h.get_stats_catalog().await), "WM4007", "for nobody");
    assert_eq!(code(h.get_stats_now(&now).await), "WM4007");
    let c = as_sam.get_stats_catalog().await.unwrap();
    assert_eq!((c.access.visible, c.series.len()), (false, 0), "told that it's hidden, and nothing else");
    assert_eq!(code(as_sam.get_stats_now(&now).await), "WM4007");
    assert_eq!(code(as_sam.get_stats_drives().await), "WM4007");
    *house.open_stats.lock().unwrap() = true;
    assert!(as_sam.get_stats_catalog().await.unwrap().access.visible);
    assert_eq!(as_sam.get_stats_now(&now).await.unwrap().server.unwrap().name, None);
    assert_eq!(as_sam.get_stats_report().await.unwrap().generated_at, 2, "their own libraries");
    assert_eq!(code(as_sam.get_stats_history(&past).await), "WM4004", "the whole machine");
    assert_eq!(code(as_sam.get_stats_drives().await), "WM4004");
    assert_eq!(as_ada.get_stats_now(&now).await.unwrap().server.unwrap().name.as_deref(), Some("cpu+memory"));
    assert!(as_ada.get_stats_history(&past).await.unwrap().series.contains_key("cpu"));
    as_ada.get_stats_drives().await.unwrap();

    let rating = |value: &str| RatingValue { system: "mpaa".into(), value: value.into() };
    let ask = |person: i64, ratings| RatingsAllowedRequest { person: person.to_string(), ratings };
    let both = || vec![rating("PG"), rating("R")];
    assert_eq!(h.ratings_allowed(&ask(2, both())).await.unwrap().allowed, [true, false]);
    assert_eq!(as_ada.ratings_allowed(&ask(1, both())).await.unwrap().allowed, [true, true]);
    assert_eq!(code(as_ada.ratings_allowed(&ask(2, both())).await), "WM2003", "someone else");
    assert_eq!(code(h.ratings_allowed(&ask(9, both())).await), "WM4001");
    for bad in [vec![], vec![rating("PG"); 201], vec![rating(&"P".repeat(33))]] {
        assert_eq!(code(h.ratings_allowed(&ask(2, bad)).await), "WM3002");
    }
    let items = |person: i64, items: Vec<String>| AllowedRequest { person: person.to_string(), items };
    let two = || vec!["1".to_owned(), "2".to_owned()];
    assert_eq!(h.items_allowed(&items(2, two())).await.unwrap().allowed, [true, false]);
    assert_eq!(code(as_sam.items_allowed(&items(1, two())).await), "WM2003");
    assert_eq!(code(h.items_allowed(&items(2, vec!["1".into(); 501])).await), "WM3002");

    // Limits: anyone's for the module itself, and never "none" for who can't be read.
    let sams = h.get_user_limits("2").await.unwrap();
    assert!(sams.limited && sams.limits.is_empty(), "only the module's own switches");
    assert_eq!(code(as_sam.get_user_limits("2").await), "WM2003", "a request made for them has theirs already");
    assert_eq!(code(as_ada.get_user_limits("2").await), "WM2003", "someone else");
    assert_eq!(code(h.get_user_limits("9").await), "WM4001");
    let nosy = on(&m, dir.path(), &manifest("nosy", &[("library.read", false)], json!({})), &[]).await;
    assert_eq!(code(nosy.get_user_limits("2").await), "WM2003", "without users.read");
    m.stop().await;
}

/// The file every command of the module `pics` took.
struct Sent(std::path::PathBuf);

impl wms_modules::UploadReader for Sent {
    fn open_for_module(&self, module: &str, id: &str) -> Option<(std::fs::File, wms_modules::UploadMeta)> {
        let meta = wms_modules::UploadMeta { name: "a.png".into(), content_type: "image/png".into(), size: 4 };
        (module == "pics" && id == "one").then(|| Some((std::fs::File::open(&self.0).ok()?, meta))).flatten()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_module_a_file_was_sent_to_reads_it() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let file = dir.path().join("sent");
    std::fs::write(&file, b"abcd").unwrap();
    m.uploads(Arc::new(Sent(file)));
    let pics = on(&m, dir.path(), &manifest("pics", &[], json!({})), &[]).await;
    let other = on(&m, dir.path(), &manifest("other", &[], json!({})), &[]).await;
    let got = pics.read_upload("one", Default::default()).await.unwrap();
    assert_eq!(to_bytes(got.into_body(), 100).await.unwrap(), b"abcd".as_slice());
    assert_eq!(code(other.read_upload("one", Default::default()).await), "WM4001", "another module's");
    assert_eq!(code(pics.read_upload("two", Default::default()).await), "WM4001", "an id nobody has");
    m.stop().await;
}
