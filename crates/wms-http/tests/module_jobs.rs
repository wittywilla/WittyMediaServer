// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The jobs modules ask the server to do: run when they're due, or when an administrator says so, and shown as tasks.
//! The module is this test program, started again.

#![allow(clippy::unwrap_used)]

mod support;

use std::{collections::BTreeMap, io::Write, path::Path, time::Duration};

use http::StatusCode;
use serde_json::{Value, json};
use support::Server;
use tempfile::TempDir;
use witty::{Cx, Module, Problem};
use witty_api::module::{JobRun, JobRunWhy};
use witty_client_api::{Error, types::*};
use wms_modules::{Actor, Modules};

/// Not a test: the module. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    if std::env::var(witty_api::wire::env::PROCESS).is_err() {
        return;
    }
    /// Half way, and then it stays there.
    async fn long(cx: Cx, run: JobRun) -> Result<(), Problem> {
        cx.progress(&run, 0.5, "half way").await?;
        tokio::time::sleep(Duration::from_secs(120)).await;
        Ok(())
    }
    async fn wakes(_: Cx, run: JobRun) -> Result<(), Problem> {
        if run.why == JobRunWhy::Start { Ok(()) } else { Err(Problem::mismatch("it was to run at the start")) }
    }
    async fn fails(_: Cx, _: JobRun) -> Result<(), Problem> {
        eprintln!("{}", json!({"level": "DEBUG", "topic": "shelves", "message": "looked at a shelf", "shelf": 3}));
        eprintln!("{}", json!({"level": "DEBUG", "message": "chatter"}));
        eprintln!("{}", json!({"level": "WARN", "message": "the shelf is nearly empty"}));
        Err(Problem::mismatch("the shelf is empty"))
    }
    let _ = Module::new().job("long", long).job("wakes", wakes).job("fails", fails).run().await;
}

/// A module that runs this program, with these jobs, turned on.
async fn module(jobs: Value) -> (TempDir, Modules) {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let command = [&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec();
    let db = wms_db::Db::open(&data).unwrap();
    let modules = Modules::open_running(db, &data, "0.10.0-alpha", Some(command), false).await.unwrap();
    modules.install_trusted(&package(dir.path(), jobs), &Actor::default()).await.unwrap();
    modules.set("echo", true, vec!["jobs".into()], &Actor::default()).await.unwrap();
    (dir, modules)
}

fn package(dir: &Path, jobs: Value) -> std::path::PathBuf {
    let manifest = json!({"id": "echo", "name": "Echo", "version": "1.0.0", "publisher": "someone", "license": "MIT",
        "status": "stable", "summary": "Does things now and then.", "api": "7", "server": ">=0.10.0-alpha",
        "processes": {"main": {"limits": {"memory": "100MB", "cpu": 1}}},
        "permissions": [{"capability": "jobs", "why": "The test needs it."}], "extends": {"jobs": jobs},
        "declares": {"logTopics": [{"id": "shelves", "label": "Shelves", "description": "Every shelf looked at."}]}});
    let program = format!("bin/{}/main{}", wms_modules::platform(), std::env::consts::EXE_SUFFIX);
    let mut files = BTreeMap::from([
        ("witty.json".to_owned(), manifest.to_string()),
        (program, "started from the test's own program".to_owned()),
    ]);
    let line = |(n, b): (&String, &String)| format!("{}  {n}\n", wms_update::verify::sha256_hex(b.as_bytes()));
    let list: String = files.iter().map(line).collect();
    files.insert("META-INF/DIGESTS".into(), list);
    let to = dir.join("echo.wmod");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&to).unwrap());
    for (name, text) in &files {
        z.start_file(name.as_str(), zip::write::SimpleFileOptions::default().unix_permissions(0o755)).unwrap();
        z.write_all(text.as_bytes()).unwrap();
    }
    z.finish().unwrap();
    let key = dir.join("key");
    std::fs::write(&key, witty_engine::pack::keygen().0).unwrap();
    witty_engine::pack::sign(&to, &key).unwrap();
    to
}

fn job(id: &str, more: Value) -> Value {
    let mut job = json!({"id": id, "label": format!("Do {id}"), "process": "main"});
    job.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    job
}

fn status<T: std::fmt::Debug>(result: Result<T, Error>) -> u16 {
    match result.unwrap_err() {
        Error::Problem(problem) => u16::try_from(problem.status).unwrap(),
        other => panic!("not a problem: {other:?}"),
    }
}

/// Waits until `f` answers something, for up to 30 seconds.
async fn until<T>(what: &str, f: impl AsyncFn() -> Option<T>) -> T {
    for _ in 0..600 {
        if let Some(t) = f().await {
            return t;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what} never happened");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_administrator_starts_follows_and_stops_a_modules_job() {
    let by_hand = json!({"byHand": true});
    let jobs = json!([job("long", by_hand.clone()), job("fails", by_hand), job("wakes", json!({"at": "03:30"}))]);
    let (_dir, modules) = module(jobs).await;
    let served = modules.clone();
    let server = Server::start_built(move |app| app.modules(served)).await;
    let owner = server.owner().await;

    let list = owner.list_module_jobs().await.unwrap().jobs;
    let told: Vec<_> = list.iter().map(|j| (j.id.as_str(), j.title.as_str(), j.by_hand, j.next_at.is_some())).collect();
    assert_eq!(
        told,
        [("fails", "Do fails", true, false), ("long", "Do long", true, false), ("wakes", "Do wakes", false, true)]
    );
    assert!(list.iter().all(|j| j.module == "Echo" && !j.running && j.last_at.is_none()));

    let task = owner.start_module_job("echo", "long").await.unwrap();
    assert_eq!((task.kind.as_str(), task.title.as_str()), ("module.echo.long", "Echo: Do long"));
    let half =
        until("half way", async || Some(owner.get_task(&task.id).await.unwrap()).filter(|t| t.percent == Some(50)));
    assert_eq!(half.await.detail.as_deref(), Some("half way"));
    assert_eq!(status(owner.start_module_job("echo", "long").await), StatusCode::CONFLICT.as_u16(), "it's running");
    assert!(
        owner.list_module_jobs().await.unwrap().jobs.iter().any(|j| j.id == "long" && j.running && j.last_at.is_some())
    );
    owner.cancel_task(&task.id).await.unwrap();
    let ended = async |id: &str| {
        until("the end", async || Some(owner.get_task(id).await.unwrap()).filter(|t| t.state != TaskState::Running))
            .await
    };
    assert_eq!(ended(&task.id).await.state, TaskState::Cancelled);

    let task = owner.start_module_job("echo", "fails").await.unwrap();
    let failed = ended(&task.id).await;
    assert_eq!(failed.state, TaskState::Failed);
    assert!(failed.detail.unwrap().contains("the shelf is empty"), "in the module's words");

    assert_eq!(status(owner.start_module_job("echo", "wakes").await), StatusCode::CONFLICT.as_u16(), "not by hand");
    assert_eq!(status(owner.start_module_job("echo", "nothing").await), StatusCode::NOT_FOUND.as_u16());
    modules.set("echo", false, vec!["jobs".into()], &Actor::default()).await.unwrap();
    assert!(owner.list_module_jobs().await.unwrap().jobs.is_empty(), "off");
    modules.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_modules_lines_reach_the_log_with_what_an_administrator_wants_of_them() {
    let (_dir, modules) = module(json!([job("fails", json!({"byHand": true}))])).await;
    let served = modules.clone();
    let server = Server::start_diag_built(move |app| app.modules(served).server_screens_and(Vec::new())).await;
    let owner = server.owner().await;
    let _alone = support::LOG_LEVELS.write().await;
    let echo = async || {
        let settings = owner.get_log_settings().await.unwrap();
        settings.modules.into_iter().find(|m| m.id == "echo").unwrap()
    };
    let before = echo().await;
    assert_eq!((before.name.as_str(), before.topics.len()), ("Echo", 0));
    let offered: Vec<_> =
        before.offers.iter().map(|t| (t.id.as_str(), t.label.as_str(), t.description.as_str())).collect();
    assert_eq!(offered[0].0, "calls", "what the server offers for every module comes first");
    assert_eq!(offered[1..], [("shelves", "Shelves", "Every shelf looked at.")]);

    let runs = async || {
        let task = owner.start_module_job("echo", "fails").await.unwrap();
        until("the end", async || {
            Some(owner.get_task(&task.id).await.unwrap()).filter(|t| t.state != TaskState::Running)
        })
        .await;
    };
    let said = async || {
        let asked = SearchLogEntriesQuery { module: Some("echo".into()), ..Default::default() };
        let entries = owner.search_log_entries(&asked).await.unwrap().entries;
        entries.into_iter().map(|e| (e.level, e.msg)).collect::<Vec<_>>()
    };
    let has = |said: &[(String, String)], level: &str, text: &str| said.iter().any(|(l, m)| l == level && m == text);
    runs().await;
    let nearly = "the shelf is nearly empty";
    let first = until("the warning", async || Some(said().await).filter(|s| has(s, "warn", nearly))).await;
    assert!(!first.iter().any(|(_, m)| m.contains("looked at") || m == "chatter"), "{first:?}");

    // The option turns on its own lines, and no others. The Logs page has a switch for it.
    let token = format!("Bearer {}", server.token("owner").await.expose());
    let post = async |path: &str, body: Value| server.json(path, &[("authorization", &token)], &body.to_string()).await;
    let web = json!({"platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100,
        "locale": "en-GB"});
    let (status, _, page) = post("/api/v2/screens/admin%2Flogs", web).await;
    assert!(
        status == StatusCode::OK && page.contains("Echo: Shelves") && page.contains("topic-echo-shelves"),
        "{page}"
    );
    let save = async |params: Value| {
        let asked = json!({"screen": "admin/logs", "item": null, "params": params});
        let (status, _, said) = post("/api/v2/commands/admin.logs.saveSettings", asked).await;
        assert_eq!(status, StatusCode::OK, "{said}");
    };
    save(json!({"module-echo": "error", "topic-echo-shelves": true})).await;
    let now = echo().await;
    assert_eq!((now.level.as_deref(), now.topics), (Some("error"), vec!["shelves".to_owned()]));
    save(json!({"module-echo": "usual"})).await;
    let now = echo().await;
    assert_eq!((now.level, now.topics), (None, vec!["shelves".to_owned()]), "what the form left out stays");
    runs().await;
    let line = "looked at a shelf shelf=3";
    let second = until("the detail", async || Some(said().await).filter(|s| has(s, "debug", line))).await;
    assert!(!second.iter().any(|(_, m)| m == "chatter"), "{second:?}");
    modules.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_that_is_due_runs_by_itself_once() {
    let (_dir, modules) = module(json!([job("wakes", json!({"atStart": true}))])).await;
    let folder = tempfile::tempdir().unwrap();
    let core = wms_core::Core::new(wms_db::Db::open(folder.path()).unwrap()).await.unwrap();
    let here = wms_core::Origin {
        address: std::net::Ipv4Addr::LOCALHOST.into(),
        here: true,
        home: true,
        secure: false,
        proxied: false,
    };
    let password = "correct horse battery".to_owned();
    let owner = core.create_first_account("owner", password, "test".into(), None, here).await.unwrap();
    let owner = core.viewer(&owner.token).await.unwrap().unwrap();
    let runner = tokio::spawn(wms_http::module_jobs::run(core.clone(), modules.clone()));
    let runs = async || {
        let tasks = core.tasks(&owner).await.unwrap();
        tasks.into_iter().filter(|t| t.kind == "module.echo.wakes").collect::<Vec<_>>()
    };
    let done = until("the run", async || runs().await.pop().filter(|t| t.state != wms_core::TaskState::Running)).await;
    assert_eq!((done.state, done.detail.as_deref()), (wms_core::TaskState::Done, Some("Done.")));

    // The clock counts whole seconds. Turned off and on again, it runs again, and only once.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(runs().await.len(), 1);
    modules.set("echo", false, vec!["jobs".into()], &Actor::default()).await.unwrap();
    modules.set("echo", true, vec!["jobs".into()], &Actor::default()).await.unwrap();
    until("two runs", async || (runs().await.len() == 2).then_some(())).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(runs().await.len(), 2);
    runner.abort();
    modules.stop().await;
}
