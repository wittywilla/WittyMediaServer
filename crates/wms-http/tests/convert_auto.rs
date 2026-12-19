// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A scan that ends starts automatic conversion of what it found, with a real FFmpeg on a clip generated here
//! (LIB2-108): the file settles for the settle time, is converted, and the run is kept.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use support::Server;
use witty_client_api::types::*;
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
async fn a_scan_that_ends_converts_the_new_files_once_they_have_settled() {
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
    // Over the size a scan takes for a sample, so it is a film: a big, plain MPEG-4 in an AVI.
    let clip = films.join("The Paper Lantern (2011).avi");
    let made = std::process::Command::new(&ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1280x720:rate=25:duration=4",
        ])
        .args(["-t", "4", "-c:v", "mpeg4", "-q:v", "1", "-an"])
        .arg(&clip)
        .status()
        .unwrap();
    assert!(made.success());
    assert!(std::fs::metadata(&clip).unwrap().len() > (5 << 20), "the clip is too small to be taken for a film");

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
    while !converted.exists() && started.elapsed() < Duration::from_secs(240) {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(converted.exists(), "nothing was converted in four minutes");
    assert!(started.elapsed() >= Duration::from_secs(10), "it waited for the file to settle");
    assert!(!clip.exists(), "the file is the new one now");

    // The run is on record, and what was done is remembered.
    let mut state = String::new();
    for _ in 0..80 {
        state = server
            .db
            .read(|c| {
                Ok::<_, wms_db::Error>(
                    c.query_row(
                        "SELECT json_extract(record, '$.state') FROM convert_runs WHERE kind = 'transcode'",
                        [],
                        |r| r.get::<_, String>(0),
                    )
                    .unwrap_or_default(),
                )
            })
            .await
            .unwrap();
        if state == "done" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(state, "done");
}
