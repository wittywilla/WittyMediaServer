// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looking after a server through the same typed client the apps use: repair, reset, the port check, the speed test
//! and the device profiles.

#![allow(clippy::unwrap_used)]

mod support;

use std::{fs, time::Duration};

use bytes::Bytes;
use http::StatusCode;
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{BASE_PATH, Client, Error, types::*};
use wms_diag::doctor::Doing;

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

async fn confirm(client: &Client<Wire>) {
    client.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
}

async fn adult(server: &Server, owner: &Client<Wire>) -> Client<Wire> {
    let account =
        NewAccount { name: "ada".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&account).await.unwrap();
    server.sign_in("ada").await
}

/// Waits until no check or repair runs, and gives the page's state.
async fn idle(owner: &Client<Wire>) -> RepairView {
    for _ in 0..1200 {
        let view = owner.get_repair().await.unwrap();
        if view.running.is_none() {
            return view;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the check didn't end");
}

async fn restart_was_asked(server: &Server) {
    tokio::time::timeout(Duration::from_secs(5), server.network.restart_asked()).await.expect("a restart");
}

fn check_of(only: &[&str]) -> RepairCheckRequest {
    RepairCheckRequest { only: Some(only.iter().map(|s| (*s).to_owned()).collect()) }
}

fn fix_of(keys: &[&str], all_safe: bool) -> RepairFixRequest {
    RepairFixRequest {
        keys: Some(keys.iter().map(|s| (*s).to_owned()).collect()),
        all_safe: Some(all_safe),
        option: None,
    }
}

fn leave_a_stopped_install(server: &Server) -> std::path::PathBuf {
    let left = server.data.join("modules/upload.tmp");
    fs::create_dir_all(server.data.join("modules")).unwrap();
    fs::write(&left, "half a module").unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(2 * 3600);
    fs::File::options().write(true).open(&left).unwrap().set_modified(old).unwrap();
    left
}

#[tokio::test]
async fn only_an_administrator_looks_after_the_server() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let adult = adult(&server, &owner).await;
    assert_eq!(code(adult.get_repair().await), "forbidden");
    assert_eq!(code(adult.run_health_checks(&RepairCheckRequest { only: None }).await), "forbidden");
    assert_eq!(code(adult.apply_repair_fixes(&fix_of(&[], true)).await), "forbidden");
    let remap = RemapRequest { from: "/a".into(), to: "/b".into(), apply: false };
    assert_eq!(code(adult.remap_folder(&remap).await), "forbidden");
    assert_eq!(code(adult.restart_for_repair().await), "forbidden");
    assert_eq!(code(adult.get_reset().await), "forbidden");
    let ask = ResetAsk { confirm: "RESET".into(), delete: false };
    assert_eq!(code(adult.request_reset(&ask).await), "forbidden");
    assert_eq!(code(adult.delete_reset_copy("before-reset-20260101-000000").await), "forbidden");
    assert_eq!(code(adult.cancel_reset().await), "forbidden");
    assert_eq!(code(adult.check_port(&PortCheckRequest { port: 8080 }).await), "forbidden");
    // Anyone signed in may see the profiles, and nobody else.
    adult.list_playback_profiles().await.unwrap();
    assert_eq!(code(server.client().list_playback_profiles().await), "signed_out");
    assert_eq!(code(server.client().get_repair().await), "signed_out");
    assert_eq!(code(server.client().get_reset().await), "signed_out");
}

#[tokio::test]
async fn the_health_checks_run_all_or_some() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let first = owner.get_repair().await.unwrap();
    assert!(first.report.is_none() && first.running.is_none() && !first.restart_needed);
    assert!(first.available.iter().any(|c| c.id == "temp-files"));

    assert_eq!(code(owner.run_health_checks(&check_of(&["nonsense"])).await), "unknown_check");
    // By area.
    owner.run_health_checks(&check_of(&["modules"])).await.unwrap();
    let report = idle(&owner).await.report.unwrap();
    assert!(!report.checks.is_empty() && report.checks.iter().all(|c| c.area == RepairArea::Modules));
    // By id.
    owner.run_health_checks(&check_of(&["temp-files"])).await.unwrap();
    let report = idle(&owner).await.report.unwrap();
    assert_eq!(report.checks.len(), 1);
    // Everything.
    owner.run_health_checks(&RepairCheckRequest { only: None }).await.unwrap();
    let report = idle(&owner).await.report.unwrap();
    assert_eq!(report.checks.len(), first.available.len());
}

#[tokio::test]
async fn one_check_or_repair_at_a_time() {
    let server = Server::start().await;
    let owner = server.owner().await;
    confirm(&owner).await;
    let turn = server.repair.claim(Doing::Check).unwrap();
    assert_eq!(owner.get_repair().await.unwrap().running.unwrap().doing, RepairDoing::Check);
    assert_eq!(code(owner.run_health_checks(&RepairCheckRequest { only: None }).await), "busy");
    assert_eq!(code(owner.apply_repair_fixes(&fix_of(&[], true)).await), "busy");
    let to = server.data.parent().unwrap().to_string_lossy().into_owned();
    let remap = RemapRequest { from: "/a".into(), to, apply: false };
    assert_eq!(code(owner.remap_folder(&remap).await), "busy");
    assert_eq!(code(owner.restart_for_repair().await), "busy");
    assert_eq!(code(owner.request_reset(&ResetAsk { confirm: "RESET".into(), delete: false }).await), "busy");
    assert!(owner.get_reset().await.unwrap().blocked.is_some());
    drop(turn);
    assert!(owner.get_repair().await.unwrap().running.is_none());
    assert!(owner.get_reset().await.unwrap().blocked.is_none());
}

#[tokio::test]
async fn fixes_are_applied_by_key_or_every_safe_one() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert_eq!(code(owner.apply_repair_fixes(&fix_of(&[], true)).await), "not_checked");

    for by_key in [true, false] {
        let left = leave_a_stopped_install(&server);
        owner.run_health_checks(&check_of(&["modules"])).await.unwrap();
        let report = idle(&owner).await.report.unwrap();
        let found = report.issues.iter().find(|i| i.key == "module-updates").expect("what an install left is found");
        assert!(found.can_fix && found.safety == RepairSafety::Safe);

        assert_eq!(code(owner.apply_repair_fixes(&fix_of(&["nothing-like-it"], false)).await), "invalid");
        assert_eq!(code(owner.apply_repair_fixes(&fix_of(&[], false)).await), "nothing_to_fix");
        // A named choice has to be one the issue offers.
        let mut choice = fix_of(&["module-updates"], false);
        choice.option = Some("reinstall".into());
        assert_eq!(code(owner.apply_repair_fixes(&choice).await), "invalid");

        let fix = if by_key { fix_of(&["module-updates"], false) } else { fix_of(&[], true) };
        owner.apply_repair_fixes(&fix).await.unwrap();
        let view = idle(&owner).await;
        let done = view.results.iter().find(|r| r.key == "module-updates").unwrap();
        assert!(done.ok && done.copy.is_some(), "{done:?}");
        assert!(!left.exists());
        // The same checks ran again.
        assert!(view.report.unwrap().issues.iter().all(|i| i.key != "module-updates"));
    }
}

#[tokio::test]
async fn a_fix_that_is_not_marked_safe_takes_the_password() {
    let server = Server::start().await;
    let owner = server.owner().await;
    // A reset nobody carried out: taking it back is a careful fix.
    let request = server.data.join("reset-request.json");
    fs::write(&request, r#"{"mode":"keep-copy","at":1}"#).unwrap();
    let an_hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    fs::File::options().write(true).open(&request).unwrap().set_modified(an_hour_ago).unwrap();
    owner.run_health_checks(&check_of(&["data"])).await.unwrap();
    let report = idle(&owner).await.report.unwrap();
    let found = report.issues.iter().find(|i| i.key == "reset-state:stale").expect("the old request is found");
    assert!(found.can_fix && found.safety == RepairSafety::Careful);
    let fix = fix_of(&["reset-state:stale"], false);
    assert_eq!(code(owner.apply_repair_fixes(&fix).await), "confirm_needed");
    // Refused, it gives its turn back and changes nothing.
    let view = owner.get_repair().await.unwrap();
    assert!(view.running.is_none() && view.copies.is_empty() && request.exists());
    confirm(&owner).await;
    owner.apply_repair_fixes(&fix).await.unwrap();
    let view = idle(&owner).await;
    assert!(view.results.iter().all(|r| r.ok), "{:?}", view.results);
    assert!(!request.exists());
    assert!(view.copies.len() == 1 && view.copies[0].starts_with("before-repair-"), "{:?}", view.copies);
}

#[tokio::test]
async fn a_moved_folder_is_previewed_then_applied_with_the_password() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let media = tempfile::tempdir().unwrap();
    let (old, new) = (media.path().join("old"), media.path().join("new"));
    fs::create_dir_all(&new).unwrap();
    let (old, new) = (old.to_string_lossy().into_owned(), new.to_string_lossy().into_owned());
    let path = old.clone();
    server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (name, kind, created_at) VALUES ('Home', 'movies', 1)", [])?;
            tx.execute(
                "INSERT INTO library_folders (library_id, position, path) VALUES (?1, 0, ?2)",
                wms_db::rusqlite::params![tx.last_insert_rowid(), path],
            )?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let ask = |to: &str, apply| RemapRequest { from: old.clone(), to: to.into(), apply };
    for bad in ["relative/folder", "//other-machine/share", r"\\other-machine\share", "/no/such/folder/anywhere"] {
        assert_eq!(code(owner.remap_folder(&ask(bad, false)).await), "folder_refused", "{bad}");
    }
    let plan = owner.remap_folder(&ask(&new, false)).await.unwrap();
    assert!(plan.can_apply && !plan.applied && plan.roots == 1, "{plan:?}");
    assert_eq!(code(owner.remap_folder(&ask(&new, true)).await), "confirm_needed");
    confirm(&owner).await;
    let done = owner.remap_folder(&ask(&new, true)).await.unwrap();
    assert!(done.applied && done.copy.is_some(), "{done:?}");
    let now: String = server
        .db
        .read(|c| c.query_row("SELECT path FROM library_folders", [], |r| r.get(0)).map_err(wms_db::Error::from))
        .await
        .unwrap();
    assert_eq!(now, new);
}

#[tokio::test]
async fn a_restart_is_only_for_a_waiting_repair() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert_eq!(code(owner.restart_for_repair().await), "nothing_waiting");
    let stage = wms_backup::repair::new_stage(&server.data, 1_800_000_000).unwrap();
    fs::write(server.data.join(&stage).join(wms_db::FILE), "new").unwrap();
    let request =
        wms_backup::repair::RepairRequest { stage, keep_in: "backups/before-repair-x".into(), at: 1_800_000_000 };
    wms_backup::repair::ask(&server.data, &request).unwrap();
    assert!(owner.get_repair().await.unwrap().restart_needed);
    assert!(owner.restart_for_repair().await.unwrap().restarting);
    restart_was_asked(&server).await;
}

#[tokio::test]
async fn a_reset_is_asked_for_shown_and_taken_back() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let view = owner.get_reset().await.unwrap();
    assert_eq!(view.data_dir, server.data.to_string_lossy());
    assert!(view.copies.is_empty() && view.pending.is_none() && view.last.is_none() && view.blocked.is_none());
    assert!(view.can_restart && !view.two_factor);

    let ask = |confirm: &str, delete| ResetAsk { confirm: confirm.into(), delete };
    assert_eq!(code(owner.request_reset(&ask("reset", false)).await), "invalid");
    assert_eq!(code(owner.request_reset(&ask("RESET", false)).await), "confirm_needed");
    assert!(owner.get_reset().await.unwrap().pending.is_none());
    assert!(!owner.cancel_reset().await.unwrap().cancelled);
    confirm(&owner).await;
    for (delete, mode) in [(false, ResetMode::KeepCopy), (true, ResetMode::Delete)] {
        assert!(owner.request_reset(&ask("RESET", delete)).await.unwrap().restarting);
        restart_was_asked(&server).await;
        assert_eq!(owner.get_reset().await.unwrap().pending.unwrap().mode, mode);
        assert!(owner.cancel_reset().await.unwrap().cancelled);
        assert!(owner.get_reset().await.unwrap().pending.is_none());
    }
}

#[tokio::test]
async fn a_library_inside_the_data_folder_blocks_a_reset() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let inside = server.data.join("films").to_string_lossy().into_owned();
    server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (name, kind, created_at) VALUES ('Home', 'movies', 1)", [])?;
            tx.execute(
                "INSERT INTO library_folders (library_id, position, path) VALUES (?1, 0, ?2)",
                wms_db::rusqlite::params![tx.last_insert_rowid(), inside],
            )?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    assert!(owner.get_reset().await.unwrap().blocked.unwrap().contains("library folder"));
    confirm(&owner).await;
    let ask = ResetAsk { confirm: "RESET".into(), delete: true };
    assert_eq!(code(owner.request_reset(&ask).await), "reset_blocked");
    assert!(owner.get_reset().await.unwrap().pending.is_none());
}

#[tokio::test]
async fn a_copy_from_a_reset_is_listed_and_deleted() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let name = "before-reset-20260101-000000";
    fs::create_dir_all(server.data.join(name)).unwrap();
    fs::write(server.data.join(name).join("server.db"), "12345").unwrap();
    let copies = owner.get_reset().await.unwrap().copies;
    assert_eq!((copies.len(), copies[0].name.as_str(), copies[0].bytes), (1, name, 5));
    assert_eq!(code(owner.delete_reset_copy(name).await), "confirm_needed");
    confirm(&owner).await;
    assert_eq!(code(owner.delete_reset_copy("before-reset-20990101-000000").await), "not_found");
    assert_eq!(code(owner.delete_reset_copy("modules").await), "not_found");
    owner.delete_reset_copy(name).await.unwrap();
    assert!(!server.data.join(name).exists());
    assert!(owner.get_reset().await.unwrap().copies.is_empty());
}

#[tokio::test]
async fn a_port_is_checked_without_saving_it() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let check = |port| {
        let owner = owner.clone();
        async move { owner.check_port(&PortCheckRequest { port }).await.unwrap() }
    };
    let before = owner.get_network().await.unwrap();
    for port in [0, 65_536, -1] {
        assert!(check(port).await.problems[0].contains("1 to 65535"), "{port}");
    }
    // Its own port is fine.
    assert!(check(i64::from(server.address.port())).await.problems.is_empty());
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = i64::from(taken.local_addr().unwrap().port());
    assert_eq!(check(port).await.problems.len(), 1);
    // One browsers refuse, which is also a low one.
    let refused = check(25).await;
    assert!(!refused.problems.is_empty() && refused.warnings.iter().any(|w| w.contains("below 1024")));
    // Remote access's own port is worth knowing about while it isn't open.
    let theirs = check(9443).await;
    assert!(theirs.warnings.iter().any(|w| w.contains("Remote access")), "{theirs:?}");
    let after = owner.get_network().await.unwrap();
    assert_eq!(after.next_port, before.next_port);
    assert!(!server.data.join("config.toml").exists());
}

#[tokio::test]
async fn the_speed_test_sends_as_many_zeros_as_asked() {
    let server = Server::start().await;
    server.owner().await;
    let token = server.token("owner").await;
    let url = |query: &str| format!("{BASE_PATH}/playback/speedtest{query}");
    for (query, kb) in [("", 512), ("?kb=64", 64), ("?kb=4096", 4096)] {
        let gzip = [("accept-encoding", "gzip")];
        let (status, headers, body) = server.bytes("GET", &url(query), Some(token.expose()), &gzip, Bytes::new()).await;
        assert_eq!(status, StatusCode::OK, "{query}");
        assert_eq!(headers["cache-control"], "no-store");
        assert!(!headers.contains_key("content-encoding"));
        assert_eq!(body.len(), kb * 1024);
        assert!(body.iter().all(|b| *b == 0));
    }
    for query in ["?kb=63", "?kb=4097", "?kb=-5"] {
        let (status, ..) = server.raw("GET", &url(query), Some(token.expose()), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
    }
    let (status, ..) = server.raw("GET", &url("?kb=lots"), Some(token.expose()), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, ..) = server.raw("GET", &url(""), None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_built_in_profiles_and_picture_sizes_are_listed() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let list = owner.list_playback_profiles().await.unwrap();
    let ids: Vec<&str> = list.profiles.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["web", "appletv", "appletv-hd", "androidtv"]);
    assert!(list.profiles.iter().all(|p| p.device.hls && !p.device.video.is_empty()));
    let heights: Vec<i32> = list.qualities.iter().map(|q| q.height).collect();
    assert_eq!(heights, [2160, 1080, 720, 480, 360]);
}
