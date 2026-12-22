// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Automatic conversion after a scan, end to end with a real FFmpeg on a clip generated here (LIB2-108 to LIB2-110).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use wms_core::Core;
use wms_db::Db;
use wms_library::{ConvertHooks, Library};
use wms_media::Tools;
use wms_play::convert::engine::{Engine, Timing};
use wms_play::convert::policy::Output;
use wms_play::convert::{PresetId, RunState, Settings, preset_policy};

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

/// A 2 second silent-free clip: MPEG-4 in an AVI, so the compatible recipe has something to do.
fn make_clip(path: &Path, ffmpeg: &Path) -> bool {
    std::process::Command::new(ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=25:duration=2",
        ])
        .args([
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=44100:cl=stereo",
            "-t",
            "2",
            "-c:v",
            "mpeg4",
            "-q:v",
            "3",
            "-c:a",
            "mp3",
        ])
        .arg(path)
        .status()
        .is_ok_and(|s| s.success())
}

#[tokio::test]
async fn a_new_file_is_converted_after_the_scan_once_it_has_settled_and_never_again() {
    let (Some(ffmpeg), Some(ffprobe)) = (find("ffmpeg"), find("ffprobe")) else { return };
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("films");
    std::fs::create_dir_all(&media).unwrap();
    let clip = media.join("The Paper Lantern (2011).avi");
    if !make_clip(&clip, &ffmpeg) {
        return;
    }
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let folder = media.to_string_lossy().into_owned();
    let path = clip.to_string_lossy().into_owned();

    // Automatic conversion is on, from now.
    let settings =
        Settings { enabled: true, acknowledged: true, min_free_gb: 1, settle_seconds: 10, ..Settings::default() };
    library.convert_settings_save(settings.clone()).await.unwrap();
    let mut policy = preset_policy(PresetId::Compatible).unwrap();
    policy.video.skip_below_kbps = 0;
    policy.video.constant_rate = false;
    let rule = wms_play::convert::Rule {
        library_id: 1,
        policy,
        output: Output::Keep,
        allow_writes: false,
        auto: true,
        auto_since: 0,
        saved: false,
    };
    // The library and its film are found after the rule was saved.
    db.write(move |tx| {
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
        tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [folder])?;
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    let saved = library.convert_rule_save(rule).await.unwrap();
    assert!(saved.saved && saved.auto_since > 0, "turning it on starts counting new files from now");
    let since = saved.auto_since;
    let p = path.clone();
    db.write(move |tx| {
        tx.execute(
            "INSERT INTO items (library_id, kind, key, title, sort_title, added_at, updated_at) VALUES (1, 'movie', ?1, 'The Paper Lantern', 'the paper lantern', ?2, ?2)",
            wms_db::rusqlite::params![p, since + 1],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1, 0)",
            wms_db::rusqlite::params![id, p],
        )?;
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();

    let tools = Tools::locate(wms_media::Locate { ffmpeg: Some(ffmpeg), ffprobe: Some(ffprobe), ..Default::default() })
        .await
        .unwrap();
    let hooks = Arc::new(ConvertHooks::new(|| false));
    let quick = Timing {
        poll: Duration::from_millis(20),
        tick: Duration::from_millis(20),
        space_check: Duration::from_millis(20),
        swap_wait: Duration::from_millis(300),
    };
    let engine = Arc::new(Engine::with_timing(tools, None, hooks.clone(), settings, quick));
    let stop = AtomicBool::new(false);

    let started = std::time::Instant::now();
    let record = library.auto_convert(&engine, &hooks, 1, true, &stop).await.unwrap().expect("a run");
    assert!(started.elapsed() >= Duration::from_secs(10), "the file settled for the settle time first");
    assert!(record.auto && record.state == RunState::Done, "{record:?}");
    assert_eq!(record.summary.done, 1);

    // The file is a new one in the library, the original is kept, and the run is on record.
    let now_path: String = db
        .read(|c| Ok::<_, wms_library::Error>(c.query_row("SELECT path FROM media_files", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert!(now_path.ends_with(".mp4") && Path::new(&now_path).exists() && !clip.exists(), "{now_path}");
    let runs = library.transcode_runs(1).await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].state, RunState::Done);
    assert_eq!(runs[0].id, record.id);

    // A second scan finds nothing to do: the file was done, and its new self is not looked at again.
    assert!(library.auto_convert(&engine, &hooks, 1, true, &stop).await.unwrap().is_none());
    assert_eq!(library.transcode_runs(1).await.unwrap().len(), 1);

    // A new file there is nothing to do to is looked at, and leaves neither a run nor a task behind.
    let task = core.latest_task("convert-library").await.unwrap();
    assert_eq!((task.state, task.by, task.admin_only), (wms_core::TaskState::Done, None, true));
    let fine = media.join("Tin Boat (2013).mp4");
    std::fs::copy(&now_path, &fine).unwrap();
    let p = fine.to_string_lossy().into_owned();
    db.write(move |tx| {
        tx.execute(
            "INSERT INTO items (library_id, kind, key, title, sort_title, added_at, updated_at) VALUES (1, 'movie', ?1, 'Tin Boat', 'tin boat', ?2, ?2)",
            wms_db::rusqlite::params![p, since + 1],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1, 0)",
            wms_db::rusqlite::params![id, p],
        )?;
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    assert!(library.auto_convert(&engine, &hooks, 1, true, &stop).await.unwrap().is_none());
    assert_eq!(library.transcode_runs(1).await.unwrap().len(), 1);
    let mut left = 0;
    for _ in 0..200 {
        let count = "SELECT COUNT(*) FROM tasks WHERE kind = 'convert-library'";
        left = db.read(|c| Ok::<_, wms_library::Error>(c.query_row(count, [], |r| r.get(0))?)).await.unwrap();
        if left == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(left, 1, "only the one that did something is in the history");
}

#[tokio::test]
async fn nothing_is_converted_while_it_is_off_or_the_rule_was_never_saved() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let library = Library::start(db.clone(), core).await.unwrap();
    db.write(|tx| {
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    let Some(tools) = ({
        match (find("ffmpeg"), find("ffprobe")) {
            (Some(f), Some(p)) => {
                Tools::locate(wms_media::Locate { ffmpeg: Some(f), ffprobe: Some(p), ..Default::default() }).await.ok()
            }
            _ => None,
        }
    }) else {
        return;
    };
    let hooks = Arc::new(ConvertHooks::new(|| false));
    let engine = Arc::new(Engine::new(tools, None, hooks.clone(), Settings::default()));
    let stop = AtomicBool::new(false);
    // Off, and the starting-point rule: no run.
    assert!(library.auto_convert(&engine, &hooks, 1, true, &stop).await.unwrap().is_none());
    assert!(library.transcode_runs(1).await.unwrap().is_empty());
}
