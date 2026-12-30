// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Scans, the switches of a library, forgetting what was downloaded, and the health page, through the typed client,
//! over a real database and real folders.

#![allow(clippy::unwrap_used)]

mod support;

use std::time::Duration;

use bytes::Bytes;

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
    let id = owner.create_library(&input).await.unwrap().id;
    // A library that is added is scanned straight away.
    finished(owner, &id).await;
    id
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
    HealthFix { action, target: None, id: None, ids: None, key: None }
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
async fn a_scan_is_one_of_the_servers_tasks_and_stays_in_the_history() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    let scans = ListTaskHistoryQuery { kind: Some("scan".into()), ..Default::default() };
    let mut found = Vec::new();
    for _ in 0..100 {
        found = owner.list_task_history(&scans).await.unwrap().tasks;
        if !found.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let [scan] = &found[..] else { panic!("{found:?}") };
    assert_eq!((scan.title.as_str(), scan.state), ("Scanning Films", TaskState::Done));
    assert_eq!((scan.done, scan.unit.as_deref()), (Some(2), Some("files")));
    assert_eq!(scan.detail, owner.get_scan(&library).await.unwrap().result, "in the scan's own words");
}

#[tokio::test]
async fn a_scan_finds_the_files_and_anyone_may_ask_how_it_went() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    let kid = child(&server, &owner).await;
    // Adding the library has scanned it already.
    let first = owner.get_scan(&library).await.unwrap();
    assert!(!first.scanning && first.result.is_some());
    assert_eq!(first.state, ScanState::Idle);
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
    // How they are now, for the page that has the switches.
    assert_eq!(code(kid.get_library_switches(&library).await), "forbidden");
    assert_eq!(code(owner.get_library_switches("999").await), "not_found");
    let now = owner.get_library_switches(&library).await.unwrap();
    assert_eq!((now.read_only, now.use_nfo, now.watch, now.show_main), (false, false, true, true));
}

#[tokio::test]
async fn a_library_of_commercials_is_shown_only_when_the_owner_says_so() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let kid = child(&server, &owner).await;
    let input = LibraryInput {
        name: "Adverts".into(),
        kind: LibraryKind::Commercials,
        folders: vec![folder.path().to_string_lossy().into_owned()],
    };
    let adverts = owner.create_library(&input).await.unwrap().id;
    let films = films(&server, &owner, &folder.path().join("films")).await;
    assert_eq!(code(kid.set_library_main(&adverts, &MainChoice { show: true }).await), "forbidden");
    assert_eq!(code(owner.set_library_main("999", &MainChoice { show: true }).await), "not_found");
    assert_eq!(code(owner.set_library_main(&films, &MainChoice { show: false }).await), "invalid", "always shown");
    assert!(!owner.get_library_switches(&adverts).await.unwrap().show_main);
    owner.set_library_main(&adverts, &MainChoice { show: true }).await.unwrap();
    assert!(owner.get_library_switches(&adverts).await.unwrap().show_main);
}

#[tokio::test]
async fn watching_a_library_can_be_asked_about_and_turned_off() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    let kid = child(&server, &owner).await;
    assert_eq!(code(kid.get_library_watch(&library).await), "forbidden");
    assert_eq!(code(kid.set_library_watch(&library, &WatchChoice { watch: false }).await), "forbidden");
    assert_eq!(code(owner.get_library_watch("999").await), "not_found");
    let before = owner.get_library_watch(&library).await.unwrap();
    assert_eq!((before.watch, before.state), (true, WatchState::Periodic), "on, and not started yet");
    assert!(before.reason.is_some());
    server.app.start_watching();
    let mut now = before;
    for _ in 0..200 {
        now = owner.get_library_watch(&library).await.unwrap();
        if now.state == WatchState::Watching {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(now.state, WatchState::Watching);
    assert!(now.folders.is_some_and(|n| n >= 1) && now.reason.is_none());
    let off = owner.set_library_watch(&library, &WatchChoice { watch: false }).await.unwrap();
    assert_eq!((off.watch, off.state, off.folders), (false, WatchState::Off, None));
    assert!(off.reason.is_some_and(|r| r.contains("turned off")));
    let on = owner.set_library_watch(&library, &WatchChoice { watch: true }).await.unwrap();
    assert_eq!((on.watch, on.state), (true, WatchState::Watching));
    server.app.stop_scanning();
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
    let title = unmatched.rows.iter().find(|r| r.title.starts_with("Paper")).unwrap().id.clone();
    let forget = HealthFix { target: Some("item".into()), id: Some(title), ..fix(HealthFixAction::Forget) };
    assert_eq!(code(owner.fix_library_health(&forget).await), "file_present");
    std::fs::remove_file(films_folder.join("Paper Lantern (2011).mkv")).unwrap();
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    finished(&owner, &library).await;
    owner.fix_library_health(&forget).await.unwrap();
    assert_eq!(code(owner.fix_library_health(&forget).await), "not_found");
    // A file is read again only with ffprobe, which these servers don't have.
    let probe = HealthFix { id: Some("999".into()), ..fix(HealthFixAction::Probe) };
    assert_eq!(code(owner.fix_library_health(&probe).await), "not_found");
    let kite =
        owner.list_items(&ListItemsQuery { library: Some(library.clone()), ..Default::default() }).await.unwrap().items
            [0]
        .id
        .clone();
    let probe = HealthFix { id: Some(kite), ..fix(HealthFixAction::Probe) };
    assert_eq!(code(owner.fix_library_health(&probe).await), "no_ffprobe");
    // The check of NFO files starts once, and can be stopped.
    // Two askers at once: one check starts, and both are told it runs. The check is held open, so the second ask
    // always finds the first still running, however slow the machine.
    let _gate = server.app.hold_health_checks();
    let query = StartHealthCheckQuery::default();
    let (a, b) = tokio::join!(owner.start_health_check(&query), owner.start_health_check(&query));
    let (a, b) = (a.unwrap(), b.unwrap());
    assert!(a.running && b.running);
    let mut started = [a.started, b.started];
    started.sort();
    assert_eq!(started, [Some(false), Some(true)]);
    owner.stop_health_check().await.unwrap();
}

/// What the metadata services say about the invented film the next test scans.
fn lantern_services() -> wms_metadata::FixtureFetch {
    let search = serde_json::json!({"results": [
        {"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01", "vote_average": 7.5, "overview": "A lamp.", "poster_path": "/p.jpg"}
    ]});
    let film = serde_json::json!({"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01",
        "overview": "A lamp that was lit.", "tagline": "Lit.", "vote_average": 7.25, "runtime": 98,
        "genres": [{"name": "Drama"}], "production_companies": [{"name": "Small Pictures"}]});
    wms_metadata::FixtureFetch::new()
        .json("/search/movie", search)
        .json("/search/tv", serde_json::json!({"results": []}))
        .json("/movie/11", film)
}

#[tokio::test]
async fn what_a_scan_finds_is_described_with_the_keys_from_the_settings() {
    let server = Server::start_describing(lantern_services()).await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    // Without a key there is no TMDB, and nothing is learned.
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    finished(&owner, &library).await;
    let before =
        owner.list_items(&ListItemsQuery { library: Some(library.clone()), ..Default::default() }).await.unwrap();
    assert!(before.items.iter().all(|i| i.overview.is_none()), "{before:?}");
    // A key is kept, and never shown again: only that there is one.
    let set = SettingsChange { tmdb_key: Some("a-test-key".into_secret()), ..Default::default() };
    let settings = owner.change_settings(&set).await.unwrap();
    assert!(settings.tmdb_key_set && !settings.tvdb_key_set && !settings.tvdb_pin_set && !settings.guide_key_set);
    let shown = serde_json::to_string(&owner.get_settings().await.unwrap()).unwrap();
    assert!(!shown.contains("a-test-key"));
    owner.start_scan(&library, &ScanRequest { mode: Some(ScanMode::Full) }).await.unwrap();
    finished(&owner, &library).await;
    let mut told = None;
    for _ in 0..100 {
        let page =
            owner.list_items(&ListItemsQuery { library: Some(library.clone()), ..Default::default() }).await.unwrap();
        told = page.items.iter().find(|i| i.title == "The Paper Lantern").and_then(|i| i.overview.clone());
        if told.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(told.as_deref(), Some("A lamp that was lit."));
    // The others are kept the same way.
    let more = SettingsChange {
        tvdb_key: Some("another-key".into_secret()),
        tvdb_pin: Some("a-pin".into_secret()),
        guide_key: Some("a-guide-key".into_secret()),
        ..Default::default()
    };
    let settings = owner.change_settings(&more).await.unwrap();
    assert!(settings.tmdb_key_set && settings.tvdb_key_set && settings.tvdb_pin_set && settings.guide_key_set);
    let shown = serde_json::to_string(&owner.get_settings().await.unwrap()).unwrap();
    assert!(!["another-key", "a-pin", "a-guide-key"].iter().any(|secret| shown.contains(secret)));
    // A key is taken away with an empty one.
    let none = SettingsChange { tmdb_key: Some("".into_secret()), ..Default::default() };
    assert!(!owner.change_settings(&none).await.unwrap().tmdb_key_set);
}

fn by_name(pairs: &[(&str, serde_json::Value)]) -> SettingsChange {
    let values = pairs.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
    SettingsChange { values: Some(values), ..Default::default() }
}

#[tokio::test]
async fn thetvdb_is_signed_in_to_with_the_saved_key_and_pin() {
    use std::sync::{Arc, Mutex};
    let sent: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&sent);
    let services = wms_metadata::FixtureFetch::new().reply(None, "http", move |request| {
        let body = request.body.as_deref().map(String::from_utf8_lossy).unwrap_or_default();
        log.lock().unwrap().push(format!("{} {body}", request.url));
        Err(wms_metadata::FetchError::Network("nobody answers".into()))
    });
    let server = Server::start_describing(services).await;
    let owner = server.sign_in("owner").await;
    let keys = [("tvdbKey", serde_json::json!("the-tvdb-key")), ("tvdbPin", serde_json::json!("2468"))];
    owner.change_settings(&by_name(&keys)).await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    let season = folder.path().join("Harbour Nights/Season 01");
    std::fs::create_dir_all(&season).unwrap();
    std::fs::File::create(season.join("Harbour Nights S01E01.mkv")).unwrap().set_len(6 * 1024 * 1024).unwrap();
    let input = LibraryInput {
        name: "Shows".into(),
        kind: LibraryKind::Shows,
        folders: vec![folder.path().to_string_lossy().into_owned()],
    };
    let shows = owner.create_library(&input).await.unwrap().id;
    finished(&owner, &shows).await;
    // Describing goes on after a scan has ended.
    let signed_in = || {
        sent.lock()
            .unwrap()
            .iter()
            .any(|s| s.contains("thetvdb.com") && s.contains("the-tvdb-key") && s.contains("2468"))
    };
    for _ in 0..200 {
        if signed_in() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(signed_in(), "{:?}", sent.lock().unwrap());
}

/// Whether there is a file whose name ends like this in a folder.
fn has_file(folder: &std::path::Path, ending: &str) -> bool {
    std::fs::read_dir(folder).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(ending))
}

/// Whether an NFO is beside the films once a scan has matched them, with "saveMetadata" at this.
async fn nfo_after_a_scan(save: bool) -> bool {
    let server = Server::start_describing(lantern_services()).await;
    let owner = server.sign_in("owner").await;
    let choice = [("saveMetadata", serde_json::json!(save)), ("tmdbKey", serde_json::json!("a-test-key"))];
    owner.change_settings(&by_name(&choice)).await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    let films_dir = folder.path().join("films");
    let library = films(&server, &owner, &films_dir).await;
    let query = ListItemsQuery { library: Some(library), ..Default::default() };
    let mut described = false;
    for _ in 0..200 {
        described = owner.list_items(&query).await.unwrap().items.iter().any(|i| i.overview.is_some());
        if described {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(described, "nothing was learned about the film");
    // Writing follows the title's details by a moment.
    for _ in 0..if save { 200 } else { 10 } {
        if has_file(&films_dir, ".nfo") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    has_file(&films_dir, ".nfo")
}

#[tokio::test]
async fn details_are_written_beside_the_media_only_while_saving_is_on() {
    assert!(!nfo_after_a_scan(false).await, "saving beside the media is off");
    assert!(nfo_after_a_scan(true).await, "written once saving is on");
}

#[tokio::test]
async fn a_companion_file_is_written_beside_the_media_only_while_both_saving_settings_are_on() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let films_dir = folder.path().join("films");
    let library = films(&server, &owner, &films_dir).await;
    let query = ListItemsQuery { library: Some(library.clone()), ..Default::default() };
    let film =
        owner.list_items(&query).await.unwrap().items.iter().find(|i| i.title == "Paper Lantern").unwrap().id.clone();
    let beside = films_dir.join("Paper Lantern (2011).wittyinfo");
    let manifest = serde_json::json!({"format": "wittyinfo", "version": 2, "scope": "item",
        "details": {"title": "The Paper Lantern"}});
    let edit = WittyInfoEdit { info: manifest.as_object().unwrap().clone() };
    for (metadata, companion) in [(true, false), (false, true), (true, true)] {
        let choice = [("saveMetadata", serde_json::json!(metadata)), ("saveWittyinfo", serde_json::json!(companion))];
        owner.change_settings(&by_name(&choice)).await.unwrap();
        let saved = owner.put_wittyinfo("item", &film, &PutWittyinfoQuery::default(), &edit).await.unwrap();
        let writes = metadata && companion;
        assert_eq!(saved.can_write, writes, "{metadata} {companion}");
        assert_eq!(beside.is_file(), writes, "{metadata} {companion}");
    }
}

#[tokio::test]
async fn a_service_is_asked_only_while_its_setting_is_on() {
    use std::sync::{Arc, Mutex};
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = Arc::clone(&asked);
    let services = wms_metadata::FixtureFetch::new().reply(None, "http", move |request| {
        log.lock().unwrap().push(request.url.clone());
        Err(wms_metadata::FetchError::Network("nobody answers".into()))
    });
    let server = Server::start_describing(services).await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let films = films(&server, &owner, &folder.path().join("films")).await;
    let shows = folder.path().join("shows");
    let season = shows.join("Harbour Nights/Season 01");
    std::fs::create_dir_all(&season).unwrap();
    std::fs::File::create(season.join("Harbour Nights S01E01.mkv")).unwrap().set_len(6 * 1024 * 1024).unwrap();
    let input = LibraryInput {
        name: "Shows".into(),
        kind: LibraryKind::Shows,
        folders: vec![shows.to_string_lossy().into_owned()],
    };
    let shows = owner.create_library(&input).await.unwrap().id;
    finished(&owner, &shows).await;

    for (key, library, host) in [("wikidata", &films, "wikidata.org"), ("tvmaze", &shows, "tvmaze.com")] {
        for on in [false, true] {
            let value = if on { "1" } else { "0" };
            let write = server.db.write(move |tx| {
                let sql = "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)";
                tx.execute(sql, [key, value]).map_err(wms_library::Error::from)
            });
            write.await.unwrap();
            asked.lock().unwrap().clear();
            owner.start_scan(library, &ScanRequest { mode: Some(ScanMode::Full) }).await.unwrap();
            finished(&owner, library).await;
            // Describing goes on after a scan has ended.
            let was_asked = || asked.lock().unwrap().iter().any(|url| url.contains(host));
            for _ in 0..if on { 200 } else { 10 } {
                if was_asked() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert_eq!(was_asked(), on, "{key} set to {value}");
        }
    }
}

#[tokio::test]
async fn copies_of_a_film_are_told_under_the_main_one_and_leave_the_lists() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    finished(&owner, &library).await;
    let kid = child(&server, &owner).await;
    let list = || ListItemsQuery { library: Some(library.clone()), ..Default::default() };
    let both = owner.list_items(&list()).await.unwrap();
    let id_of = |page: &ItemPage, name: &str| page.items.iter().find(|i| i.title == name).unwrap().id.clone();
    let (lantern, kite) = (id_of(&both, "Paper Lantern"), id_of(&both, "Kite Flyers"));
    // Only an administrator makes copies.
    let input =
        LinkInput { link: LinkKind::Version, main_id: lantern.clone(), extra_type: None, label: Some("4K".into()) };
    assert_eq!(code(kid.attach_item(&kite, &input).await), "forbidden");
    assert_eq!(
        code(
            owner
                .attach_item(
                    &kite,
                    &LinkInput { link: LinkKind::Version, main_id: kite.clone(), extra_type: None, label: None }
                )
                .await
        ),
        "invalid"
    );
    owner.attach_item(&kite, &input).await.unwrap();
    let after = owner.list_items(&list()).await.unwrap();
    assert_eq!((after.total, after.items.len()), (1, 1));
    let main = owner.get_item(&lantern).await.unwrap();
    let copies = main.attached.unwrap();
    assert_eq!((copies.len(), copies[0].id.as_str(), copies[0].label.as_deref()), (1, kite.as_str(), Some("4K")));
    assert!(main.attached_to.is_none());
    assert_eq!(main.source, Some(ItemSourceKind::File));
    assert!(main.disc.is_none());
    // The copy still opens by its own id, and says what it is a copy of.
    let copy = owner.get_item(&kite).await.unwrap();
    assert_eq!(copy.attached_to.map(|v| v.id), Some(lantern.clone()));
    assert!(copy.attached.is_none());
    // Split, then make them copies again from the health page.
    owner.detach_item(&kite).await.unwrap();
    assert_eq!(owner.list_items(&list()).await.unwrap().total, 2);
    let copies = HealthFix { ids: Some(vec![lantern.clone(), kite.clone()]), ..fix(HealthFixAction::Versions) };
    owner.fix_library_health(&copies).await.unwrap();
    assert_eq!(owner.list_items(&list()).await.unwrap().total, 1);
    let one = HealthFix { ids: Some(vec![lantern]), ..fix(HealthFixAction::Versions) };
    assert_eq!(code(owner.fix_library_health(&one).await), "invalid");
}

/// What the films of a scan got for a poster, with the "noPoster" setting at this.
async fn posters_after_a_scan(choice: NoPosterChoice) -> Vec<bool> {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let set = SettingsChange { no_poster: Some(choice), ..Default::default() };
    assert_eq!(owner.change_settings(&set).await.unwrap().no_poster, choice);
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    finished(&owner, &library).await;
    let list = ListItemsQuery { library: Some(library.clone()), ..Default::default() };
    let page = owner.list_items(&list).await.unwrap();
    assert_eq!(page.items.len(), 2);
    page.items.iter().map(|i| i.pictures.as_ref().is_some_and(|p| p.poster.is_some())).collect()
}

#[tokio::test]
async fn a_title_with_no_poster_gets_what_the_setting_says() {
    // Its name made into a poster; or nothing, so apps draw their own. A frame needs FFmpeg, which isn't here.
    assert_eq!(posters_after_a_scan(NoPosterChoice::Title).await, [true, true]);
    assert_eq!(posters_after_a_scan(NoPosterChoice::None).await, [false, false]);
    assert_eq!(posters_after_a_scan(NoPosterChoice::Frame).await, [false, false]);
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    assert_eq!(owner.get_settings().await.unwrap().no_poster, NoPosterChoice::Frame);
}

fn rule(pattern: &str, tags: &[&str]) -> MatchRule {
    MatchRule {
        id: None,
        position: None,
        pattern: pattern.into(),
        lookup: Some("none".into()),
        tags: Some(tags.iter().map(|t| (*t).to_owned()).collect()),
        extra: None,
        enabled: Some(true),
    }
}

#[tokio::test]
async fn naming_rules_are_kept_checked_and_tried_on_the_files_of_a_library() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    let kid = child(&server, &owner).await;
    let ask = GetMatchRulesQuery { library: library.clone() };
    assert!(owner.get_match_rules(&ask).await.unwrap().rules.is_empty());
    assert_eq!(code(kid.get_match_rules(&ask).await), "forbidden");

    // A rule that can't be read is refused, and nothing is kept.
    let bad = MatchRulesInput { library: library.clone(), rules: vec![rule("{nonsense}", &[])] };
    assert_eq!(code(owner.set_match_rules(&bad).await), "invalid");
    assert!(owner.get_match_rules(&ask).await.unwrap().rules.is_empty());
    let odd = MatchRule { extra: Some("blooper".into()), ..rule("{title}", &[]) };
    assert_eq!(
        code(owner.set_match_rules(&MatchRulesInput { library: library.clone(), rules: vec![odd] }).await),
        "invalid"
    );

    // Tried before it is saved: it changes nothing, and says what it would read from each file.
    let rules = vec![rule("{title} ({year})", &["classic", "classic"])];
    let tried =
        owner.try_match_rules(&MatchRulesInput { library: library.clone(), rules: rules.clone() }).await.unwrap();
    assert_eq!(tried.matches.len(), 2);
    assert!(tried.matches.iter().any(|m| m.file == "Kite Flyers (2014).mkv" && m.result.year == Some(2014)));
    assert!(owner.get_match_rules(&ask).await.unwrap().rules.is_empty());

    let kept = owner.set_match_rules(&MatchRulesInput { library: library.clone(), rules }).await.unwrap().rules;
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].tags, Some(vec!["classic".to_owned()]), "a tag once");
    assert!(kept[0].id.is_some());
    assert_eq!(owner.get_match_rules(&ask).await.unwrap().rules, kept);
    assert_eq!(code(owner.get_match_rules(&GetMatchRulesQuery { library: "999".into() }).await), "not_found");
}

#[tokio::test]
async fn listings_networks_and_listening_answer_as_the_old_server_did() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let kid = {
        let folder = tempfile::tempdir().unwrap();
        films(&server, &owner, &folder.path().join("films")).await;
        child(&server, &owner).await
    };
    // Anyone may ask whether listings are on; only an administrator changes them.
    let seen = kid.get_listings().await.unwrap();
    assert!(!seen.enabled && !seen.statements.is_empty() && seen.checking.is_none());
    assert_eq!(owner.get_listings().await.unwrap().checking, Some(false));
    let choice = ListingChoice { enabled: true, region: "NL".into(), accepted: None };
    assert_eq!(code(kid.set_listings(&choice).await), "forbidden");
    assert_eq!(code(owner.set_listings(&choice).await), "invalid", "turning them on asks for the statements first");
    assert_eq!(code(kid.refresh_listings().await), "forbidden");

    let facts = owner.get_networks_refresh().await.unwrap();
    assert!(!facts.running);
    assert_eq!(code(kid.refresh_networks().await), "forbidden");

    // Listening needs a show that is here.
    assert_eq!(code(owner.detect_intros("999", &IntroRequest { season: None }).await), "not_found");
    assert_eq!(code(kid.detect_intros("1", &IntroRequest { season: None }).await), "forbidden");
}

#[tokio::test]
async fn a_scan_asks_the_owners_own_agents() {
    let list = wms_metadata::FixtureFetch::new().status("Kite", 404, "{}").json(
        "films.example.test",
        serde_json::json!({"id": "7", "title": "Paper Lantern", "year": 2011, "overview": "From the club's list."}),
    );
    let server = Server::start_describing(list).await;
    let owner = server.sign_in("owner").await;
    let agent = MetadataAgentInput {
        id: "club".into(),
        name: "Film club".into(),
        url: "http://films.example.test/find?t={title}&y={year}".into(),
        header: None,
        kinds: vec![MetadataAgentKind::Movies],
        enabled: true,
    };
    owner.set_metadata_agents(&MetadataAgentsInput { agents: vec![agent] }).await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    let query = ListItemsQuery { library: Some(library), ..Default::default() };
    let mut told = None;
    for _ in 0..200 {
        let page = owner.list_items(&query).await.unwrap();
        told = page.items.iter().find(|i| i.title == "Paper Lantern").and_then(|i| i.overview.clone());
        if told.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let page = owner.list_items(&query).await.unwrap();
    assert_eq!(told.as_deref(), Some("From the club's list."), "{page:?}");
}

#[tokio::test]
async fn listings_are_turned_on_once_accepted_and_asked_for_in_the_background() {
    let providers =
        serde_json::json!({"results": {"US": {"flatrate": [{"provider_id": 1, "provider_name": "Lantern Plus"}]}}});
    let listed = wms_metadata::FixtureFetch::new()
        .json("Kite", serde_json::json!({"results": []}))
        .json("/movie/11/watch/providers", providers)
        .json(
            "/search/movie",
            serde_json::json!({"results": [{"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01"}]}),
        )
        .json("/search/tv", serde_json::json!({"results": []}))
        .json("/movie/11", serde_json::json!({"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01"}));
    let server = Server::start_describing(listed).await;
    let owner = server.sign_in("owner").await;
    let key = SettingsChange { tmdb_key: Some("a-test-key".into_secret()), ..Default::default() };
    owner.change_settings(&key).await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    films(&server, &owner, &folder.path().join("films")).await;

    let off = owner.get_listings().await.unwrap();
    let yes = ListingChoice { enabled: true, region: "us".into(), accepted: Some(off.statements.clone()) };
    let on = owner.set_listings(&yes).await.unwrap();
    assert!(on.enabled && on.region == "US" && !on.accepted.is_empty(), "{on:?}");
    // A film found is matched after its scan, so it's asked about until it's listed.
    let mut services = Vec::new();
    for _ in 0..200 {
        owner.refresh_listings().await.unwrap();
        services = owner.get_listings().await.unwrap().services;
        if !services.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let page = owner.list_items(&ListItemsQuery::default()).await.unwrap();
    let seen: Vec<_> = services.iter().map(|s| (s.name.as_str(), s.titles)).collect();
    assert_eq!(seen, [("Lantern Plus", 1)], "{page:?}");
    // What was accepted stays accepted: another region, or off, asks for nothing more.
    let there = ListingChoice { enabled: true, region: "NL".into(), accepted: None };
    let moved = owner.set_listings(&there).await.unwrap();
    assert!(moved.enabled && moved.region == "NL" && moved.services.is_empty(), "{moved:?}");
    let none = ListingChoice { enabled: false, region: "NL".into(), accepted: None };
    assert!(!owner.set_listings(&none).await.unwrap().enabled);
}

#[tokio::test]
async fn nfo_files_are_gathered_and_spread_with_counts_and_a_report() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let kid = child(&server, &owner).await;
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path().join("films");
    std::fs::create_dir_all(&dir).unwrap();
    let nfo = dir.join("Paper Lantern (2011).nfo");
    std::fs::write(&nfo, "<movie><title>The Paper Lantern</title><plot>A lamp.</plot></movie>").unwrap();
    // Beside another program's file, nothing is saved unless somebody chose it.
    owner.change_settings(&SettingsChange { save_metadata: Some(true), ..Default::default() }).await.unwrap();
    let library = films(&server, &owner, &dir).await;

    let of_library = GetConvertCountsQuery { libraries: Some(library.clone()) };
    assert_eq!(code(kid.get_convert_counts(&of_library).await), "forbidden");
    let wrong = GetConvertCountsQuery { libraries: Some("one".into()) };
    assert_eq!(code(owner.get_convert_counts(&wrong).await), "bad_libraries");
    let before = owner.get_convert_counts(&of_library).await.unwrap();
    assert_eq!((before.counts.titles, before.counts.with_nfo, before.counts.with_info), (2, 1, 0));
    assert!(before.can_write && before.save_metadata);

    let start = |direction: &str| ConvertStart {
        direction: direction.into(),
        libraries: Some(vec![library.clone()]),
        subtitles: None,
        previews: None,
        unsure_previews: None,
        retire: None,
        format: Some("wittyinfo".into()),
    };
    assert_eq!(code(kid.convert_wittyinfo(&start("gather")).await), "forbidden");
    assert_eq!(code(owner.convert_wittyinfo(&start("sideways")).await), "bad_direction");
    let odd = ConvertStart { format: Some("zip".into()), ..start("gather") };
    assert_eq!(code(owner.convert_wittyinfo(&odd).await), "bad_format");
    let report = async |task: &str| {
        for _ in 0..200 {
            if let Ok(report) = owner.get_convert_report(&GetConvertReportQuery { task: task.into() }).await {
                return report;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the conversion left no report");
    };
    let started = owner.convert_wittyinfo(&start("gather")).await.unwrap();
    assert_eq!((started.libraries.as_slice(), started.format.as_str()), ([library.clone()].as_slice(), "wittyinfo"));
    let gathered = report(&started.task).await;
    assert_eq!((gathered.titles_converted, gathered.failed), (1, 0), "{gathered:?}");
    assert!(dir.join("Paper Lantern (2011).wittyinfo").is_file());
    assert_eq!(owner.get_convert_counts(&of_library).await.unwrap().counts.with_info, 1);

    // And back out again, which writes beside the media: only with that turned on.
    std::fs::remove_file(&nfo).unwrap();
    let saving = |on| SettingsChange { save_metadata: Some(on), ..Default::default() };
    owner.change_settings(&saving(false)).await.unwrap();
    assert_eq!(code(owner.convert_wittyinfo(&start("spread")).await), "saving_off");
    owner.change_settings(&saving(true)).await.unwrap();
    let started = owner.convert_wittyinfo(&start("spread")).await.unwrap();
    assert_eq!(report(&started.task).await.failed, 0);
    assert!(std::fs::read_to_string(&nfo).unwrap().contains("The Paper Lantern"));
    // A run that never was has no report.
    assert_eq!(code(owner.get_convert_report(&GetConvertReportQuery { task: "999".into() }).await), "not_found");
}

#[tokio::test]
async fn the_metadata_folder_is_written_in_the_background_and_read_back_as_no_change() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let kid = child(&server, &owner).await;
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    assert_eq!(code(kid.get_metadata_folder().await), "forbidden");
    assert_eq!(owner.get_metadata_folder().await.unwrap().files, 0);

    let started = owner.export_metadata_folder(&MetaExportRequest { library: Some(library) }).await.unwrap();
    assert!(started.running || started.result.is_some());
    let mut job = owner.get_metadata_folder().await.unwrap();
    for _ in 0..200 {
        if !job.job.running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        job = owner.get_metadata_folder().await.unwrap();
    }
    assert!(!job.job.running, "the export ended");
    assert_eq!(job.job.error, None);
    assert_eq!(job.job.result.as_ref().map(|r| r.written), Some(2), "a file for each film");
    assert_eq!(job.files, 2);
    assert!(!job.layout.is_empty());

    // What was just written reads back as nothing to change, and applying it saves nothing.
    let preview = owner.preview_metadata_folder().await.unwrap();
    assert_eq!((preview.changes.len(), preview.total, preview.unchanged), (0, 0, 2));
    let applied = owner.apply_metadata_folder().await.unwrap();
    assert_eq!((applied.applied, applied.batch.as_str()), (0, ""));
    assert_eq!(code(kid.preview_metadata_folder().await), "forbidden");
}

#[tokio::test]
async fn music_links_answer_for_any_title_and_only_the_owner_edits_them() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let kid = child(&server, &owner).await;
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    let query = ListItemsQuery { library: Some(library), ..Default::default() };
    let film = owner.list_items(&query).await.unwrap().items[0].id.clone();

    // A film is neither a song nor a video of a music library: it has no links, and nobody is told otherwise.
    let links = owner.get_music_links(&film).await.unwrap();
    assert_eq!((links.role.as_str(), links.can_edit, links.tied.len(), links.suggested.len()), ("", true, 0, 0));
    assert_eq!(code(kid.get_music_links(&film).await), "not_found", "what a child may not see is not there");
    assert_eq!(code(kid.get_music_suggestions(&GetMusicSuggestionsQuery::default()).await), "forbidden");
    assert!(owner.get_music_suggestions(&GetMusicSuggestionsQuery::default()).await.unwrap().links.is_empty());
    let videos = owner.list_music_videos(&ListMusicVideosQuery::default()).await.unwrap();
    assert!(videos.videos.is_empty() && !videos.more, "a film is no music video");
    let round = owner.match_music().await.unwrap();
    assert_eq!((round.tied, round.suggested), (0, 0));

    // Nothing but a song and a music video can be tied.
    let tie = MusicTie { song_id: film.clone(), video_id: film.clone(), sync_ms: None, no_sync: None };
    assert_eq!(code(owner.tie_music(&tie).await), "invalid");
    assert_eq!(code(kid.tie_music(&tie).await), "forbidden");
    assert_eq!(code(owner.get_music_candidates(&film, &GetMusicCandidatesQuery::default()).await), "invalid");
}

#[tokio::test]
async fn a_wittyinfo_is_edited_written_beside_the_media_or_kept_when_that_is_not_allowed() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let kid = child(&server, &owner).await;
    let folder = tempfile::tempdir().unwrap();
    let films_dir = folder.path().join("films");
    let library = films(&server, &owner, &films_dir).await;
    let query = ListItemsQuery { library: Some(library.clone()), ..Default::default() };
    let film =
        owner.list_items(&query).await.unwrap().items.iter().find(|i| i.title == "Paper Lantern").unwrap().id.clone();
    let beside = films_dir.join("Paper Lantern (2011).wittyinfo");
    let none = GetWittyinfoQuery::default();

    // Nothing yet: where it would go, and that an edit is written there.
    let empty = owner.get_wittyinfo("item", &film, &none).await.unwrap();
    assert!(empty.info.is_none() && empty.origin.is_empty() && empty.can_write && !empty.file_found);
    assert!(empty.path.as_deref().is_some_and(|p| p.ends_with("Paper Lantern (2011).wittyinfo")));
    assert_eq!(code(kid.get_wittyinfo("item", &film, &none).await), "forbidden");
    assert_eq!(code(owner.get_wittyinfo("album", &film, &none).await), "not_found");

    // An edit is written beside the media, checked, with an id on each time and who saved it.
    let manifest = serde_json::json!({
        "format": "wittyinfo", "version": 2, "scope": "item",
        "segments": [{"id": "s1", "type": "intro", "start": 10, "end": "1:30"}],
        "details": {"title": "The Paper Lantern"}
    });
    let edit = WittyInfoEdit { info: manifest.as_object().unwrap().clone() };
    let saved = owner.put_wittyinfo("item", &film, &PutWittyinfoQuery::default(), &edit).await.unwrap();
    assert_eq!(saved.origin, "file");
    assert!(beside.is_file(), "written beside the media");
    let info = saved.info.unwrap();
    assert_eq!(info["segments"][0]["type"], "intro");
    let makers = info["record"]["makers"].as_array().unwrap();
    assert!(makers.iter().any(|m| m["name"] == "WittyMediaServer" && m["kind"] == "program"), "{makers:?}");
    assert!(makers.iter().all(|m| m["kind"] == "program"), "nobody's account is named: {makers:?}");
    let bad = serde_json::json!({"format": "wittyinfo", "version": 2, "segments": [{"type": "intro", "start": 50, "end": 5}]});
    let bad = WittyInfoEdit { info: bad.as_object().unwrap().clone() };
    assert_eq!(code(owner.put_wittyinfo("item", &film, &PutWittyinfoQuery::default(), &bad).await), "invalid");

    // Pictures and subtitles ride along in the file.
    let with_poster = owner
        .put_wittyinfo_image("item", &film, "poster", &PutWittyinfoImageQuery::default(), "image/png", png())
        .await
        .unwrap();
    assert_eq!(with_poster.info.unwrap()["pictures"][0]["file"], "images/poster.png");
    assert!(with_poster.files.iter().any(|f| f.name == "images/poster.png" && f.url.is_some()));
    assert_eq!(
        code(
            owner
                .put_wittyinfo_image(
                    "item",
                    &film,
                    "wallpaper",
                    &PutWittyinfoImageQuery::default(),
                    "image/png",
                    Bytes::from_static(b"x")
                )
                .await
        ),
        "invalid"
    );
    let with_sub = owner
        .put_wittyinfo_subtitle(
            "item",
            &film,
            "de.srt",
            &PutWittyinfoSubtitleQuery { language: Some("de".into()), ..Default::default() },
            "application/octet-stream",
            Bytes::from_static(b"1\n"),
        )
        .await
        .unwrap();
    assert!(with_sub.files.iter().any(|f| f.name == "subtitles/de.srt"));
    let gone =
        owner.delete_wittyinfo_image("item", &film, "poster", &DeleteWittyinfoImageQuery::default()).await.unwrap();
    assert!(!gone.files.iter().any(|f| f.name.starts_with("images/")));

    // A library nothing may be written into keeps the edit with the server, and leaves the file as it was.
    let before = std::fs::read(&beside).unwrap();
    owner.set_library_read_only(&library, &ReadOnlyChoice { read_only: true }).await.unwrap();
    let kept = owner.put_wittyinfo("item", &film, &PutWittyinfoQuery::default(), &edit).await.unwrap();
    assert_eq!((kept.origin.as_str(), kept.can_write), ("stored", false));
    assert_eq!(std::fs::read(&beside).unwrap(), before);
    assert_eq!(
        code(
            owner
                .delete_wittyinfo("item", &film, &DeleteWittyinfoQuery { file: Some(true), ..Default::default() })
                .await
        ),
        "conflict"
    );
    let back = owner.delete_wittyinfo("item", &film, &DeleteWittyinfoQuery::default()).await.unwrap();
    assert_eq!(back.origin, "file", "the server's copy forgotten, the file beside the media is in use again");
    owner.set_library_read_only(&library, &ReadOnlyChoice { read_only: false }).await.unwrap();

    // Forgetting with the file moves it out of the way.
    owner
        .delete_wittyinfo("item", &film, &DeleteWittyinfoQuery { file: Some(true), ..Default::default() })
        .await
        .unwrap();
    assert!(!beside.exists() && films_dir.join("Paper Lantern (2011).wittyinfo.bak").is_file());

    // A file made elsewhere is imported as it is, another cut can be used anyway, and a picture can be shown first.
    let old = Bytes::from(std::fs::read(films_dir.join("Paper Lantern (2011).wittyinfo.bak")).unwrap());
    let imported = owner
        .import_wittyinfo("item", &film, &ImportWittyinfoQuery::default(), "application/octet-stream", old)
        .await
        .unwrap();
    assert_eq!(imported.origin, "file");
    assert!(beside.is_file());
    assert_eq!(
        code(
            owner
                .import_wittyinfo(
                    "item",
                    &film,
                    &ImportWittyinfoQuery::default(),
                    "application/octet-stream",
                    Bytes::from_static(b"nonsense")
                )
                .await
        ),
        "invalid"
    );
    assert!(
        owner
            .use_wittyinfo_anyway("item", &film, &UseWittyinfoAnywayQuery::default(), &WittyInfoForce { r#use: true })
            .await
            .unwrap()
            .force
    );
    let add = PutWittyinfoImageQuery { add: Some(true), ..Default::default() };
    owner
        .put_wittyinfo_image("item", &film, "poster", &PutWittyinfoImageQuery::default(), "image/png", png())
        .await
        .unwrap();
    let two = owner.put_wittyinfo_image("item", &film, "poster", &add, "image/png", png()).await.unwrap();
    assert_eq!(posters(two.info), ["images/poster.png", "images/poster-2.png"]);
    let first = owner
        .show_wittyinfo_image_first(
            "item",
            &film,
            "poster",
            &ShowWittyinfoImageFirstQuery { season: None, name: "images/poster-2.png".into() },
        )
        .await
        .unwrap();
    assert_eq!(posters(first.info)[0], "images/poster-2.png");
}

/// A small real picture.
fn png() -> Bytes {
    let img = image::RgbaImage::from_pixel(6, 9, image::Rgba([20, 120, 200, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    Bytes::from(out.into_inner())
}

/// The files of a manifest's posters, in order.
fn posters(info: Option<serde_json::Map<String, serde_json::Value>>) -> Vec<String> {
    let info = info.unwrap_or_default();
    let list = info.get("pictures").and_then(|p| p.as_array()).cloned().unwrap_or_default();
    list.iter().filter(|p| p["role"] == "poster").filter_map(|p| p["file"].as_str().map(str::to_owned)).collect()
}

/// Waits until a library's scan is in a state.
async fn in_state(client: &Client<Wire>, library: &str, state: ScanState) {
    for _ in 0..200 {
        if client.get_scan(library).await.unwrap().state == state {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the scan never was {state:?}");
}

async fn titles(client: &Client<Wire>, library: &str) -> usize {
    let query = ListItemsQuery { library: Some(library.to_owned()), ..ListItemsQuery::default() };
    client.list_items(&query).await.unwrap().items.len()
}

#[tokio::test]
async fn an_administrator_pauses_resumes_and_cancels_a_scan() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let films_folder = folder.path().join("films");
    let library = films(&server, &owner, &films_folder).await;
    let kid = child(&server, &owner).await;
    // With no scan there is nothing to steer.
    assert_eq!(code(owner.pause_scan(&library).await), "conflict");
    assert_eq!(code(owner.resume_scan(&library).await), "conflict");
    assert_eq!(code(owner.cancel_scan(&library).await), "conflict");
    assert_eq!(code(owner.pause_scan("999").await), "not_found");
    let add = |name: &str| std::fs::File::create(films_folder.join(name)).unwrap().set_len(6 * 1024 * 1024).unwrap();

    // Every scan waits while this is held, so that one can be caught before its first file.
    let held = server.app.scanner().hold().await;
    add("Tin Boat (2016).mkv");
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    assert_eq!(code(kid.pause_scan(&library).await), "forbidden");
    assert_eq!(code(kid.resume_scan(&library).await), "forbidden");
    assert_eq!(code(kid.cancel_scan(&library).await), "forbidden");
    assert!(owner.pause_scan(&library).await.unwrap().scanning);
    drop(held);
    in_state(&owner, &library, ScanState::Paused).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(titles(&owner, &library).await, 2, "a paused scan reads nothing");
    owner.resume_scan(&library).await.unwrap();
    finished(&owner, &library).await;
    assert_eq!(titles(&owner, &library).await, 3);

    let held = server.app.scanner().hold().await;
    add("Glass Orchard (2018).mkv");
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    owner.cancel_scan(&library).await.unwrap();
    let ended = finished(&owner, &library).await;
    assert!(ended.result.unwrap().contains("canceled"));
    drop(held);
    assert_eq!(titles(&owner, &library).await, 3);
    assert_eq!(code(owner.cancel_scan(&library).await), "conflict");

    // Taking the library off the server ends its scan, paused or not.
    let held = server.app.scanner().hold().await;
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    owner.delete_library(&library).await.unwrap();
    let id = library.parse().unwrap();
    for _ in 0..200 {
        if !server.app.scanner().running(id) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!server.app.scanner().running(id));
    drop(held);
    assert!(films_folder.join("Glass Orchard (2018).mkv").is_file(), "the files stay");
}

/// Waits until the search for suggested matches has ended.
async fn suggested(client: &Client<Wire>) -> SuggestRun {
    for _ in 0..200 {
        let run = client.get_suggesting().await.unwrap();
        if !run.running {
            return run;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the search did not end");
}

#[tokio::test]
async fn an_administrator_starts_stops_and_follows_the_search_for_suggested_matches() {
    let server = Server::start_describing(lantern_services()).await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    let kid = child(&server, &owner).await;
    // The titles were read with no key, so none is matched.
    server.keep_key().await;
    let all = SuggestRequest { library: None };
    assert_eq!(code(kid.start_suggesting(&all).await), "forbidden");
    assert_eq!(code(kid.get_suggesting().await), "forbidden");
    assert_eq!(code(kid.stop_suggesting().await), "forbidden");
    let missing = SuggestRequest { library: Some("999".into()) };
    assert_eq!(code(owner.start_suggesting(&missing).await), "not_found");
    let idle = owner.get_suggesting().await.unwrap();
    assert!(!idle.running && idle.total == 0, "{idle:?}");

    // Held before it begins: a second one is refused, and it can be stopped.
    let gate = server.app.hold_suggestions();
    let one = SuggestRequest { library: Some(library.clone()) };
    let started = owner.start_suggesting(&one).await.unwrap();
    assert!(started.running);
    assert_eq!(started.library.as_deref(), Some(library.as_str()));
    assert_eq!(code(owner.start_suggesting(&all).await), "conflict");
    owner.stop_suggesting().await.unwrap();
    gate.notify_one();
    let stopped = suggested(&owner).await;
    assert_eq!((stopped.done, stopped.found), (0, 0), "{stopped:?}");
    let id: i64 = library.parse().unwrap();
    assert_eq!(server.library.suggestion_count(id).await.unwrap(), 0);

    // Let go straight away, it covers every library and keeps what it found.
    let gate = server.app.hold_suggestions();
    gate.notify_one();
    let mut again = owner.start_suggesting(&all).await;
    for _ in 0..100 {
        if again.is_ok() {
            break;
        }
        // The stopped run's task may still be being written down.
        tokio::time::sleep(Duration::from_millis(20)).await;
        again = owner.start_suggesting(&all).await;
    }
    assert_eq!(again.unwrap().library, None);
    let done = suggested(&owner).await;
    assert_eq!((done.done, done.total, done.found), (2, 2, 2), "{done:?}");
    assert!(server.library.suggestion_count(id).await.unwrap() >= 2);
}

/// What an account was told of one kind, newest first: title, body and link.
async fn told(server: &Server, name: &'static str, kind: wms_notify::Kind) -> Vec<(String, String, String)> {
    let id = server
        .db
        .read(move |c| {
            c.query_row("SELECT id FROM accounts WHERE name = ?1", [name], |r| r.get::<_, i64>(0))
                .map_err(wms_db::Error::from)
        })
        .await
        .unwrap();
    let all = wms_notify::Notifications::new(server.db.clone()).list(id, 0, 100).await.unwrap();
    let all = all.into_iter().map(|n| n.said(&wms_words::Words::of("en")));
    all.filter(|n| n.kind == kind).map(|n| (n.title, n.body, n.link)).collect()
}

#[tokio::test]
async fn new_episodes_are_told_to_who_may_open_the_show_and_failed_scans_to_administrators() {
    use wms_notify::Kind::{Episodes, Scans};
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let _little = child(&server, &owner).await;
    for (name, role) in [("Sam", Role::Adult), ("Visitor", Role::Guest)] {
        let account = NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None };
        owner.create_account(&account).await.unwrap();
    }
    let root = tempfile::tempdir().unwrap();
    let season = root.path().join("Moon Garden").join("Season 1");
    std::fs::create_dir_all(&season).unwrap();
    let add = |episode: &str| {
        let file = std::fs::File::create(season.join(format!("Moon Garden {episode}.mkv"))).unwrap();
        file.set_len(6 * 1024 * 1024).unwrap();
    };
    add("S01E01");
    let input = LibraryInput {
        name: "Shows".into(),
        kind: LibraryKind::Shows,
        folders: vec![root.path().to_string_lossy().into_owned()],
    };
    let library = owner.create_library(&input).await.unwrap().id;
    finished(&owner, &library).await;
    assert!(told(&server, "Sam", Episodes).await.is_empty(), "a first scan finds everything, which is no news");

    // Scans again, and waits for the one asked for rather than the one before.
    let again = async || {
        owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        finished(&owner, &library).await
    };
    add("S01E02");
    again().await;
    let sam = told(&server, "Sam", Episodes).await;
    let scan = owner.get_scan(&library).await.unwrap();
    assert_eq!(sam.len(), 1, "{sam:?} {scan:?}");
    assert_eq!(sam[0].0, "New episode of Moon Garden");
    assert!(sam[0].1.starts_with("S1 E2") && sam[0].2.starts_with("/show/"), "{sam:?}");
    assert_eq!(told(&server, "owner", Episodes).await.len(), 1);
    assert!(told(&server, "Little", Episodes).await.is_empty(), "the show isn't for their age");
    assert!(told(&server, "Visitor", Episodes).await.is_empty(), "guests are told nothing");

    again().await;
    assert_eq!(told(&server, "Sam", Episodes).await.len(), 1, "nothing new, nothing said");
    add("S01E03");
    add("S01E04");
    again().await;
    // The notice of the second episode is still unread, so these two join it.
    let sam = told(&server, "Sam", Episodes).await;
    assert_eq!((sam.len(), sam[0].0.as_str()), (1, "3 new episodes of Moon Garden"), "{sam:?}");

    server
        .db
        .write(|tx| tx.execute_batch("ALTER TABLE media_files RENAME TO gone").map_err(wms_db::Error::from))
        .await
        .unwrap();
    again().await;
    let mut failed = Vec::new();
    for _ in 0..100 {
        failed = told(&server, "owner", Scans).await;
        if !failed.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].0, "The scan of Shows failed");
    assert!(!failed[0].1.is_empty());
    assert!(told(&server, "Sam", Scans).await.is_empty());
}

/// Waits until a task has ended.
async fn task_ended(client: &Client<Wire>, id: &str) -> Task {
    for _ in 0..200 {
        let task = client.get_task(id).await.unwrap();
        if task.state != TaskState::Running {
            return task;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the task did not end");
}

/// The scan of a library that is in the list of tasks as running.
async fn running_scan(client: &Client<Wire>) -> Option<Task> {
    let tasks = client.list_tasks().await.unwrap().tasks;
    tasks.into_iter().find(|t| t.kind == "scan" && t.state == TaskState::Running)
}

#[tokio::test]
async fn a_scan_is_a_task_that_is_cancelled_and_started_again() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    let kid = child(&server, &owner).await;
    let me = owner.get_me().await.unwrap().id;

    // Adding the library scanned it, which the server did by itself: its task is in the history, with what it did.
    let first = owner.list_tasks().await.unwrap().tasks.into_iter().find(|t| t.kind == "scan").unwrap();
    let first = task_ended(&owner, &first.id).await;
    assert_eq!((first.state, first.title.as_str(), first.by), (TaskState::Done, "Scanning Films", None));
    assert_eq!(first.library.as_ref().map(|l| (l.id.as_str(), l.name.as_str())), Some((library.as_str(), "Films")));
    assert!(first.detail.is_some_and(|d| d.contains('2')) && !first.can_retry && !first.admin_only);

    // Every scan waits while this is held, so that one can be caught before its first file.
    let held = server.app.scanner().hold().await;
    owner.start_scan(&library, &ScanRequest { mode: Some(ScanMode::Full) }).await.unwrap();
    let scan = running_scan(&owner).await.expect("the scan is a task");
    assert_eq!((scan.title.as_str(), scan.by.as_deref()), ("Full rescan of Films", Some(me.as_str())));
    for _ in 0..100 {
        if owner.get_task(&scan.id).await.unwrap().detail.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(owner.get_task(&scan.id).await.unwrap().detail.as_deref(), Some("Waiting for its turn"));
    // Where the owner lets everyone see tasks, someone who may open the library sees that it is scanned, not who asked
    // for it, and may not touch it.
    let everyone = SettingsChange { activity_viewers: Some(ActivityViewers::Everyone), ..Default::default() };
    owner.change_settings(&everyone).await.unwrap();
    let seen = running_scan(&kid).await.expect("the library is theirs to see");
    assert_eq!((seen.id.as_str(), seen.by, seen.detail), (scan.id.as_str(), None, None));
    assert_eq!(code(kid.cancel_task(&scan.id).await), "forbidden");
    assert_eq!(code(kid.retry_task(&scan.id).await), "forbidden");
    assert_eq!(code(owner.retry_task(&scan.id).await), "conflict", "it is still running");

    // Stopping the task is cancelling the scan.
    owner.cancel_task(&scan.id).await.unwrap();
    let ended = task_ended(&owner, &scan.id).await;
    assert_eq!((ended.state, ended.can_retry), (TaskState::Cancelled, true));
    assert!(finished(&owner, &library).await.result.unwrap().contains("canceled"));
    assert_eq!(code(owner.cancel_task(&scan.id).await), "conflict");

    // Again: the same library and the same kind of scan, for whoever asked this time. The scan's own route pauses it.
    let again = owner.retry_task(&scan.id).await.unwrap();
    assert_ne!(again.id, scan.id);
    assert_eq!((again.title.as_str(), again.by.as_deref()), ("Full rescan of Films", Some(me.as_str())));
    assert_eq!(code(owner.retry_task(&scan.id).await), "conflict", "that library is being scanned already");
    owner.pause_scan(&library).await.unwrap();
    drop(held);
    in_state(&owner, &library, ScanState::Paused).await;
    assert_eq!(owner.get_task(&again.id).await.unwrap().detail.as_deref(), Some("Paused"));
    let paused = owner.get_task(&again.id).await.unwrap();
    assert_eq!((paused.state, paused.can_pause), (TaskState::Paused, true), "the task says so, whichever way it was");
    owner.resume_scan(&library).await.unwrap();
    let done = task_ended(&owner, &again.id).await;
    assert_eq!((done.state, done.unit.as_deref(), done.can_retry), (TaskState::Done, Some("files"), false));
    assert_eq!(code(owner.retry_task(&done.id).await), "conflict", "there is nothing to do again");

    // The route that cancels a scan ends its task too, and who may not open the library sees none of this.
    let held = server.app.scanner().hold().await;
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    let scan = running_scan(&owner).await.unwrap();
    owner.cancel_scan(&library).await.unwrap();
    assert_eq!(task_ended(&owner, &scan.id).await.state, TaskState::Cancelled);
    drop(held);
    let kid_id = kid.get_me().await.unwrap().id;
    let none = Limits { library_ids: Some(vec![]), ..owner.get_limits(&kid_id).await.unwrap() };
    owner.set_limits(&kid_id, &none).await.unwrap();
    assert!(kid.list_tasks().await.unwrap().tasks.is_empty());
    assert_eq!(code(kid.get_task(&scan.id).await), "not_found");

    assert_eq!(code(owner.retry_task("9999").await), "not_found");
    assert_eq!(code(owner.cancel_task("9999").await), "not_found");
}

/// Pausing a scan's task is pausing the scan.
#[tokio::test]
async fn a_scan_is_paused_and_goes_on_from_its_task() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    let held = server.app.scanner().hold().await;
    owner.start_scan(&library, &ScanRequest { mode: Some(ScanMode::Full) }).await.unwrap();
    let scan = running_scan(&owner).await.expect("the scan is a task");
    assert!(scan.can_pause);
    assert_eq!(code(owner.resume_task(&scan.id).await), "conflict", "it isn't paused");
    assert_eq!(owner.pause_task(&scan.id).await.unwrap().state, TaskState::Paused);
    drop(held);
    in_state(&owner, &library, ScanState::Paused).await;
    let paused = owner.get_task(&scan.id).await.unwrap();
    assert_eq!((paused.state, paused.detail.as_deref()), (TaskState::Paused, Some("Paused")));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(owner.get_task(&scan.id).await.unwrap(), paused, "nothing is done meanwhile");
    assert_eq!(owner.resume_task(&scan.id).await.unwrap().state, TaskState::Running);
    let done = task_ended(&owner, &scan.id).await;
    assert_eq!((done.state, done.can_pause), (TaskState::Done, false));
    assert_eq!(code(owner.pause_task(&scan.id).await), "conflict", "it is over");

    // One that is paused can be stopped.
    let held = server.app.scanner().hold().await;
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    let scan = running_scan(&owner).await.unwrap();
    owner.pause_task(&scan.id).await.unwrap();
    drop(held);
    in_state(&owner, &library, ScanState::Paused).await;
    owner.cancel_task(&scan.id).await.unwrap();
    in_state(&owner, &library, ScanState::Idle).await;
    assert_eq!(task_ended(&owner, &scan.id).await.state, TaskState::Cancelled);
}

#[tokio::test]
async fn a_scan_says_how_many_files_it_has_done() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let films_folder = folder.path().join("films");
    let library = films(&server, &owner, &films_folder).await;
    for n in 0..30 {
        let name = format!("Made Film {n} (2015).mkv");
        std::fs::File::create(films_folder.join(name)).unwrap().set_len(6 * 1024 * 1024).unwrap();
    }
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    let scan = owner.list_tasks().await.unwrap().tasks.into_iter().find(|t| t.kind == "scan").unwrap();
    let done = task_ended(&owner, &scan.id).await;
    assert_eq!((done.state, done.unit.as_deref()), (TaskState::Done, Some("files")));
    assert!(done.detail.is_some_and(|d| d.contains("32")), "what it did, in a sentence");
    assert!(done.done.is_some_and(|n| n > 0), "{:?}", done.done);
}

#[cfg(unix)]
#[tokio::test]
async fn episodes_are_listened_to_one_run_at_a_time_and_a_cancelled_run_leaves_the_next_free() {
    let Ok(mut tools) = wms_media::Tools::locate(wms_media::Locate::from_env()).await else { return };
    // An FFmpeg that waits to be let go before it hears an episode, says which it was given, and can read none.
    let bin = tempfile::tempdir().unwrap();
    let (log, go) = (bin.path().join("heard"), bin.path().join("go"));
    tools.ffmpeg = bin.path().join("ffmpeg");
    wms_media::proc::write_program(
        &tools.ffmpeg,
        &format!(
            "#!/bin/sh\ncase \"$*\" in *5512*) echo \"$*\" >> '{}'; n=0; while [ ! -e '{}' ] && [ $n -lt 600 ]; do sleep 0.05; n=$((n+1)); done;; esac\nexit 1\n",
            log.display(),
            go.display()
        ),
    )
    .unwrap();
    let server = Server::start_describing_with(wms_metadata::FixtureFetch::default(), Some(tools)).await;
    let owner = server.sign_in("owner").await;
    let listen = |on: bool| SettingsChange { find_credits: Some(on), ..Default::default() };
    assert!(!owner.change_settings(&listen(false)).await.unwrap().find_credits);

    let folder = tempfile::tempdir().unwrap();
    let season = folder.path().join("Harbour Tales").join("Season 1");
    std::fs::create_dir_all(&season).unwrap();
    let episode = |n: u32| {
        let file = std::fs::File::create(season.join(format!("Harbour Tales S01E0{n}.mkv"))).unwrap();
        file.set_len(6 * 1024 * 1024).unwrap();
    };
    episode(1);
    episode(2);
    let folders = vec![folder.path().to_string_lossy().into_owned()];
    let library = LibraryInput { name: "Shows".into(), kind: LibraryKind::Shows, folders };
    let library = owner.create_library(&library).await.unwrap().id;
    finished(&owner, &library).await;
    let query = ListItemsQuery { library: Some(library.clone()), ..Default::default() };
    let show = owner.list_items(&query).await.unwrap().items[0].id.clone();
    let heard = || std::fs::read_to_string(&log).unwrap_or_default();
    let until = async |what: &str, done: &dyn Fn() -> bool| {
        for _ in 0..600 {
            if done() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("{what}");
    };
    let ended = async || {
        for _ in 0..600 {
            let tasks = owner.list_tasks().await.unwrap().tasks;
            let task = tasks.into_iter().find(|t| t.kind == "intros").unwrap();
            if task.state != TaskState::Running {
                return task;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the run did not end");
    };

    let all = IntroRequest { season: None };
    let started = owner.detect_intros(&show, &all).await.unwrap();
    assert_eq!((started.episodes, started.seasons), (2, 1));
    until("nothing was listened to", &|| !heard().is_empty()).await;
    assert_eq!(code(owner.detect_intros(&show, &all).await), "conflict", "one run at a time");
    let running = owner.list_tasks().await.unwrap().tasks.into_iter().find(|t| t.kind == "intros").unwrap();
    owner.cancel_task(&running.id).await.unwrap();
    std::fs::write(&go, "").unwrap();
    assert_eq!(ended().await.state, TaskState::Cancelled);

    // Another run starts as if nothing happened, and episodes that can't be read don't end it.
    owner.detect_intros(&show, &all).await.unwrap();
    let task = ended().await;
    assert_eq!(task.state, TaskState::Done, "{task:?}");
    assert!(task.detail.as_deref().is_some_and(|d| d.starts_with("2 episodes heard")), "{task:?}");

    // With the setting on, a scan that finds a new episode has it listened to.
    owner.change_settings(&listen(true)).await.unwrap();
    assert!(!heard().contains("S01E03"));
    episode(3);
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    until("the new episode was not listened to", &|| heard().contains("S01E03")).await;
}

#[tokio::test]
async fn where_a_title_can_be_watched_is_answered_for_what_a_viewer_may_see() {
    let services = serde_json::json!({"results": {"US": {"link": "https://www.themoviedb.org/movie/77/watch",
        "flatrate": [{"provider_id": 1, "provider_name": "Kite Plus", "display_priority": 1}],
        "rent": [{"provider_id": 2, "provider_name": "Shop", "display_priority": 2}]}}});
    let fetch = wms_metadata::FixtureFetch::default().json("/movie/77/watch/providers", services);
    let server = Server::start_describing(fetch).await;
    let owner = server.sign_in("owner").await;
    let kid = child(&server, &owner).await;
    let folder = tempfile::tempdir().unwrap();
    let library = films(&server, &owner, &folder.path().join("films")).await;
    let query = ListItemsQuery { library: Some(library), ..Default::default() };
    let film = owner.list_items(&query).await.unwrap().items[0].id.clone();
    let here = GetWatchOffersQuery::default();
    let by_number = |n: &str| FindWatchOffersQuery { tmdb_id: n.into(), show: None, region: None };

    // Listings are off: what is here is still said.
    let got = owner.get_watch_offers(&film, &here).await.unwrap();
    assert_eq!((got.reason, got.groups.len()), (Some(WatchReason::Off), 0));
    assert_eq!(got.here.unwrap().item_id, film);
    assert_eq!(code(kid.get_watch_offers(&film, &here).await), "not_found", "what a child may not see is not there");

    let key = SettingsChange { tmdb_key: Some("a-key-for-the-test".into_secret()), ..Default::default() };
    owner.change_settings(&key).await.unwrap();
    let accepted = Some(owner.get_listings().await.unwrap().statements);
    owner.set_listings(&ListingChoice { enabled: true, region: "US".into(), accepted }).await.unwrap();
    let got = owner.find_watch_offers(&by_number("77")).await.unwrap();
    let kinds: Vec<_> = got.groups.iter().map(|g| (g.kind, g.services[0].name.as_str())).collect();
    assert_eq!(kinds, [(WatchKind::Subscription, "Kite Plus"), (WatchKind::Rent, "Shop")]);
    assert!(got.here.is_none() && got.reason.is_none() && got.credit.is_some());
    assert_eq!(code(owner.find_watch_offers(&by_number("7x")).await), "invalid");
}

#[tokio::test]
async fn an_owner_names_chapters_in_a_home_video() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let kid = child(&server, &owner).await;
    let folder = tempfile::tempdir().unwrap();
    std::fs::File::create(folder.path().join("Garden party.mp4")).unwrap().set_len(6 * 1024 * 1024).unwrap();
    let input = LibraryInput {
        name: "Home videos".into(),
        kind: LibraryKind::Videos,
        folders: vec![folder.path().to_string_lossy().into_owned()],
    };
    let library = owner.create_library(&input).await.unwrap().id;
    finished(&owner, &library).await;
    let query = ListItemsQuery { library: Some(library), ..Default::default() };
    let video = owner.list_items(&query).await.unwrap().items.remove(0).id;
    // Filed as a film: the web app goes by the library's kind to call the editor "Chapters".
    let item = owner.get_item(&video).await.unwrap();
    assert_eq!((item.kind, item.library_kind), (ItemKind::Movie, Some(LibraryKind::Videos)));

    let manifest = serde_json::json!({"format": "wittyinfo", "version": 2, "scope": "item",
        "chapters": [{"id": "c1", "title": "The cake", "start": 65}]});
    let edit = WittyInfoEdit { info: manifest.as_object().unwrap().clone() };
    let refused = kid.put_wittyinfo("item", &video, &PutWittyinfoQuery::default(), &edit).await;
    assert_eq!(code(refused), "forbidden");
    let saved = owner.put_wittyinfo("item", &video, &PutWittyinfoQuery::default(), &edit).await.unwrap();
    assert_eq!(saved.info.unwrap()["chapters"][0]["title"], "The cake");
    let played = server.library.wittyinfo_playback(video.parse().unwrap()).await.unwrap();
    assert_eq!(played.scenes.len(), 1);
    assert_eq!(played.scenes[0].title, "The cake");
}
