// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module hears of its own life: installed, upgraded, turned on and off, and removed. The module is this test
//! program, started again.

#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use std::{io::Write, path::Path};

#[allow(dead_code, reason = "each test program uses what it needs")]
#[path = "support/run.rs"]
mod run;
#[path = "support/package.rs"]
mod support;

use run::open;
use support::{manifest, package};
use witty::{Module, Problem};
use witty_api::host::{PutStoreParams, StorePut};
use wms_modules::{Actor, Error, Modules};

/// Adds a line to what the module heard, in its data folder.
fn heard(line: &str) -> Result<(), Problem> {
    let file = witty::data().unwrap().join("heard.txt");
    let mut f = std::fs::OpenOptions::new().append(true).create(true).open(file).unwrap();
    writeln!(f, "{line}").unwrap();
    Ok(())
}

/// Fails when the package has this file.
fn unless(file: &str) -> Result<(), Problem> {
    if Path::new(file).exists() { Err(Problem::new(500, "TEST", "It can't", "the disk is full")) } else { Ok(()) }
}

/// Not a test: the module.
#[tokio::test]
async fn child() {
    if std::env::var(witty_api::wire::env::PROCESS).is_err() {
        return;
    }
    let m = Module::new()
        .install(|cx, i| async move {
            unless("cant.json")?;
            // The Host API answers already.
            let put = StorePut { value: json!(i.version) };
            cx.host().put_store("installed", &PutStoreParams::default(), &put).await?;
            heard(&format!("installed {}", i.version))
        })
        .upgrade(|_, u| async move {
            unless("cant.json")?;
            heard(&format!("upgraded {} to {}", u.from, u.to))
        })
        .enable(|_| async { heard("on") })
        .disable(|_| async { heard("off") })
        .quiesce(|_| async { heard("quiet") })
        .uninstall(|_, u| async move { heard(&format!("removed, data {}", u.remove_data)) });
    let _ = m.run().await;
}

/// What it heard since the last time this was asked.
fn news(dir: &Path) -> Vec<String> {
    let file = dir.join("data/module-data/notes/heard.txt");
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let _ = std::fs::remove_file(&file);
    text.lines().map(Into::into).collect()
}

/// Installs a version from a file.
async fn send(
    m: &Modules,
    dir: &Path,
    version: &str,
    files: &[(&str, Value)],
) -> Result<wms_modules::Installed, Error> {
    let man = manifest("notes", &[("data", false), ("store", false)], json!({ "version": version }));
    m.install_trusted(&package(dir, &man, files), &Actor::default()).await
}

async fn install(m: &Modules, dir: &Path, version: &str, files: &[(&str, Value)]) {
    send(m, dir, version, files).await.unwrap();
}

async fn turn(m: &Modules, on: bool) -> Result<wms_modules::Installed, Error> {
    m.set("notes", on, vec!["data".into(), "store".into()], &Actor::default()).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_hears_of_each_step_of_its_life_once() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    let nothing: Vec<String> = vec![];
    let (_, m) = open(at).await;
    install(&m, at, "1.0.0", &[]).await;
    assert_eq!(news(at), nothing, "nothing of it runs before someone agreed");
    turn(&m, true).await.unwrap();
    assert_eq!(news(at), ["installed 1.0.0", "on"]);
    turn(&m, true).await.unwrap();
    assert_eq!(news(at), nothing, "it was on");
    m.stop().await;
    drop(m);

    let (_, m) = open(at).await;
    assert_eq!(news(at), nothing, "the server stopping isn't the module turned off");
    turn(&m, false).await.unwrap();
    turn(&m, false).await.unwrap();
    assert_eq!(news(at), ["off"]);
    turn(&m, true).await.unwrap();
    assert_eq!(news(at), ["on"]);

    install(&m, at, "1.1.0", &[]).await;
    assert_eq!(news(at), ["quiet", "upgraded 1.0.0 to 1.1.0"], "it stays on, as it asks for nothing more");
    m.go_back("notes", &Actor::default()).await.unwrap();
    assert_eq!(news(at), ["quiet"], "the version before doesn't know the one after it");
    install(&m, at, "1.1.0", &[]).await;
    assert_eq!(news(at), ["quiet", "upgraded 1.0.0 to 1.1.0"]);

    m.remove("notes", true, &Actor::default()).await.unwrap();
    assert_eq!(news(at), ["removed, data false"]);
    install(&m, at, "1.1.0", &[]).await;
    turn(&m, true).await.unwrap();
    assert_eq!(news(at), ["installed 1.1.0", "on"], "it's new again");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_that_cant_set_itself_up_stays_off() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    let (_, m) = open(at).await;
    let cant = [("cant.json", json!({}))];
    install(&m, at, "1.0.0", &cant).await;
    let why = turn(&m, true).await.unwrap_err().to_string();
    assert!(why.contains("couldn't set itself up: the disk is full"), "{why}");
    assert!(!m.get("notes").await.unwrap().enabled);
    assert!(m.host_client("notes", None).is_err(), "nothing of it runs");
    assert_eq!(news(at).len(), 0, "it wasn't told that it's on");

    install(&m, at, "1.0.1", &[]).await;
    turn(&m, true).await.unwrap();
    assert_eq!(news(at), ["installed 1.0.1", "on"], "the first try didn't count");
    let why = send(&m, at, "1.0.2", &cant).await.unwrap_err().to_string();
    assert!(why.contains("1.0.1 runs again") && why.contains("the disk is full"), "{why}");
    let now = m.get("notes").await.unwrap();
    assert_eq!((now.version.as_str(), now.enabled), ("1.0.1", true));
    assert!(m.host_client("notes", None).is_ok(), "the version before runs again");
    assert_eq!(news(at), ["quiet"]);
    install(&m, at, "1.0.3", &[]).await;
    assert_eq!(news(at), ["quiet", "upgraded 1.0.1 to 1.0.3"]);
    m.stop().await;
}
