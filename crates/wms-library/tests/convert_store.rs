// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What conversions did is kept across restarts (LIB2-109, LIB2-110, LIB2-120).

#![allow(clippy::unwrap_used, missing_docs)]

use std::path::Path;

use wms_core::Core;
use wms_db::Db;
use wms_library::{ConvertReport, Library};
use wms_play::convert::policy::Output;
use wms_play::convert::{PresetId, RunRecord, RunState, Summary, preset_policy};

async fn open(dir: &Path) -> Library {
    let db = Db::open(&dir.join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    Library::start(db, core).await.unwrap()
}

fn run(library: i64, state: RunState) -> RunRecord {
    RunRecord {
        id: 0,
        library_id: library,
        dry: false,
        auto: false,
        policy: preset_policy(PresetId::Compatible).unwrap(),
        output: Output::Keep,
        state,
        by: "Someone".into(),
        created_at: 1,
        finished_at: state.is_finished().then_some(2),
        summary: Summary { files: 3, ..Summary::default() },
    }
}

#[tokio::test]
async fn the_last_20_finished_runs_of_each_library_are_kept_across_a_restart_and_a_run_that_was_going_is_marked_interrupted()
 {
    let dir = tempfile::tempdir().unwrap();
    {
        let lib = open(dir.path()).await;
        for _ in 0..25 {
            lib.transcode_run_keep(&run(1, RunState::Done)).await.unwrap();
        }
        lib.transcode_run_keep(&run(2, RunState::Done)).await.unwrap();
        // One going when the server stops.
        lib.transcode_run_keep(&run(1, RunState::Running)).await.unwrap();
        assert_eq!(lib.transcode_runs(1).await.unwrap().len(), 21, "20 finished and the one going");
        assert_eq!(lib.transcode_runs(2).await.unwrap().len(), 1, "each library has its own 20");
    }
    let lib = open(dir.path()).await;
    let kept = lib.transcode_runs(1).await.unwrap();
    assert_eq!(kept.len(), 21);
    assert_eq!(kept[0].state, RunState::Running);
    assert_eq!(kept[0].summary.files, 3);
    assert_eq!(lib.transcode_runs_interrupted().await.unwrap(), 1);
    let kept = lib.transcode_runs(1).await.unwrap();
    assert_eq!(kept[0].state, RunState::Interrupted);
    assert!(kept[0].finished_at.is_some());
    assert_eq!(lib.transcode_runs_interrupted().await.unwrap(), 0, "only the ones going");
}

#[tokio::test]
async fn a_wittyinfo_conversions_report_is_kept_for_each_library_it_covered_and_found_by_its_task() {
    let dir = tempfile::tempdir().unwrap();
    let report = ConvertReport { titles: 4, converted: 2, failed: 1, ..ConvertReport::default() };
    {
        let lib = open(dir.path()).await;
        lib.convert_report_keep(41, &[1, 2], &report).await.unwrap();
        for task in 100..125 {
            lib.convert_report_keep(task, &[1], &ConvertReport::default()).await.unwrap();
        }
    }
    let lib = open(dir.path()).await;
    assert_eq!(lib.convert_reports(1).await.unwrap().len(), 20);
    assert!(
        lib.convert_report_of(41).await.unwrap().is_some_and(|s| s.report == report && s.libraries == [1, 2]),
        "still kept for library 2"
    );
    assert!(lib.convert_report_of(7).await.unwrap().is_none());
    assert_eq!(lib.convert_reports(2).await.unwrap().len(), 1);
}

#[tokio::test]
async fn what_was_done_to_a_file_is_remembered_until_the_file_or_the_recipe_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = Path::new("/srv/films/a.mkv");
    let compat = preset_policy(PresetId::Compatible).unwrap();
    let save = preset_policy(PresetId::SaveSpace).unwrap();
    {
        let lib = open(dir.path()).await;
        lib.convert_memo_remember(path, &compat, 100, 5, "done").await.unwrap();
    }
    let lib = open(dir.path()).await;
    assert_eq!(lib.convert_memo_recall(path, &compat, 100, 5).await.unwrap().as_deref(), Some("done"));
    assert_eq!(lib.convert_memo_recall(path, &compat, 101, 5).await.unwrap(), None, "the file changed in size");
    assert_eq!(lib.convert_memo_recall(path, &compat, 100, 6).await.unwrap(), None, "and in time");
    assert_eq!(lib.convert_memo_recall(path, &save, 100, 5).await.unwrap(), None, "another recipe");
    lib.convert_memo_remember(path, &compat, 101, 6, "failed").await.unwrap();
    assert_eq!(lib.convert_memo_recall(path, &compat, 101, 6).await.unwrap().as_deref(), Some("failed"));
    assert_eq!(lib.convert_memo_recall(path, &compat, 100, 5).await.unwrap(), None, "the newest wins");
}
