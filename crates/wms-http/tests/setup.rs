// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! First-run setup and modules' setup steps, end to end.

#![allow(clippy::unwrap_used)]

mod support;

use std::{io::Write, path::Path};

use bytes::Bytes;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};
use wms_modules::Modules;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

async fn kept(server: &Server, key: &'static str) -> Option<String> {
    let read = server.db.read(move |c| {
        let mut query = c.prepare("SELECT value FROM settings WHERE key = ?1")?;
        let mut rows = query.query_map([key], |r| r.get::<_, String>(0))?;
        Ok::<_, wms_db::Error>(rows.next().transpose()?)
    });
    read.await.unwrap()
}

/// Saves a step without a session, with the setup code in its header when one is given.
async fn save(server: &Server, headers: &[(&str, &str)], setup_code: Option<&str>) -> (u16, Value) {
    let mut all = vec![("content-type", "application/json")];
    all.extend_from_slice(headers);
    if let Some(code) = setup_code {
        all.push(("x-setup-code", code));
    }
    let body = Bytes::from_static(br#"{"step":"account","done":["welcome"]}"#);
    let (status, _, text) = server.bytes("PUT", "/api/v2/setup", None, &all, body).await;
    let answer: Value = serde_json::from_slice(&text).unwrap();
    (status.as_u16(), answer)
}

/// An owner, an adult and a child, each signed in.
async fn household(server: &Server) -> [Client<Wire>; 3] {
    let owner = server.owner().await;
    for (name, role) in [("adult", Role::Adult), ("kid", Role::Kids)] {
        let account = NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None };
        owner.create_account(&account).await.unwrap();
    }
    let adult = server.sign_in("adult").await;
    let kid = server.sign_in("kid").await;
    [owner, adult, kid]
}

fn progress(step: SetupStep, done: &[SetupStep]) -> FirstRunSave {
    FirstRunSave { step, done: done.to_vec() }
}

#[tokio::test]
async fn first_run_before_the_first_account_takes_the_setup_code_from_elsewhere() {
    let server = Server::start().await;
    let state = server.away().get_first_run().await.unwrap();
    assert!(!state.complete);
    assert_eq!(state.step, SetupStep::Welcome);
    assert!(state.done.is_empty());
    use SetupStep::{Account, Look, Media, Modules, Ready, Welcome};
    assert_eq!(state.steps, [Welcome, Account, Modules, Media, Look, Ready]);
    assert_eq!(state.url.unwrap(), format!("https://{}/setup", server.address));

    let away = support::AWAY;
    let (status, answer) = save(&server, &away, None).await;
    assert_eq!((status, answer["code"].as_str()), (403, Some("setup_code")));
    assert_eq!(save(&server, &away, Some("AAAAA-AAAAA")).await.0, 403);
    assert_eq!(save(&server, &[("host", "media-box.lan")], None).await.0, 403, "the home network, unless allowed");
    let (status, answer) = save(&server, &away, Some(server.core.setup_code())).await;
    assert_eq!((status, answer["step"].as_str()), (200, Some("account")), "{answer}");
    assert_eq!(save(&server, &[], None).await.0, 200, "at the server itself");
    let state = server.client().get_first_run().await.unwrap();
    assert_eq!((state.step, state.done), (Account, vec![Welcome]));

    for _ in 0..5 {
        save(&server, &away, Some("AAAAA-AAAAA")).await;
    }
    assert_eq!(save(&server, &away, Some("AAAAA-AAAAA")).await.0, 429, "guessing is slowed down");

    let home = Server::start_with(true).await;
    assert_eq!(save(&home, &[("host", "media-box.lan")], None).await.0, 200);
    assert_eq!(save(&home, &away, None).await.0, 403, "never from outside");
}

#[tokio::test]
async fn first_run_is_saved_and_finished_by_administrators_only() {
    let server = Server::start().await;
    let [owner, adult, kid] = household(&server).await;
    use SetupStep::{Account, Media, Modules, Ready, Welcome};
    server.set_setting("setupDone", "0").await;
    server.set_setting("setupVersion", "").await;

    let next = progress(Media, &[Modules, Welcome, Account, Welcome]);
    assert_eq!(code(server.client().save_first_run(&next).await), "signed_out");
    assert_eq!(save(&server, &[], Some(server.core.setup_code())).await.0, 401, "the code is no good any more");
    assert_eq!(code(adult.save_first_run(&next).await), "admin_only");
    assert_eq!(code(kid.save_first_run(&next).await), "admin_only");
    let state = owner.save_first_run(&next).await.unwrap();
    assert_eq!((state.step, state.done), (Media, vec![Welcome, Account, Modules]), "in order, once each");
    let bad = Some(("application/json", r#"{"step":"nothing","done":[]}"#));
    let token = server.token("owner").await;
    assert_eq!(server.raw("PUT", "/api/v2/setup", Some(token.expose()), bad).await.0, 400);

    assert_eq!(code(server.client().finish_first_run().await), "signed_out");
    assert_eq!(code(adult.finish_first_run().await), "forbidden");
    assert_eq!(code(kid.finish_first_run().await), "forbidden");
    let state = owner.finish_first_run().await.unwrap();
    assert_eq!((state.complete, state.step, state.done.len()), (true, Ready, 6));
    assert!(server.client().get_first_run().await.unwrap().complete);
    assert_eq!(kept(&server, "setupDone").await.as_deref(), Some("1"));
    assert_eq!(kept(&server, "setupVersion").await.as_deref(), Some(VERSION));
    assert_eq!(kept(&server, "lastRunVersion").await.as_deref(), Some(VERSION));
    assert_eq!(code(owner.save_first_run(&next).await), "conflict");

    server.set_setting("setupVersion", "0.1.0").await;
    assert!(owner.finish_first_run().await.unwrap().complete);
    assert_eq!(kept(&server, "setupVersion").await.as_deref(), Some("0.1.0"), "finishing again changes nothing");
}

#[tokio::test]
async fn nobody_but_an_administrator_gets_in_before_first_run_is_finished() {
    let server = Server::start().await;
    let owner = server.founder().await;
    assert!(!owner.get_first_run().await.unwrap().complete, "making the account doesn't finish it");
    let adult =
        NewAccount { name: "adult".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&adult).await.unwrap();
    let credentials = |name: &str, password: &str| Credentials {
        name: name.into(),
        password: Some(password.into_secret()),
        code: None,
        device: "television".into(),
    };
    let pairing = NewPairing { device: "television".into(), platform: "tv".into() };
    assert_eq!(code(server.client().start_pairing(&pairing).await), "setup_unfinished");
    assert_eq!(code(server.client().create_session(&credentials("adult", PASSWORD)).await), "setup_unfinished");
    let wrong = server.client().create_session(&credentials("adult", "not the password")).await;
    assert_eq!(code(wrong), "wrong_password", "it says nothing more to someone guessing");
    server.client().create_session(&credentials("owner", PASSWORD)).await.unwrap();

    owner.finish_first_run().await.unwrap();
    server.client().start_pairing(&pairing).await.unwrap();
    server.client().create_session(&credentials("adult", PASSWORD)).await.unwrap();
}

#[tokio::test]
async fn accounts_with_no_record_of_first_run_count_as_set_up() {
    let server = Server::start().await;
    let owner = server.founder().await;
    assert_eq!(kept(&server, "setupDone").await.as_deref(), Some("0"));
    server
        .db
        .write(|c| c.execute("DELETE FROM settings WHERE key = 'setupDone'", []).map_err(wms_db::Error::from))
        .await
        .unwrap();
    assert!(server.client().get_first_run().await.unwrap().complete);
    assert_eq!(code(owner.save_first_run(&progress(SetupStep::Look, &[])).await), "conflict");
}

#[tokio::test]
async fn the_first_account_records_the_notice() {
    for acknowledged in [None, Some(false), Some(true)] {
        let server = Server::start().await;
        let first = FirstAccount {
            name: "Ada".into(),
            password: PASSWORD.into_secret(),
            device: "test".into(),
            setup_code: None,
            acknowledged_legal: acknowledged,
        };
        server.client().create_first_account(&first).await.unwrap();
        assert_eq!(kept(&server, "noticeAcknowledged").await.is_some(), acknowledged == Some(true));
    }
}

/// Installs a signed package of a module that has a setup step, turned on.
/// Not a test: the module. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    if std::env::var(witty_api::wire::env::PROCESS).is_ok() {
        let _ = witty::Module::new().run().await;
    }
}

async fn install(server: &Server, id: &str, name: &str) {
    let dir = tempfile::tempdir().unwrap();
    let manifest = json!({"id":id,"name":name,"version":"1.0.0","publisher":"someone","license":"MIT","status":"stable",
        "summary":"For tests.","api":"7","server":">=0.10.0-alpha","processes":{"main":{"limits":{"memory":"100MB","cpu":1}}},
        "extends":{"setup":[{"id":"intro","label":"Set it up","run":{"page":"home"},"version":2,
            "later":"In Settings."}]}});
    let program = format!("bin/{}/main{}", wms_modules::platform(), if cfg!(windows) { ".exe" } else { "" });
    let files = std::collections::BTreeMap::from([
        (program, b"never run".to_vec()),
        ("witty.json".to_owned(), manifest.to_string().into_bytes()),
    ]);
    let digests: String = files
        .iter()
        .map(|(n, b)| format!("{}  {n}\n", Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect::<String>()))
        .collect();
    let file = dir.path().join("module.wmod");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
    let o = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
    for (name, bytes) in files.iter().chain([(&"META-INF/DIGESTS".to_owned(), &digests.into_bytes())]) {
        z.start_file(name.as_str(), o).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap();
    let (private, _) = witty_engine::pack::keygen();
    let key = dir.path().join("key");
    std::fs::write(&key, private).unwrap();
    witty_engine::pack::sign(&file, Path::new(&key)).unwrap();
    let by = wms_modules::Actor::default();
    server.modules.install_trusted(&file, &by).await.unwrap();
    server.modules.set(id, true, vec![], &by).await.unwrap();
}

#[tokio::test]
async fn a_modules_setup_step_is_put_off_or_done() {
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let server = Server::start_running([&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec()).await;
    let [owner, adult, kid] = household(&server).await;
    assert!(owner.list_module_steps().await.unwrap().steps.is_empty());
    install(&server, "echo", "Echo").await;

    let step = owner.list_module_steps().await.unwrap().steps.remove(0);
    assert_eq!((step.module.as_str(), step.module_name.as_str(), step.step.as_str()), ("echo", "Echo", "intro"));
    assert_eq!((step.label.as_str(), step.later.as_deref(), step.version), ("Set it up", Some("In Settings."), 2));
    assert_eq!(step.state, ModuleStepState::Waiting);

    let later = ModuleStepChange { state: ModuleStepOutcome::Later };
    let done = ModuleStepChange { state: ModuleStepOutcome::Done };
    for (client, refused) in [(server.client(), "signed_out"), (adult, "forbidden"), (kid, "forbidden")] {
        assert_eq!(code(client.list_module_steps().await), refused);
        assert_eq!(code(client.set_module_step("echo", "intro", &done).await), refused);
    }
    assert_eq!(code(owner.set_module_step("echo", "other", &done).await), "not_found");
    assert_eq!(code(owner.set_module_step("nothing", "intro", &done).await), "not_found");

    owner.set_module_step("echo", "intro", &later).await.unwrap();
    assert_eq!(owner.list_module_steps().await.unwrap().steps[0].state, ModuleStepState::Later);
    owner.set_module_step("echo", "intro", &done).await.unwrap();
    assert_eq!(owner.list_module_steps().await.unwrap().steps[0].state, ModuleStepState::Done);
    server.set_setting("moduleStep/echo/intro", "done:1").await;
    let state = owner.list_module_steps().await.unwrap().steps[0].state;
    assert_eq!(state, ModuleStepState::Waiting, "the step changed since");
}
