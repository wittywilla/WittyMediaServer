// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the tests share: real FFmpeg, test songs made with it, and separators that are small shell
//! programs.

#![allow(clippy::unwrap_used, dead_code, missing_docs)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use wms_config::MachineClass;
use wms_karaoke::{Config, Karaoke, Search, Settings, Song};
use wms_media::{Locate, Tools};

/// The FFmpeg of this machine.
pub async fn tools() -> Tools {
    Tools::locate(Locate::from_env()).await.expect("ffmpeg and ffprobe")
}

/// Whether this machine has no FFmpeg, which a test with real sound needs: it is skipped then.
pub async fn no_ffmpeg() -> bool {
    let none = Tools::locate(Locate::from_env()).await.is_err();
    if none {
        eprintln!("skipped: no FFmpeg here");
    }
    none
}

/// Runs ffmpeg to make a test file.
pub fn ffmpeg(args: &[&str], out: &Path) {
    let status = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(args)
        .arg(out)
        .status()
        .unwrap();
    assert!(status.success(), "ffmpeg couldn't make {out:?}");
}

/// A stereo song of `seconds`: a tone in the middle and a different one on the left.
pub fn song(dir: &Path, name: &str, seconds: u32) -> PathBuf {
    let path = dir.join(name);
    let graph = format!(
        "sine=frequency=440:sample_rate=44100:duration={seconds}[m];sine=frequency=660:sample_rate=44100:duration={seconds}[s];\
         [m]asplit[m1][m2];[m1][s]amix=inputs=2:normalize=0[l];[l][m2]join=inputs=2:channel_layout=stereo[out]"
    );
    ffmpeg(&["-filter_complex", &graph, "-map", "[out]"], &path);
    path
}

/// A shell program. Run through `/bin/sh` so that a freshly written file is never exec'd.
pub fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    path
}

/// A separator that writes a two-part song's vocals and accompaniment, taken from the input with
/// FFmpeg, and counts its runs.
pub fn fake_separator(dir: &Path) -> String {
    let body = format!(
        "echo run >> '{runs}'\n\
         echo ' 50%|#####     |' >&2\n\
         mkdir -p \"$2/model/song\"\n\
         ffmpeg -v error -nostdin -y -i \"$1\" \"$2/model/song/vocals.wav\" || exit 1\n\
         ffmpeg -v error -nostdin -y -i \"$1\" -t 1 \"$2/model/song/no_vocals.flac\" || exit 1\n\
         echo notes > \"$2/model/song/drums.wav\"\n\
         echo '100%|##########|' >&2\n",
        runs = dir.join("runs").display()
    );
    format!("/bin/sh '{}' {{input}} {{output}}", script(dir, "separator.sh", &body).display())
}

pub fn runs(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("runs")).map_or(0, |s| s.lines().count())
}

pub struct Rig {
    pub dir: tempfile::TempDir,
    pub karaoke: Karaoke,
    pub settings: Arc<Mutex<Settings>>,
    pub busy: Arc<Mutex<bool>>,
}

impl Rig {
    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    pub fn song(&self, id: i64, name: &str, seconds: u32) -> Song {
        Song { id, path: song(self.path(), name, seconds) }
    }

    pub fn set(&self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings.lock().unwrap());
    }

    /// Waits until nothing is being made.
    pub async fn settle(&self) {
        let started = std::time::Instant::now();
        while self.karaoke.making() {
            assert!(started.elapsed() < Duration::from_secs(120), "still making");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

pub struct NoDownloads;

impl wms_karaoke::download::Downloader for NoDownloads {
    fn download<'a>(
        &'a self,
        _url: &'a str,
        _to: &'a Path,
        _max: u64,
        _progress: &'a wms_karaoke::download::OnBytes<'a>,
    ) -> std::pin::Pin<Box<dyn Future<Output = wms_karaoke::Result<()>> + Send + 'a>> {
        Box::pin(async { Err(wms_karaoke::Error::Install("no downloads in this test".into())) })
    }
}

/// Karaoke in a folder of its own, finding no separator on the machine unless one is configured.
pub async fn rig(configure: impl FnOnce(&Path, &mut Config)) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let settings = Arc::new(Mutex::new(Settings::default()));
    let busy = Arc::new(Mutex::new(false));
    let (s, b) = (settings.clone(), busy.clone());
    let mut config = Config {
        data_dir: dir.path().join("data"),
        extras_dir: dir.path().join("data/media-extras"),
        work_dir: dir.path().join("cache"),
        command: None,
        tools: Tools::locate(Locate::from_env()).await.ok(),
        machine: MachineClass::Roomy,
        memory_mb: 16_000,
        settings: Arc::new(move || s.lock().unwrap().clone()),
        busy: Arc::new(move || *b.lock().unwrap()),
        search: Search::in_dirs(vec![dir.path().join("bin")]),
        downloader: Arc::new(NoDownloads),
    };
    configure(dir.path(), &mut config);
    Rig { karaoke: Karaoke::new(config), dir, settings, busy }
}

/// How long a file plays, by ffprobe.
pub async fn seconds(path: &Path) -> f64 {
    tools().await.probe(path).await.unwrap().duration_ms.unwrap() as f64 / 1000.0
}
