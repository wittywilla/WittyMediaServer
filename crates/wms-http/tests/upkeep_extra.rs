// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Request ids, how much of the log is kept, the settings file and what decided the data folder.

#![allow(clippy::unwrap_used)]

mod support;

use std::path::Path;

use http::StatusCode;
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};
use wms_config::{DataFrom, Environment};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// An account that isn't an administrator's.
async fn other(server: &Server, owner: &Client<Wire>, name: &str, role: Role) -> Client<Wire> {
    owner.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    let password = Some(PASSWORD.into_secret());
    owner.create_account(&NewAccount { name: name.into(), password, role, picture: None }).await.unwrap();
    server.sign_in(name).await
}

fn place(root: &Path, from: DataFrom) -> wms_http::DataPlace {
    std::fs::create_dir_all(root.join("data")).unwrap();
    wms_http::DataPlace {
        data: root.join("data"),
        from,
        apart: Vec::new(),
        desktop: false,
        install_dir: root.join("program"),
        kind: wms_instance::datahome::InstallKind::Archive,
        environment: Environment::empty(root.join("program")),
        settings_file: root.join("config.toml"),
    }
}

/// One request that brings an id, and the id its answer has.
async fn answered(server: &Server, path: &str, id: Option<&str>) -> (StatusCode, String) {
    let mut request = http::Request::get(path);
    if let Some(id) = id {
        request = request.header("x-request-id", id);
    }
    let answer = server.wire().open(request.body(bytes::Bytes::new()).unwrap()).await.unwrap();
    (answer.status(), answer.headers()["x-request-id"].to_str().unwrap().to_owned())
}

#[tokio::test]
async fn every_answer_has_an_id() {
    let server = Server::start().await;
    // An answer, a refusal, and a page that isn't the API's.
    for path in ["/api/v2/legal/notices", "/api/v2/logs", "/api/v2/nothing", "/"] {
        let (_, one) = answered(&server, path, None).await;
        let (_, two) = answered(&server, path, None).await;
        assert!(one.len() == 16 && one != two, "{path}: {one} {two}");
        assert_eq!(answered(&server, path, Some("mine-1")).await.1, "mine-1");
        assert_ne!(answered(&server, path, Some("not a plain one")).await.1, "not a plain one");
        assert_ne!(answered(&server, path, Some(&"x".repeat(65))).await.1.len(), 65);
    }
    assert_eq!(answered(&server, "/api/v2/logs", None).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_log_is_searched_by_request() {
    let server = Server::start_diag().await;
    let owner = server.owner().await;
    let bea = other(&server, &owner, "Bea", Role::Adult).await;
    let _alone = support::LOG_LEVELS.read().await;
    // Its own line keeps the request that failed; the report itself was another request.
    let event = |request: Option<&str>| ClientEvent {
        level: None,
        kind: Some("request".into()),
        message: "it failed".into(),
        stack: None,
        page: None,
        session: None,
        request: request.map(Into::into),
        module: None,
        count: None,
        time: None,
    };
    let report = ClientReport { app: None, version: None, device: None, events: vec![event(Some("failed-7f3"))] };
    bea.report_client_errors(&report).await.unwrap();
    let asked = |id: &str| SearchLogEntriesQuery { request: Some(id.into()), ..Default::default() };
    let found = owner.search_log_entries(&asked("failed-7f3")).await.unwrap().entries;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].request.as_deref(), Some("failed-7f3"));
    assert!(owner.search_log_entries(&asked("failed-7f4")).await.unwrap().entries.is_empty());
    assert_eq!(code(owner.search_log_entries(&asked("../x")).await), "invalid");
    assert_eq!(code(bea.search_log_entries(&asked("failed-7f3")).await), "forbidden");
}

#[tokio::test]
async fn an_administrator_chooses_how_much_log_is_kept() {
    let server = Server::start_diag().await;
    let owner = server.owner().await;
    let bea = other(&server, &owner, "Bea", Role::Adult).await;
    let _alone = support::LOG_LEVELS.write().await;
    let log = support::logging();
    let (old, mine) = (log.dir.join("server-2001-01-01.log"), log.dir.join("server-notes.log"));
    std::fs::write(&mine, "mine").unwrap();
    std::fs::write(&old, "x\n").unwrap();

    let wanted = LogSettingsChange { max_size: Some(50 << 20), keep_days: Some(3), ..Default::default() };
    assert_eq!(code(bea.change_log_settings(&wanted).await), "forbidden");
    log.logger.flush();
    assert!(old.is_file(), "a refused change deletes nothing");

    let kept = owner.change_log_settings(&wanted).await.unwrap();
    assert_eq!((kept.max_size, kept.keep_days), (Some(50 << 20), Some(3)));
    log.logger.flush();
    assert!(!old.exists());
    assert_eq!(std::fs::read_to_string(&mine).unwrap(), "mine", "only the log's own files go");

    for bad in [
        LogSettingsChange { max_size: Some(1), ..Default::default() },
        LogSettingsChange { keep_days: Some(0), ..Default::default() },
    ] {
        assert!(owner.change_log_settings(&bad).await.is_err());
    }
    let now = owner.get_log_settings().await.unwrap();
    assert_eq!((now.max_size, now.keep_days), (Some(50 << 20), Some(3)));
    std::fs::remove_file(&mine).unwrap();
}

#[tokio::test]
async fn the_settings_file_is_for_administrators() {
    let root = tempfile::tempdir().unwrap();
    let at = place(root.path(), DataFrom::Default);
    let file = at.settings_file.clone();
    let server = Server::start_built(|app| app.data_place(at)).await;
    let owner = server.owner().await;
    let none = owner.get_settings_file().await.unwrap();
    assert_eq!((none.path.as_str(), none.exists, none.mistakes.len()), (file.to_str().unwrap(), false, 0));
    std::fs::write(&file, "lissten = \"x\"\nremote-access = \"maybe\"\n").unwrap();
    let found = owner.get_settings_file().await.unwrap();
    assert!(found.exists);
    let got: Vec<_> = found.mistakes.iter().map(|m| (m.kind, m.line, m.key.as_deref())).collect();
    assert_eq!(
        got,
        [
            (SettingsFileMistakeKind::Name, Some(1), Some("lissten")),
            (SettingsFileMistakeKind::Value, Some(2), Some("remote-access"))
        ]
    );
    for (name, role) in [("Bea", Role::Adult), ("Cas", Role::Kids), ("Dee", Role::Guest)] {
        let someone = other(&server, &owner, name, role).await;
        assert_eq!(code(someone.get_settings_file().await), "forbidden");
        assert_eq!(code(someone.get_data_location().await), "forbidden");
    }
    let (status, _, body) = server.raw("GET", "/api/v2/settings-file", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(!body.contains("config.toml"));
}

#[tokio::test]
async fn the_data_folder_says_what_decided_it() {
    for (from, word) in [
        (DataFrom::Default, DataChosenBy::Default),
        (DataFrom::Config, DataChosenBy::File),
        (DataFrom::Env, DataChosenBy::Environment),
        (DataFrom::Flag, DataChosenBy::Command),
        (DataFrom::Pointer, DataChosenBy::Moved),
    ] {
        let root = tempfile::tempdir().unwrap();
        let at = place(root.path(), from);
        let server = Server::start_built(|app| app.data_place(at)).await;
        let owner = server.owner().await;
        assert_eq!(owner.get_data_location().await.unwrap().chosen_by, Some(word));
    }
}
