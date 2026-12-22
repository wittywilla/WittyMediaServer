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
use std::{io::Write, path::Path};
use witty::{
    Cx, Module, Problem,
    web::{Json, Router, get, post},
};
use witty_api::module::Person;
use wms_modules::{Actor, Error, Modules};

/// Not a test: the module. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    if std::env::var(witty_api::wire::env::PROCESS).is_err() {
        return;
    }
    async fn hello(cx: Cx) -> Result<Json<Value>, Problem> {
        Ok(Json(json!(cx.host().hello().await?)))
    }
    let m = Module::new().routes(Router::new().route("/hello", get(hello)).route("/admin", post(|| async {})));
    let _ = m.run().await;
}

/// A package of the module, signed with a new key.
fn package(dir: &Path) -> std::path::PathBuf {
    let op = |id: &str, auth: &str| {
        format!(r#"{{"operationId":"{id}","x-witty-auth":"{auth}","responses":{{"200":{{}}}}}}"#)
    };
    let routes = format!(
        r#"{{"openapi":"3.1.0","info":{{"title":"T","version":"1"}},"paths":{{"/hello":{{"get":{}}},"/admin":{{"post":{}}}}}}}"#,
        op("hello", "user"),
        op("admin", "admin")
    );
    let ask = |c: &str| json!({"capability": c, "why": "The test needs it.", "optional": c == "notify"});
    let asks = ["library.read", "notify"].map(ask);
    let manifest = json!({"id":"echo","name":"Echo","version":"1.0.0","publisher":"someone","license":"MIT","status":"stable",
        "summary":"Says hello.","api":"7","server":">=0.10.0-alpha","routes":"api.json",
        "processes":{"main":{"limits":{"memory":"100MB","cpu":1}}},
        "permissions": asks});
    let program = format!("bin/{}/main{}", wms_modules::platform(), if cfg!(windows) { ".exe" } else { "" });
    let files = std::collections::BTreeMap::from([
        ("api.json".to_owned(), routes.into_bytes()),
        (program, b"started from the test's own program".to_vec()),
        ("witty.json".to_owned(), manifest.to_string().into_bytes()),
    ]);
    let digests: String = files
        .iter()
        .map(|(n, b)| format!("{}  {n}\n", Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect::<String>()))
        .collect();
    let file = dir.join("echo.wmod");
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
    let data = dir.path().join("data");
    let db = wms_db::Db::open(&data).unwrap();
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let command = [&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec();
    let m = Modules::open_running(db, &data, "0.10.0-alpha", Some(command)).await.unwrap();
    let admin = Person { id: 1, name: "Ada".into(), admin: true, ..Default::default() };
    let sam = Person { id: 2, name: "Sam".into(), ..Default::default() };

    let installed = m.install(&package(dir.path()), &Actor::default()).await.unwrap();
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
    assert_eq!(call(&m, Some(&admin), "POST", "/admin").await.0, 200);
    assert_eq!(call(&m, Some(&admin), "GET", "/not/there").await.0, 404);

    assert!(!m.set("echo", false, vec!["library.read".into()], &Actor::default()).await.unwrap().enabled);
    assert_eq!(call(&m, Some(&admin), "GET", "/hello").await.0, 404, "turned off");
    assert_eq!(m.list().await.unwrap().len(), 1);
    m.stop().await;
}
