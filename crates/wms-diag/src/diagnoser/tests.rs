// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tests of the diagnoser: targets by id, and discs through a module that isn't there.

use std::{
    fs,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use super::*;
use crate::storage::{Finding, JobCtx, Limits, Severity, StorageContext, report::state};

fn folders(root: &Path) -> ServerFolders {
    let make = |name: &str| {
        let p = root.join(name);
        fs::create_dir_all(&p).unwrap();
        p
    };
    ServerFolders {
        data: make("data"),
        transcode: make("transcode"),
        cache: make("cache"),
        images: make("images"),
        logs: make("logs"),
    }
}

fn diagnoser(root: &Path, checkers: Arc<dyn DiscCheckers>) -> Diagnoser {
    Diagnoser::new(Setup {
        folders: folders(root),
        version: "test".into(),
        busy: None,
        storage: StorageContext::default(),
        checkers,
        limits: Limits {
            walk_entries: 50,
            walk_budget: Duration::from_secs(5),
            speed_bytes: 1 << 20,
            speed_budget: Duration::from_secs(5),
            write_bytes: 1 << 20,
        },
    })
}

/// Two modules: the first says no to every image, the second checks it.
struct Two {
    asked: Mutex<Vec<String>>,
    saw_cancel: AtomicBool,
}

impl DiscCheckers for Two {
    fn claims(&self, kind: DiscKind) -> Vec<Claim> {
        let claim = |n: &str| Claim {
            module: n.to_lowercase(),
            name: n.into(),
            command: format!("{}:diagnose", n.to_lowercase()),
        };
        match kind {
            DiscKind::Image(_) => vec![claim("First"), claim("Second")],
            DiscKind::DvdFolder => vec![claim("Second")],
            DiscKind::BlurayFolder => Vec::new(),
        }
    }

    fn check(&self, claim: &Claim, disc: &DiscPath, options: DiscOptions, job: &JobCtx) -> Result<(), DiscFailure> {
        self.asked.lock().unwrap().push(claim.name.clone());
        if claim.name == "First" {
            return Err(DiscFailure::NotMine);
        }
        if options.damage {
            // Runs until it's told to stop.
            while !job.cancelled() {
                std::thread::sleep(Duration::from_millis(5));
            }
            self.saw_cancel.store(true, Ordering::Relaxed);
            return Ok(());
        }
        job.progress(0.5);
        job.add(Finding::new(Severity::Warn, "A scratch").what(format!("Found at {}", disc.path.display())));
        Ok(())
    }
}

#[test]
fn storage_targets_are_chosen_by_id_only() {
    let root = tempfile::tempdir().unwrap();
    let lib = root.path().join("films");
    fs::create_dir_all(&lib).unwrap();
    let d = diagnoser(root.path(), Arc::new(NoCheckers));
    let libraries =
        vec![LibraryFolders { id: 7, name: "Films".into(), folders: vec![lib.to_string_lossy().into_owned()] }];
    let ids: Vec<String> = d.targets(&libraries).into_iter().map(|t| t.id).collect();
    assert_eq!(ids, ["library-7-1", "data", "transcode", "cache", "images", "logs"]);
    assert!(matches!(d.check_storage(&[], StorageParts::default(), &libraries), Err(Refusal::NoTargets)));
    let path = lib.to_string_lossy().into_owned();
    assert!(matches!(d.check_storage(&[path], StorageParts::default(), &libraries), Err(Refusal::UnknownTarget)));
    let id =
        d.check_storage(&["library-7-1".into(), "library-7-1".into()], StorageParts::default(), &libraries).unwrap();
    assert!(d.manager().wait_idle(Duration::from_secs(30)));
    let report = d.report(&id, false).unwrap();
    assert_eq!(report.kind, "storage");
    assert_eq!(report.subject, "1 folder");
    assert!(matches!(d.cancel(&id), Err(Refusal::Finished)));
    assert!(matches!(d.cancel("diag-nope"), Err(Refusal::NotFound)));
}

#[test]
fn a_disc_goes_to_the_module_that_reads_it() {
    let root = tempfile::tempdir().unwrap();
    let two = Arc::new(Two { asked: Mutex::new(Vec::new()), saw_cancel: AtomicBool::new(false) });
    let d = diagnoser(root.path(), two.clone());
    let image = root.path().join("Holiday.iso");
    fs::write(&image, "x").unwrap();
    let id = d.check_disc(&image, DiscOptions::default()).unwrap();
    assert!(d.manager().wait_idle(Duration::from_secs(30)));
    assert_eq!(*two.asked.lock().unwrap(), ["First", "Second"]);
    let report = d.report(&id, false).unwrap();
    assert_eq!((report.kind.as_str(), report.subject.as_str()), ("disc", "Disc image (.iso)"));
    assert_eq!(report.label, "Holiday.iso");
    assert_eq!(report.checked_by, "Second");
    assert_eq!(report.count(Severity::Warn), 1);
    // The disc's path never reaches a finding.
    assert!(report.findings[0].what.contains("this disc"));
    assert!(report.text().contains("Checked by: Second"));
    assert!(report.redact().label.is_empty());

    // Nothing claims a Blu-ray, and a plain folder isn't a disc.
    let bd = root.path().join("bd");
    fs::create_dir_all(bd.join("BDMV")).unwrap();
    assert!(matches!(d.check_disc(&bd, DiscOptions::default()), Err(Refusal::NoChecker(DiscKind::BlurayFolder))));
    assert!(matches!(d.check_disc(root.path(), DiscOptions::default()), Err(Refusal::NotADisc)));

    // A cancel reaches the module.
    let dvd = root.path().join("dvd");
    fs::create_dir_all(dvd.join("VIDEO_TS")).unwrap();
    let id = d.check_disc(&dvd, DiscOptions { crawl: false, damage: true }).unwrap();
    let started = std::time::Instant::now();
    while d.job(&id).unwrap().report.state != state::RUNNING {
        assert!(started.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(5));
    }
    d.cancel(&id).unwrap();
    assert!(d.manager().wait_idle(Duration::from_secs(30)));
    assert!(two.saw_cancel.load(Ordering::Relaxed));
    assert_eq!(d.job(&id).unwrap().report.state, state::CANCELLED);
}

#[test]
fn without_modules_no_disc_is_checked() {
    let root = tempfile::tempdir().unwrap();
    let d = diagnoser(root.path(), Arc::new(NoCheckers));
    let dvd = root.path().join("VIDEO_TS");
    fs::create_dir_all(&dvd).unwrap();
    let refused = d.check_disc(&dvd, DiscOptions::default()).unwrap_err();
    assert_eq!(refused.to_string(), "No installed module checks DVD discs.");
}
