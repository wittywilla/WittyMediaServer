// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A scan that ends starts automatic conversion of what it found, with a real FFmpeg on a clip generated here
//! (LIB2-108): the file settles for the settle time, is converted, and the run is kept. The run is a quiet task.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, types::*};
use wms_play::convert::policy::Output;
use wms_play::convert::{PresetId, Rule, Settings, preset_policy};

fn find(name: &str) -> Option<PathBuf> {
    let on_path =
        std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(name)).find(|f| f.is_file()));
    on_path.or_else(|| {
        ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"]
            .iter()
            .map(|d| PathBuf::from(d).join(name))
            .find(|f| f.is_file())
    })
}

#[tokio::test]
async fn a_scan_that_ends_converts_the_new_files_once_they_have_settled_as_a_quiet_task() {
    let (Some(ffmpeg), Some(ffprobe)) = (find("ffmpeg"), find("ffprobe")) else { return };
    let tools = wms_media::Tools::locate(wms_media::Locate {
        ffmpeg: Some(ffmpeg.clone()),
        ffprobe: Some(ffprobe),
        ..Default::default()
    })
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let films = dir.path().join("films");
    std::fs::create_dir_all(&films).unwrap();
    let clip = films.join("The Paper Lantern (2011).avi");
    big_clip(&ffmpeg, &clip, 4);

    let server = Server::start_describing_with(wms_metadata::FixtureFetch::default(), Some(tools)).await;
    let owner = server.sign_in("owner").await;

    // Automatic conversion is on for the library that is about to be made (its number is 1), counting from the start.
    let mut policy = preset_policy(PresetId::Compatible).unwrap();
    policy.video.skip_below_kbps = 0;
    policy.video.constant_rate = false;
    let rule = Rule {
        library_id: 1,
        policy,
        output: Output::Keep,
        allow_writes: true,
        auto: true,
        auto_since: 0,
        saved: true,
    };
    let settings =
        Settings { enabled: true, acknowledged: true, min_free_gb: 1, settle_seconds: 10, ..Settings::default() };
    let (rule, settings) = (serde_json::to_string(&rule).unwrap(), serde_json::to_string(&settings).unwrap());
    server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO convert_config (key, json) VALUES ('settings', ?1)", [settings])?;
            tx.execute("INSERT INTO convert_config (key, json) VALUES ('rule:1', ?1)", [rule])?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();

    // Adding the library scans it; when that ends the watch starts.
    let input = LibraryInput {
        name: "Films".into(),
        kind: LibraryKind::Movies,
        folders: vec![films.to_string_lossy().into_owned()],
    };
    let started = Instant::now();
    owner.create_library(&input).await.unwrap();
    let converted = films.join("The Paper Lantern (2011).mp4");
    // The run is a task as any other, for administrators alone, that nobody started. Held, it says how far it is.
    let task = appeared(&owner, &[]).await;
    assert!(started.elapsed() >= Duration::from_secs(10), "it waited for the file to settle");
    assert_eq!((task.title.as_str(), task.by.as_deref(), task.admin_only), ("Converting Films", None, true));
    assert!(task.can_pause && task.library.is_some());
    assert_eq!(owner.pause_task(&task.id).await.unwrap().state, TaskState::Paused);
    let everyone = SettingsChange { activity_viewers: Some(ActivityViewers::Everyone), ..Default::default() };
    owner.change_settings(&everyone).await.unwrap();
    let password = Some(PASSWORD.into_secret());
    let new = NewAccount { name: "adult".into(), password, role: Role::Adult, picture: None };
    owner.create_account(&new).await.unwrap();
    let adult = server.sign_in("adult").await;
    assert!(!adult.list_tasks().await.unwrap().tasks.iter().any(|t| t.kind == KIND));
    tokio::time::sleep(Duration::from_secs(3)).await;
    let held = owner.get_task(&task.id).await.unwrap();
    assert_eq!((held.state, held.detail.as_deref()), (TaskState::Paused, Some("Paused")));
    assert_eq!((held.done, held.total, held.unit.as_deref()), (Some(0), Some(1), Some("files")));
    assert!(clip.exists() && !converted.exists(), "nothing changes while it is held");
    owner.resume_task(&task.id).await.unwrap();
    let done = ended(&owner, &task.id).await;
    assert_eq!((done.state, done.can_retry), (TaskState::Done, false), "{done:?}");
    assert!(converted.exists() && !clip.exists(), "the file is the new one now");
    let query = ListConversionRunsQuery { library: None };
    let runs = owner.list_conversion_runs(&query).await.unwrap().runs;
    assert_eq!((runs.len(), runs[0].state, runs[0].auto), (1, ConversionRunState::Done, true));
    // It did something, so the history has it.
    let history = ListTaskHistoryQuery { kind: Some(KIND.into()), ..Default::default() };
    assert_eq!(owner.list_task_history(&history).await.unwrap().tasks.len(), 1);

    // Another film is found, and its conversion is stopped from the list: the film stays as it was.
    let second = films.join("Tin Boat (2013).avi");
    // Long enough that a fast computer isn't done with it before it is stopped.
    big_clip(&ffmpeg, &second, 60);
    let was = std::fs::read(&second).unwrap();
    owner.start_scan("1", &ScanRequest { mode: None }).await.unwrap();
    let task = appeared(&owner, &[&task.id]).await;
    owner.cancel_task(&task.id).await.unwrap();
    let stopped = ended(&owner, &task.id).await;
    assert_eq!((stopped.state, stopped.can_retry), (TaskState::Cancelled, true));
    assert_eq!(std::fs::read(&second).unwrap(), was);
    let runs = owner.list_conversion_runs(&query).await.unwrap().runs;
    assert_eq!((runs.len(), runs[0].state), (2, ConversionRunState::Cancelled));
}

const KIND: &str = "convert-library";

/// The next conversion that is in the list of tasks and isn't one of these.
async fn appeared(owner: &Client<Wire>, known: &[&String]) -> Task {
    let since = Instant::now();
    loop {
        let tasks = owner.list_tasks().await.unwrap().tasks;
        if let Some(task) = tasks.into_iter().find(|t| t.kind == KIND && !known.contains(&&t.id)) {
            return task;
        }
        assert!(since.elapsed() < Duration::from_secs(240), "nothing was converted in four minutes");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn ended(owner: &Client<Wire>, id: &str) -> Task {
    let since = Instant::now();
    loop {
        let task = owner.get_task(id).await.unwrap();
        if !matches!(task.state, TaskState::Running | TaskState::Paused) {
            return task;
        }
        assert!(since.elapsed() < Duration::from_secs(240), "it never ended: {task:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Over the size a scan takes for a sample, so it is a film: a big, plain MPEG-4 in an AVI.
fn big_clip(ffmpeg: &Path, to: &Path, seconds: u32) {
    let made = std::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "lavfi", "-i", &format!("testsrc2=size=1280x720:rate=25:duration={seconds}")])
        .args(["-c:v", "mpeg4", "-q:v", "1", "-an"])
        .arg(to)
        .status()
        .unwrap();
    assert!(made.success());
    assert!(std::fs::metadata(to).unwrap().len() > (5 << 20), "the clip is too small to be taken for a film");
}
