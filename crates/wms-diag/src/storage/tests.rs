// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tests of the storage check and of what a diagnostic job leaves behind.

use std::{fs, path::Path, time::Duration};

use super::*;

fn manager(data: &Path) -> Manager {
    Manager::new(JobEnv { data_dir: data.to_path_buf(), version: "test".into(), busy: None })
}

fn target(role: &str, path: &Path) -> StorageTarget {
    StorageTarget {
        id: "t1".into(),
        role: role.into(),
        label: "Films".into(),
        plain: "A library".into(),
        path: path.to_path_buf(),
        library_id: 1,
    }
}

fn small() -> Limits {
    Limits {
        walk_entries: 50,
        walk_budget: Duration::from_secs(5),
        speed_bytes: 1 << 20,
        speed_budget: Duration::from_secs(5),
        write_bytes: 1 << 20,
    }
}

#[test]
fn a_library_is_read_and_walked_and_never_written_to() {
    let d = tempfile::tempdir().expect("dir");
    let lib = d.path().join("films");
    fs::create_dir_all(lib.join("sub")).expect("dir");
    for i in 0..5 {
        fs::write(lib.join("sub").join(format!("f{i}.mkv")), vec![1u8; 4096]).expect("file");
    }
    let m = manager(&d.path().join("data"));
    let opts =
        StorageOptions { read_test: true, write_test: true, walk: true, libraries: vec![lib.clone()], limits: small() };
    let id = m.submit_storage(vec![target("library", &lib)], opts, StorageContext::default()).expect("queued");
    assert!(m.wait_idle(Duration::from_secs(60)));
    let report = m.report_for(&id).expect("report");
    assert_eq!(report.state, report::state::DONE);
    assert!(!report.findings.is_empty());
    assert_ne!(report.worst, Some(Severity::Problem), "{}", report.text());
    // Nothing was written into the library.
    let mut names: Vec<_> = fs::read_dir(&lib).expect("read").flatten().map(|e| e.file_name()).collect();
    names.sort();
    assert_eq!(names, ["sub"]);
    // The report was saved as JSON in the diagnostics folder.
    let saved: Vec<_> = fs::read_dir(d.path().join("data").join("diagnostics")).expect("folder").flatten().collect();
    assert_eq!(saved.len(), 1);
    assert!(saved[0].file_name().to_string_lossy().ends_with(".json"));
}

#[test]
fn only_the_servers_own_folders_may_be_written() {
    let d = tempfile::tempdir().expect("dir");
    let lib = d.path().join("films");
    fs::create_dir_all(&lib).expect("dir");
    assert!(!may_write("library", &lib, std::slice::from_ref(&lib)));
    assert!(!may_write("cache", &lib.join("inside"), std::slice::from_ref(&lib)));
    fs::create_dir_all(d.path().join("cache")).expect("dir");
    assert!(may_write("cache", &d.path().join("cache"), &[lib]));
    assert!(within(d.path(), &d.path().join("a")));
    assert!(overlap(d.path(), &d.path().join("a")) && !overlap(&d.path().join("a"), &d.path().join("b")));
}

#[test]
fn a_missing_folder_is_a_problem_not_a_crash() {
    let d = tempfile::tempdir().expect("dir");
    let m = manager(d.path());
    let opts = StorageOptions { read_test: true, write_test: false, walk: true, libraries: vec![], limits: small() };
    let id = m
        .submit_storage(vec![target("library", &d.path().join("gone"))], opts, StorageContext::default())
        .expect("queued");
    assert!(m.wait_idle(Duration::from_secs(60)));
    let r = m.report_for(&id).expect("report");
    assert_eq!(r.worst, Some(Severity::Problem), "{}", r.text());
}

#[test]
fn the_walk_stops_at_its_limit_and_says_so() {
    let d = tempfile::tempdir().expect("dir");
    let lib = d.path().join("films");
    fs::create_dir_all(&lib).expect("dir");
    for i in 0..120 {
        fs::write(lib.join(format!("f{i}.txt")), "x").expect("file");
    }
    let m = manager(d.path());
    let opts = StorageOptions {
        read_test: false,
        write_test: false,
        walk: true,
        libraries: vec![lib.clone()],
        limits: small(),
    };
    let id = m.submit_storage(vec![target("library", &lib)], opts, StorageContext::default()).expect("queued");
    assert!(m.wait_idle(Duration::from_secs(60)));
    let text = m.report_for(&id).expect("report").text();
    assert!(text.contains("50") || text.to_lowercase().contains("stopped"), "{text}");
}

#[test]
fn findings_keep_at_most_fifty_examples_and_sorted_severity() {
    let names: Vec<String> = (0..80).map(|i| format!("file-{i}")).collect();
    let f = Finding::new(Severity::Warn, "Odd names").names(names, 80);
    assert_eq!(f.names.len(), report::MAX_EXAMPLES);
    assert_eq!(f.more, 30);
    assert!(Severity::Problem.rank() < Severity::Warn.rank() && Severity::Warn.rank() < Severity::Info.rank());
}

#[test]
fn a_shared_report_hides_names_and_labels() {
    let d = tempfile::tempdir().expect("dir");
    let lib = d.path().join("Private Holiday Films");
    fs::create_dir_all(&lib).expect("dir");
    fs::write(lib.join("beach\u{0}odd.mkv"), "x").ok();
    let m = manager(d.path());
    let opts = StorageOptions {
        read_test: true,
        write_test: false,
        walk: true,
        libraries: vec![lib.clone()],
        limits: small(),
    };
    let id = m.submit_storage(vec![target("library", &lib)], opts, StorageContext::default()).expect("queued");
    assert!(m.wait_idle(Duration::from_secs(60)));
    let r = m.report_for(&id).expect("report");
    let shared = r.redact();
    assert!(shared.redacted);
    assert!(!shared.text().contains("Private Holiday Films"), "{}", shared.text());
    assert!(!serde_json::to_string(&shared).expect("json").contains("Private Holiday Films"));
}

#[test]
fn speed_is_judged_in_words() {
    let mut times = vec![Duration::from_millis(10); 8];
    let f = speed_finding(256 << 20, Duration::from_secs(1), &mut times);
    assert!(f.severity == Severity::Ok, "{f:?}");
    let slow = speed_finding(256 << 20, Duration::from_secs(400), &mut times);
    assert!(slow.severity.rank() <= Severity::Warn.rank(), "{slow:?}");
}

#[test]
fn odd_file_names_are_named() {
    assert!(odd_name(std::ffi::OsStr::new("fine.mkv")).is_none());
    assert!(
        odd_name(std::ffi::OsStr::new(" leading space.mkv")).is_some()
            || odd_name(std::ffi::OsStr::new("trailing .mkv")).is_some()
    );
}
