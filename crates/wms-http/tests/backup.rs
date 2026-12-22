// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Backups, restores and resets through the same typed client the apps use, on a real server.

#![allow(clippy::unwrap_used)]

mod support;

use std::time::Duration;

use bytes::Bytes;
use http::StatusCode;
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

async fn confirm(client: &Client<Wire>) {
    client.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
}

fn parts(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| (*s).to_owned()).collect()
}

/// Waits until no job runs, and gives the page's state.
async fn idle(owner: &Client<Wire>) -> BackupView {
    for _ in 0..600 {
        let view = owner.get_backup().await.unwrap();
        if !view.job.running {
            return view;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the job didn't end");
}

async fn make(owner: &Client<Wire>, password: Option<&str>) -> BackupFile {
    let body = BackupCreate {
        parts: parts(&["library", "settings", "users"]),
        password: password.map(IntoSecret::into_secret),
    };
    let before: Vec<String> = owner.get_backup().await.unwrap().files.into_iter().map(|f| f.name).collect();
    let task = owner.create_backup(&body).await.unwrap();
    assert_eq!(task.state, TaskState::Running);
    // The job may not have started when the first look comes, and then the last job's finished view is what's
    // seen: wait for the new file, and pick it by name rather than by where the list puts it.
    for _ in 0..600 {
        let view = idle(owner).await;
        if let Some(file) = view.files.iter().find(|f| !before.contains(&f.name)) {
            assert_eq!(view.job.error, None, "{:?}", view.job);
            assert_eq!(view.job.kind, Some(BackupJobKind::Create));
            assert!(view.job.result.as_deref().unwrap_or_default().starts_with("Backed up"));
            return file.clone();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no new backup was listed");
}

#[tokio::test]
async fn a_server_without_backups_says_so() {
    let server = Server::start().await;
    server.owner().await;
    // The same accounts, answered by a router that wasn't given backups.
    let listener = wms_http::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let address = listener.local_addr().unwrap();
    let network = wms_http::Network::new(address, wms_config::SetBy::File, server.data.join("config.toml"));
    let app = wms_http::App::new(server.core.clone(), "bare".into(), network);
    tokio::spawn(wms_http::serve(listener, app.router(), None, std::future::pending()));
    let token = server.token("owner").await;
    let http = hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
        .build_http::<http_body_util::Full<Bytes>>();
    let url = format!("http://{address}{}/backup/estimate", witty_client_api::BASE_PATH);
    let request = http::Request::get(url)
        .header(http::header::AUTHORIZATION, format!("Bearer {}", token.expose()))
        .body(http_body_util::Full::new(Bytes::new()))
        .unwrap();
    let answer = http.request(request).await.unwrap();
    assert_eq!(answer.status(), StatusCode::SERVICE_UNAVAILABLE);
    let text = http_body_util::BodyExt::collect(answer.into_body()).await.unwrap().to_bytes();
    let problem: serde_json::Value = serde_json::from_slice(&text).unwrap();
    assert_eq!(problem["code"], "unavailable");
    assert!(problem["detail"].as_str().unwrap().contains("Backups"));
}

#[tokio::test]
async fn who_may_call_what() {
    let server = Server::start().await;
    let owner = server.owner().await;
    owner
        .create_account(&NewAccount {
            name: "ada".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let adult = server.sign_in("ada").await;
    assert_eq!(code(adult.get_backup().await), "admin_only");
    assert_eq!(code(adult.cancel_backup().await), "admin_only");
    assert_eq!(
        code(adult.create_backup(&BackupCreate { parts: parts(&["library"]), password: None }).await),
        "forbidden"
    );
    assert_eq!(code(adult.estimate_backup().await), "forbidden");
    assert_eq!(code(adult.cancel_restore().await), "admin_only");
    assert_eq!(code(adult.undo_restore(&BackupUndo { copy: "x".into() }).await), "forbidden");
    // An account exists, so nobody gets in without a sign-in.
    assert_eq!(code(server.client().get_backup().await), "signed_out");
    assert_eq!(code(server.client().cancel_restore().await), "signed_out");
    // Making one and looking at it need the owner.
    owner.get_backup().await.unwrap();
    owner.cancel_backup().await.unwrap();
}

#[tokio::test]
async fn a_backup_is_made_in_the_background_and_listed() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let first = owner.get_backup().await.unwrap();
    assert!(!first.first_run);
    assert_eq!(first.files.len(), 0);
    assert_eq!(first.schedule.frequency, BackupFrequency::Off);
    assert_eq!((first.schedule.hour, first.schedule.keep), (3, 7));
    assert!(first.parts.iter().any(|p| p.id == "library" && p.default));
    assert_eq!(first.two_factor, Some(false));

    // Its progress also goes out on the live stream, as a task.
    let token = server.token("owner").await;
    let mut events = server.listen(&token, None).await;
    let file = make(&owner, None).await;
    assert!(file.name.starts_with("wms-backup-") && file.name.ends_with(".zip"));
    assert!(!file.protected && !file.auto && file.size > 0);
    let mut told = false;
    while let Some(kind) = events.kind().await {
        if kind == EventKind::Tasks {
            told = true;
            break;
        }
    }
    assert!(told);

    let protected = make(&owner, Some("a long enough password")).await;
    assert!(protected.protected);

    let sizes = owner.estimate_backup().await.unwrap();
    assert!(sizes.parts.iter().any(|p| p.id == "library"));

    // Nothing to give back, a bad part, and no parts.
    assert_eq!(
        code(owner.create_backup(&BackupCreate { parts: parts(&["nonsense"]), password: None }).await),
        "invalid"
    );
    assert_eq!(code(owner.create_backup(&BackupCreate { parts: vec![], password: None }).await), "invalid");
    assert_eq!(
        code(
            owner
                .create_backup(&BackupCreate { parts: parts(&["library"]), password: Some("short".into_secret()) })
                .await
        ),
        "invalid"
    );
}

#[tokio::test]
async fn a_backup_leaves_by_a_short_link_and_is_deleted() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let file = make(&owner, None).await;

    // Asking for the way out, or for the removal, takes the password again.
    assert_eq!(code(owner.link_backup(&file.name).await), "confirm_needed");
    assert_eq!(code(owner.delete_backup(&file.name).await), "confirm_needed");
    assert_eq!(code(owner.link_backup("nonsense.zip").await), "not_found");
    confirm(&owner).await;
    let made = owner.link_backup(&file.name).await.unwrap();
    assert_eq!(made.expires_in_seconds, 600);
    assert!(made.url.ends_with(&format!("/backup/download?st={}", made.token)));

    // The link is the permission: no sign-in.
    let (status, headers, body) = server.bytes("GET", &made.url, None, &[], Bytes::new()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "application/zip");
    assert_eq!(headers["cache-control"], "no-store");
    assert!(headers["content-disposition"].to_str().unwrap().contains(&file.name));
    assert_eq!(body.len() as i64, file.size);
    assert_eq!(&body[..2], b"PK");
    // Ranges.
    let (status, headers, part) = server.bytes("GET", &made.url, None, &[("range", "bytes=0-9")], Bytes::new()).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.len(), 10);
    assert_eq!(headers["content-range"], format!("bytes 0-9/{}", file.size));
    let (status, _, tail) = server.bytes("GET", &made.url, None, &[("range", "bytes=-4")], Bytes::new()).await;
    assert_eq!((status, tail), (StatusCode::PARTIAL_CONTENT, body.slice(body.len() - 4..)));
    let (status, ..) = server.bytes("GET", &made.url, None, &[("range", "bytes=99999999999-")], Bytes::new()).await;
    assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE);
    // A link nobody made.
    let (status, _, text) =
        server.raw("GET", &format!("{}/backup/download?st=nope", witty_client_api::BASE_PATH), None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{text}");

    owner.delete_backup(&file.name).await.unwrap();
    assert_eq!(owner.get_backup().await.unwrap().files.len(), 0);
    assert_eq!(code(owner.delete_backup(&file.name).await), "not_found");
    // Its link goes with it.
    let (status, ..) = server.bytes("GET", &made.url, None, &[], Bytes::new()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_folder_is_chosen_with_the_password() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let elsewhere = tempfile::tempdir().unwrap();
    // The server keeps a folder's real path (on macOS the temporary folder is behind a link).
    let real = std::fs::canonicalize(elsewhere.path()).unwrap();
    let body = BackupFolder { folder: real.to_string_lossy().into_owned() };
    assert_eq!(code(owner.set_backup_folder(&body).await), "confirm_needed");
    confirm(&owner).await;
    let view = owner.set_backup_folder(&body).await.unwrap();
    assert_eq!(view.chosen_folder.as_deref(), Some(body.folder.as_str()));
    let made = make(&owner, None).await;
    assert!(made.elsewhere);
    assert!(elsewhere.path().join(&made.name).is_file());
    // A folder that isn't there, and the data folder's own again.
    let gone = BackupFolder { folder: elsewhere.path().join("nowhere").to_string_lossy().into_owned() };
    assert_eq!(code(owner.set_backup_folder(&gone).await), "folder_refused");
    let back = owner.set_backup_folder(&BackupFolder { folder: String::new() }).await.unwrap();
    assert_eq!(back.chosen_folder, None);
}

#[tokio::test]
async fn the_schedule_is_kept_and_fewer_takes_the_password() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let change = |keep, password: Option<&str>, clear| BackupScheduleChange {
        frequency: BackupFrequency::Weekly,
        hour: 4,
        weekday: 2,
        keep,
        parts: None,
        password: password.map(IntoSecret::into_secret),
        clear_password: clear,
    };
    let kept = owner.set_backup_schedule(&change(10, Some("a long enough password"), None)).await.unwrap();
    assert_eq!((kept.frequency, kept.hour, kept.weekday, kept.keep), (BackupFrequency::Weekly, 4, 2, 10));
    assert!(kept.protected);
    assert_eq!(owner.get_backup().await.unwrap().schedule, kept);
    // Keeping fewer than before removes backups.
    assert_eq!(code(owner.set_backup_schedule(&change(3, None, None)).await), "confirm_needed");
    confirm(&owner).await;
    let fewer = owner.set_backup_schedule(&change(3, None, Some(true))).await.unwrap();
    assert_eq!(fewer.keep, 3);
    assert!(!fewer.protected);
    let bad = BackupScheduleChange { parts: Some(parts(&["nonsense"])), ..change(5, None, None) };
    assert_eq!(code(owner.set_backup_schedule(&bad).await), "invalid");
}

#[tokio::test]
async fn an_upload_is_checked_and_restored_and_the_server_restarts() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let made = make(&owner, None).await;
    confirm(&owner).await;
    let link = owner.link_backup(&made.name).await.unwrap();
    let (_, _, zip) = server.bytes("GET", &link.url, None, &[], Bytes::new()).await;
    owner.delete_backup(&made.name).await.unwrap();

    let token = server.token("owner").await;
    let path = format!("{}/backup/restore/upload", witty_client_api::BASE_PATH);
    let (status, _, answer) =
        server.bytes("POST", &path, Some(token.expose()), &[("content-type", "application/zip")], zip.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{answer:?}");
    let sent: serde_json::Value = serde_json::from_slice(&answer).unwrap();
    let name = sent["file"].as_str().unwrap().to_owned();
    assert_eq!(sent["size"], zip.len());
    assert!(name.starts_with("wms-backup-upload-"));
    // The file is in the backups folder, and no temporary file is left.
    let kept: Vec<String> = std::fs::read_dir(server.data.join("backups"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(kept, vec![name.clone()]);

    // Nothing is checked yet.
    let start = BackupRestoreStart { confirm: "RESTORE".into(), parts: parts(&["settings"]) };
    confirm(&owner).await;
    assert_eq!(code(owner.start_restore(&start).await), "not_checked");
    assert_eq!(
        code(owner.inspect_backup(&BackupInspect { file: "nope.zip".into(), password: None }).await),
        "not_found"
    );

    owner.inspect_backup(&BackupInspect { file: name.clone(), password: None }).await.unwrap();
    let view = idle(&owner).await;
    assert_eq!(view.job.error, None, "{:?}", view.job);
    let checked = view.inspection.unwrap();
    assert_eq!(checked.name, name);
    assert!(checked.accounts.iter().any(|a| a.name == "owner" && a.admin));

    let wrong = BackupRestoreStart { confirm: "restore".into(), parts: parts(&["settings"]) };
    assert_eq!(code(owner.start_restore(&wrong).await), "invalid");
    owner.start_restore(&start).await.unwrap();
    let view = idle(&owner).await;
    assert_eq!(view.job.error, None, "{:?}", view.job);
    assert_eq!(view.job.kind, Some(BackupJobKind::Restore));
    assert!(view.job.restarting);
    // The server asks to start again, and what waits for it is shown, and can be taken back.
    tokio::time::timeout(Duration::from_secs(5), server.network.restart_asked()).await.unwrap();
    let pending = view.pending.unwrap();
    assert_eq!((pending.mode.as_str(), pending.parts), ("restore", parts(&["settings"])));
    assert!(owner.cancel_restore().await.unwrap().cancelled);
    assert!(!owner.cancel_restore().await.unwrap().cancelled);
    assert!(owner.get_backup().await.unwrap().pending.is_none());
}

#[tokio::test]
async fn uploads_are_stopped_by_room_and_a_refused_one_is_removed() {
    let server = Server::start().await;
    // No account yet: only the server's own computer, or the setup code, may bring a backup in.
    let path = format!("{}/backup/restore/upload", witty_client_api::BASE_PATH);
    let away = [("x-forwarded-for", "192.0.2.1")];
    let (status, _, text) = server.send("POST", &path, &away).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{text}");
    assert!(text.contains("setup_code"));
    let first = server.client().get_backup().await.unwrap();
    assert!(first.first_run);
    assert!(first.files.is_empty() && first.folder.is_none() && first.last_error.is_none());
    assert_eq!(code(server.away().get_backup().await), "setup_code");

    let junk = Bytes::from_static(b"this is not a backup");
    let mut names = Vec::new();
    for _ in 0..3 {
        let (status, _, answer) = server.bytes("POST", &path, None, &[], junk.clone()).await;
        assert_eq!(status, StatusCode::CREATED);
        names.push(serde_json::from_slice::<serde_json::Value>(&answer).unwrap()["file"].as_str().unwrap().to_owned());
    }
    let (status, _, answer) = server.bytes("POST", &path, None, &[], junk).await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer:?}");

    // Checking one refuses it, and an upload that is refused doesn't stay.
    server.client().inspect_backup(&BackupInspect { file: names[0].clone(), password: None }).await.unwrap();
    let mut view = server.client().get_backup().await.unwrap();
    while view.job.running {
        tokio::time::sleep(Duration::from_millis(20)).await;
        view = server.client().get_backup().await.unwrap();
    }
    assert!(view.job.refused, "{:?}", view.job);
    assert!(!server.data.join("backups").join(&names[0]).exists());
    assert!(server.data.join("backups").join(&names[1]).exists());
    // And nothing is left of the first-run restore to take back.
    assert!(!server.client().cancel_restore().await.unwrap().cancelled);
    server.client().cancel_backup().await.unwrap();
}

#[tokio::test]
async fn an_upload_bigger_than_the_room_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let db = wms_db::Db::open(folder.path()).unwrap();
    let core = wms_core::Core::new(db.clone()).await.unwrap();
    // The server keeps more than the drive has.
    let rules = wms_backup::Rules { protect: Vec::new(), free_floor: u64::MAX / 2 };
    let service = wms_backup::Service::open(db, wms_backup::Folders::new(folder.path()), "test", rules).await.unwrap();
    let listener = wms_http::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let address = listener.local_addr().unwrap();
    let network = wms_http::Network::new(address, wms_config::SetBy::File, folder.path().join("config.toml"));
    let app = wms_http::App::new(core, "full".into(), network).backup(service);
    tokio::spawn(wms_http::serve(listener, app.router(), None, std::future::pending()));
    let url = format!("http://{address}{}/backup/restore/upload", witty_client_api::BASE_PATH);
    let http = hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
        .build_http::<http_body_util::Full<Bytes>>();
    let request = http::Request::post(url).body(http_body_util::Full::new(Bytes::from_static(b"PK"))).unwrap();
    let answer = http.request(request).await.unwrap();
    assert_eq!(answer.status(), StatusCode::INSUFFICIENT_STORAGE);
    let kept = std::fs::read_dir(folder.path().join("backups")).map(|d| d.count()).unwrap_or(0);
    assert_eq!(kept, 0, "nothing stays when it is turned away");
}

#[tokio::test]
async fn undoing_and_bringing_back_a_copy_need_a_copy_and_the_password() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let body = BackupUndo { copy: "before-restore-20260101-000000".into() };
    assert_eq!(code(owner.undo_restore(&body).await), "confirm_needed");
    assert_eq!(code(owner.restore_reset_copy(&body).await), "confirm_needed");
    confirm(&owner).await;
    assert_eq!(code(owner.undo_restore(&body).await), "not_found");
    assert_eq!(code(owner.restore_reset_copy(&body).await), "not_found");
    // A copy that is there: the server asks to start again.
    let copy = "before-reset-20260101-000000";
    std::fs::create_dir(server.data.join(copy)).unwrap();
    let answer = owner.restore_reset_copy(&BackupUndo { copy: copy.into() }).await;
    assert!(answer.unwrap().restarting);
    tokio::time::timeout(Duration::from_secs(5), server.network.restart_asked()).await.unwrap();
}

/// Every table of a full server, other than a derived one such as a search index, is in a part of a backup or is never
/// in one. The backup's own test sees only the core's tables.
#[tokio::test]
async fn every_table_of_a_full_server_is_in_a_part_of_a_backup_or_never() {
    let server = Server::start().await;
    let c = wms_db::rusqlite::Connection::open(server.data.join(wms_db::FILE)).unwrap();
    let names = |sql: &str| -> Vec<String> {
        let mut q = c.prepare(sql).unwrap();
        q.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    };
    let derived = names("SELECT name FROM sqlite_master WHERE type = 'table' AND sql LIKE 'CREATE VIRTUAL%'");
    for table in names("SELECT name FROM sqlite_master WHERE type = 'table' AND sql NOT LIKE 'CREATE VIRTUAL%'") {
        if derived.iter().any(|d| table.starts_with(&format!("{d}_"))) {
            continue;
        }
        assert!(
            wms_backup::TABLE_PARTS.iter().any(|(t, _)| *t == table)
                || wms_backup::NEVER_TABLES.contains(&table.as_str()),
            "{table} isn't in any part of a backup and isn't marked as never: choose one in wms-backup's parts.rs"
        );
    }
}

#[tokio::test]
async fn a_reset_needs_the_word_a_confirmed_session_and_waits_for_the_restart() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let ask = |word: &str, delete: Option<bool>| ResetRequest { confirm: word.into(), delete };
    assert_eq!(code(owner.reset_server(&ask("reset please", None)).await), "invalid", "the word is checked first");
    assert_eq!(code(owner.reset_server(&ask("RESET", None)).await), "confirm_needed");
    assert!(!server.data.join("reset-request.json").exists());
    confirm(&owner).await;
    assert!(owner.reset_server(&ask("RESET", None)).await.unwrap().restarting);
    let kept = std::fs::read_to_string(server.data.join("reset-request.json")).unwrap();
    assert!(kept.contains("keep-copy"), "a copy is kept unless it is asked not to: {kept}");
    tokio::time::timeout(Duration::from_secs(5), server.network.restart_asked()).await.unwrap();
    // Asking again with delete replaces what waits.
    owner.reset_server(&ask("RESET", Some(true))).await.unwrap();
    let kept = std::fs::read_to_string(server.data.join("reset-request.json")).unwrap();
    assert!(kept.contains("\"delete\""), "{kept}");
}

#[tokio::test]
async fn backups_start_off_with_the_documented_parts_and_the_schedule_is_range_checked() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let view = owner.get_backup().await.unwrap();
    let ids: Vec<&str> = view.parts.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "library",
            "settings",
            "users",
            "history",
            "channels",
            "artwork",
            "modules",
            "metadatafiles",
            "lyrics",
            "recordings"
        ]
    );
    let on: Vec<&str> = view.parts.iter().filter(|p| p.default).map(|p| p.id.as_str()).collect();
    assert_eq!(on, ["library", "settings", "users", "history", "channels", "artwork", "modules", "metadatafiles"]);
    let needs = |id: &str| view.parts.iter().find(|p| p.id == id).unwrap().needs.clone();
    assert_eq!(needs("history"), ["library", "users"]);
    assert_eq!(needs("channels"), ["library"]);
    let s = &view.schedule;
    assert_eq!((s.frequency, s.hour, s.keep, s.protected), (BackupFrequency::Off, 3, 7, false));
    let change = |hour, weekday, keep| BackupScheduleChange {
        frequency: BackupFrequency::Daily,
        hour,
        weekday,
        keep,
        parts: None,
        password: None,
        clear_password: None,
    };
    for (hour, weekday, keep) in [(24, 0, 7), (-1, 0, 7), (3, 7, 7), (3, 0, 0), (3, 0, 366)] {
        assert_eq!(
            code(owner.set_backup_schedule(&change(hour, weekday, keep)).await),
            "invalid",
            "{hour} {weekday} {keep}"
        );
    }
    let daily = owner.set_backup_schedule(&change(23, 6, 365)).await.unwrap();
    assert_eq!((daily.frequency, daily.hour, daily.weekday, daily.keep), (BackupFrequency::Daily, 23, 6, 365));
    assert_eq!(daily.parts, on, "no parts named means the default ones");
}
