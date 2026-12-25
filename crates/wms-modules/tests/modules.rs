// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module installed from a signed package, turned on and called: this test program, started again as the module.

#![allow(clippy::unwrap_used)]

use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path, time::Duration};
#[path = "support/run.rs"]
mod run;
#[path = "support/package.rs"]
mod support;

use run::{House, code, count, open, until};
use support::{manifest, package};
use witty::{
    Cx, Module, Problem,
    web::{Json, Router, get, post},
};
use witty_api::{
    host::{
        DiscMedia, EmitEvent, FeatureSource, GetItemParams, HostClient, Item, ItemDetail, ItemFile, ListStoreParams,
        LiveWindow, Notification, PersonSettings, PlayoutEntry, Progress, PutStoreParams, ReadScanFileParams,
        SecondAudio, SettingsPut, Slate, SlateNext, StorePut, StreamSource, TranscodeLimits, TranscodeOutput,
        TranscodeOutputFormat, TranscodeRequest, TranscodeRequestHdr, TranscodeRequestProfile,
    },
    module::{Event, JobRun, Person, PersonKindsOff},
};
use wms_modules::{
    Actor, Answer, CheckResult, Error, Folders, Found, Identified, Identify, ItemChange, JobRunWhy, Library, Modules,
    Place, ScanClaims, ScannedBy, Served, Transcoding, Unidentified, Watcher,
};

/// Not a test: the module. Without the variable it does nothing. Every module of these tests runs it.
#[tokio::test]
async fn child() {
    if std::env::var(witty_api::wire::env::PROCESS).is_err() {
        return;
    }
    async fn hello(cx: Cx) -> Result<Json<Value>, Problem> {
        Ok(Json(json!(cx.host().hello().await?)))
    }
    /// Who the module is told is asking.
    async fn who(cx: Cx) -> Result<Json<Value>, Problem> {
        Ok(Json(json!(cx.person().map(|p| (p.id.clone(), p.admin)))))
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
        .routes(
            Router::new()
                .route("/hello", get(hello))
                .route("/who", get(who))
                .route("/admin", post(|| async {}))
                .route("/tune/{channel}", get(tune)),
        )
        .event("settings.changed", record)
        .event("echo.said", record)
        .event("user.deleted", record)
        .event("library.item.added", record)
        .event("library.items.changed", record)
        .event("transcode.ended", record)
        .job("sync", sync)
        .check("up", |_| async { Ok(CheckResult { ok: true, ..Default::default() }) })
        .check("tuner", |_| async {
            let (detail, fix) = (Some("The tuner is gone.".into()), Some("Plug it in.".into()));
            Ok(CheckResult { ok: false, detail, fix })
        })
        .identify(identify)
        .feature("disc.playback", "titles", disc_titles)
        .feature("disc.playback", "media", disc_media);
    let _ = m.run().await;
}

/// A tuner module's stream of a channel: `<channel>.ts` of its data folder, after which it says nothing more. One it has
/// no file of is encrypted.
async fn tune(axum::extract::Path(channel): axum::extract::Path<String>) -> axum::response::Response {
    let data = std::env::var(witty_api::wire::env::DATA).unwrap();
    let file = Path::new(&data).join(format!("{channel}.ts"));
    // Written when the answer is let go of: the tuner is free again.
    let held = Released(Path::new(&data).join(format!("{channel}.released")));
    let Ok(bytes) = std::fs::read(file) else {
        return axum::response::IntoResponse::into_response(axum::http::StatusCode::FORBIDDEN);
    };
    let rest = futures_util::StreamExt::chain(
        futures_util::stream::iter([Ok::<_, std::io::Error>(axum::body::Bytes::from(bytes))]),
        futures_util::StreamExt::map(futures_util::stream::pending(), move |nothing| {
            let _ = &held;
            nothing
        }),
    );
    axum::response::Response::new(Body::from_stream(rest))
}

struct Released(std::path::PathBuf);

impl Drop for Released {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.0, b"released");
    }
}

/// Takes roms, never answers about one, stops on another, and has a problem with a third.
async fn identify(_: Cx, f: Identify) -> Result<Identified, Problem> {
    match f.path.as_str() {
        "hangs.rom" => std::future::pending().await,
        "stops.rom" => std::process::exit(1),
        "bad.rom" => Err(Problem::new(422, "ROM422", "That rom can't be read", "")),
        path => Ok(Identified { claim: path.ends_with(".rom"), kind: Some(f.kind), ..Default::default() }),
    }
}

/// The disc of the disc tests: one disc, `disc-1`, with a short title 1 and a main title 3 of 12 seconds.
const DISC: &str = "disc-1";
const VOB: &str = "VIDEO_TS/VTS_01_1.VOB";

/// Counts a call in the module's store, as `asked/<call>`.
async fn asked(cx: &Cx, call: &str) -> Result<(), Problem> {
    let key = format!("asked/{call}");
    let n = cx.host().get_store(&key).await.map_or(0, |v| v.value.as_i64().unwrap_or(0));
    cx.host().put_store(&key, &PutStoreParams::default(), &StorePut { value: json!(n + 1) }).await?;
    Ok(())
}

/// `disc.playback`'s `titles`, as a disc module answers it.
async fn disc_titles(cx: Cx, q: Value) -> Result<Value, Problem> {
    asked(&cx, "titles").await?;
    if q["item"] != DISC {
        return Err(Problem::new(404, "DISC404", "The disc has no such title", ""));
    }
    Ok(json!({"kind": "dvd", "main": 3, "titles": [
        {"n": 1, "durationSec": 4.0, "chapters": 1},
        {"n": 3, "durationSec": 12.0, "chapters": 4, "main": true}]}))
}

/// `disc.playback`'s `media`: the whole of the test's VOB is title 3, and from and to cut it.
async fn disc_media(cx: Cx, q: Value) -> Result<Value, Problem> {
    asked(&cx, "media").await?;
    let ttn = match q["ttn"].as_i64().unwrap_or(0) {
        0 => 3,
        n => n,
    };
    if q["item"] != DISC || ttn != 3 {
        return Err(Problem::new(404, "DISC404", "The disc has no such title", ""));
    }
    let (from, to) = (q["from"].as_f64().unwrap_or(0.0), q["to"].as_f64().unwrap_or(12.0));
    if to <= from || to > 12.0 {
        return Err(Problem::new(422, "DISC422", "This disc can't be played", "to is not after where it starts"));
    }
    let size = cx.host().get_store("disc/size").await?.value;
    Ok(json!({"start": from, "length": to - from, "media": {"type": "clip", "token": "t3", "container": "mpeg",
        "files": [VOB], "extents": [[0, 0, size]],
        "segments": [{"bytes": size, "startSec": 0.0, "durationSec": 12.0}], "durationSec": 12.0}}))
}

async fn call(m: &Modules, person: Option<&Person>, method: &str, path: &str) -> (u16, Value) {
    let r = Request::builder().method(method).uri(path).body(Body::empty()).unwrap();
    match m.request("echo", person.cloned(), Some(1), r).await {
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
    let admin = Person { id: "1".into(), name: "Ada".into(), admin: true, ..Default::default() };
    let sam = Person { id: "2".into(), name: "Sam".into(), ..Default::default() };

    let echo = manifest("echo", &[("library.read", false), ("notify", true)], json!({}));
    let installed = m.install_trusted(&package(dir.path(), &echo, &[]), &Actor::default()).await.unwrap();
    assert_eq!((installed.id.as_str(), installed.version.as_str(), installed.enabled), ("echo", "1.0.0", false));
    assert_eq!(
        installed.asks.iter().map(|a| (a.capability.as_str(), a.optional)).collect::<Vec<_>>(),
        [("library.read", false), ("notify", true)]
    );
    assert_eq!(call(&m, Some(&admin), "GET", "/hello").await, (404, json!({"code": "WM5004"})), "installed off");

    assert!(
        matches!(m.set("echo", true, vec![], &Actor::default()).await, Err(Error::Invalid(_))),
        "it can't run without library.read"
    );
    assert!(
        matches!(m.set("echo", true, vec!["users.read".into()], &Actor::default()).await, Err(Error::Invalid(_))),
        "it doesn't ask for that"
    );
    let on = m.set("echo", true, vec!["library.read".into()], &Actor::default()).await.unwrap();
    assert!(on.enabled);

    let (status, hello) = call(&m, Some(&sam), "GET", "/hello").await;
    assert_eq!(status, 200, "{hello}");
    assert_eq!(hello["host"], "WittyMediaServer");
    assert_eq!(hello["module"], "echo");
    assert_eq!(hello["capabilities"], json!(["library.read"]), "only what was agreed to");
    assert_eq!(call(&m, None, "GET", "/hello").await.0, 401);
    assert_eq!(call(&m, Some(&sam), "POST", "/admin").await.0, 403);
    // What a browser says about who it is doesn't reach the module.
    let forged = json!({"person": {"id": "1", "name": "Ada", "admin": true}}).to_string();
    let forged = base64::Engine::encode(&base64::prelude::BASE64_URL_SAFE_NO_PAD, forged);
    let r = Request::builder()
        .uri("/who")
        .header(witty_api::wire::headers::CONTEXT, forged)
        .header(witty_api::wire::headers::TOKEN, "a token")
        .body(Body::empty())
        .unwrap();
    let a = m.request("echo", Some(sam.clone()), Some(1), r).await.unwrap();
    let body = to_bytes(a.into_body(), 1 << 20).await.unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), json!(["2", false]));
    assert_eq!(call(&m, Some(&admin), "POST", "/admin").await.0, 200);
    assert_eq!(call(&m, Some(&admin), "GET", "/not/there").await.0, 404);

    assert!(!m.set("echo", false, vec!["library.read".into()], &Actor::default()).await.unwrap().enabled);
    assert_eq!(call(&m, Some(&admin), "GET", "/hello").await.0, 404, "turned off");
    assert_eq!(m.list().await.unwrap().len(), 1);
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_modules_own_checks_are_asked_while_it_is_on() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let check = |id: &str| json!({"id": id, "label": format!("Is {id} well"), "process": "main"});
    // The module answers the first two; the last it only declares.
    let checks = json!({"extends": {"checks": [check("up"), check("tuner"), check("lost")]}});
    m.install_trusted(&package(dir.path(), &manifest("echo", &[], checks), &[]), &Actor::default()).await.unwrap();
    assert!(m.run_checks("echo").await.is_empty(), "it is off");
    assert!(m.run_checks("nobody").await.is_empty());

    m.set("echo", true, vec![], &Actor::default()).await.unwrap();
    let answers = m.run_checks("echo").await;
    let asked: Vec<_> = answers.iter().map(|a| (a.id.as_str(), a.label.as_str())).collect();
    assert_eq!(asked, [("up", "Is up well"), ("tuner", "Is tuner well"), ("lost", "Is lost well")]);
    assert!(answers[0].answer.as_ref().unwrap().ok);
    let tuner = answers[1].answer.as_ref().unwrap();
    assert_eq!((tuner.ok, tuner.fix.as_deref()), (false, Some("Plug it in.")));
    assert!(answers[2].answer.is_err(), "it declares a check it doesn't answer");
    m.stop().await;
}

fn values(v: Value) -> BTreeMap<String, Value> {
    serde_json::from_value(v).unwrap()
}

/// What a module saw of the events of one type.
async fn heard(h: &HostClient, kind: &str) -> Vec<Value> {
    let q = ListStoreParams { prefix: Some(format!("got/{kind}/")), cursor: None };
    h.list_store(&q).await.unwrap().entries.into_iter().map(|e| e.value).collect()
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
    let ada = Person { id: "1".into(), name: "ada".into(), admin: true, ..Default::default() };
    let sam = Person { id: "2".into(), name: "sam".into(), ..Default::default() };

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
    m.install_trusted(&echo, &Actor::default()).await.unwrap();
    m.install_trusted(&ear, &Actor::default()).await.unwrap();
    m.set("echo", true, asks.iter().map(|(c, _)| (*c).into()).collect(), &Actor::default()).await.unwrap();
    m.set("ear", true, vec!["store".into()], &Actor::default()).await.unwrap();
    let module = m.host_client("echo", None).unwrap();
    let as_sam = m.host_client("echo", Some(sam.clone())).unwrap();
    let as_ada = m.host_client("echo", Some(ada.clone())).unwrap();
    let put = |v: Value| SettingsPut { values: values(v) };
    let mine = |v: Value| PersonSettings { values: values(v) };

    // The server's settings, checked against the schema.
    let s = module.get_settings().await.unwrap();
    assert_eq!(json!(s.values), json!({"greeting": "hello", "theme": "light"}), "the defaults");
    assert!(s.person.is_empty() && s.person_set.is_empty(), "nobody");
    assert!(s.set.is_empty(), "nothing but defaults");
    assert_eq!(code(as_sam.put_settings(&put(json!({"count": 3}))).await), "WM2007", "only an administrator");
    for wrong in [json!({"count": -1}), json!({"theme": "dark"}), json!({"nope": 1})] {
        assert_eq!(code(module.put_settings(&put(wrong.clone())).await), "WM3002", "{wrong}");
    }
    module.put_settings(&put(json!({"count": 3, "greeting": "hi"}))).await.unwrap();
    as_ada.put_settings(&put(json!({"count": 4}))).await.unwrap();
    m.set_settings("echo", values(json!({"apiKey": "s3cret"})), &Actor::default()).await.unwrap();
    let s = module.get_settings().await.unwrap();
    assert_eq!(json!(s.values), json!({"count": 4, "greeting": "hi", "theme": "light"}), "never a secret");
    assert_eq!(s.set, ["apiKey", "count", "greeting"], "that a secret is set may be known");
    assert_eq!(module.get_secret("apiKey").await.unwrap().value, "s3cret");
    assert_eq!(code(module.get_secret("greeting").await), "WM4001", "not a secret");
    module.put_settings(&put(json!({"greeting": null}))).await.unwrap();
    let s = module.get_settings().await.unwrap();
    assert_eq!(s.values["greeting"], "hello", "null is the default again");
    assert_eq!(s.set, ["apiKey", "count"]);

    // Each person's own.
    assert_eq!(code(module.put_my_settings(&mine(json!({"theme": "dark"}))).await), "WM4003");
    for wrong in [json!({"count": 1}), json!({"nope": 1}), json!({"theme": "blue"})] {
        assert_eq!(code(as_sam.put_my_settings(&mine(wrong.clone())).await), "WM3002", "{wrong}");
    }
    as_sam.put_my_settings(&mine(json!({"theme": "dark"}))).await.unwrap();
    assert_eq!(json!(as_sam.get_settings().await.unwrap().person), json!({"theme": "dark"}));
    assert_eq!(as_sam.get_settings().await.unwrap().person_set, ["theme"]);
    let adas = as_ada.get_settings().await.unwrap();
    assert_eq!((json!(adas.person), adas.person_set.len()), (json!({"theme": "light"}), 0));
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
    m.publish("playback.started", json!({"item": "7", "user": "2"}));
    m.publish("user.deleted", json!({"user": "9"}));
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
    assert_eq!((to_ada.len(), to_ada[0].kind), (1, wms_notify::Kind::Messages));
    // The module's words are its own: marked, so that nothing translates them.
    assert_eq!(to_ada[0].title, wms_words::isolate("Synced"));
    assert_eq!(notes.list(2, 0, 0).await.unwrap()[0].link, "/modules/echo/discs/7");

    // A job, as a task of the server's, with what the module says of how far it got.
    let stray = Progress { run: "sync-nope".into(), done: Some(0.5), note: None };
    assert_eq!(code(module.job_progress(&stray).await), "WM4001");
    let core = wms_core::Core::new(db.clone()).await.unwrap();
    let origin = wms_core::Origin {
        address: std::net::Ipv4Addr::LOCALHOST.into(),
        here: true,
        home: true,
        secure: false,
        proxied: false,
    };
    let signed_in = core.sign_in("ada", None, None, "test".into(), origin).await.unwrap();
    let viewer = core.viewer(&signed_in.token).await.unwrap().unwrap();
    let modules = m.clone();
    let task = core
        .start_task(wms_core::TaskSpec::new("module.echo.sync", "Sync"), move |p| async move {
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
        let t = core.task(&viewer, task.id).await.unwrap();
        (t.percent == Some(50) && t.detail.as_deref() == Some("half way")).then_some(())
    })
    .await;
    module.put_store("go", &no, &value(json!(true))).await.unwrap();
    until("the end", || async {
        let t = core.task(&viewer, task.id).await.unwrap();
        (t.state != wms_core::TaskState::Running).then_some(t)
    })
    .await;
    assert_eq!(core.task(&viewer, task.id).await.unwrap().state, wms_core::TaskState::Done);

    // A person's own go with them, and everything goes with the module.
    let mine_of = |id: i64| format!("SELECT count(*) FROM module_person_settings WHERE account_id = {id}");
    assert_eq!(count(dir.path(), &mine_of(2)), 1);
    {
        let c = rusqlite::Connection::open(dir.path().join("data").join(wms_db::FILE)).unwrap();
        c.pragma_update(None, "foreign_keys", true).unwrap();
        c.execute("DELETE FROM accounts WHERE id = 2", []).unwrap();
    }
    assert_eq!(count(dir.path(), &mine_of(2)), 0);
    m.remove("echo", false, &Actor::default()).await.unwrap();
    for table in ["module_settings", "module_store", "module_person_settings"] {
        assert_eq!(count(dir.path(), &format!("SELECT count(*) FROM {table} WHERE module = 'echo'")), 0, "{table}");
    }
    assert!(count(dir.path(), "SELECT count(*) FROM module_store WHERE module = 'ear'") > 0, "ear keeps its own");
    assert!(!dir.path().join("data/modules/echo").exists());
    assert!(matches!(m.get("echo").await, Err(Error::NotFound(_))));
    m.stop().await;
}

/// The film that is only for people without limits.
const GROWN: &str = "film-2";

/// The library of the transcode tests: a disc a module holds, and a film nobody does.
struct Shelf(BTreeMap<String, Found>);

impl Library for Shelf {
    fn item<'a>(&'a self, id: &'a str, person: Option<&'a Person>) -> Answer<'a, Option<Found>> {
        let kept = person.is_some_and(|p| p.kinds_off.contains(&PersonKindsOff::Video));
        // One for grown-ups, which nobody with limits may have.
        let kept = kept || (id == GROWN && person.is_some_and(|p| p.limited));
        Box::pin(async move { Ok(self.0.get(id).filter(|_| !kept).cloned()) })
    }
}

fn found(id: &str, holder: Option<&str>, file: &Path, path: &str) -> Found {
    let size = std::fs::metadata(file).map_or(0, |m| m.len() as i64);
    let name = path.rsplit('/').next().unwrap().to_owned();
    Found {
        item: Item {
            id: id.into(),
            library: "1".into(),
            kind: "movie".into(),
            title: "A test pattern".into(),
            files: vec![ItemFile { index: 0, name, path: path.into(), size, mime: None, folder: None, modified: None }],
            detail: Some(ItemDetail { runtime: Some(12.0), ..ItemDetail::default() }),
            ..Item::default()
        },
        own_kind: "movie".into(),
        holder: holder.map(Into::into),
        identified_by: None,
        places: vec![Place { path: file.to_owned(), offset: 0 }],
    }
}

/// FFmpeg, when this machine has it: the tests that run it say so and stop without it.
async fn tools() -> Option<wms_media::Tools> {
    let t = wms_media::Tools::locate(wms_media::Locate::from_env()).await.ok()?;
    t.version.is_some().then_some(t)
}

/// Makes `seconds` of a silent test picture with FFmpeg's own generator, into `file`, in the format its name says.
fn picture(tools: &wms_media::Tools, file: &Path, seconds: u32, format: &[&str]) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let out = std::process::Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-f", "lavfi", "-i"])
        .arg(format!("testsrc=size=160x120:rate=25:duration={seconds}"))
        .args(["-an", "-c:v", "mpeg2video", "-g", "12"])
        .args(format)
        .arg(file)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

/// Modules with a disc module (`disc`) and one that plays things (`tv`), the library of [`Shelf`] and the disc's file.
/// With `tools`, the disc's file is 12 seconds of picture; without, it is empty.
async fn discs(dir: &Path, tools: Option<&wms_media::Tools>) -> (Modules, HostClient, HostClient, std::path::PathBuf) {
    let (_, m) = open(dir).await;
    let contract = json!({"$schema": "https://schemas.wittymediaserver.com/module/7/feature.json",
        "name": "disc.playback", "title": "Disc playback", "version": "1.2.0", "calls": [
        {"name": "titles", "request": {"type": "object"}, "response": {"type": "object"},
            "examples": [{"request": {"item": "404"}, "problem": {"status": 404}}]},
        {"name": "media", "request": {"type": "object"}, "response": {"type": "object"},
            "examples": [{"request": {"item": "404"}, "problem": {"status": 404}}]}]});
    let disc = manifest(
        "disc",
        &[("features.provide", false), ("store", false)],
        json!({"provides": [{"name": "disc.playback", "version": "1.2.0", "contract": "disc.playback.json"}]}),
    );
    let tv_asks = [("transcode", false), ("library.read", false), ("data", false), ("store", false)];
    let tv = manifest("tv", &tv_asks, json!({"events": {"subscribe": [{"type": "transcode.ended", "wake": true}]}}));
    m.install_trusted(&package(dir, &disc, &[("disc.playback.json", contract)]), &Actor::default()).await.unwrap();
    m.install_trusted(&package(dir, &tv, &[]), &Actor::default()).await.unwrap();
    m.set("disc", true, vec!["features.provide".into(), "store".into()], &Actor::default()).await.unwrap();
    m.set("tv", true, tv_asks.iter().map(|(c, _)| (*c).into()).collect(), &Actor::default()).await.unwrap();

    let media = dir.join("media");
    let vob = media.join("disc").join(VOB);
    match tools {
        Some(t) => picture(t, &vob, 12, &["-f", "vob"]),
        None => {
            std::fs::create_dir_all(vob.parent().unwrap()).unwrap();
            // A test may have put its own there.
            std::fs::OpenOptions::new().append(true).create(true).open(&vob).unwrap();
        }
    }
    let film = media.join("film.mkv");
    let shelf = [found(DISC, Some("disc"), &vob, VOB), found("film-1", None, &film, "film.mkv")];
    m.set_library(std::sync::Arc::new(Shelf(shelf.into_iter().map(|f| (f.item.id.clone(), f)).collect()))).unwrap();
    let disc = m.host_client("disc", None).unwrap();
    let tv = m.host_client("tv", None).unwrap();
    (m, disc, tv, media)
}

/// How many times the disc module was asked a call.
async fn times(disc: &HostClient, call: &str) -> i64 {
    disc.get_store(&format!("asked/{call}")).await.map_or(0, |v| v.value.as_i64().unwrap())
}

fn entry(item: &str, title: Option<i64>, from: Option<f64>, to: Option<f64>) -> TranscodeRequest {
    TranscodeRequest {
        playout: vec![PlayoutEntry { item: Some(item.into()), title, from, to, ..Default::default() }],
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_items_disc_detail_comes_from_its_module_and_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let (m, disc, tv, _) = discs(dir.path(), None).await;
    let detail = GetItemParams { detail: Some(true), watched_by: None };
    let item = tv.get_item(DISC, &detail).await.unwrap();
    let d = item.detail.unwrap().disc.unwrap();
    assert_eq!((d.main_title, d.chapters, d.encrypted), (Some(3), Some(4), false));
    assert_eq!(d.titles.iter().map(|t| (t.id, t.duration)).collect::<Vec<_>>(), [(1, 4.0), (3, 12.0)], "by id");
    assert_eq!(item.files[0].path, VOB);
    tv.get_item(DISC, &detail).await.unwrap();
    assert_eq!(times(&disc, "titles").await, 1, "kept");
    assert!(tv.get_item(DISC, &GetItemParams::default()).await.unwrap().detail.is_none(), "only when asked");

    m.publish("library.item.changed", json!({"item": DISC, "library": "1"}));
    assert!(tv.get_item(DISC, &detail).await.unwrap().detail.unwrap().disc.is_some());
    assert_eq!(times(&disc, "titles").await, 2, "asked again once the item changed");

    let film = tv.get_item("film-1", &detail).await.unwrap();
    assert!(film.detail.unwrap().disc.is_none(), "no disc module holds it");
    assert_eq!(times(&disc, "titles").await, 2);
    assert_eq!(code(tv.get_item("nope", &detail).await), "WM4001");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disc_modules_refusals_reach_the_module_that_asked() {
    let dir = tempfile::tempdir().unwrap();
    let (m, disc, tv, _) = discs(dir.path(), None).await;
    disc.put_store("disc/size", &PutStoreParams::default(), &StorePut { value: json!(0) }).await.unwrap();
    let r = tv.transcode(&entry(DISC, Some(9), None, None)).await.unwrap_err();
    assert_eq!((r.status, r.code.as_str()), (404, "DISC404"), "no such title");
    let r = tv.transcode(&entry(DISC, Some(3), Some(50.0), None)).await.unwrap_err();
    assert_eq!((r.status, r.code.as_str()), (422, "DISC422"), "from past the title's end");
    assert_eq!(times(&disc, "media").await, 2, "each asked of the disc module");
    let past = entry(DISC, Some(0), Some(5.0), Some(50.0));
    assert_eq!(
        code(tv.transcode(&past).await),
        "WM3001",
        "an end past the title's own is its end: only FFmpeg is missing"
    );
    assert_eq!(code(tv.transcode(&entry(DISC, Some(3), Some(8.0), Some(5.0))).await), "WM3002", "to before from");
    let asked = times(&disc, "media").await;
    assert_eq!(code(tv.transcode(&entry("film-1", Some(1), None, None)).await), "WM3002", "not on a disc");
    assert_eq!(code(tv.transcode(&entry(DISC, Some(-1), None, None)).await), "WM3002");
    let two = TranscodeRequest {
        playout: [entry(DISC, Some(3), None, None).playout, entry(DISC, Some(3), None, None).playout].concat(),
        ..Default::default()
    };
    assert_eq!(code(tv.transcode(&two).await), "WM3001", "no FFmpeg was given");
    assert_eq!(times(&disc, "media").await, asked);
    m.stop().await;
}

/// A second sound and picture are mixed in, a disc's sound is made into a file, and a route is looked for where one is
/// named: each was once answered with "not yet".
#[tokio::test(flavor = "multi_thread")]
async fn a_discs_second_streams_and_its_sound_as_a_file_are_made() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    // Made first: what the server knows of the file is read from it as it is.
    let vob = dir.path().join("media").join("disc").join(VOB);
    std::fs::create_dir_all(vob.parent().unwrap()).unwrap();
    let made = std::process::Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-f", "lavfi", "-i"])
        .args(["testsrc=size=160x120:rate=25:duration=6", "-f", "lavfi", "-i", "sine=duration=6"])
        .args(["-c:v", "mpeg2video", "-g", "12", "-c:a", "mp2", "-ar", "48000", "-f", "vob"])
        .arg(&vob)
        .status()
        .unwrap();
    assert!(made.success());
    let (m, _, tv, _) = discs(dir.path(), None).await;
    let size = std::fs::metadata(&vob).unwrap().len();
    let sessions = wms_play::hls::Sessions::new(wms_play::hls::Config::new(tools.ffmpeg.clone(), dir.path().join("t")));
    m.set_transcoding(Transcoding { tools: tools.clone(), sessions }).unwrap();

    let disc: DiscMedia = serde_json::from_value(json!({"container": "mpeg", "files": [VOB],
        "extents": [[0, 0, size]], "durationSec": 6.0, "video": 224, "audio": 192}))
    .unwrap();
    let ask = TranscodeRequest { item: Some(DISC.into()), media: Some(disc), ..Default::default() };
    let mixed = TranscodeRequest {
        second_audio: Some(serde_json::from_value(json!({"audio": 192, "at": 1.0, "gain": -3.0})).unwrap()),
        second_video: Some(
            serde_json::from_value(json!({"video": 224, "x": 0.5, "y": 0.5, "width": 0.25, "at": 1.0})).unwrap(),
        ),
        ..ask.clone()
    };
    let id = tv.transcode(&mixed).await.unwrap().session.unwrap();
    m.transcode_file(&id, "index.m3u8", Watcher::Host).await.unwrap();
    match m.transcode_file(&id, "seg0.m4s", Watcher::Host).await {
        Ok(Served::File(_)) => {}
        Ok(_) => panic!("no segment"),
        Err(e) => panic!("{e:?}"),
    }
    tv.end_transcode(&id).await.unwrap();

    let output = TranscodeOutput {
        format: TranscodeOutputFormat::Flac,
        to: Some("data:sound/one.flac".into()),
        ..Default::default()
    };
    let file = TranscodeRequest { output: Some(output), ..ask.clone() };
    assert!(tv.transcode(&file).await.unwrap().session.is_some());
    let made = dir.path().join("data/module-data/tv/sound/one.flac");
    until("the audio file", || async { made.is_file().then_some(()) }).await;
    assert_eq!(std::fs::read(&made).unwrap()[..4], *b"fLaC");
    assert_eq!(code(tv.transcode(&file).await), "WM4002", "never written over");

    let route = serde_json::from_value(json!({"operationId": "bytes"})).unwrap();
    let routed = TranscodeRequest { route: Some(route), ..ask };
    assert_eq!(code(tv.transcode(&routed).await), "WM4001", "this module has no routes");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disc_title_plays_its_range_in_one_session() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (m, disc, tv, media) = discs(dir.path(), Some(&tools)).await;
    let vob = media.join("disc").join(VOB);
    let size = std::fs::metadata(&vob).unwrap().len();
    disc.put_store("disc/size", &PutStoreParams::default(), &StorePut { value: json!(size) }).await.unwrap();
    let mut cfg = wms_play::hls::Config::new(tools.ffmpeg.clone(), dir.path().join("transcode"));
    cfg.max_transcodes = 8;
    let sessions = wms_play::hls::Sessions::new(cfg);
    m.set_transcoding(Transcoding { tools: tools.clone(), sessions: sessions.clone() }).unwrap();

    let s = tv.transcode(&entry(DISC, Some(0), Some(2.0), Some(8.0))).await.unwrap();
    let id = s.session.unwrap();
    assert_eq!(s.url, format!("/api/v2/module-transcodes/{id}/index.m3u8"));
    let spec = m.transcode_spec(&id).unwrap();
    assert_eq!((spec.stretch, spec.duration), (Some(2.0), 6.0), "the module's start and length");
    assert_eq!(spec.inputs.len(), 1, "one input, read from the disc's file");
    let hw =
        wms_play::hls::HwChoice::software(wms_play::hls::EncoderChoice::software("h264", &spec.quality, None, false));
    let params = wms_play::hls::CommandParams {
        dir: Path::new("/t"),
        hw: &hw,
        rate: 1.0,
        readrate_burst: false,
        cpus: 1,
        host_cpus: 1,
    };
    let line = redacted(&wms_play::hls::command_line(&spec, 0, &params).args);
    assert!(line.contains("-ss 2.000000 -f concat") && line.contains("-t 6.000"), "{line}");
    let list = std::fs::read_to_string(spec.inputs[0].path()).unwrap();
    assert!(list.contains(&format!("subfile,,start,0,end,{size},,:")) && list.contains("duration 12.000000"), "{list}");

    // FFmpeg makes it: the playlist, the start and the first segment.
    let Served::Playlist(p) = m.transcode_file(&id, "index.m3u8", Watcher::Host).await.unwrap() else {
        panic!("a playlist")
    };
    assert!(p.contains("#EXT-X-MAP:URI=\"init.mp4\"") && p.contains("seg0.m4s") && p.contains("#EXT-X-ENDLIST"), "{p}");
    let Served::File(seg) = m.transcode_file(&id, "seg0.m4s", Watcher::Host).await.unwrap() else {
        panic!("a segment")
    };
    assert!(std::fs::metadata(&seg).unwrap().len() > 0);
    let start = m.transcode_file(&id, "init.mp4", Watcher::Host).await;
    let made: Vec<_> = std::fs::read_dir(seg.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| (e.file_name(), e.metadata().map(|m| m.len()).ok()))
        .collect();
    let said = start.as_ref().map(|_| ()).map_err(ToString::to_string);
    assert!(matches!(start, Ok(Served::File(_))), "the start of the stream: {said:?}, beside {made:?}");
    assert_eq!(times(&disc, "media").await, 1, "asked once, and the module's stream never opened");

    // A start and a length straight from the request, on the disc's main title.
    let part = TranscodeRequest {
        item: Some(DISC.into()),
        title: Some(0),
        start: Some(1.0),
        length: Some(3.0),
        ..Default::default()
    };
    let other = tv.transcode(&part).await.unwrap();
    let spec = m.transcode_spec(other.session.as_deref().unwrap()).unwrap();
    assert_eq!((spec.stretch, spec.duration), (Some(1.0), 3.0));

    // Whether it runs is for the module that started it to know, and asking doesn't keep it going.
    tv.get_transcode(&id).await.unwrap();
    assert_eq!(code(tv.get_transcode("clip-never").await), "WM4001");
    // A copy that can't be had is said; and what isn't done here is refused, never left out in silence.
    let copy = tv.transcode(&TranscodeRequest { copy_video: Some(true), ..part.clone() }).await.unwrap();
    assert!(copy.video_copied == Some(false) && copy.video_not_copied.is_some_and(|why| !why.is_empty()));
    let plain = TranscodeRequest { hdr: Some(TranscodeRequestHdr::Keep), ..part.clone() };
    assert!(tv.transcode(&plain).await.is_ok(), "a picture in the normal range stays as it is");
    let second = TranscodeRequest {
        title: None,
        media: Some(DiscMedia::default()),
        second_audio: Some(SecondAudio::default()),
        ..part.clone()
    };
    assert_eq!(code(tv.transcode(&second).await), "WM3002", "a second sound is named by its id");
    let still = TranscodeRequest { warm: Some(true), still: Some(true), length: None, ..part.clone() };
    assert_eq!(code(tv.transcode(&still).await), "WM3002");

    // Only the module that started it ends it, and hears that it ended.
    let echo = manifest("echo", &[("transcode", false)], json!({}));
    m.install_trusted(&package(dir.path(), &echo, &[]), &Actor::default()).await.unwrap();
    m.set("echo", true, vec!["transcode".into()], &Actor::default()).await.unwrap();
    let echo = m.host_client("echo", None).unwrap();
    assert_eq!(code(echo.get_transcode(&id).await), "WM4001");
    assert_eq!(code(echo.end_transcode(&id).await), "WM4001");
    tv.end_transcode(&id).await.unwrap();
    assert_eq!(code(tv.get_transcode(&id).await), "WM4001");
    assert!(m.transcode_spec(&id).is_none() && sessions.get(&id).is_none());
    assert_eq!(code(tv.end_transcode(&id).await), "WM4001");
    let ended =
        until("transcode.ended", || async { Some(heard(&tv, "transcode.ended").await).filter(|h| !h.is_empty()) })
            .await;
    assert_eq!(ended, [json!({"session": id, "reason": "stopped"})]);
    assert!(heard(&disc, "transcode.ended").await.is_empty(), "the module's own");

    // The other ends with the module.
    let other = other.session.unwrap();
    assert!(sessions.get(&other).is_some());
    m.set("tv", false, vec![], &Actor::default()).await.unwrap();
    assert!(sessions.get(&other).is_none(), "gone with the module");
    m.stop().await;
}

/// A disc module plays its own disc with the sound and the shape the viewer has chosen, as a DVD's session always asks.
#[tokio::test(flavor = "multi_thread")]
async fn a_discs_other_sound_shape_and_subtitle_are_played() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let vob = dir.path().join("media/disc").join(VOB);
    std::fs::create_dir_all(vob.parent().unwrap()).unwrap();
    let made = std::process::Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(["-f", "lavfi", "-i", "testsrc=size=720x480:rate=30000/1001:duration=4"])
        .args(["-f", "lavfi", "-i", "anullsrc=duration=4", "-f", "lavfi", "-i", "sine=frequency=880:duration=4"])
        .args(["-map", "0:v", "-map", "1:a", "-map", "2:a", "-c:v", "mpeg2video", "-g", "12"])
        .args(["-c:a:0", "ac3", "-ac:a:0", "2", "-c:a:1", "ac3", "-ac:a:1", "2", "-f", "vob"])
        .arg(&vob)
        .output()
        .unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let size = i64::try_from(std::fs::metadata(&vob).unwrap().len()).unwrap();
    let (m, _, tv, _) = discs(dir.path(), None).await;
    let cfg = wms_play::hls::Config::new(tools.ffmpeg.clone(), dir.path().join("transcode"));
    m.set_transcoding(Transcoding { tools: tools.clone(), sessions: wms_play::hls::Sessions::new(cfg) }).unwrap();

    let segments = serde_json::from_value(json!([{"bytes": size, "startSec": 0.0, "durationSec": 4.0}])).unwrap();
    let ask = |subtitle: Option<&str>, aspect: &str| TranscodeRequest {
        item: Some(DISC.into()),
        media: Some(DiscMedia {
            container: Some("mpeg".into()),
            files: vec![VOB.into()],
            extents: vec![vec![0, 0, size]],
            segments,
            video: Some(0xE0),
            audio: Some(0x80),
            aspect: Some("4:3".into()),
            ..Default::default()
        }),
        audio: Some("129".into()),
        aspect: Some(aspect.into()),
        angle: Some(1),
        subtitle: subtitle.map(Into::into),
        ..Default::default()
    };
    // The disc has no subtitle in this stretch, which is no reason not to play it.
    for (subtitle, aspect, width) in [(None, "16:9", 852), (Some("0x20"), "4:3", 640)] {
        let id = tv.transcode(&ask.clone()(subtitle, aspect)).await.unwrap().session.unwrap();
        let mut whole = Vec::new();
        for name in ["init.mp4", "seg0.m4s"] {
            let Ok(Served::File(f)) = m.transcode_file(&id, name, Watcher::Host).await else { panic!("{name}") };
            whole.extend(std::fs::read(f).unwrap());
        }
        let out = dir.path().join("whole.mp4");
        std::fs::write(&out, whole).unwrap();
        let info = tools.probe(&out).await.unwrap();
        let picture = info.video().and_then(|s| s.video.as_ref()).unwrap();
        assert_eq!((picture.width, picture.height), (width, 480), "{aspect}");
        // The disc's first sound is silence, and the second one that was asked for isn't.
        let heard = std::process::Command::new(&tools.ffmpeg)
            .args(["-hide_banner", "-nostdin", "-i"])
            .arg(&out)
            .args(["-map", "0:a:0", "-af", "volumedetect", "-f", "null", "-"])
            .output()
            .unwrap();
        let heard = String::from_utf8_lossy(&heard.stderr).into_owned();
        let level = heard.split("mean_volume: ").nth(1).and_then(|l| l.split(' ').next()).unwrap();
        assert!(level.parse::<f64>().unwrap() > -60.0, "{level} dB");
        tv.end_transcode(&id).await.unwrap();
    }
    let free = TranscodeRequest { item: Some(DISC.into()), aspect: Some("4:3".into()), ..Default::default() };
    assert_eq!(code(tv.transcode(&free).await), "WM3002", "only of a disc's media");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_transcodes_a_file_of_its_own_and_ends_it() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (m, _, tv, media) = discs(dir.path(), None).await;
    picture(&tools, &dir.path().join("data/module-data/tv/clips/test.mkv"), 20, &[]);
    picture(&tools, &media.join("film.mkv"), 6, &[]);
    let sessions = wms_play::hls::Sessions::new(wms_play::hls::Config::new(tools.ffmpeg.clone(), dir.path().join("t")));
    m.set_transcoding(Transcoding { tools: tools.clone(), sessions: sessions.clone() }).unwrap();

    let ask = TranscodeRequest { input: Some("clips/test.mkv".into()), start: Some(2.0), ..Default::default() };
    let s = tv.transcode(&ask).await.unwrap();
    let id = s.session.unwrap();
    let spec = m.transcode_spec(&id).unwrap();
    assert!(spec.stretch == Some(2.0) && (spec.duration - 18.0).abs() < 0.2, "{:?} {}", spec.stretch, spec.duration);
    assert!(matches!(m.transcode_file(&id, "seg0.m4s", Watcher::Host).await, Ok(Served::File(_))));
    // Its bitrate can change while it plays, and it's no taller than this already.
    let limits = |kbps, height| TranscodeLimits { max_kbps: kbps, max_height: height };
    tv.change_transcode(&id, &limits(Some(700), None)).await.unwrap();
    let next = m.transcode_file(&id, "seg1.m4s", Watcher::Host).await;
    assert!(matches!(next, Ok(Served::File(_))), "{:?}", next.err());
    tv.change_transcode(&id, &limits(None, Some(144))).await.unwrap();
    let other = m.host_client("disc", None).unwrap();
    assert!(other.change_transcode(&id, &limits(Some(1), None)).await.is_err(), "another module's stream");
    tv.end_transcode(&id).await.unwrap();
    assert!(sessions.get(&id).is_none());
    assert!(matches!(m.transcode_file(&id, "index.m3u8", Watcher::Host).await, Err(p) if p.code == "WM4001"));

    // Sound alone has no picture to change, and says so.
    let sound = TranscodeRequest { profile: TranscodeRequestProfile::AudioHls, ..ask.clone() };
    let s = tv.transcode(&sound).await.unwrap();
    let p = tv.change_transcode(s.session.as_deref().unwrap(), &limits(Some(700), None)).await.unwrap_err();
    assert_eq!((p.status, p.code.as_str()), (400, "WM3002"));

    // An item of the library, a plain file.
    let s = tv.transcode(&TranscodeRequest { item: Some("film-1".into()), ..Default::default() }).await.unwrap();
    assert_eq!(m.transcode_spec(s.session.as_deref().unwrap()).unwrap().duration, 12.0, "the library's runtime");
    for wrong in [
        TranscodeRequest { input: Some("../escape.mkv".into()), ..Default::default() },
        TranscodeRequest { input: Some("a".into()), item: Some("film-1".into()), ..Default::default() },
    ] {
        assert!(tv.transcode(&wrong).await.is_err(), "{wrong:?}");
    }
    assert_eq!(
        code(tv.transcode(&TranscodeRequest { input: Some("nope.mkv".into()), ..Default::default() }).await),
        "WM4001"
    );
    m.stop().await;
    assert!(sessions.is_empty(), "every session ends with the modules");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_plays_only_for_the_session_it_was_made_for() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (m, _, tv, _) = discs(dir.path(), None).await;
    m.set_server(std::sync::Arc::new(House::default())).unwrap();
    picture(&tools, &dir.path().join("data/module-data/tv/clips/test.mkv"), 6, &[]);
    let sessions = wms_play::hls::Sessions::new(wms_play::hls::Config::new(tools.ffmpeg.clone(), dir.path().join("t")));
    m.set_transcoding(Transcoding { tools: tools.clone(), sessions: sessions.clone() }).unwrap();
    let ada = Person { id: "1".into(), name: "Ada".into(), ..Default::default() };
    let clip = TranscodeRequest { input: Some("clips/test.mkv".into()), ..Default::default() };

    // Ada's request, from her app session 7, made the module start it.
    let s = m.host_client_in("tv", ada.clone(), 7).unwrap().transcode(&clip).await.unwrap();
    let id = s.session.unwrap();
    assert!(id.len() > 20, "an id nobody can guess");
    let ada_here = Watcher::Session { account: 1, session: 7 };
    let file = |name: &'static str, who| {
        let (m, id) = (m.clone(), id.clone());
        async move { m.transcode_file(&id, name, who).await }
    };
    assert!(matches!(file("index.m3u8", ada_here).await, Ok(Served::Playlist(_))));
    assert!(matches!(file("seg0.m4s", ada_here).await, Ok(Served::File(_))));
    for (who, what) in [
        (Watcher::Session { account: 2, session: 8 }, "another person on another device"),
        (Watcher::Session { account: 1, session: 9 }, "her own account in another session"),
        (Watcher::Host, "the host's own use"),
    ] {
        for name in ["index.m3u8", "seg0.m4s", "init.mp4"] {
            let p = file(name, who).await.unwrap_err();
            assert_eq!((p.status, p.code.as_str()), (404, "WM4001"), "{what}: {name}");
        }
    }

    // She signs out: it ends, and is gone for her too.
    m.session_ended(7).await;
    assert_eq!(file("index.m3u8", ada_here).await.unwrap_err().status, 404, "after signing out");
    assert!(sessions.get(&id).is_none());

    // One nobody's request started is the host's alone.
    let s = tv.transcode(&clip).await.unwrap().session.unwrap();
    assert!(matches!(m.transcode_file(&s, "index.m3u8", Watcher::Host).await, Ok(Served::Playlist(_))));
    assert_eq!(m.transcode_file(&s, "index.m3u8", ada_here).await.unwrap_err().status, 404);
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_ends_when_its_item_is_kept_from_whoever_watches() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (m, _, _, media) = discs(dir.path(), None).await;
    let house = std::sync::Arc::new(House::default());
    m.set_server(house.clone()).unwrap();
    picture(&tools, &media.join("film.mkv"), 6, &[]);
    let sessions = wms_play::hls::Sessions::new(wms_play::hls::Config::new(tools.ffmpeg.clone(), dir.path().join("t")));
    m.set_transcoding(Transcoding { tools: tools.clone(), sessions }).unwrap();
    let film = |still| TranscodeRequest { item: Some("film-1".into()), still, ..Default::default() };
    let person = |id: &str| Person { id: id.into(), name: id.into(), ..Default::default() };
    let sams = m.host_client_in("tv", person("2"), 8).unwrap();
    let id = sams.transcode(&film(None)).await.unwrap().session.unwrap();
    let still = sams.transcode(&film(Some(true))).await.unwrap().url;
    let still = still.rsplit('/').nth(1).unwrap().to_owned();
    let adas = m.host_client_in("tv", person("1"), 7).unwrap().transcode(&film(None)).await.unwrap().session.unwrap();
    let sam = Watcher::Session { account: 2, session: 8 };

    // Something else of Sam's changed: it goes on.
    m.person_changed(2);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(m.transcode_for(&id, sam).is_ok() && m.transcode_for(&still, sam).is_ok());
    house.kinds_off.lock().unwrap().push(PersonKindsOff::Video);
    m.person_changed(2);
    until("both to end", || async {
        (m.transcode_for(&id, sam).is_err() && m.transcode_for(&still, sam).is_err()).then_some(())
    })
    .await;
    assert!(m.transcode_for(&adas, Watcher::Session { account: 1, session: 7 }).is_ok(), "Ada's goes on");
    m.stop().await;
}

/// FFmpeg run with these arguments, writing `file`.
fn make(tools: &wms_media::Tools, args: &str, file: &Path) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let out = std::process::Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(args.split(' '))
        .arg(file)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

const BROADCAST: &str = "-f lavfi -i testsrc=size=320x180:rate=25:duration=12 -f lavfi -i anullsrc=r=48000 -shortest \
                         -c:v libx264 -preset ultrafast -pix_fmt yuv420p -g 25 -bf 0 -c:a aac -f mpegts";

/// Modules with `tv`, which plays live things, and `tuner`, which provides `example.tuner` with one channel, 7.
async fn live(dir: &Path, tools: &wms_media::Tools) -> (Modules, HostClient) {
    live_in(dir, tools, std::sync::Arc::default()).await
}

/// The same, with a server the test can change.
async fn live_in(dir: &Path, tools: &wms_media::Tools, house: std::sync::Arc<House>) -> (Modules, HostClient) {
    let (_, m) = open(dir).await;
    let contract = json!({"$schema": "https://schemas.wittymediaserver.com/module/7/feature.json",
        "name": "example.tuner", "title": "Tuner", "version": "1.0.0", "calls": [
        {"name": "titles", "request": {"type": "object"}, "response": {"type": "object"},
            "examples": [{"request": {}, "problem": {"status": 404}}]}]});
    let routes = json!({"openapi": "3.1.0", "info": {"title": "T", "version": "1"}, "paths": {"/tune/{channel}": {"get": {
        "operationId": "tune", "x-witty-auth": "host", "responses": {"200": {"description": "The stream."}},
        "parameters": [{"name": "channel", "in": "path", "required": true, "schema": {"type": "string"}}]}}}});
    // It counts as games, so that a test can turn all of it off for someone.
    let provides = json!({"categories": ["games"],
        "provides": [{"name": "example.tuner", "version": "1.0.0", "contract": "tuner.json"}]});
    let tuner = manifest("tuner", &[("features.provide", false), ("data", false)], provides);
    m.install_trusted(&package(dir, &tuner, &[("tuner.json", contract), ("api.json", routes)]), &Actor::default())
        .await
        .unwrap();
    m.set("tuner", true, vec!["features.provide".into(), "data".into()], &Actor::default()).await.unwrap();

    let caps =
        ["transcode", "library.read", "data", "store", "features.use", "files.write", "network", "network.listen.lan"];
    let mut tv = manifest(
        "tv",
        &caps.map(|c| (c, false)),
        json!({"events": {"subscribe": [{"type": "transcode.ended", "wake": true}]}, "settings": "settings.json",
            "uses": [{"name": "example.tuner", "range": "^1.0.0"}]}),
    );
    for p in tv["permissions"].as_array_mut().unwrap().iter_mut().filter(|p| p["capability"] == "network") {
        p["hosts"] = json!(["tv.example.com", "*.cdn.example.net"]);
    }
    let settings = json!({"$schema": "https://json-schema.org/draft/2020-12/schema", "type": "object", "properties": {
        "dvr": {"type": "string", "title": "Recordings", "format": "folder", "x-witty-access": "write"}}});
    m.install_trusted(&package(dir, &tv, &[("settings.json", settings)]), &Actor::default()).await.unwrap();
    m.set("tv", true, caps.iter().map(|c| (*c).into()).collect(), &Actor::default()).await.unwrap();

    make(tools, BROADCAST, &dir.join("data/module-data/tuner/7.ts"));
    let film = dir.join("media/film.mkv");
    picture(tools, &film, 6, &[]);
    let shelf = [found("film-1", None, &film, "film.mkv"), found(GROWN, None, &film, "film.mkv")];
    m.set_library(std::sync::Arc::new(Shelf(shelf.into_iter().map(|f| (f.item.id.clone(), f)).collect()))).unwrap();
    let mut cfg = wms_play::hls::Config::new(tools.ffmpeg.clone(), dir.join("transcode"));
    cfg.max_transcodes = 2;
    m.set_transcoding(Transcoding { tools: tools.clone(), sessions: wms_play::hls::Sessions::new(cfg) }).unwrap();
    m.set_server(house).unwrap();
    let tv = m.host_client("tv", None).unwrap();
    (m, tv)
}

/// The kind of channel decides, before anything is opened: House allows person 2 the server's own channels alone, and
/// nobody it doesn't know.
#[tokio::test(flavor = "multi_thread")]
async fn a_channel_the_limits_leave_out_is_neither_watched_nor_recorded() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (m, _) = live(dir.path(), &tools).await;
    let person = |id: &str, name: &str| Person { id: id.into(), name: name.into(), ..Default::default() };
    let ben = m.host_client_in("tv", person("2", "Ben"), 8).unwrap();
    let net = StreamSource { url: "https://tv.example.com/a".into() };
    let to_file =
        TranscodeOutput { format: TranscodeOutputFormat::Mpegts, to: Some("data:a.ts".into()), ..Default::default() };
    for ask in [
        tuned("/tune/7"),
        TranscodeRequest { stream: Some(net), ..Default::default() },
        TranscodeRequest { live: None, output: Some(to_file), ..tuned("/tune/7") },
    ] {
        assert_eq!(code(ben.transcode(&ask).await), "WM4013");
    }
    let own = TranscodeRequest {
        live: Some(LiveWindow { window: 600.0, ..Default::default() }),
        ..entry("film-1", None, Some(1.0), Some(3.0))
    };
    let made = ben.transcode(&own).await.unwrap().session.unwrap();
    assert_eq!(m.channel_of(&made), Some(wms_modules::ChannelKind::Library));
    let ada = m.host_client_in("tv", person("1", "Ada"), 7).unwrap();
    let made = ada.transcode(&tuned("/tune/7")).await.unwrap().session.unwrap();
    assert_eq!(m.channel_of(&made), Some(wms_modules::ChannelKind::Tuner));
    m.stop().await;
}

fn tuned(route: &str) -> TranscodeRequest {
    TranscodeRequest {
        feature: Some(FeatureSource { name: "example.tuner".into(), route: route.into() }),
        live: Some(LiveWindow { window: 600.0, ..Default::default() }),
        ..Default::default()
    }
}

/// Nothing is opened for someone whose screen time is up; a recording is nobody's watching.
#[tokio::test(flavor = "multi_thread")]
async fn a_live_stream_is_refused_at_the_start_when_screen_time_is_up() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let house = std::sync::Arc::new(House::default());
    let (m, tv) = live_in(dir.path(), &tools, house.clone()).await;
    *house.no_play.lock().unwrap() = Some("WM4012");
    let person = Person { id: "1".into(), name: "Ada".into(), ..Default::default() };
    let ada = m.host_client_in("tv", person, 7).unwrap();
    let own = TranscodeRequest {
        live: Some(LiveWindow { window: 600.0, ..Default::default() }),
        ..entry("film-1", None, Some(1.0), Some(3.0))
    };
    for ask in [tuned("/tune/7"), own] {
        assert_eq!(code(ada.transcode(&ask).await), "WM4012");
    }
    // The module's own, with nobody behind it, is not anyone's time.
    let made = tv.transcode(&tuned("/tune/7")).await.unwrap().session.unwrap();
    tv.end_transcode(&made).await.unwrap();
    *house.no_play.lock().unwrap() = None;
    assert!(ada.transcode(&tuned("/tune/7")).await.is_ok());
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_film_is_refused_at_the_start_when_screen_time_is_up() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let house = std::sync::Arc::new(House::default());
    let (m, tv) = live_in(dir.path(), &tools, house.clone()).await;
    *house.no_play.lock().unwrap() = Some("WM4012");
    let person = Person { id: "1".into(), name: "Ada".into(), ..Default::default() };
    let ada = m.host_client_in("tv", person, 7).unwrap();
    let film = TranscodeRequest { item: Some("film-1".into()), ..Default::default() };
    assert_eq!(code(ada.transcode(&film).await), "WM4012");
    // The module's own, with nobody behind it, is not anyone's time.
    let made = tv.transcode(&film).await.unwrap().session.unwrap();
    tv.end_transcode(&made).await.unwrap();
    *house.no_play.lock().unwrap() = None;
    assert!(ada.transcode(&film).await.is_ok());
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_still_a_disc_stretch_and_new_limits_for_a_film() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (m, tv) = live(dir.path(), &tools).await;
    let person = Person { id: "1".into(), name: "Ada".into(), ..Default::default() };
    let ada = m.host_client_in("tv", person, 7).unwrap();
    let film = |more: TranscodeRequest| TranscodeRequest { item: Some("film-1".into()), ..more };

    // A still is a picture of its own, for whoever asked, and no session.
    let ask = film(TranscodeRequest { still: Some(true), start: Some(2.0), ..Default::default() });
    let still = ada.transcode(&ask).await.unwrap();
    assert!(still.session.is_none() && still.url.ends_with("/still.jpg"), "{}", still.url);
    let id = still.url.rsplit('/').nth(1).unwrap();
    let who = Watcher::Session { account: 1, session: 7 };
    let Served::File(frame) = m.transcode_file(id, "still.jpg", who).await.unwrap() else { panic!("no picture") };
    assert_eq!(std::fs::read(frame).unwrap()[..2], [0xff, 0xd8]);
    let other = Watcher::Session { account: 2, session: 8 };
    assert!(m.transcode_file(id, "still.jpg", other).await.is_err());

    // Kept in the module's data folder instead: a new file of the format asked for, and no address.
    let kept = |to: &str, format| {
        let output = TranscodeOutput { format, to: Some(to.into()), ..Default::default() };
        film(TranscodeRequest { still: Some(true), start: Some(2.0), output: Some(output), ..Default::default() })
    };
    use TranscodeOutputFormat::{Hls, Jpeg, Png};
    let made = ada.transcode(&kept("data:shots/one.png", Png)).await.unwrap();
    assert!(made.session.is_none() && made.url.is_empty());
    let file = dir.path().join("data/module-data/tv/shots/one.png");
    assert_eq!(std::fs::read(&file).unwrap()[..4], [0x89, b'P', b'N', b'G']);
    for (to, format, want) in [
        ("data:shots/one.png", Png, "WM4002"),
        ("data:../one.png", Png, "WM4010"),
        ("data:shots/two.exe", Jpeg, "WM3002"),
        ("data:shots/two.png", Jpeg, "WM3002"),
        ("stream", Jpeg, "WM3002"),
        ("folder:shows/two.jpg", Jpeg, "WM3002"),
        ("data:shots/two.jpg", Hls, "WM3002"),
    ] {
        assert_eq!(code(ada.transcode(&kept(to, format)).await), want, "{to}");
    }
    let mut film_jpeg = kept("data:shots/two.jpg", Jpeg);
    film_jpeg.still = None;
    assert_eq!(code(ada.transcode(&film_jpeg).await), "WM3002", "a picture is only with still");

    // A disc stretch the module described plays with a live window too. A disc is read as what it is said to be.
    let file = dir.path().join("media/film.mkv");
    let known = std::fs::metadata(&file).unwrap().len();
    picture(&tools, &file, 6, &["-f", "vob"]);
    // No further than the library knows the file to go.
    let size = known.min(std::fs::metadata(&file).unwrap().len());
    let media = serde_json::from_value(json!({"container": "mpeg", "files": ["film.mkv"],
        "extents": [[0, 0, size]], "durationSec": 6.0}))
    .unwrap();
    let ask = TranscodeRequest {
        media: Some(media),
        live: Some(LiveWindow { window: 600.0, ..Default::default() }),
        ..Default::default()
    };
    assert_eq!(code(ada.transcode(&ask).await), "WM3002", "media goes with item");
    let id = ada.transcode(&film(ask)).await.unwrap().session.unwrap();
    listed(&m, &id, who, "r0-0.m4s").await;
    ada.end_transcode(&id).await.unwrap();
    picture(&tools, &file, 6, &[]);

    // A film's limits change while it plays: the same session, and the next pieces are made to them.
    let id = ada.transcode(&film(Default::default())).await.unwrap().session.unwrap();
    let limits = TranscodeLimits { max_height: Some(144), max_kbps: Some(500) };
    tv.change_transcode(&id, &limits).await.unwrap();
    let spec = m.transcode_spec(&id).unwrap();
    assert_eq!((spec.max_height, spec.video_bitrate.as_deref()), (Some(144), Some("500k")));
    assert!(m.transcode_file(&id, "seg0.m4s", who).await.is_ok());
    let sound = TranscodeRequest { profile: TranscodeRequestProfile::AudioHls, ..Default::default() };
    let sound = ada.transcode(&film(sound)).await.unwrap().session.unwrap();
    assert_eq!(code(tv.change_transcode(&sound, &limits).await), "WM3002");
    assert_eq!(code(tv.change_transcode("nope", &limits).await), "WM4001");
    m.stop().await;
}

/// A module's read is let go of when its stream stops, watched or recorded: the tuner behind it is free again.
#[tokio::test(flavor = "multi_thread")]
async fn a_modules_read_is_released_when_its_stream_stops() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (m, tv) = live(dir.path(), &tools).await;
    let released = dir.path().join("data/module-data/tuner/7.released");
    let to = TranscodeOutput {
        format: TranscodeOutputFormat::Mpegts,
        to: Some("data:recordings/news.ts".into()),
        ..Default::default()
    };
    for ask in [tuned("/tune/7"), TranscodeRequest { output: Some(to), live: None, ..tuned("/tune/7") }] {
        let _ = std::fs::remove_file(&released);
        let id = tv.transcode(&ask).await.unwrap().session.unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(!released.exists(), "held while the stream runs");
        tv.end_transcode(&id).await.unwrap();
        until("the read being let go of", || async { released.exists().then_some(()) }).await;
    }
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_warm_stream_starts_at_once() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (m, tv) = live(dir.path(), &tools).await;
    let film = |more: TranscodeRequest| TranscodeRequest { item: Some("film-1".into()), ..more };
    let warm = tv.transcode(&film(TranscodeRequest { warm: Some(true), ..Default::default() })).await.unwrap();
    let id = warm.session.unwrap();
    // Nothing is asked of the stream: the segment is there all the same.
    fn made(under: &Path) -> bool {
        let Ok(entries) = std::fs::read_dir(under) else { return false };
        entries.flatten().any(|e| e.file_name() == "seg00000.m4s" || made(&e.path()))
    }
    assert!(m.transcode_spec(&id).is_some());
    let root = dir.path().to_owned();
    until("the first segment, unasked", || async { made(&root).then_some(()) }).await;
    m.stop().await;
}

/// The playlist of a live stream, once it holds `text`.
async fn listed(m: &Modules, id: &str, who: Watcher, text: &str) -> String {
    until(text, || async {
        match m.transcode_file(id, "index.m3u8", who).await {
            Ok(Served::Playlist(p)) if p.contains(text) => Some(p),
            _ => None,
        }
    })
    .await
}

/// The reason each session ended, as `tv` heard it.
async fn why(tv: &HostClient, id: &str) -> String {
    until("transcode.ended", || async {
        let all = heard(tv, "transcode.ended").await;
        all.iter().find(|e| e["session"] == id).map(|e| e["reason"].as_str().unwrap().to_owned())
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_channel_plays_slates_and_films_by_the_clock() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (m, tv) = live(dir.path(), &tools).await;
    let slate = |text: &str| PlayoutEntry {
        slate: Some(Slate {
            text: Some(text.into()),
            next: Some(SlateNext {
                title: "A test pattern".into(),
                at: Some(jiff::Timestamp::now()),
                ..Default::default()
            }),
            ..Default::default()
        }),
        seconds: Some(2.0),
        ..Default::default()
    };
    let film = |item: &str| entry(item, None, Some(1.0), Some(3.0)).playout.remove(0);
    let ask = TranscodeRequest {
        // The third isn't there: it stays dark, and the channel goes on.
        playout: vec![slate("Up next"), film("film-1"), film("nope"), slate("Bye")],
        live: Some(LiveWindow { window: 600.0, ..Default::default() }),
        ..Default::default()
    };
    let id = tv.transcode(&ask).await.unwrap().session.unwrap();
    let list = listed(&m, &id, Watcher::Host, "#EXT-X-ENDLIST").await;
    let long: f64 =
        list.lines().filter_map(|l| l.strip_prefix("#EXTINF:")?.trim_end_matches(',').parse::<f64>().ok()).sum();
    assert!((7.0..9.5).contains(&long), "{long}\n{list}");
    let first = list.lines().find(|l| l.ends_with(".m4s")).unwrap();
    assert!(matches!(m.transcode_file(&id, first, Watcher::Host).await, Ok(Served::File(f)) if f.is_file()));
    assert_eq!(m.transcode_file(&id, "../x.m4s", Watcher::Host).await.unwrap_err().status, 404);
    let work = m.transcode_file(&id, "work.json", Watcher::Host).await.unwrap();
    assert!(matches!(&work, Served::Work(w) if w.encoder.contains("264") && !w.running), "{work:?}");
    assert_eq!(why(&tv, &id).await, "done");

    for (wrong, want) in [
        (PlayoutEntry::default(), "WM3002"),
        (PlayoutEntry { seconds: None, ..slate("x") }, "WM3002"),
        (
            PlayoutEntry { slate: Some(Slate { image: Some("../x.png".into()), ..Default::default() }), ..slate("x") },
            "WM4010",
        ),
    ] {
        let ask = TranscodeRequest { playout: vec![film("film-1"), wrong], ..Default::default() };
        assert_eq!(code(tv.transcode(&ask).await), want, "{ask:?}");
    }
    m.stop().await;
}

/// A channel nobody's request started, which several people came to watch: each entry is held to everyone's limits when it
/// comes on, and so is whoever comes later.
#[tokio::test(flavor = "multi_thread")]
async fn a_channel_goes_on_without_whoever_may_not_see_what_comes() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (m, tv) = live(dir.path(), &tools).await;
    let person = |id: &str, name: &str| Person { id: id.into(), name: name.into(), ..Default::default() };
    let ada = m.host_client_in("tv", person("1", "Ada"), 7).unwrap();
    let sam = m.host_client_in("tv", person("2", "Sam"), 8).unwrap();
    let (ada_here, sam_here) =
        (Watcher::Session { account: 1, session: 7 }, Watcher::Session { account: 2, session: 8 });
    let slate = |seconds| PlayoutEntry {
        slate: Some(Slate { text: Some("Soon".into()), ..Default::default() }),
        seconds: Some(seconds),
        ..Default::default()
    };
    let film = |item: &str| entry(item, None, Some(0.0), Some(5.0)).playout.remove(0);
    let channel = |list| TranscodeRequest {
        playout: list,
        live: Some(LiveWindow { window: 600.0, ..Default::default() }),
        ..Default::default()
    };
    let limits = TranscodeLimits { max_height: Some(144), max_kbps: None };

    // Long enough before the film that both are there when it is asked for.
    let id = tv.transcode(&channel(vec![slate(30.0), film(GROWN), slate(30.0)])).await.unwrap().session.unwrap();
    ada.change_transcode(&id, &limits).await.unwrap();
    sam.change_transcode(&id, &limits).await.unwrap();
    listed(&m, &id, sam_here, ".m4s").await;
    until("Sam to be left out", || async { m.transcode_for(&id, sam_here).is_err().then_some(()) }).await;
    assert_eq!(m.transcode_file(&id, "index.m3u8", sam_here).await.unwrap_err().status, 404);
    assert!(m.transcode_for(&id, ada_here).is_ok(), "it goes on for whoever may see it");
    assert_eq!(code(sam.change_transcode(&id, &limits).await), "WM2003", "nor may they come back while it is there");
    tv.end_transcode(&id).await.unwrap();

    // One that Sam's own request started has nobody left then: it ends, and the module hears it.
    let id = sam.transcode(&channel(vec![slate(20.0), film(GROWN)])).await.unwrap().session.unwrap();
    m.transcode_for(&id, sam_here).unwrap();
    assert_eq!(why(&tv, &id).await, "stopped");
    assert!(m.transcode_for(&id, sam_here).is_err());
    m.stop().await;
}

/// The route a stream is read from may be turned off for someone: nothing starts then, and what plays ends.
#[tokio::test(flavor = "multi_thread")]
async fn a_route_that_is_off_for_someone_plays_nothing_for_them() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let house = std::sync::Arc::new(House::default());
    let (m, tv) = live_in(dir.path(), &tools, house.clone()).await;
    let person = Person { id: "1".into(), name: "Ada".into(), ..Default::default() };
    let ada = m.host_client_in("tv", person, 7).unwrap();
    let ada_here = Watcher::Session { account: 1, session: 7 };
    let id = ada.transcode(&tuned("/tune/7")).await.unwrap().session.unwrap();
    m.transcode_for(&id, ada_here).unwrap();
    *house.no_games.lock().unwrap() = true;
    m.person_changed(1);
    until("it to end", || async { m.transcode_for(&id, ada_here).is_err().then_some(()) }).await;
    assert_eq!(code(ada.transcode(&tuned("/tune/7")).await), "WM2012");
    *house.no_games.lock().unwrap() = false;
    // So does a tuner's channel once those are off for them.
    let id = ada.transcode(&tuned("/tune/7")).await.unwrap().session.unwrap();
    m.transcode_for(&id, ada_here).unwrap();
    *house.no_tuner.lock().unwrap() = true;
    m.person_changed(1);
    until("the tuner's stream to end", || async { m.transcode_for(&id, ada_here).is_err().then_some(()) }).await;
    assert_eq!(code(ada.transcode(&tuned("/tune/7")).await), "WM4013");
    *house.no_tuner.lock().unwrap() = false;
    *house.no_games.lock().unwrap() = true;
    // One that runs for nobody isn't theirs to join either.
    let id = tv.transcode(&tuned("/tune/7")).await.unwrap().session.unwrap();
    let limits = TranscodeLimits { max_height: Some(144), max_kbps: None };
    assert_eq!(code(ada.change_transcode(&id, &limits).await), "WM2003");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tuners_channel_is_handed_on_changed_and_ended() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (m, tv) = live(dir.path(), &tools).await;
    let person = |id: &str, name: &str| Person { id: id.into(), name: name.into(), ..Default::default() };
    let ada = m.host_client_in("tv", person("1", "Ada"), 7).unwrap();
    // A tuner's channels are off for account 2, so the other one who watches is Ada too, on another device.
    let ben = m.host_client_in("tv", person("2", "Ben"), 9).unwrap();
    let there = m.host_client_in("tv", person("1", "Ada"), 8).unwrap();
    let (ada_here, ada_there) =
        (Watcher::Session { account: 1, session: 7 }, Watcher::Session { account: 1, session: 8 });

    let id = ada.transcode(&tuned("/tune/7")).await.unwrap().session.unwrap();
    listed(&m, &id, ada_here, ".m4s").await;
    assert_eq!(m.transcode_file(&id, "index.m3u8", ada_there).await.unwrap_err().status, 404, "not tuned in there yet");
    let limits = TranscodeLimits { max_height: Some(144), max_kbps: None };
    assert_eq!(code(ben.change_transcode(&id, &limits).await), "WM4013", "as when Ben asks for it");
    there.change_transcode(&id, &limits).await.unwrap();
    listed(&m, &id, ada_there, ".m4s").await;
    m.session_ended(7).await;
    assert_eq!(m.transcode_file(&id, "index.m3u8", ada_here).await.unwrap_err().status, 404, "signed out here");
    listed(&m, &id, ada_there, ".m4s").await;
    tv.end_transcode(&id).await.unwrap();
    assert_eq!(why(&tv, &id).await, "stopped");
    assert_eq!(code(there.change_transcode(&id, &limits).await), "WM4001");
    assert_eq!(code(there.change_transcode(&id, &TranscodeLimits::default()).await), "WM3002");

    let shut = tv.transcode(&tuned("/tune/9")).await.unwrap().session.unwrap();
    assert_eq!(why(&tv, &shut).await, "encrypted");

    let mut other = tuned("/tune/7");
    other.feature.as_mut().unwrap().name = "example.other".into();
    assert_eq!(code(tv.transcode(&other).await), "WM2003", "not in uses");
    assert_eq!(code(tv.transcode(&tuned("/nope")).await), "WM4001");
    for bad in ["tune/7", "/tune/../7", "/tune/%2e%2E/7", "/tune/7?x=1"] {
        assert_eq!(code(tv.transcode(&tuned(bad)).await), "WM3002", "{bad}");
    }
    let net = |url: &str| TranscodeRequest { stream: Some(StreamSource { url: url.into() }), ..Default::default() };
    for bad in ["https://other.example.org/a", "https://cdn.example.net/a", "https://a:b@tv.example.com/a"] {
        assert_eq!(code(tv.transcode(&net(bad)).await), "WM4011", "{bad}");
    }
    assert_eq!(code(tv.transcode(&net("ftp://tv.example.com/a")).await), "WM3002");
    assert_eq!(code(tv.transcode(&net("http://127.0.0.1:1/a.ts")).await), "WM3005", "allowed, but nobody is there");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_goes_to_the_picked_folder_and_goes_on() {
    let Some(tools) = tools().await else {
        eprintln!("skipped: no FFmpeg here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (m, tv) = live(dir.path(), &tools).await;
    let ask = |to: &str, append: bool| TranscodeRequest {
        live: None,
        output: Some(TranscodeOutput {
            format: TranscodeOutputFormat::Mpegts,
            to: Some(to.into()),
            append: Some(append),
            ..Default::default()
        }),
        ..tuned("/tune/7")
    };
    let size = |f: &Path| std::fs::metadata(f).map_or(0, |f| f.len());
    let sent = size(&dir.path().join("data/module-data/tuner/7.ts"));
    let grown = |f: std::path::PathBuf, to: u64| async move {
        until("the recording", || async { (size(&f) >= to).then_some(()) }).await;
    };

    // With no folder picked it goes to the module's own.
    let own = dir.path().join("data/module-data/tv/news.ts");
    let id = tv.transcode(&ask("folder:dvr/news.ts", false)).await.unwrap().session.unwrap();
    grown(own.clone(), sent / 2).await;
    tv.end_transcode(&id).await.unwrap();
    assert_eq!(why(&tv, &id).await, "stopped");
    let first = size(&own);

    let picked = dir.path().join("recordings");
    let values = BTreeMap::from([("dvr".to_owned(), json!(picked.to_string_lossy()))]);
    assert_eq!(
        code(tv.put_settings(&SettingsPut { values: values.clone() }).await),
        "WM2007",
        "not the module's to pick"
    );
    let admin = Person { id: "1".into(), name: "Ada".into(), admin: true, ..Default::default() };
    m.host_client_in("tv", admin, 7).unwrap().put_settings(&SettingsPut { values }).await.unwrap();
    // Its process starts again, to be let into the folder.
    let tv = until("the module being back", || async {
        let tv = m.host_client("tv", None).ok()?;
        tv.get_settings().await.is_ok().then_some(tv)
    })
    .await;
    assert_eq!(code(tv.transcode(&ask("folder:dvr/a/news.ts", true)).await), "WM4001", "nothing to go on with");
    let id = tv.transcode(&ask("folder:dvr/a/news.ts", false)).await.unwrap().session.unwrap();
    let file = picked.join("a/news.ts");
    grown(file.clone(), sent / 2).await;
    tv.end_transcode(&id).await.unwrap();
    let before = size(&file);
    assert_eq!(code(tv.transcode(&ask("folder:dvr/a/news.ts", false)).await), "WM4002", "never written over");
    let id = tv.transcode(&ask("folder:dvr/a/news.ts", true)).await.unwrap().session.unwrap();
    grown(file.clone(), before + sent / 2).await;
    tv.end_transcode(&id).await.unwrap();
    assert_eq!(size(&own), first, "the other is left alone");

    for (to, append, want) in [
        ("folder:dvr/../x.ts", false, "WM4010"),
        ("folder:other/x.ts", false, "WM3002"),
        ("data:/etc/x.ts", false, "WM4010"),
        ("stream", false, "WM3002"),
        ("data:x.ts", true, "WM3002"),
    ] {
        assert_eq!(code(tv.transcode(&ask(to, append)).await), want, "{to}");
    }

    // A link in its folder doesn't lead the server out of it, whether or not there is something at its end.
    #[cfg(unix)]
    {
        let (own, outside) = (dir.path().join("data/module-data/tv"), dir.path().join("outside"));
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("theirs.ts"), "theirs").unwrap();
        for (name, to) in [("out", outside.clone()), ("new.ts", outside.join("new.ts"))] {
            std::os::unix::fs::symlink(&to, own.join(name)).unwrap();
            std::os::unix::fs::symlink(&to, picked.join(name)).unwrap();
        }
        for (to, append) in [
            ("data:out/x.ts", false),
            ("data:out/deeper/x.ts", false),
            ("data:new.ts", false),
            ("folder:dvr/out/x.ts", false),
            ("folder:dvr/new.ts", false),
            ("folder:dvr/out/theirs.ts", true),
        ] {
            assert_eq!(code(tv.transcode(&ask(to, append)).await), "WM4010", "{to}");
        }
        let read = TranscodeRequest { input: Some("out/theirs.ts".into()), ..Default::default() };
        assert_eq!(code(tv.transcode(&read).await), "WM4010");
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1, "nothing was made there");
        // One that stays inside is as good as what it leads to.
        std::os::unix::fs::symlink(picked.join("a"), picked.join("same")).unwrap();
        assert_eq!(code(tv.transcode(&ask("folder:dvr/same/news.ts", false)).await), "WM4002");
    }
    m.stop().await;
}

/// A command line as one string.
fn redacted(args: &[std::ffi::OsString]) -> String {
    args.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_that_scans_a_kind_of_library_is_found_and_asked_what_a_file_is() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let scan = |identify: bool| json!({"extends": {"scan": {"libraryKinds": ["games"], "process": "main", "identify": identify}}});
    assert_eq!(m.scanned_by("games").await.unwrap(), None, "nothing is installed");
    m.install_trusted(&package(dir.path(), &manifest("describes", &[], scan(false)), &[]), &Actor::default())
        .await
        .unwrap();
    m.set("describes", true, vec![], &Actor::default()).await.unwrap();
    assert_eq!(m.scanned_by("games").await.unwrap(), None, "it doesn't identify files");

    let by = |id: &str, on| Some(ScannedBy { id: id.into(), name: "Echo".into(), on });
    for id in ["play", "sport"] {
        m.install_trusted(&package(dir.path(), &manifest(id, &[], scan(true)), &[]), &Actor::default()).await.unwrap();
    }
    assert_eq!(m.scanned_by("games").await.unwrap(), by("play", false), "installed off");
    m.set("sport", true, vec![], &Actor::default()).await.unwrap();
    assert_eq!(m.scanned_by("games").await.unwrap(), by("sport", true), "the one that is on");
    m.set("play", true, vec![], &Actor::default()).await.unwrap();
    assert_eq!(m.scanned_by("games").await.unwrap(), by("play", true));
    assert_eq!(m.scanned_by("movies").await.unwrap(), None);

    let ask = |path: &str, seconds| {
        let file = Identify { library: "1".into(), kind: "games".into(), path: path.into(), ..Default::default() };
        let m = m.clone();
        let at = Folders { from: Path::new("/games"), all: &[] };
        async move { m.identify("play", &file, at, Duration::from_secs(seconds)).await }
    };
    let said = ask("a.rom", 30).await.unwrap();
    assert!(said.claim && said.kind.as_deref() == Some("games"));
    assert!(!ask("notes.txt", 30).await.unwrap().claim);
    assert!(matches!(ask("bad.rom", 30).await, Err(Unidentified::Refused(p)) if p.code == "ROM422"));
    assert!(matches!(ask("hangs.rom", 1).await, Err(Unidentified::Silent(_))), "it isn't waited for");
    assert!(matches!(ask("stops.rom", 30).await, Err(Unidentified::Silent(_))));
    assert!(ask("a.rom", 30).await.unwrap().claim, "it was started again");
    m.set("play", false, vec![], &Actor::default()).await.unwrap();
    assert!(matches!(ask("a.rom", 30).await, Err(Unidentified::Off(_))));
    m.stop().await;
}

/// A read of a file a scan asked about: the range given and the bytes, or the status and code of the refusal.
async fn part(c: &HostClient, library: &str, path: &str, range: &str) -> Result<(String, Vec<u8>), (u16, String)> {
    let q = ReadScanFileParams { library: library.into(), path: path.into(), range: range.into() };
    let r = c.read_scan_file(&q, axum::http::HeaderMap::new()).await.map_err(|p| (p.status, p.code))?;
    assert_eq!(r.status().as_u16(), 206);
    let given = r.headers()[axum::http::header::CONTENT_RANGE].to_str().unwrap().to_owned();
    Ok((given, to_bytes(r.into_body(), 4 << 20).await.unwrap().to_vec()))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_reads_only_the_files_a_running_scan_asked_it_about_and_those_beside_them() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let hook = json!({"extends": {"scan": {"libraryKinds": ["movies"], "process": "main", "identify": true}}});
    for (id, asks) in [("reads", &[("media.read", false)][..]), ("other", &[("media.read", false)]), ("without", &[])] {
        m.install_trusted(&package(dir.path(), &manifest(id, asks, hook.clone()), &[]), &Actor::default())
            .await
            .unwrap();
        m.set(id, true, asks.iter().map(|(c, _)| (*c).into()).collect(), &Actor::default()).await.unwrap();
    }
    let films = dir.path().join("films");
    for sub in ["a/deeper", "b"] {
        std::fs::create_dir_all(films.join(sub)).unwrap();
    }
    let long: Vec<u8> = (0..(3 << 20)).map(|i| (i % 251) as u8).collect();
    std::fs::write(films.join("long.rom"), &long).unwrap();
    for (name, bytes) in
        [("a/disc.rom", "SHEET"), ("a/Disc.BIN", "DATA0123"), ("a/deeper/x.bin", "DEEP"), ("b/never.rom", "NEVER")]
    {
        std::fs::write(films.join(name), bytes).unwrap();
    }
    std::fs::write(dir.path().join("secret.txt"), "SECRET").unwrap();
    let all = [films.clone()];
    let ask = |module: &'static str, path: &'static str| {
        let file = Identify { library: "1".into(), kind: "movies".into(), path: path.into(), ..Default::default() };
        let (m, all) = (m.clone(), &all);
        async move { m.identify(module, &file, Folders { from: &all[0], all }, Duration::from_secs(30)).await.unwrap() }
    };
    let (c, other) = (m.host_client("reads", None).unwrap(), m.host_client("other", None).unwrap());
    let no = |status: u16, code: &str| Err((status, code.to_owned()));
    assert_eq!(part(&c, "1", "a/disc.rom", "bytes=0-").await, no(404, "WM4001"), "nothing was asked yet");
    ask("reads", "a/disc.rom").await;
    ask("reads", "long.rom").await;
    ask("without", "a/disc.rom").await;

    // The file itself, by range; an end past the file's is cut to it, and a long range to 1 MiB.
    assert_eq!(part(&c, "1", "a/disc.rom", "bytes=1-3").await, Ok(("bytes 1-3/5".into(), b"HEE".to_vec())));
    assert_eq!(part(&c, "1", "a/disc.rom", "bytes=3-99").await, Ok(("bytes 3-4/5".into(), b"ET".to_vec())));
    let (given, bytes) = part(&c, "1", "long.rom", "bytes=5-").await.unwrap();
    assert_eq!((given.as_str(), bytes.len()), ("bytes 5-1048580/3145728", 1 << 20));
    assert_eq!(bytes, long[5..5 + (1 << 20)]);
    // A file beside it, by its name in any case.
    for name in ["a/Disc.BIN", "a/disc.bin"] {
        assert_eq!(part(&c, "1", name, "bytes=0-3").await, Ok(("bytes 0-3/8".into(), b"DATA".to_vec())), "{name}");
    }

    for bad in ["", "bytes=-4", "bytes=0-1,3-4", "bytes=5-2", "bytes=+1-2", "items=0-1", "0-1"] {
        assert_eq!(part(&c, "1", "a/disc.rom", bad).await, no(400, "WM3002"), "{bad}");
    }
    assert_eq!(part(&c, "1", "a/disc.rom", "bytes=5-").await, no(416, "WM3002"));
    let secret = dir.path().join("secret.txt").to_string_lossy().into_owned();
    for (library, path) in [
        ("1", "b/never.rom"),
        ("1", "a/deeper/x.bin"),
        ("1", "a/deeper"),
        ("1", "a/../b/never.rom"),
        ("1", "../secret.txt"),
        ("1", "a/"),
        ("1", "a/.."),
        ("1", "a\\disc.rom"),
        ("1", "a/gone.bin"),
        ("1", "/long.rom"),
        ("1", secret.as_str()),
        ("2", "a/disc.rom"),
        ("", ""),
    ] {
        assert_eq!(part(&c, library, path, "bytes=0-3").await, no(404, "WM4001"), "{library:?} {path:?}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("secret.txt"), films.join("a/out.bin")).unwrap();
        std::os::unix::fs::symlink(films.join("b/never.rom"), films.join("a/in.bin")).unwrap();
        assert_eq!(part(&c, "1", "a/out.bin", "bytes=0-3").await, no(404, "WM4001"), "a link out of the library");
        assert_eq!(part(&c, "1", "a/in.bin", "bytes=0-3").await, Ok(("bytes 0-3/5".into(), b"NEVE".to_vec())));
        std::fs::remove_file(films.join("long.rom")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("secret.txt"), films.join("long.rom")).unwrap();
        assert_eq!(part(&c, "1", "long.rom", "bytes=0-3").await, no(404, "WM4001"), "the file became a link out");
    }
    // What one module was asked about is not another's, and it takes the permission.
    assert_eq!(part(&other, "1", "a/disc.rom", "bytes=0-3").await, no(404, "WM4001"));
    let without = m.host_client("without", None).unwrap();
    assert_eq!(part(&without, "1", "a/disc.rom", "bytes=0-3").await, no(403, "WM2003"));

    m.scan_ended("2");
    assert!(part(&c, "1", "a/disc.rom", "bytes=0-3").await.is_ok(), "another library's scan ended");
    m.scan_ended("1");
    assert_eq!(part(&c, "1", "a/disc.rom", "bytes=0-3").await, no(404, "WM4001"), "the scan ended");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_takes_files_in_a_kind_of_library_only_by_the_endings_it_lists() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let hook = |endings: Value| {
        json!({"extends": {"scan": {"libraryKinds": ["movies"], "process": "main", "identify": true,
            "extensions": endings}}})
    };
    for (id, endings) in [("none", json!([])), ("off", json!([".iso"])), ("on", json!([".iso", ".img"]))] {
        m.install_trusted(&package(dir.path(), &manifest(id, &[], hook(endings)), &[]), &Actor::default())
            .await
            .unwrap();
        m.set(id, id != "off", vec![], &Actor::default()).await.unwrap();
    }
    let by = ScannedBy { id: "on".into(), name: "Echo".into(), on: true };
    let only = ScanClaims { by, endings: vec!["iso".into(), "img".into()] };
    assert_eq!(m.claims("movies").await.unwrap(), [only]);
    assert_eq!(m.claims("shows").await.unwrap(), []);
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_asks_about_the_server_only_what_it_and_its_person_may() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let asks = [("library.read", false), ("users.read", false)];
    m.install_trusted(&package(dir.path(), &manifest("ear", &asks, json!({})), &[]), &wms_modules::Actor::default())
        .await
        .unwrap();
    m.set("ear", true, asks.iter().map(|(c, _)| (*c).into()).collect(), &wms_modules::Actor::default()).await.unwrap();
    m.install_trusted(
        &package(dir.path(), &manifest("echo", &[("store", false)], json!({})), &[]),
        &wms_modules::Actor::default(),
    )
    .await
    .unwrap();
    m.set("echo", true, vec!["store".into()], &wms_modules::Actor::default()).await.unwrap();

    let ada = Person { id: "1".into(), name: "ada".into(), admin: true, ..Default::default() };
    let sam = Person { id: "2".into(), name: "sam".into(), ..Default::default() };
    let ear = m.host_client("ear", None).unwrap();
    // A module that asks while the server is still starting waits for it.
    let early = tokio::spawn({
        let ear = m.host_client("ear", None).unwrap();
        async move { ear.get_server().await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    m.set_server(std::sync::Arc::new(House::default())).unwrap();
    assert_eq!(early.await.unwrap().unwrap().name, "Home");

    let all = ear.list_libraries().await.unwrap().libraries;
    assert!(all.len() == 2 && all.iter().all(|l| l.paths.is_empty()), "where they are is for library.write");
    assert_eq!(ear.list_users().await.unwrap().users.len(), 2);
    let as_ada = m.host_client("ear", Some(ada)).unwrap();
    assert_eq!(as_ada.list_users().await.unwrap().users.len(), 2);
    let as_sam = m.host_client("ear", Some(sam)).unwrap();
    let libraries = as_sam.list_libraries().await.unwrap().libraries;
    assert_eq!(libraries.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["1"], "what sam may open");
    assert_eq!(code(as_sam.list_users().await), "WM2003", "an administrator's");

    // Without the capabilities: only what the server is, which needs none.
    let echo = m.host_client("echo", None).unwrap();
    assert_eq!(echo.get_server().await.unwrap().address, "http://192.168.1.20:9797");
    assert_eq!(code(echo.list_libraries().await), "WM2003");
    assert_eq!(code(echo.list_users().await), "WM2003");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_hears_of_the_kinds_it_names_and_of_many_changes_together() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let asks = [("library.read", false), ("store", false)];
    let hears = |id: &str, kinds: Value| {
        let one = |kind: &str| {
            let mut s = json!({"type": kind, "wake": true});
            if !kinds.is_null() {
                s["kinds"] = kinds.clone();
            }
            s
        };
        let both = [one("library.item.added"), one("library.items.changed")];
        manifest(id, &asks, json!({"events": {"subscribe": both}}))
    };
    for (id, kinds) in [("films", json!(["movie"])), ("all", Value::Null)] {
        m.install_trusted(&package(dir.path(), &hears(id, kinds), &[]), &Actor::default()).await.unwrap();
        m.set(id, true, asks.iter().map(|(c, _)| (*c).into()).collect(), &Actor::default()).await.unwrap();
    }
    // One that may not read the library hears nothing, gathered or not.
    let mut deaf = hears("deaf", Value::Null);
    deaf["permissions"] = manifest("deaf", &[("store", false)], json!({}))["permissions"].clone();
    m.install_trusted(&package(dir.path(), &deaf, &[]), &Actor::default()).await.unwrap();
    m.set("deaf", true, vec!["store".into()], &Actor::default()).await.unwrap();

    m.item_changed("1", "movie", "7", ItemChange::Added);
    m.item_changed("1", "movie", "7", ItemChange::Changed);
    m.item_changed("1", "movie", "8", ItemChange::Removed);
    m.item_changed("1", "song", "9", ItemChange::Added);
    let [films, all, deaf] = ["films", "all", "deaf"].map(|id| m.host_client(id, None).unwrap());
    let movies = json!({"library": "1", "kind": "movie", "added": ["7"], "changed": [], "removed": ["8"]});
    let songs = json!({"library": "1", "kind": "song", "added": ["9"], "changed": [], "removed": []});
    let got =
        until("what changed", || async { Some(heard(&all, "library.items.changed").await).filter(|h| h.len() == 2) })
            .await;
    assert!(got.contains(&movies) && got.contains(&songs), "{got:?}");
    let got =
        until("the films", || async { Some(heard(&films, "library.items.changed").await).filter(|h| !h.is_empty()) })
            .await;
    assert_eq!(got, [movies]);
    assert_eq!(heard(&all, "library.item.added").await.len(), 2);
    assert_eq!(heard(&films, "library.item.added").await, [json!({"item": "7", "library": "1", "kind": "movie"})]);
    for kind in ["library.item.added", "library.items.changed"] {
        assert!(heard(&deaf, kind).await.is_empty(), "{kind} without library.read");
    }
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_reads_an_items_bytes_a_range_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let (_, m) = open(dir.path()).await;
    let asks = [("media.read", false)];
    m.install_trusted(&package(dir.path(), &manifest("reads", &asks, json!({})), &[]), &Actor::default())
        .await
        .unwrap();
    m.set("reads", true, vec!["media.read".into()], &Actor::default()).await.unwrap();
    let file = dir.path().join("book.epub");
    let bytes: Vec<u8> = (0..(5u32 << 20)).map(|n| (n % 251) as u8).collect();
    std::fs::write(&file, &bytes).unwrap();
    let book = found("9", None, &file, "book.epub");
    m.set_library(std::sync::Arc::new(Shelf(BTreeMap::from([("9".to_owned(), book)])))).unwrap();
    let c = m.host_client("reads", None).unwrap();

    let read = async |index: i64, path: Option<&str>, range: Option<&str>| {
        let q = witty_api::host::ReadItemFileParams { path: path.map(Into::into), ..Default::default() };
        let mut h = axum::http::HeaderMap::new();
        if let Some(r) = range {
            h.insert("range", r.parse().unwrap());
        }
        match c.read_item_file("9", index, &q, h).await {
            Ok(a) => {
                let said = a.headers().get("content-range").map(|v| v.to_str().unwrap().to_owned());
                let status = a.status().as_u16();
                Ok((status, said, to_bytes(a.into_body(), 8 << 20).await.unwrap()))
            }
            Err(p) => Err((p.status, p.code)),
        }
    };
    let (status, said, got) = read(0, None, Some("bytes=250-259")).await.unwrap();
    assert_eq!((status, said.unwrap()), (206, "bytes 250-259/5242880".to_owned()));
    assert_eq!(got[..], bytes[250..260]);
    let (_, said, got) = read(0, Some("book.epub"), Some("bytes=10-")).await.unwrap();
    assert_eq!((said.unwrap(), got.len()), ("bytes 10-4194313/5242880".to_owned(), 4 << 20), "4 MiB a call");
    let (_, said, got) = read(0, None, Some("bytes=-10")).await.unwrap();
    assert_eq!((said.unwrap(), &got[..]), ("bytes 5242870-5242879/5242880".to_owned(), &bytes[5_242_870..]));
    let (status, said, got) = read(0, None, None).await.unwrap();
    assert_eq!((status, said, got.len()), (200, None, 5 << 20));
    assert_eq!(read(0, None, Some("bytes=5242880-")).await.unwrap_err().0, 416);
    assert_eq!(read(3, None, None).await.unwrap_err().0, 404);
    assert_eq!(read(0, Some("other.epub"), None).await.unwrap_err().0, 404);
    assert_eq!(read(0, Some("../modules.rs"), None).await.unwrap_err(), (400, "WM4010".to_owned()));
    assert_eq!(c.read_item_file("10", 0, &Default::default(), Default::default()).await.unwrap_err().status, 404);
    m.stop().await;
}
