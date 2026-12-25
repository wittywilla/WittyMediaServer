// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A scan of real videos must fit the stacks the server's workers have. Tokio's workers have 2 MB, and the futures of a
//! debug build are far bigger than a release build's, so a big future that is polled in place overflows there. The
//! test runs the whole path (scan, probe, hooks, describe, linking) on a runtime built with those stacks.

#![allow(clippy::unwrap_used, missing_docs)]

mod support;

use std::time::Duration;

use support::{IntoSecret, Server};
use witty_client_api::types::*;

const STACK: usize = 512 << 10;

fn services() -> wms_metadata::FixtureFetch {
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

/// A real video of the given size: made by FFmpeg, then padded so that a scan does not take it for a sample.
fn video(ffmpeg: &std::path::Path, at: &std::path::Path, size: u64) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    let mut command = std::process::Command::new(ffmpeg);
    command.args(["-v", "error", "-f", "lavfi", "-i", "testsrc=duration=2:size=64x48:rate=5", "-y"]).arg(at);
    assert!(support::run_timed(command, 60).status.success());
    let len = std::fs::metadata(at).unwrap().len();
    std::fs::OpenOptions::new().write(true).open(at).unwrap().set_len(len.max(size)).unwrap();
}

#[test]
fn a_scan_of_real_videos_runs_on_small_worker_stacks() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_stack_size(STACK)
        .enable_all()
        .build()
        .unwrap();
    // The test itself runs on a thread of this size too, as the server's main thread would not.
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || runtime.block_on(scan_and_describe()))
        .unwrap()
        .join()
        .unwrap();
}

async fn scan_and_describe() {
    let Ok(tools) = wms_media::Tools::locate(wms_media::Locate::from_env()).await else {
        eprintln!("skipped: no ffmpeg on this machine");
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let films = root.path().join("films");
    for (name, year) in [("Paper Lantern", 2011), ("Kite Flyers", 2014)] {
        let folder = films.join(format!("{name} ({year})"));
        video(&tools.ffmpeg, &folder.join(format!("{name} ({year}).mkv")), 7 * 1024 * 1024);
    }
    // A trailer beside the first, to be linked as an extra.
    video(&tools.ffmpeg, &films.join("Paper Lantern (2011)").join("Paper Lantern (2011)-trailer.mkv"), 6 * 1024 * 1024);
    let server = Server::start_describing_with(services(), Some(tools)).await;
    let owner = server.sign_in("owner").await;
    let set = SettingsChange { tmdb_key: Some("a-test-key".into_secret()), ..Default::default() };
    owner.change_settings(&set).await.unwrap();
    let input = LibraryInput {
        name: "Films".into(),
        kind: LibraryKind::Movies,
        folders: vec![films.to_string_lossy().into_owned()],
    };
    let library = owner.create_library(&input).await.unwrap().id;
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    let mut told = None;
    // A busy machine takes its time over real videos.
    for _ in 0..2400 {
        let status = owner.get_scan(&library).await.unwrap();
        if !status.scanning && status.result.is_some() {
            let page = owner
                .list_items(&ListItemsQuery { library: Some(library.clone()), ..Default::default() })
                .await
                .unwrap();
            told = page.items.iter().find(|i| i.title == "The Paper Lantern").and_then(|i| i.overview.clone());
            if told.is_some() {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let ended = owner.get_scan(&library).await.unwrap();
    let page = owner.list_items(&ListItemsQuery { library: Some(library), ..Default::default() }).await.unwrap();
    let seen: Vec<_> = page.items.iter().map(|i| (&i.title, &i.overview)).collect();
    assert_eq!(told.as_deref(), Some("A lamp that was lit."), "{ended:?} {seen:?}");
}
