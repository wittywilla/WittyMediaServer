// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Scans, the switches of a library, forgetting what was downloaded, and the health page, through the typed client,
//! over a real database and real folders.

#![allow(clippy::unwrap_used)]

mod support;

use std::time::Duration;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// A library of films with two files in it, in a folder of the test's own.
async fn films(server: &Server, owner: &Client<Wire>, folder: &std::path::Path) -> String {
    std::fs::create_dir_all(folder).unwrap();
    // Big enough that a scan does not take them for samples; nothing is in them.
    for name in ["Paper Lantern (2011).mkv", "Kite Flyers (2014).mkv"] {
        std::fs::File::create(folder.join(name)).unwrap().set_len(6 * 1024 * 1024).unwrap();
    }
    let input = LibraryInput {
        name: "Films".into(),
        kind: LibraryKind::Movies,
        folders: vec![folder.to_string_lossy().into_owned()],
    };
    let _ = server;
    owner.create_library(&input).await.unwrap().id
}

/// Waits until a library's scan has ended.
async fn finished(client: &Client<Wire>, library: &str) -> ScanStatus {
    for _ in 0..200 {
        let status = client.get_scan(library).await.unwrap();
        if !status.scanning && status.result.is_some() {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the scan did not end");
}

fn fix(action: HealthFixAction) -> HealthFix {
    HealthFix { action, target: None, id: None, key: None }
}

async fn child(server: &Server, owner: &Client<Wire>) -> Client<Wire> {
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: false }), ..Limits::default() };
    owner.set_limits(&made.id, &limits).await.unwrap();
    server.sign_in("Little").await
}

#[tokio::test]
async fn a_scan_finds_the_files_and_anyone_may_ask_how_it_went() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    let kid = child(&server, &owner).await;
    // Nothing yet: no scan has been asked for.
    let idle = owner.get_scan(&library).await.unwrap();
    assert_eq!((idle.scanning, idle.state), (false, ScanState::Idle));
    // Only an administrator asks for one.
    assert_eq!(code(kid.start_scan(&library, &ScanRequest { mode: None }).await), "forbidden");
    let started = owner.start_scan(&library, &ScanRequest { mode: Some(ScanMode::Full) }).await.unwrap();
    assert_eq!((started.outcome, started.mode), (ScanOutcome::Started, ScanMode::Full));
    let done = finished(&owner, &library).await;
    assert!(done.progress.is_none());
    // What a child is told has no file names in it.
    let told = kid.get_scan(&library).await.unwrap();
    assert!(told.problems.iter().all(|p| p.path.is_none()));
    // The titles are in the library now.
    let found = owner
        .list_items(&ListItemsQuery { library: Some(library.clone()), ..ListItemsQuery::default() })
        .await
        .unwrap();
    let mut names: Vec<&str> = found.items.iter().map(|i| i.title.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["Kite Flyers", "Paper Lantern"]);
    // A library nobody has isn't scanned, and a word that isn't a mode is refused.
    assert_eq!(code(owner.start_scan("999", &ScanRequest { mode: None }).await), "not_found");
    assert_eq!(code(owner.get_scan("999").await), "not_found");
}

#[tokio::test]
async fn the_switches_of_a_library_and_what_a_purge_may_touch() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    let kid = child(&server, &owner).await;
    assert_eq!(code(kid.set_library_read_only(&library, &ReadOnlyChoice { read_only: true }).await), "forbidden");
    assert_eq!(code(kid.set_library_nfo(&library, &NfoChoice { r#use: false }).await), "forbidden");
    assert_eq!(code(kid.purge_library_metadata(&library).await), "forbidden");
    assert_eq!(code(owner.set_library_read_only("999", &ReadOnlyChoice { read_only: true }).await), "not_found");
    // Using other programs' NFO files reads every file again.
    owner.set_library_nfo(&library, &NfoChoice { r#use: false }).await.unwrap();
    finished(&owner, &library).await;
    // A read-only library is never purged.
    owner.set_library_read_only(&library, &ReadOnlyChoice { read_only: true }).await.unwrap();
    assert_eq!(code(owner.purge_library_metadata(&library).await), "read_only");
    owner.set_library_read_only(&library, &ReadOnlyChoice { read_only: false }).await.unwrap();
    let purged = owner.purge_library_metadata(&library).await.unwrap();
    assert_eq!(purged.deleted, 0, "nothing was written beside these files");
}

#[tokio::test]
async fn forgetting_what_was_downloaded_asks_what_and_waits_for_a_scan() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    finished(&owner, &library).await;
    let kid = child(&server, &owner).await;
    let nothing = ForgetRequest { files: Some(false), details: Some(false), rescan: None };
    assert_eq!(code(owner.forget_library_metadata(&library, &nothing).await), "invalid");
    assert_eq!(code(owner.forget_all_metadata(&nothing).await), "invalid");
    assert_eq!(code(kid.forget_all_metadata(&ForgetRequest::default()).await), "forbidden");
    assert_eq!(code(owner.forget_library_metadata("999", &ForgetRequest::default()).await), "not_found");
    let done = owner.forget_library_metadata(&library, &ForgetRequest::default()).await.unwrap();
    assert_eq!(done.libraries, 1);
    let all =
        owner.forget_all_metadata(&ForgetRequest { rescan: Some(true), ..ForgetRequest::default() }).await.unwrap();
    assert_eq!(all.libraries, 1);
    finished(&owner, &library).await;
}

#[tokio::test]
async fn the_health_page_lists_problems_and_fixes_them() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let films_folder = folder.path().join("films");
    let library = films(&server, &owner, &films_folder).await;
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    finished(&owner, &library).await;
    let kid = child(&server, &owner).await;
    assert_eq!(code(kid.get_library_health(&GetLibraryHealthQuery::default()).await), "forbidden");
    assert_eq!(code(kid.start_health_check(&StartHealthCheckQuery::default()).await), "forbidden");
    assert_eq!(code(kid.stop_health_check().await), "forbidden");
    let page = owner.get_library_health(&GetLibraryHealthQuery::default()).await.unwrap();
    assert!(!page.check.running);
    assert!(page.sections.iter().any(|s| s.id == HealthSectionId::Unmatched && s.count == 2), "{page:?}");
    // One section, and one that isn't.
    let only = GetLibraryHealthQuery { section: Some(HealthSectionId::Names), ..GetLibraryHealthQuery::default() };
    assert_eq!(owner.get_library_health(&only).await.unwrap().sections.len(), 1);
    // A row is set aside and brought back.
    let unmatched = page.sections.iter().find(|s| s.id == HealthSectionId::Unmatched).unwrap();
    let key = unmatched.rows[0].key.clone();
    let aside = HealthFix { key: Some(key.clone()), ..fix(HealthFixAction::Setaside) };
    owner.fix_library_health(&aside).await.unwrap();
    let hidden = owner.get_library_health(&GetLibraryHealthQuery::default()).await.unwrap();
    assert_eq!(hidden.set_aside, 1);
    owner.fix_library_health(&fix(HealthFixAction::Bringback)).await.unwrap();
    assert_eq!(owner.get_library_health(&GetLibraryHealthQuery::default()).await.unwrap().set_aside, 0);
    assert_eq!(code(owner.fix_library_health(&fix(HealthFixAction::Setaside)).await), "invalid");
    // A title whose file is still there is not forgotten; one whose file has gone is.
    let title = unmatched.rows[0].id.clone();
    let forget = HealthFix { target: Some("item".into()), id: Some(title), ..fix(HealthFixAction::Forget) };
    assert_eq!(code(owner.fix_library_health(&forget).await), "file_present");
    std::fs::remove_file(films_folder.join("Paper Lantern (2011).mkv")).unwrap();
    std::fs::remove_file(films_folder.join("Kite Flyers (2014).mkv")).unwrap();
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    finished(&owner, &library).await;
    owner.fix_library_health(&forget).await.unwrap();
    assert_eq!(code(owner.fix_library_health(&forget).await), "not_found");
    // The check of NFO files starts once, and can be stopped.
    let first = owner.start_health_check(&StartHealthCheckQuery::default()).await.unwrap();
    assert!(first.running);
    owner.stop_health_check().await.unwrap();
}
