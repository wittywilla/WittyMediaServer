// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The real thing: installs the processor-only Demucs with this crate's installer into the build's
//! own folder, separates a generated tone mix, prints time and memory, and removes it.

#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use common::{ffmpeg, rig, seconds};
use wms_karaoke::download::HttpDownloader;
use wms_karaoke::{Accel, Ask, InstallAnswer, Origin, Song};

/// The most memory, in MB, any process running from `dir` held, watched until `stop`.
fn watch(dir: String, stop: Arc<AtomicBool>, peak: Arc<AtomicU64>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            for e in std::fs::read_dir("/proc").unwrap().filter_map(|e| e.ok()) {
                let p = e.path();
                let runs = std::fs::read(p.join("cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).contains(&dir));
                let Ok(status) = std::fs::read_to_string(p.join("status")) else { continue };
                if let Some(line) = status.lines().find(|l| runs && l.starts_with("VmHWM:")) {
                    let kb: u64 = line.split_whitespace().nth(1).unwrap().parse().unwrap();
                    peak.fetch_max(kb >> 10, Ordering::Relaxed);
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    })
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "downloads about 500 MB from the internet and takes minutes; run by hand with --ignored --nocapture"]
async fn install_and_separate_for_real() {
    let base = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("real-demucs");
    let _ = std::fs::remove_dir_all(&base);
    let data = base.join("data");
    let rig = rig(|_, c| {
        c.data_dir = data.clone();
        c.downloader = Arc::new(HttpDownloader::new().unwrap());
    })
    .await;
    let dir = data.join("separator");

    let started = Instant::now();
    assert_eq!(rig.karaoke.install(Some(Accel::Cpu)), InstallAnswer::Started);
    let mut phase = String::new();
    loop {
        let p = rig.karaoke.separator_state().await.unwrap().install;
        if p.phase != phase {
            phase = p.phase.clone();
            println!("{:>6.1} s  {:>3}%  {phase}", started.elapsed().as_secs_f64(), p.percent);
        }
        if !p.running {
            assert_eq!(p.failed, "");
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let state = rig.karaoke.separator_state().await.unwrap().installed.unwrap();
    println!("installed in {:.1} s, {} MB", started.elapsed().as_secs_f64(), state.size_bytes >> 20);

    // A tone mix: a low pulse, a middle tone and noise, stereo, half a minute.
    let path = rig.path().join("Tone Mix.flac");
    ffmpeg(
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=110:beep_factor=4:sample_rate=44100:duration=30",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=523:sample_rate=44100:duration=30",
            "-f",
            "lavfi",
            "-i",
            "anoisesrc=amplitude=0.05:sample_rate=44100:duration=30",
            "-filter_complex",
            "[0][1][2]amix=inputs=3:normalize=0,aformat=channel_layouts=stereo",
        ],
        &path,
    );
    let (stop, peak) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
    let watcher = watch(dir.to_str().unwrap().to_owned(), stop.clone(), peak.clone());
    let admin = Ask { account: 1, admin: true };
    for (id, what) in [(1, "first song (Demucs starting)"), (2, "second song (kept running)")] {
        let copy = rig.path().join(format!("Tone Mix {id}.flac"));
        std::fs::copy(&path, &copy).unwrap();
        let song = Song { id, path: copy };
        let started = Instant::now();
        rig.karaoke.state(&song, admin, Some(false)).await.unwrap();
        while rig.karaoke.making() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let got = rig.karaoke.state(&song, admin, None).await.unwrap();
        assert_eq!((got.state, got.quality), ("ready", "stems"), "{got:?}");
        println!(
            "{what}: {:.1} s for 30 s of sound, peak {} MB",
            started.elapsed().as_secs_f64(),
            peak.load(Ordering::Relaxed)
        );
        let parts = rig.karaoke.stems(&song).await.unwrap();
        let names: Vec<_> = parts.iter().map(|s| (s.name, s.mime, s.size)).collect();
        println!("{names:?}");
        assert_eq!(parts.iter().map(|s| s.name).collect::<Vec<_>>(), ["vocals", "drums", "bass", "other"]);
        for part in &parts {
            assert!((seconds(&part.path).await - 30.0).abs() < 0.2);
        }
    }
    stop.store(true, Ordering::Relaxed);
    watcher.join().unwrap();
    assert_eq!(rig.karaoke.separator(false).await.unwrap().origin, Origin::Installed);

    assert!(!rig.karaoke.remove_separator().await.unwrap());
    assert!(!dir.exists());
    std::fs::remove_dir_all(&base).unwrap();
}
