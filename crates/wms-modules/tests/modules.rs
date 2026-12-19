// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module installed from a signed package, turned on and called: this test program, started again as the module.

#![allow(clippy::unwrap_used)]

use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Write, path::Path, time::Duration};
use witty::{
    Cx, Module, Problem,
    web::{Json, Router, get, post},
};
use witty_api::{
    host::{
        EmitEvent, HostClient, ListStoreParams, Notification, PersonSettings, Progress, PutStoreParams, SettingsPut,
        StorePut,
    },
    module::{Event, JobRun, Person},
};
use wms_modules::{Error, JobRunWhy, Modules};

/// Not a test: the module. Without the variable it does nothing. Every module of these tests runs it.
#[tokio::test]
async fn child() {
    if std::env::var(witty_api::wire::env::PROCESS).is_err() {
        return;
    }
    async fn hello(cx: Cx) -> Result<Json<Value>, Problem> {
        Ok(Json(json!(cx.host().hello().await?)))
    }
    /// Keeps each event it hears in its store, as `got/<type>/<id>`.
    async fn record(cx: Cx, e: Event) -> Result<(), Problem> {
        let key = format!("got/{}/{}", e.r#type, e.id);
        cx.host().put_store(&key, &PutStoreParams::default(), &StorePut { value: e.data }).await?;
        Ok(())
    }
    /// Says it is half way, and finishes once the store has `go`.
    async fn sync(cx: Cx, run: JobRun) -> Result<(), Problem> {
        cx.progress(&run, 0.5, "half way").await?;
        for _ in 0..600 {
            if cx.host().get_store("go").await.is_ok() {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(Problem::mismatch("never told to go"))
    }
    let m = Module::new()
        .routes(Router::new().route("/hello", get(hello)).route("/admin", post(|| async {})))
        .event("settings.changed", record)
        .event("echo.said", record)
        .event("user.deleted", record)
        .event("library.item.added", record)
        .job("sync", sync);
    let _ = m.run().await;
}

/// A package of a module, signed with a new key: its manifest, its routes and its other files.
fn package(dir: &Path, manifest: &Value, more: &[(&str, Value)]) -> std::path::PathBuf {
    let op = |id: &str, auth: &str| {
        format!(r#"{{"operationId":"{id}","x-witty-auth":"{auth}","responses":{{"200":{{}}}}}}"#)
    };
    let routes = format!(
        r#"{{"openapi":"3.1.0","info":{{"title":"T","version":"1"}},"paths":{{"/hello":{{"get":{}}},"/admin":{{"post":{}}}}}}}"#,
        op("hello", "user"),
        op("admin", "admin")
    );
    let program = format!("bin/{}/main{}", wms_modules::platform(), if cfg!(windows) { ".exe" } else { "" });
    let mut files = std::collections::BTreeMap::from([
        ("api.json".to_owned(), routes.into_bytes()),
        (program, b"started from the test's own program".to_vec()),
        ("witty.json".to_owned(), manifest.to_string().into_bytes()),
    ]);
    files.extend(more.iter().map(|(n, v)| ((*n).to_owned(), v.to_string().into_bytes())));
    let digests: String = files
        .iter()
        .map(|(n, b)| format!("{}  {n}\n", Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect::<String>()))
        .collect();
    let file = dir.join(format!("{}.wmod", manifest["id"].as_str().unwrap()));
    let mut z = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
    let o = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
    for (name, bytes) in files.iter().chain([(&"META-INF/DIGESTS".to_owned(), &digests.into_bytes())]) {
        z.start_file(name.as_str(), o).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap();
    let (private, _) = witty_engine::pack::keygen();
    let key = dir.join("key");
    std::fs::write(&key, private).unwrap();
    witty_engine::pack::sign(&file, &key).unwrap();
    file
}

/// A manifest, with what the module asks for, as the capabilities and whether each is optional.
fn manifest(id: &str, asks: &[(&str, bool)], more: Value) -> Value {
    let asks: Vec<Value> = asks
        .iter()
        .map(|(c, optional)| json!({"capability": c, "why": "The test needs it.", "optional": optional}))
        .collect();
    let mut m = json!({"id":id,"name":"Echo","version":"1.0.0","publisher":"someone","license":"MIT","status":"stable",
        "summary":"Says hello.","api":"7","server":">=0.10.0-alpha","routes":"api.json",
        "processes":{"main":{"limits":{"memory":"100MB","cpu":1}}},
        "permissions": asks});
    if let (Some(m), Some(more)) = (m.as_object_mut(), more.as_object()) {
        m.extend(more.clone());
    }
    m
}

/// Modules that run this test program.
async fn open(dir: &Path) -> (wms_db::Db, Modules) {
    let data = dir.join("data");
    let db = wms_db::Db::open(&data).unwrap();
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let command = [&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec();
    let m = Modules::open_running(db.clone(), &data, "0.10.0-alpha", Some(command)).await.unwrap();
    (db, m)
}

/// Waits until `f` answers something, for up to 30 seconds.
async fn until<T, F: Future<Output = Option<T>>>(what: &str, f: impl Fn() -> F) -> T {
    for _ in 0..600 {
        if let Some(t) = f().await {
            return t;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what} never happened");
}

async fn call(m: &Modules, person: Option<&Person>, method: &str, path: &str) -> (u16, Value) {
    let r = Request::builder().method(method).uri(path).body(Body::empty()).unwrap();
    match m.request("echo", person.cloned(), r).await {
        Ok(a) => {
            let status = a.status().as_u16();
            let body = to_bytes(a.into_body(), 1 << 20).await.unwrap();
            (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
        }
        Err(p) => (p.status, json!({"code": p.code})),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_is_installed_turned_on_and_called() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let admin = Person { id: 1, name: "Ada".into(), admin: true, ..Default::default() };
    let sam = Person { id: 2, name: "Sam".into(), ..Default::default() };

    let echo = manifest("echo", &[("library.read", false), ("notify", true)], json!({}));
    let installed = m.install(&package(dir.path(), &echo, &[])).await.unwrap();
    assert_eq!((installed.id.as_str(), installed.version.as_str(), installed.enabled), ("echo", "1.0.0", false));
    assert_eq!(
        installed.asks.iter().map(|a| (a.capability.as_str(), a.optional)).collect::<Vec<_>>(),
        [("library.read", false), ("notify", true)]
    );
    assert_eq!(call(&m, Some(&admin), "GET", "/hello").await, (404, json!({"code": "WM5004"})), "installed off");

    assert!(matches!(m.set("echo", true, vec![]).await, Err(Error::Invalid(_))), "it can't run without library.read");
    assert!(
        matches!(m.set("echo", true, vec!["users.read".into()]).await, Err(Error::Invalid(_))),
        "it doesn't ask for that"
    );
    let on = m.set("echo", true, vec!["library.read".into()]).await.unwrap();
    assert!(on.enabled);

    let (status, hello) = call(&m, Some(&sam), "GET", "/hello").await;
    assert_eq!(status, 200, "{hello}");
    assert_eq!(hello["host"], "WittyMediaServer");
    assert_eq!(hello["module"], "echo");
    assert_eq!(hello["capabilities"], json!(["library.read"]), "only what was agreed to");
    assert_eq!(call(&m, None, "GET", "/hello").await.0, 401);
    assert_eq!(call(&m, Some(&sam), "POST", "/admin").await.0, 403);
    assert_eq!(call(&m, Some(&admin), "POST", "/admin").await.0, 200);
    assert_eq!(call(&m, Some(&admin), "GET", "/not/there").await.0, 404);

    assert!(!m.set("echo", false, vec!["library.read".into()]).await.unwrap().enabled);
    assert_eq!(call(&m, Some(&admin), "GET", "/hello").await.0, 404, "turned off");
    assert_eq!(m.list().await.unwrap().len(), 1);
    m.stop().await;
}

/// The code of what went wrong.
fn code<T: std::fmt::Debug>(r: Result<T, witty_api::Problem>) -> String {
    r.unwrap_err().code
}

fn values(v: Value) -> BTreeMap<String, Value> {
    serde_json::from_value(v).unwrap()
}

/// What a module saw of the events of one type.
async fn heard(h: &HostClient, kind: &str) -> Vec<Value> {
    let q = ListStoreParams { prefix: Some(format!("got/{kind}/")), cursor: None };
    h.list_store(&q).await.unwrap().entries.into_iter().map(|e| e.value).collect()
}

fn count(data: &Path, sql: &str) -> i64 {
    let c = rusqlite::Connection::open(data.join("data").join(wms_db::FILE)).unwrap();
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_keeps_settings_and_a_store_sends_events_and_notes_and_runs_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let (db, m) = open(dir.path()).await;
    {
        let c = rusqlite::Connection::open(dir.path().join("data").join(wms_db::FILE)).unwrap();
        for (name, role) in [("ada", "admin"), ("sam", "adult")] {
            let sql =
                "INSERT INTO accounts (name, name_key, role, password_hash, created_at) VALUES (?1, ?1, ?2, '', 1)";
            c.execute(sql, [name, role]).unwrap();
        }
    }
    let ada = Person { id: 1, name: "ada".into(), admin: true, ..Default::default() };
    let sam = Person { id: 2, name: "sam".into(), ..Default::default() };

    let settings = json!({"type":"object","additionalProperties":false,"properties":{
        "greeting":{"type":"string","default":"hello"},
        "count":{"type":"integer","minimum":0},
        "apiKey":{"type":"string","x-witty-secret":true},
        "theme":{"type":"string","enum":["light","dark"],"default":"light","x-witty-scope":"person"}}});
    let said = json!({"type":"object","properties":{"text":{"type":"string"}},"required":["text"]});
    let asks = [
        ("library.read", false),
        ("notify", false),
        ("store", false),
        ("secrets", false),
        ("events.emit", false),
        ("jobs", false),
    ];
    let echo = manifest(
        "echo",
        &asks,
        json!({"settings":"settings.json",
            "events":{"emit":[{"type":"said","schema":"said.json"}],"subscribe":[{"type":"settings.changed","wake":true},
                {"type":"user.deleted","wake":true},{"type":"library.item.added","wake":true}]},
            "declares":{"notifyKinds":[{"id":"done","label":"Done"}]},
            "extends":{"jobs":[{"id":"sync","label":"Sync","process":"main","byHand":true}]}}),
    );
    let echo = package(dir.path(), &echo, &[("settings.json", settings), ("said.json", said)]);
    let ear = manifest(
        "ear",
        &[("store", false)],
        json!({"events":{"subscribe":[{"type":"echo.said","wake":true},{"type":"library.item.added","wake":true}]}}),
    );
    let ear = package(dir.path(), &ear, &[]);
    m.install(&echo).await.unwrap();
    m.install(&ear).await.unwrap();
    m.set("echo", true, asks.iter().map(|(c, _)| (*c).into()).collect()).await.unwrap();
    m.set("ear", true, vec!["store".into()]).await.unwrap();
    let module = m.host_client("echo", None).unwrap();
    let as_sam = m.host_client("echo", Some(sam.clone())).unwrap();
    let as_ada = m.host_client("echo", Some(ada.clone())).unwrap();
    let put = |v: Value| SettingsPut { values: values(v) };
    let mine = |v: Value| PersonSettings { values: values(v) };

    // The server's settings, checked against the schema.
    let s = module.get_settings().await.unwrap();
    assert_eq!(json!(s.values), json!({"greeting": "hello", "theme": "light"}), "the defaults");
    assert!(s.person.is_empty(), "nobody");
    assert_eq!(code(as_sam.put_settings(&put(json!({"count": 3}))).await), "WM2007", "only an administrator");
    for wrong in [json!({"count": -1}), json!({"theme": "dark"}), json!({"nope": 1})] {
        assert_eq!(code(module.put_settings(&put(wrong.clone())).await), "WM3002", "{wrong}");
    }
    module.put_settings(&put(json!({"count": 3, "greeting": "hi"}))).await.unwrap();
    as_ada.put_settings(&put(json!({"count": 4}))).await.unwrap();
    m.set_settings("echo", values(json!({"apiKey": "s3cret"}))).await.unwrap();
    let s = module.get_settings().await.unwrap();
    assert_eq!(json!(s.values), json!({"count": 4, "greeting": "hi", "theme": "light"}), "never a secret");
    assert_eq!(module.get_secret("apiKey").await.unwrap().value, "s3cret");
    assert_eq!(code(module.get_secret("greeting").await), "WM4001", "not a secret");
    module.put_settings(&put(json!({"greeting": null}))).await.unwrap();
    assert_eq!(module.get_settings().await.unwrap().values["greeting"], "hello", "null is the default again");

    // Each person's own.
    assert_eq!(code(module.put_my_settings(&mine(json!({"theme": "dark"}))).await), "WM4003");
    for wrong in [json!({"count": 1}), json!({"nope": 1}), json!({"theme": "blue"})] {
        assert_eq!(code(as_sam.put_my_settings(&mine(wrong.clone())).await), "WM3002", "{wrong}");
    }
    as_sam.put_my_settings(&mine(json!({"theme": "dark"}))).await.unwrap();
    assert_eq!(json!(as_sam.get_settings().await.unwrap().person), json!({"theme": "dark"}));
    assert_eq!(json!(as_ada.get_settings().await.unwrap().person), json!({"theme": "light"}));
    assert_eq!(module.get_settings().await.unwrap().values["theme"], "light", "the server's has the default");
    as_sam.put_my_settings(&mine(json!({"theme": null}))).await.unwrap();
    assert_eq!(json!(as_sam.get_settings().await.unwrap().person), json!({"theme": "light"}));
    as_sam.put_my_settings(&mine(json!({"theme": "dark"}))).await.unwrap();
    // The module heard of each change, its own and a person's.
    let changes = until("settings.changed", || async {
        let h = heard(&module, "settings.changed").await;
        (h.len() == 7).then_some(h)
    })
    .await;
    assert!(changes.contains(&json!({"keys": ["theme"]})) && changes.contains(&json!({"keys": ["apiKey"]})));

    // The store.
    let no = PutStoreParams::default();
    let at = |v: &str| PutStoreParams { if_match: Some(v.into()) };
    let value = |v: Value| StorePut { value: v };
    assert_eq!(module.put_store("a", &no, &value(json!({"n": 1}))).await.unwrap().version, 1);
    assert_eq!(module.put_store("a", &at("1"), &value(json!({"n": 2}))).await.unwrap().version, 2);
    assert_eq!(code(module.put_store("a", &at("1"), &value(json!(3))).await), "WM4002", "it changed");
    assert_eq!(code(module.put_store("b", &at("1"), &value(json!(3))).await), "WM4002", "it isn't there");
    assert_eq!(module.get_store("a").await.unwrap().value, json!({"n": 2}));
    assert_eq!(code(m.host_client("ear", None).unwrap().get_store("a").await), "WM4001", "each its own");
    assert_eq!(code(module.put_store(&"k".repeat(129), &no, &value(json!(1))).await), "WM3002", "a long key");
    assert_eq!(code(module.put_store("x", &no, &value(json!("v".repeat(70_000)))).await), "WM3003", "a large value");
    for i in 0..150 {
        module.put_store(&format!("p/{i:03}"), &no, &value(json!(i))).await.unwrap();
    }
    let first = module.list_store(&ListStoreParams { prefix: Some("p/".into()), cursor: None }).await.unwrap();
    assert_eq!((first.entries.len(), first.entries[0].key.as_str()), (100, "p/000"));
    let next = module.list_store(&ListStoreParams { prefix: Some("p/".into()), cursor: first.next }).await.unwrap();
    assert_eq!((next.entries.len(), next.entries[0].key.as_str(), next.next), (50, "p/100", None));
    let mut full = None;
    for i in 0..20 {
        if let Err(p) = module.put_store(&format!("big/{i}"), &no, &value(json!("v".repeat(60_000)))).await {
            full = Some((i, p.code));
            break;
        }
    }
    assert!(matches!(full, Some((15..=17, ref c)) if c == "WM3003"), "1 MiB a module: {full:?}");
    module.delete_store("a").await.unwrap();
    module.delete_store("a").await.unwrap();
    assert_eq!(code(module.get_store("a").await), "WM4001");

    // Events, to the modules that subscribe.
    let emit = |kind: &str, data: Value| EmitEvent { r#type: kind.into(), data };
    assert_eq!(code(module.emit_event(&emit("said", json!({}))).await), "WM3002", "not its schema");
    assert_eq!(code(module.emit_event(&emit("shouted", json!({}))).await), "WM3002", "not declared");
    assert_eq!(code(m.host_client("ear", None).unwrap().emit_event(&emit("said", json!({}))).await), "WM2003");
    module.emit_event(&emit("said", json!({"text": "hi"}))).await.unwrap();
    let ear = m.host_client("ear", None).unwrap();
    let got = until("echo.said", || async { Some(heard(&ear, "echo.said").await).filter(|h| !h.is_empty()) }).await;
    assert_eq!(got, [json!({"text": "hi"})]);
    assert!(heard(&module, "echo.said").await.is_empty(), "echo doesn't subscribe to its own");

    // The host's events, to each module that subscribes and may hear them.
    m.publish("settings.changed", json!({"keys": ["greeting"]}));
    m.publish("playback.started", json!({"item": "7", "user": 2}));
    m.publish("user.deleted", json!({"user": 9}));
    m.publish("library.item.added", json!({"item": "7", "library": "1"}));
    for (n, kind) in [(1, "user.deleted"), (2, "library.item.added")] {
        let got = until(kind, || async { Some(heard(&module, kind).await).filter(|h| !h.is_empty()) }).await;
        assert_eq!(got.len(), 1, "{n}: {kind} once");
    }
    // What ear would have heard came before what echo heard last, in the same order.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(heard(&ear, "library.item.added").await.is_empty(), "ear may not read the library");
    assert!(heard(&ear, "user.deleted").await.is_empty(), "ear doesn't subscribe");
    assert_eq!(heard(&module, "settings.changed").await.len(), 7, "the host's own: not published to all");

    // Notifications: to the administrators when nobody is named.
    let note =
        |kind: &str, to: Vec<i64>| Notification { kind: kind.into(), title: "Synced".into(), to, ..Default::default() };
    assert_eq!(code(module.notify(&note("spam", vec![])).await), "WM3002");
    module.notify(&note("done", vec![])).await.unwrap();
    module.notify(&Notification { link: Some("discs/7".into()), ..note("done", vec![2]) }).await.unwrap();
    let notes = wms_notify::Notifications::new(db.clone());
    let to_ada = notes.list(1, 0, 0).await.unwrap();
    assert_eq!((to_ada.len(), to_ada[0].kind, to_ada[0].title.as_str()), (1, wms_notify::Kind::Messages, "Synced"));
    assert_eq!(notes.list(2, 0, 0).await.unwrap()[0].link, "/modules/echo/discs/7");

    // A job, as a task of the server's, with what the module says of how far it got.
    let stray = Progress { run: "sync-nope".into(), done: Some(0.5), note: None };
    assert_eq!(code(module.job_progress(&stray).await), "WM4001");
    let core = wms_core::Core::new(db.clone()).await.unwrap();
    let modules = m.clone();
    let task = core
        .start_task("module.echo.sync", "Sync", move |p| async move {
            let report = move |done: Option<f64>, note: Option<String>| {
                p.report(done.map(|d| (d * 100.0).round() as u8), note.unwrap_or_default());
            };
            match modules.run_job("echo", "sync", JobRunWhy::Hand, report).await {
                Ok(_) => Ok("Synced.".into()),
                Err(e) => Err(wms_core::Unfinished::Failed(e.to_string())),
            }
        })
        .await
        .unwrap();
    until("progress", || async {
        let t = core.task(task.id).await.unwrap();
        (t.percent == Some(50) && t.detail.as_deref() == Some("half way")).then_some(())
    })
    .await;
    module.put_store("go", &no, &value(json!(true))).await.unwrap();
    until("the end", || async {
        let t = core.task(task.id).await.unwrap();
        (t.state != wms_core::TaskState::Running).then_some(t)
    })
    .await;
    assert_eq!(core.task(task.id).await.unwrap().state, wms_core::TaskState::Done);

    // A person's own go with them, and everything goes with the module.
    let mine_of = |id: i64| format!("SELECT count(*) FROM module_person_settings WHERE account_id = {id}");
    assert_eq!(count(dir.path(), &mine_of(2)), 1);
    {
        let c = rusqlite::Connection::open(dir.path().join("data").join(wms_db::FILE)).unwrap();
        c.pragma_update(None, "foreign_keys", true).unwrap();
        c.execute("DELETE FROM accounts WHERE id = 2", []).unwrap();
    }
    assert_eq!(count(dir.path(), &mine_of(2)), 0);
    m.remove("echo", false).await.unwrap();
    for table in ["module_settings", "module_store", "module_person_settings"] {
        assert_eq!(count(dir.path(), &format!("SELECT count(*) FROM {table} WHERE module = 'echo'")), 0, "{table}");
    }
    assert!(count(dir.path(), "SELECT count(*) FROM module_store WHERE module = 'ear'") > 0, "ear keeps its own");
    assert!(!dir.path().join("data/modules/echo").exists());
    assert!(matches!(m.get("echo").await, Err(Error::NotFound(_))));
    m.stop().await;
}
