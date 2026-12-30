// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! WittyDiagnoser through the same typed client the apps use: picking a disc, storage checks chosen by id, disc checks
//! by a module (a fake one here), and the jobs and reports.

#![allow(clippy::unwrap_used)]

mod support;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use http::StatusCode;
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};
use wms_diag::{
    diagnoser::{Claim, DiscCheckers, DiscFailure, DiscKind, DiscOptions, DiscPath, NoCheckers},
    storage::{Finding, JobCtx, Severity},
};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

fn detail<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.detail.unwrap_or_default(),
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// A module that checks DVD folders and `.iso` images, and nothing else.
#[derive(Default)]
struct Fake {
    /// What it was asked to check.
    asked: Mutex<Vec<(DiscKind, DiscOptions)>>,
    /// Lets a check with `crawl` finish.
    release: AtomicBool,
    /// A check with `damage` saw that it was cancelled.
    saw_cancel: AtomicBool,
}

impl DiscCheckers for Fake {
    fn claims(&self, kind: DiscKind) -> Vec<Claim> {
        match kind {
            DiscKind::DvdFolder | DiscKind::Image(wms_diag::diagnoser::ImageFormat::Iso) => {
                vec![Claim { module: "fakedvd".into(), name: "FakeDVD".into(), kind: "fakedvd".into() }]
            }
            _ => Vec::new(),
        }
    }

    fn check(&self, _: &Claim, disc: &DiscPath, options: DiscOptions, job: &JobCtx) -> Result<(), DiscFailure> {
        self.asked.lock().unwrap().push((disc.kind, options));
        if options.damage {
            // Reads every sector: it takes until it's told to stop.
            while !job.cancelled() {
                std::thread::sleep(Duration::from_millis(5));
            }
            self.saw_cancel.store(true, Ordering::Relaxed);
            return Ok(());
        }
        job.set_label("HOLIDAY_DISC");
        job.step("Reading the menus", 0.4);
        if options.crawl {
            while !self.release.load(Ordering::Relaxed) && !job.cancelled() {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        job.add(
            Finding::new(Severity::Warn, "A title can't be read")
                .what(format!("Reading {} stopped at title 2.", disc.path.display()))
                .names(vec!["VTS_02_1.VOB".into()], 1),
        );
        job.progress(1.0);
        Ok(())
    }
}

/// An owner, and a plain adult beside them, and their tokens.
async fn people(server: &Server) -> (Client<Wire>, Client<Wire>, String, String) {
    let owner = server.owner().await;
    owner
        .create_account(&NewAccount {
            name: "Bea".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let bea = server.sign_in("Bea").await;
    let (a, b) = (server.token("owner").await, server.token("Bea").await);
    (owner, bea, a.expose().to_owned(), b.expose().to_owned())
}

/// A path as the server spells it: whole, without Windows' `\\?\`.
fn whole(path: &Path) -> PathBuf {
    let canonical = std::fs::canonicalize(path).unwrap();
    PathBuf::from(canonical.to_str().unwrap().trim_start_matches(r"\\?\"))
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

async fn wait_for(owner: &Client<Wire>, id: &str, until: impl Fn(&DiagnoserJob) -> bool) -> DiagnoserJob {
    let started = std::time::Instant::now();
    loop {
        let job = owner.get_diagnoser_job(id).await.unwrap();
        if until(&job) {
            return job;
        }
        assert!(started.elapsed() < Duration::from_secs(30), "the check never got there: {job:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn finished(job: &DiagnoserJob) -> bool {
    matches!(job.report.state, DiagnoserState::Done | DiagnoserState::Cancelled) && job.saved
}

fn disc(path: &Path, crawl: bool, damage: bool) -> DiscCheck {
    DiscCheck { path: text(path), crawl: Some(crawl), damage: Some(damage) }
}

#[tokio::test]
async fn without_it_the_routes_say_so() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert_eq!(code(owner.list_diagnoser_targets().await), "unavailable");
    assert_eq!(code(owner.list_diagnoser_jobs().await), "unavailable");
}

#[tokio::test]
async fn every_route_is_for_administrators_only() {
    let server = Server::start_diagnoser(Arc::new(Fake::default())).await;
    let (owner, bea, a, b) = people(&server).await;
    // A temporary folder's own name starts with a dot, so the disc is a folder inside it.
    let temp = tempfile::tempdir().unwrap();
    let dvd = temp.path().join("Disc");
    std::fs::create_dir_all(dvd.join("VIDEO_TS")).unwrap();
    let made = owner.check_disc(&disc(&dvd, false, false)).await.unwrap();
    let id = made.report.id.clone();
    assert_eq!(made.report.kind, DiagnoserKind::Disc);
    wait_for(&owner, &id, finished).await;

    owner.list_diagnoser_targets().await.unwrap();
    owner.list_diagnoser_jobs().await.unwrap();
    owner.list_diagnoser_discs().await.unwrap();
    assert_eq!(code(bea.list_diagnoser_discs().await), "forbidden");
    owner.get_diagnoser_report(&id, &GetDiagnoserReportQuery::default()).await.unwrap();
    assert_eq!(code(bea.list_diagnoser_targets().await), "forbidden");
    assert_eq!(code(bea.list_diagnoser_jobs().await), "forbidden");
    assert_eq!(code(bea.get_diagnoser_job(&id).await), "forbidden");
    assert_eq!(code(bea.cancel_diagnoser_job(&id).await), "forbidden");
    assert_eq!(code(bea.get_diagnoser_report(&id, &GetDiagnoserReportQuery::default()).await), "forbidden");
    let storage = StorageCheck { targets: vec!["data".into()], read_test: None, write_test: None, walk: None };
    assert_eq!(code(bea.check_storage(&storage).await), "forbidden");
    assert_eq!(code(bea.check_disc(&disc(&dvd, false, false)).await), "forbidden");
    let discs = ListFolderQuery { path: Some(text(&dvd)), discs: Some(true), hidden: None, as_admin: None };
    assert_eq!(code(bea.list_folder(&discs).await), "forbidden");

    let text_path = format!("/api/v2/diagnoser/jobs/{id}/report/text");
    for (method, path) in [
        ("GET", "/api/v2/diagnoser/targets".to_owned()),
        ("GET", "/api/v2/diagnoser/jobs".to_owned()),
        ("GET", format!("/api/v2/diagnoser/jobs/{id}")),
        ("DELETE", format!("/api/v2/diagnoser/jobs/{id}")),
        ("GET", format!("/api/v2/diagnoser/jobs/{id}/report")),
        ("GET", text_path.clone()),
    ] {
        assert_eq!(server.raw(method, &path, None, None).await.0, StatusCode::UNAUTHORIZED, "{method} {path}");
        assert_eq!(server.raw(method, &path, Some(&b), None).await.0, StatusCode::FORBIDDEN, "{method} {path}");
    }
    for path in ["/api/v2/diagnoser/storage", "/api/v2/diagnoser/disc"] {
        let body = Some(("application/json", r#"{"targets":["data"],"path":"/"}"#));
        assert_eq!(server.raw("POST", path, Some(&b), body).await.0, StatusCode::FORBIDDEN, "{path}");
    }
    assert_eq!(server.raw("GET", &text_path, Some(&a), None).await.0, StatusCode::OK);
}

#[tokio::test]
async fn browsing_marks_discs_and_images_anywhere_and_refuses_what_list_folder_refuses() {
    let server = Server::start_diagnoser(Arc::new(NoCheckers)).await;
    let (owner, ..) = people(&server).await;
    // Not in any library.
    let root = tempfile::tempdir().unwrap();
    let root_path = whole(root.path());
    std::fs::create_dir_all(root_path.join("Trip").join("VIDEO_TS")).unwrap();
    std::fs::create_dir_all(root_path.join("Party").join("BDMV")).unwrap();
    std::fs::create_dir_all(root_path.join("Photos")).unwrap();
    std::fs::create_dir_all(root_path.join(".cache").join("VIDEO_TS")).unwrap();
    std::fs::write(root_path.join("old.iso"), vec![0u8; 4096]).unwrap();
    std::fs::write(root_path.join("songs.cue"), "FILE").unwrap();
    std::fs::write(root_path.join("notes.txt"), "x").unwrap();

    let found = owner
        .list_folder(&ListFolderQuery { path: Some(text(&root_path)), discs: Some(true), hidden: None, as_admin: None })
        .await
        .unwrap();
    assert_eq!(found.path, text(&root_path));
    let entries: Vec<_> = found.entries.iter().map(|e| (e.name.as_str(), e.dir, e.disc, e.size)).collect();
    assert_eq!(
        entries,
        [
            ("Party", true, Some(DiscShape::Bluray), None),
            ("Photos", true, None, None),
            ("Trip", true, Some(DiscShape::Dvd), None),
            ("old.iso", false, Some(DiscShape::Image), Some(4096)),
            ("songs.cue", false, Some(DiscShape::Image), Some(4)),
        ]
    );
    let inside = owner
        .list_folder(&ListFolderQuery {
            path: Some(text(&root_path.join("Trip"))),
            discs: Some(true),
            hidden: None,
            as_admin: None,
        })
        .await
        .unwrap();
    assert_eq!(inside.entries[0].disc, Some(DiscShape::Dvd));
    // Without discs, nothing is marked.
    let plain = owner
        .list_folder(&ListFolderQuery { path: Some(text(&root_path)), discs: None, hidden: None, as_admin: None })
        .await
        .unwrap();
    assert!(plain.entries.iter().all(|e| e.disc.is_none() && e.size.is_some() != e.dir));
    assert!(plain.entries.iter().any(|e| e.name == "notes.txt"));

    // The same refusals as listFolder's.
    let at = |path: String| ListFolderQuery { path: Some(path), discs: Some(true), hidden: None, as_admin: None };
    assert_eq!(code(owner.list_folder(&at("some/where".into())).await), "invalid");
    assert_eq!(code(owner.list_folder(&at(text(&root_path.join("missing")))).await), "not_found");
    assert_eq!(code(owner.list_folder(&at(text(&root_path.join("notes.txt")))).await), "invalid");
}

#[tokio::test]
async fn storage_checks_are_chosen_by_id_only_and_reported() {
    let server = Server::start_diagnoser(Arc::new(NoCheckers)).await;
    let (owner, ..) = people(&server).await;
    let library = tempfile::tempdir().unwrap();
    let library_path = whole(library.path());
    std::fs::create_dir_all(library_path.join("Season 1")).unwrap();
    std::fs::write(library_path.join("Season 1").join("Episode 1.mkv"), vec![1u8; 8192]).unwrap();
    let input =
        LibraryInput { name: "Home videos".into(), kind: LibraryKind::Movies, folders: vec![text(&library_path)] };
    let made = owner.create_library(&input).await.unwrap();

    let targets = owner.list_diagnoser_targets().await.unwrap().targets;
    let ids: Vec<_> = targets.iter().map(|t| t.id.as_str()).collect();
    let library_id = format!("library-{}-1", made.id);
    assert_eq!(ids, [library_id.as_str(), "data", "transcode", "cache", "images", "logs"]);
    assert_eq!(targets[0].role, DiagnoserRole::Library);
    assert_eq!(targets[0].library_id.as_deref(), Some(made.id.as_str()));
    assert_eq!(targets[0].path, text(&library_path));
    assert_eq!(targets[0].name, "Home videos");

    // A path is never a target, and neither is an id that isn't listed.
    for wrong in [text(&library_path), "library-999-1".into(), "/".into()] {
        let check = StorageCheck { targets: vec![wrong], read_test: Some(true), write_test: None, walk: None };
        assert_eq!(code(owner.check_storage(&check).await), "invalid");
    }
    let none = StorageCheck { targets: Vec::new(), read_test: None, write_test: None, walk: None };
    assert_eq!(code(owner.check_storage(&none).await), "invalid");

    let before: Vec<_> = walk(&library_path);
    let check = StorageCheck {
        targets: vec![library_id.clone(), "cache".into(), library_id.clone()],
        read_test: Some(true),
        write_test: Some(true),
        walk: Some(true),
    };
    let queued = owner.check_storage(&check).await.unwrap();
    assert_eq!(queued.report.kind, DiagnoserKind::Storage);
    assert_eq!(queued.report.subject, "2 folders");
    assert_eq!(queued.report.options.write_test, Some(true));
    assert_eq!(queued.report.options.crawl, None);
    let done = wait_for(&owner, &queued.report.id, finished).await;
    assert_eq!(done.report.state, DiagnoserState::Done);
    assert!(done.report.finished.is_some());
    assert!(!done.report.findings.is_empty());
    // It never wrote in the library.
    assert_eq!(walk(&library_path), before);

    let listed = owner.list_diagnoser_jobs().await.unwrap().jobs;
    let mine = listed.iter().find(|j| j.report.id == queued.report.id).unwrap();
    assert!(mine.report.findings.is_empty());
    assert!(mine.saved);

    let report = owner.get_diagnoser_report(&queued.report.id, &GetDiagnoserReportQuery::default()).await.unwrap();
    assert!(!report.redacted);
    assert!(report.findings.iter().any(|f| f.target.as_deref() == Some("Home videos")));
    let redacted =
        owner.get_diagnoser_report(&queued.report.id, &GetDiagnoserReportQuery { redact: Some(true) }).await.unwrap();
    assert!(redacted.redacted);
    assert!(redacted.findings.iter().all(|f| f.names.is_none() && f.target.as_deref() != Some("Home videos")));
    let serialized = serde_json::to_string(&redacted).unwrap();
    assert!(!serialized.contains("Home videos"), "{serialized}");
    assert!(!serialized.contains(&text(&library_path)), "{serialized}");
}

fn walk(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(root).unwrap().flatten() {
        found.push(entry.path());
        if entry.path().is_dir() {
            found.extend(walk(&entry.path()));
        }
    }
    found.sort();
    found
}

#[tokio::test]
async fn a_disc_goes_to_the_module_that_claims_its_kind() {
    let fake = Arc::new(Fake::default());
    let server = Server::start_diagnoser(fake.clone()).await;
    let (owner, _, a, _) = people(&server).await;
    let root = tempfile::tempdir().unwrap();
    let root_path = whole(root.path());
    let dvd = root_path.join("Trip");
    std::fs::create_dir_all(dvd.join("VIDEO_TS")).unwrap();
    let bluray = root_path.join("Party");
    std::fs::create_dir_all(bluray.join("BDMV")).unwrap();
    std::fs::write(root_path.join("songs.cue"), "FILE").unwrap();
    std::fs::create_dir_all(root_path.join(".hidden").join("VIDEO_TS")).unwrap();

    // What no module claims, and what isn't a disc, is answered plainly.
    let refused = owner.check_disc(&disc(&bluray, false, false)).await;
    assert_eq!(detail(refused), "No installed module checks Blu-ray discs.");
    assert_eq!(code(owner.check_disc(&disc(&bluray, false, false)).await), "no_checker");
    assert_eq!(
        detail(owner.check_disc(&disc(&root_path.join("songs.cue"), false, false)).await),
        "No installed module checks .cue disc images."
    );
    std::fs::create_dir_all(root_path.join("Plain")).unwrap();
    assert_eq!(code(owner.check_disc(&disc(&root_path.join("Plain"), false, false)).await), "not_a_disc");
    // The picker's rules.
    assert_eq!(code(owner.check_disc(&disc(Path::new("Trip"), false, false)).await), "invalid");
    assert_eq!(code(owner.check_disc(&disc(&root_path.join(".hidden"), false, false)).await), "invalid");
    assert_eq!(code(owner.check_disc(&disc(&root_path.join("gone.iso"), false, false)).await), "not_found");
    assert!(fake.asked.lock().unwrap().is_empty());

    // A DVD goes to the module, and its progress shows while it runs.
    let queued = owner.check_disc(&disc(&dvd, true, false)).await.unwrap();
    let id = queued.report.id.clone();
    assert_eq!(queued.report.subject, "DVD folder");
    assert_eq!(queued.report.options.crawl, Some(true));
    let running = wait_for(&owner, &id, |j| j.phase.as_deref() == Some("Reading the menus")).await;
    assert_eq!(running.report.state, DiagnoserState::Running);
    assert!((running.fraction - 0.4).abs() < 1e-9);
    assert_eq!(running.report.checked_by.as_deref(), Some("FakeDVD"));
    let listed = owner.list_diagnoser_jobs().await.unwrap().jobs;
    assert!(listed.iter().any(|j| j.report.id == id && j.report.state == DiagnoserState::Running));
    fake.release.store(true, Ordering::Relaxed);
    let done = wait_for(&owner, &id, finished).await;
    assert_eq!(done.report.state, DiagnoserState::Done);
    assert_eq!(done.report.label.as_deref(), Some("HOLIDAY_DISC"));
    assert_eq!(done.report.counts.warn, 1);
    assert_eq!(done.report.worst, Some(DiagnoserSeverity::Warn));
    let finding = &done.report.findings[0];
    assert_eq!(finding.names.as_deref(), Some(&["VTS_02_1.VOB".to_owned()][..]));
    // The disc's path never reaches a finding.
    assert_eq!(finding.what.as_deref(), Some("Reading this disc stopped at title 2."));
    assert_eq!(*fake.asked.lock().unwrap(), [(DiscKind::DvdFolder, DiscOptions { crawl: true, damage: false })]);

    // The report, as text, whole and redacted, never kept by a cache.
    let path = format!("/api/v2/diagnoser/jobs/{id}/report/text");
    let (status, headers, body) = server.raw("GET", &path, Some(&a), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers["content-type"].to_str().unwrap().starts_with("text/plain"));
    assert_eq!(headers["cache-control"], "no-store");
    assert!(!headers.contains_key("content-disposition"));
    assert!(body.contains("Checked: Disc: DVD folder"), "{body}");
    assert!(body.contains("Checked by: FakeDVD"), "{body}");
    assert!(body.contains("HOLIDAY_DISC") && body.contains("VTS_02_1.VOB"), "{body}");
    let (status, headers, body) = server.raw("GET", &format!("{path}?redact=true&download=true"), Some(&a), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(
        headers["content-disposition"].to_str().unwrap(),
        format!("attachment; filename=\"wittydiagnoser-{id}.txt\"")
    );
    assert!(!body.contains("HOLIDAY_DISC") && !body.contains("VTS_02_1.VOB") && !body.contains("Trip"), "{body}");
    assert!(body.contains("Names of files were hidden"), "{body}");
    let (status, headers, body) =
        server.raw("GET", &format!("/api/v2/diagnoser/jobs/{id}/report"), Some(&a), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["cache-control"], "no-store");
    assert!(body.contains("VTS_02_1.VOB"));
    let redacted = owner.get_diagnoser_report(&id, &GetDiagnoserReportQuery { redact: Some(true) }).await.unwrap();
    assert!(redacted.redacted && redacted.label.is_none());
    assert_eq!(redacted.findings[0].names, None);
    assert_eq!(redacted.findings[0].more, Some(1));

    // An image goes to the same module.
    let image = root_path.join("old.iso");
    std::fs::write(&image, "x").unwrap();
    let queued = owner.check_disc(&disc(&image, false, false)).await.unwrap();
    assert_eq!(queued.report.subject, "Disc image (.iso)");
    wait_for(&owner, &queued.report.id, finished).await;
}

#[tokio::test]
async fn a_cancel_reaches_the_module_and_unknown_jobs_are_not_found() {
    let fake = Arc::new(Fake::default());
    let server = Server::start_diagnoser(fake.clone()).await;
    let (owner, _, a, _) = people(&server).await;
    // A temporary folder's own name starts with a dot, so the disc is a folder inside it.
    let temp = tempfile::tempdir().unwrap();
    let dvd = temp.path().join("Disc");
    std::fs::create_dir_all(dvd.join("VIDEO_TS")).unwrap();

    let queued = owner.check_disc(&disc(&dvd, false, true)).await.unwrap();
    let id = queued.report.id.clone();
    wait_for(&owner, &id, |j| j.report.state == DiagnoserState::Running).await;
    let cancelled = owner.cancel_diagnoser_job(&id).await.unwrap();
    assert_eq!(cancelled.report.id, id);
    let done = wait_for(&owner, &id, finished).await;
    assert_eq!(done.report.state, DiagnoserState::Cancelled);
    assert!(fake.saw_cancel.load(Ordering::Relaxed));
    // Once finished, there's nothing to stop.
    assert_eq!(code(owner.cancel_diagnoser_job(&id).await), "finished");

    for unknown in ["diag-0-0", "nope", "diag-..-x"] {
        assert_eq!(code(owner.get_diagnoser_job(unknown).await), "not_found", "{unknown}");
        assert_eq!(code(owner.cancel_diagnoser_job(unknown).await), "not_found", "{unknown}");
        assert_eq!(
            code(owner.get_diagnoser_report(unknown, &GetDiagnoserReportQuery::default()).await),
            "not_found",
            "{unknown}"
        );
    }
    let (status, ..) = server.raw("GET", "/api/v2/diagnoser/jobs/diag-0-0/report/text", Some(&a), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_full_queue_answers_429_with_retry_after() {
    let fake = Arc::new(Fake::default());
    let server = Server::start_diagnoser(fake.clone()).await;
    let (owner, _, a, _) = people(&server).await;
    // A temporary folder's own name starts with a dot, so the disc is a folder inside it.
    let temp = tempfile::tempdir().unwrap();
    let dvd = temp.path().join("Disc");
    std::fs::create_dir_all(dvd.join("VIDEO_TS")).unwrap();

    // One runs until it's stopped, and the queue fills behind it.
    let mut ids = Vec::new();
    let first = owner.check_disc(&disc(&dvd, false, true)).await.unwrap();
    wait_for(&owner, &first.report.id, |j| j.report.state == DiagnoserState::Running).await;
    ids.push(first.report.id);
    for n in 0..wms_diag::storage::job::MAX_WAITING {
        let waiting = owner.check_disc(&disc(&dvd, false, true)).await.unwrap();
        assert_eq!(waiting.report.state, DiagnoserState::Queued);
        assert_eq!(waiting.position, Some(i32::try_from(n + 2).unwrap()));
        ids.push(waiting.report.id);
    }
    assert_eq!(code(owner.check_disc(&disc(&dvd, false, true)).await), "queue_full");
    let storage = StorageCheck { targets: vec!["data".into()], read_test: None, write_test: None, walk: None };
    assert_eq!(code(owner.check_storage(&storage).await), "queue_full");
    let body = format!(r#"{{"path":{}}}"#, serde_json::to_string(&text(&dvd)).unwrap());
    let (status, headers, _) =
        server.raw("POST", "/api/v2/diagnoser/disc", Some(&a), Some(("application/json", &body))).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(headers["retry-after"], "60");

    // Stopping them empties the queue. One that waited stops at once.
    for id in ids.iter().skip(1).rev() {
        assert_eq!(owner.cancel_diagnoser_job(id).await.unwrap().report.state, DiagnoserState::Cancelled);
    }
    owner.cancel_diagnoser_job(&ids[0]).await.unwrap();
    assert_eq!(wait_for(&owner, &ids[0], finished).await.report.state, DiagnoserState::Cancelled);
    let again = owner.check_storage(&storage).await.unwrap();
    wait_for(&owner, &again.report.id, finished).await;
}
