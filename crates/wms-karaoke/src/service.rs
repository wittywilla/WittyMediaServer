// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Karaoke as the server uses it. An app asks one thing, "the karaoke of this song", and the server
//! does what is right by itself: it uses the separator named in the configuration, the one it
//! installed or one already on the machine, and otherwise FFmpeg's quick version; it makes a version
//! the first time someone asks for one, the quick one at once and the real one behind it; and it
//! keeps what it made under a size cap.
//!
//! The server decides who may see a song before asking here; this takes a [`Song`] already allowed.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::task::AbortHandle;
use wms_config::MachineClass;
use wms_media::Tools;
use wms_scan::music::extras::{MULTITRACK, stem_mime};

use crate::accel::{self, Accel};
use crate::command::{CommandLine, split_words};
use crate::download::Downloader;
use crate::error::{Error, Result};
use crate::find::{self, Found, Origin, Search};
use crate::install;
use crate::keep;
use crate::pins;
use crate::queue::{Pushed, Queue};
use crate::separate::Separation;
use crate::stems::{self, Source, Stem, Upload};
use crate::worker::{self, Worker};
use crate::{approx, cache};

/// The least memory Demucs is offered with: separating a song on the processor holds about 3 GB at
/// its peak, and the server and the system need theirs.
pub const MIN_MEMORY_MB: u64 = 3500;
/// Real separations one account may start in an hour.
const REAL_PER_HOUR: usize = 30;
/// Quick versions one account may start in an hour.
const QUICK_PER_HOUR: usize = 40;
/// How long a song that failed isn't tried again by itself.
const FAILED_FOR: Duration = Duration::from_secs(6 * 60 * 60);
/// How long "nothing found" is believed before looking again.
const LOOK_AGAIN: Duration = Duration::from_secs(15 * 60);
/// The most accounts and songs remembered.
const MAX_NOTES: usize = 512;
/// How full the space for karaoke may get from work on the whole library, in percent.
const LIBRARY_FILL: u64 = 80;

/// Who may have karaoke made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Anyone, on first use.
    #[default]
    Auto,
    /// Only an administrator starts it.
    Admin,
    /// Nobody.
    Never,
}

/// The four karaoke settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// `karaokeAuto`.
    pub auto: Mode,
    /// `karaokeCacheMB`.
    pub cache_mb: u64,
    /// `karaokeLibrary` is "idle": make karaoke for the whole library while nothing else is going on.
    pub library_when_idle: bool,
    /// `karaokeDevice`; None is "auto", what the install chose.
    pub device: Option<Accel>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { auto: Mode::Auto, cache_mb: 2048, library_when_idle: false, device: None }
    }
}

/// A value a setting can't take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct SettingError(pub &'static str);

/// Whether a karaoke setting can take a value. Other keys are refused.
pub fn check_setting(key: &str, value: &str) -> std::result::Result<(), SettingError> {
    let (ok, why) = match key {
        "karaokeAuto" => (matches!(value, "auto" | "admin" | "never"), "karaokeAuto is auto, admin or never"),
        "karaokeCacheMB" => (
            value.parse::<u64>().is_ok_and(|n| (100..=1_000_000).contains(&n)),
            "karaokeCacheMB is a whole number from 100 to 1000000",
        ),
        "karaokeLibrary" => (matches!(value, "off" | "idle"), "karaokeLibrary is off or idle"),
        "karaokeDevice" => {
            (value == "auto" || Accel::parse(value).is_some(), "karaokeDevice is auto, cuda, rocm, mps, dml or cpu")
        }
        _ => (false, "not a karaoke setting"),
    };
    if ok { Ok(()) } else { Err(SettingError(why)) }
}

impl Settings {
    /// From stored values; one that is missing or can't be read is its default.
    pub fn read(get: impl Fn(&str) -> Option<String>) -> Settings {
        let value = |key: &str| get(key).filter(|v| check_setting(key, v).is_ok());
        let d = Settings::default();
        Settings {
            auto: match value("karaokeAuto").as_deref() {
                Some("admin") => Mode::Admin,
                Some("never") => Mode::Never,
                _ => d.auto,
            },
            cache_mb: value("karaokeCacheMB").and_then(|v| v.parse().ok()).unwrap_or(d.cache_mb),
            library_when_idle: value("karaokeLibrary").as_deref() == Some("idle"),
            device: value("karaokeDevice").and_then(|v| Accel::parse(&v)),
        }
    }
}

/// What karaoke is set up with.
pub struct Config {
    /// The server's data folder. Demucs is installed in `separator/` inside it.
    pub data_dir: PathBuf,
    /// Where uploads and what is made are kept.
    pub extras_dir: PathBuf,
    /// Where a separator works.
    pub work_dir: PathBuf,
    /// The separator command the owner named (`stemSeparator`), if any.
    pub command: Option<String>,
    /// FFmpeg, when there is one.
    pub tools: Option<Tools>,
    /// How small the machine is.
    pub machine: MachineClass,
    /// Its memory in megabytes; 0 when not known.
    pub memory_mb: u64,
    /// The settings as they are now.
    pub settings: Arc<dyn Fn() -> Settings + Send + Sync>,
    /// Whether people are being served work a separation should wait for.
    pub busy: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Where to look for a separator.
    pub search: Search,
    /// Where the install's files come from.
    pub downloader: Arc<dyn Downloader>,
}

/// A song whoever asks may see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Song {
    /// The item's number.
    pub id: i64,
    /// Its file.
    pub path: PathBuf,
}

/// Who asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ask {
    /// The account.
    pub account: i64,
    /// An administrator.
    pub admin: bool,
}

/// One thing an app plays, at its own loudness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Part {
    /// vocals, instrumental, drums, bass, other or full.
    pub name: &'static str,
    /// "vocals", "music", or "full" (the whole song, in a blend).
    pub role: &'static str,
    /// Its type.
    pub mime: &'static str,
    /// Changes when the file does.
    pub version: String,
}

/// How far a song's karaoke is, and what there is to play.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct State {
    /// "ready", "preparing" or "unavailable".
    pub state: &'static str,
    /// "stems" (really separated) or "approximate"; empty when nothing can be played.
    pub quality: &'static str,
    /// "parts" (each at its own loudness) or "blend" (the whole song against an instrumental).
    pub mix: &'static str,
    /// What to play.
    pub stems: Vec<Part>,
    /// Changes when what there is to play does.
    pub version: String,
    /// A really separated version is being made while this one plays.
    pub improving: bool,
    /// Of what is being made, 0 to 100, when that is known.
    pub progress: Option<u8>,
    /// Asking to prepare would start a better version.
    pub can_improve: bool,
    /// "installable" when there is no separator but one could be installed, "unsupported" when this
    /// machine can't have one; empty otherwise.
    pub separator: &'static str,
    /// Why it can't.
    pub separator_note: String,
    /// Why nothing can be played: not-a-file, off, admin-only, mono, no-voice, no-ffmpeg, busy, rate-limited,
    /// failed or not-made.
    pub reason: &'static str,
    /// The same for people.
    pub message: String,
    /// Ask again after this many seconds; 0 when nothing will change by itself.
    pub poll_seconds: u32,
}

impl Default for State {
    fn default() -> State {
        State {
            state: "unavailable",
            quality: "",
            mix: "",
            stems: Vec::new(),
            version: String::new(),
            improving: false,
            progress: None,
            can_improve: false,
            separator: "",
            separator_note: String::new(),
            reason: "",
            message: String::new(),
            poll_seconds: 0,
        }
    }
}

fn message(reason: &str) -> &'static str {
    match reason {
        "not-a-file" => "This isn't a file in a library, so there is nothing to make a karaoke version from.",
        "no-voice" => "A MIDI song has nobody singing, so there is nothing to take out. Play it as it is.",
        "off" => "Making karaoke versions is turned off on this server.",
        "admin-only" => "On this server, an administrator makes karaoke versions. Ask them for this song.",
        "mono" => {
            "This song is mono, so the quick version has nothing to work with. A separator on the server can still do it."
        }
        "no-ffmpeg" => "This server has neither FFmpeg nor a separator, so it can't make a karaoke version.",
        "busy" => "The server is busy just now. Try again in a little while.",
        "rate-limited" => "You've asked for a lot of karaoke versions in the last hour. Try again later.",
        "failed" => "The karaoke version couldn't be made.",
        "not-made" => "No karaoke version has been made for this song yet.",
        _ => "",
    }
}

/// Where an install is.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Progress {
    /// One is running.
    pub running: bool,
    /// What it is doing.
    pub phase: String,
    /// 0 to 100.
    pub percent: u8,
    /// Why the last one failed.
    pub failed: String,
}

/// One thing an install could be made for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Choice {
    /// Which.
    pub accel: Accel,
    /// Said for people.
    pub name: &'static str,
    /// Roughly what it downloads.
    pub download_mb: u32,
}

fn choice(accel: Accel) -> Choice {
    Choice { accel, name: accel.name(), download_mb: accel.download_mb() }
}

/// The installed Demucs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Installed {
    /// Its version.
    pub version: String,
    /// Its model.
    pub model: String,
    /// When, in seconds since 1970.
    pub installed: u64,
    /// The room it takes.
    pub size_bytes: u64,
    /// What songs run on now.
    pub accel: Accel,
    /// What the install chose.
    pub auto: Accel,
    /// What can be chosen.
    pub choices: Vec<Accel>,
}

/// Everything about installing a separator here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SeparatorState {
    /// It can be installed on this machine.
    pub supported: bool,
    /// Why not.
    pub why: String,
    /// "tiny", "small" or "roomy".
    pub machine: &'static str,
    /// The install running, or the last one's end.
    pub install: Progress,
    /// Demucs's version.
    pub demucs: &'static str,
    /// Its model.
    pub model: &'static str,
    /// uv's version.
    pub uv: &'static str,
    /// Python's version.
    pub python: &'static str,
    /// What an install would be made for unless told otherwise.
    pub accel: Accel,
    /// Why no graphics card would be used.
    pub why_processor: String,
    /// What this machine can use.
    pub choices: Vec<Choice>,
    /// What is installed.
    pub installed: Option<Installed>,
}

/// What became of an install asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallAnswer {
    /// Started.
    Started,
    /// One was running already.
    Running,
    /// Not done: "unsupported", "too-small", "installed" or "accel".
    Refused(&'static str, String),
}

/// The separator there is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SeparatorBrief {
    /// There is one.
    pub available: bool,
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Where it came from.
    pub source: Option<Origin>,
    /// This machine is big enough to use it.
    pub usable: bool,
}

/// What Settings shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Status {
    /// The separator.
    pub separator: SeparatorBrief,
    /// The quick version can be made (FFmpeg is there).
    pub approximate: bool,
    /// "tiny", "small" or "roomy".
    pub machine: &'static str,
    /// `karaokeAuto`.
    pub auto: Mode,
    /// `karaokeCacheMB`.
    pub cache_mb: u64,
    /// What the made versions take.
    pub used_bytes: u64,
    /// For how many songs.
    pub songs: usize,
}

/// What a step of the whole-library work did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryStep {
    /// The setting is off.
    Off,
    /// Not now, and why.
    Waiting(&'static str),
    /// This song was queued.
    Queued(i64),
}

#[derive(Default)]
struct Notes {
    looked: Option<Instant>,
    found: Option<Found>,
    asks: HashMap<(bool, i64), Vec<Instant>>,
    failed: HashMap<String, (&'static str, String, Instant)>,
    progress: HashMap<String, u8>,
    install: Progress,
    install_task: Option<AbortHandle>,
    /// Songs the library work has given up on since the server started.
    skip: HashSet<String>,
}

struct Inner {
    config: Config,
    queue: Arc<Queue>,
    worker: Worker,
    notes: Mutex<Notes>,
    look: tokio::sync::Mutex<()>,
    jobs: AtomicU64,
}

/// The karaoke feature. Cheap to clone.
#[derive(Clone)]
pub struct Karaoke(Arc<Inner>);

/// The machine's size in a word.
fn class(machine: MachineClass) -> &'static str {
    match machine {
        MachineClass::Tiny => "tiny",
        MachineClass::Small => "small",
        MachineClass::Roomy => "roomy",
    }
}

fn real_key(key: &str) -> String {
    format!("real:{key}")
}

fn quick_key(key: &str) -> String {
    format!("quick:{key}")
}

/// Removes a separator's working folder however the job ends.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    Ok(tokio::task::spawn_blocking(f).await.map_err(std::io::Error::other)?)
}

fn file_version(path: &Path) -> (u64, String) {
    let Ok(m) = std::fs::metadata(path) else { return (0, String::new()) };
    let at = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    (m.len(), format!("{:x}-{:x}", m.len(), at))
}

/// Chooses what an app plays from the stems a song has.
fn mix(stems: &[Stem], item_dir: &Path, media: &Path) -> (&'static str, &'static str, Vec<Part>) {
    let get = |n: &str| stems.iter().find(|s| s.name == n);
    let part = |name: &'static str, role, mime, path: &Path| Part { name, role, mime, version: file_version(path).1 };
    let stem = |s: &Stem, role| part(s.name, role, s.mime, &s.path);
    let instrumental = get("instrumental");
    let real = instrumental.filter(|s| s.source != Source::Approximate);
    let band = ["drums", "bass", "other"].map(get);
    if let Some(vocals) = get("vocals")
        && (real.is_some() || band.iter().any(Option::is_some))
    {
        let mut out = vec![stem(vocals, "vocals")];
        match real.filter(|_| !band.iter().all(Option::is_some)) {
            Some(i) => out.push(stem(i, "music")),
            None => out.extend(band.into_iter().flatten().map(|s| stem(s, "music"))),
        }
        return ("stems", "parts", out);
    }
    if let Some(i) = instrumental {
        // The copy encoded in the same run lines up with the quick instrumental; real stems line up
        // with the song itself.
        let copy = item_dir.join(stems::APPROX).join(approx::FULL);
        let approximate = i.source == Source::Approximate;
        let full = if approximate && stems::plain(&copy).is_some() { copy } else { media.to_path_buf() };
        // A MIDI song is played as the WAV file the server makes of it.
        let mime = if wms_midi::is_midi_name(&full) { "audio/wav" } else { stem_mime(&full.to_string_lossy()) };
        let out = vec![part("full", "full", mime, &full), stem(i, "music")];
        return (if approximate { "approximate" } else { "stems" }, "blend", out);
    }
    ("", "", Vec::new())
}

fn mix_version(parts: &[Part]) -> String {
    if parts.is_empty() {
        return String::new();
    }
    let mut hash = Sha256::new();
    for p in parts {
        hash.update(p.name);
        hash.update(&p.version);
    }
    crate::download::hex(&hash.finalize()[..8])
}

impl Karaoke {
    /// Karaoke with these settings. Nothing is started or looked for until it is asked.
    pub fn new(config: Config) -> Karaoke {
        let idle = if config.machine == MachineClass::Roomy { worker::IDLE } else { worker::IDLE_SMALL };
        Karaoke(Arc::new(Inner {
            config,
            queue: Arc::default(),
            worker: Worker::new(idle),
            notes: Mutex::default(),
            look: tokio::sync::Mutex::default(),
            jobs: AtomicU64::new(0),
        }))
    }

    fn notes(&self) -> MutexGuard<'_, Notes> {
        self.0.notes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn settings(&self) -> Settings {
        (self.0.config.settings)()
    }

    fn separator_dir(&self) -> PathBuf {
        self.0.config.data_dir.join(install::DIR_NAME)
    }

    fn item_dir(&self, song: &Song) -> PathBuf {
        self.0.config.extras_dir.join(stems::item_key(song.id, &song.path))
    }

    /// What installing the separator brought here, with each part's licence; empty when none is installed.
    pub async fn packages(&self) -> Result<Vec<crate::packages::Package>> {
        let dir = self.separator_dir();
        blocking(move || crate::packages::installed(&dir)).await
    }

    /// The numbers of the folders holding uploads made for a file like this song's: ask the library
    /// for their songs' paths and give those to [`Karaoke::adopt`].
    pub async fn like(&self, song: &Song) -> Result<HashSet<i64>> {
        let (root, id, media) = (self.0.config.extras_dir.clone(), song.id, song.path.clone());
        blocking(move || keep::like(&root, id, &media).into_iter().map(|(n, _)| n).collect()).await
    }

    /// Those of `songs` that may have uploads waiting under another number or path, for
    /// [`Karaoke::like`] and [`Karaoke::adopt`].
    pub async fn waiting(&self, songs: &[Song]) -> Result<Vec<Song>> {
        let root = self.0.config.extras_dir.clone();
        let songs = songs.to_vec();
        blocking(move || {
            let paths: Vec<_> = songs.iter().map(|s| (s.id, s.path.clone())).collect();
            keep::waiting(&root, &paths).into_iter().map(|n| songs[n].clone()).collect()
        })
        .await
    }

    /// Gives the song the uploads made for its file under another number or path; see [`keep::adopt`].
    pub async fn adopt(&self, song: &Song, songs: Vec<(i64, PathBuf)>) -> Result<()> {
        let (root, id, media) = (self.0.config.extras_dir.clone(), song.id, song.path.clone());
        blocking(move || keep::adopt(&root, id, &media, &songs)).await
    }

    /// The numbers of the songs that have a folder here: ask the library for their paths and give
    /// both to [`Karaoke::sweep`].
    pub async fn folder_songs(&self) -> Result<HashSet<i64>> {
        let root = self.0.config.extras_dir.clone();
        blocking(move || keep::folders(&root).into_iter().map(|(id, _)| id).collect()).await
    }

    /// Clears what was made for songs that are gone; see [`keep::sweep`].
    pub async fn sweep(&self, listed: HashSet<i64>, songs: Vec<(i64, PathBuf)>) -> Result<()> {
        let root = self.0.config.extras_dir.clone();
        blocking(move || keep::sweep(&root, &listed, &songs)).await
    }

    /// Removes everything kept for a forgotten title; see [`keep::forget`].
    pub async fn forget(&self, songs: Vec<(i64, PathBuf)>) -> Result<()> {
        let root = self.0.config.extras_dir.clone();
        blocking(move || keep::forget(&root, &songs)).await
    }

    /// The separator that would be used now: the configured command, else the installed Demucs, else
    /// one found on the machine. `again` looks afresh.
    pub async fn separator(&self, again: bool) -> Option<Found> {
        if let Some(line) = self.0.config.command.as_deref().filter(|l| !l.trim().is_empty()) {
            let command = CommandLine::parse(line).ok()?;
            let words = split_words(line);
            let name = Path::new(words.first()?).file_stem()?.to_string_lossy().into_owned();
            let origin = Origin::Config;
            return Some(Found { name, version: None, origin, command, env: Vec::new(), accel: None, worker: None });
        }
        if let Some(found) = install::installed(&self.separator_dir(), self.settings().device) {
            return Some(found);
        }
        let _one = self.0.look.lock().await;
        {
            let notes = self.notes();
            let fresh = notes.looked.is_some_and(|at| notes.found.is_some() || at.elapsed() < LOOK_AGAIN);
            if fresh && !again {
                return notes.found.clone();
            }
        }
        let found = find::discover(&self.0.config.search).await;
        match &found {
            Some(f) => {
                tracing::info!(cat = "extras", name = %f.name, path = %f.command.program().display(), "a stem separator was found")
            }
            None => tracing::debug!(cat = "extras", "no stem separator found"),
        }
        let mut notes = self.notes();
        notes.looked = Some(Instant::now());
        notes.found = found.clone();
        found
    }

    fn installable(&self) -> std::result::Result<(), (&'static str, String)> {
        install::supported().map_err(|why| ("unsupported", why))?;
        let c = &self.0.config;
        if c.machine == MachineClass::Tiny {
            let why = "This machine is too small to separate songs: one would take hours. Songs use the quick version.";
            return Err(("too-small", why.into()));
        }
        if c.memory_mb > 0 && c.memory_mb < MIN_MEMORY_MB {
            let why = format!(
                "This machine has {:.1} GB of memory; separating a song needs about 4 GB. Songs use the quick version.",
                c.memory_mb as f64 / 1024.0
            );
            return Err(("too-small", why));
        }
        Ok(())
    }

    fn allow(&self, quick: bool, account: i64) -> bool {
        let limit = if quick { QUICK_PER_HOUR } else { REAL_PER_HOUR };
        let hour = Duration::from_secs(3600);
        let mut notes = self.notes();
        if notes.asks.len() >= MAX_NOTES {
            notes.asks.retain(|_, t| t.last().is_some_and(|at| at.elapsed() < hour));
            if notes.asks.len() >= MAX_NOTES {
                return false;
            }
        }
        let recent = notes.asks.entry((quick, account)).or_default();
        recent.retain(|at| at.elapsed() < hour);
        if recent.len() >= limit {
            return false;
        }
        recent.push(Instant::now());
        true
    }

    fn fail(&self, job: String, reason: &'static str, why: String) {
        let mut notes = self.notes();
        if notes.failed.len() >= MAX_NOTES {
            notes.failed.retain(|_, f| f.2.elapsed() < FAILED_FOR);
            if notes.failed.len() >= MAX_NOTES {
                notes.failed.clear();
            }
        }
        notes.failed.insert(job, (reason, why, Instant::now()));
    }

    fn failure(&self, job: &str) -> Option<(&'static str, String)> {
        let notes = self.notes();
        notes.failed.get(job).filter(|f| f.2.elapsed() < FAILED_FOR).map(|f| (f.0, f.1.clone()))
    }

    fn set_progress(&self, job: &str, percent: Option<u8>) {
        let mut notes = self.notes();
        match percent {
            Some(p) => notes.progress.insert(job.to_owned(), p.min(100)),
            None => notes.progress.remove(job),
        };
    }

    /// What a song has, without the separator's folder while it is being written.
    async fn current(&self, song: &Song, making: bool) -> Result<(&'static str, &'static str, Vec<Part>)> {
        let (dir, media) = (self.item_dir(song), song.path.clone());
        blocking(move || {
            let mut list = stems::list(&dir, &media);
            list.retain(|s| s.name != MULTITRACK && !(making && s.source == Source::Separated));
            mix(&list, &dir, &media)
        })
        .await
    }

    async fn tidy(&self, keep: &str) {
        let (root, limit, keep) = (self.0.config.extras_dir.clone(), self.settings().cache_mb << 20, keep.to_owned());
        if let Ok((songs, bytes)) = blocking(move || cache::evict(&root, limit, &keep)).await
            && songs > 0
        {
            tracing::info!(cat = "extras", songs, bytes, "old karaoke versions were cleared to make room");
        }
    }

    fn start_quick(&self, song: &Song, tools: Tools) -> Pushed {
        let key = stems::item_key(song.id, &song.path);
        let job = quick_key(&key);
        let (this, song) = (self.clone(), song.clone());
        self.0.queue.push(job.clone(), true, async move {
            let dir = this.item_dir(&song).join(stems::APPROX);
            let started = Instant::now();
            match approx::make(&tools, &song.path, &dir).await {
                Ok(()) => {
                    tracing::info!(cat = "extras", item = song.id, took = ?started.elapsed(), "a quick karaoke version was made");
                    this.tidy(&key).await;
                }
                Err(e) => {
                    tracing::warn!(cat = "extras", item = song.id, error = %e, "the quick karaoke version couldn't be made");
                    let reason = if matches!(e, Error::Mono) { "mono" } else { "failed" };
                    this.fail(job, reason, e.to_string());
                }
            }
        })
    }

    /// Separates a song into its folder. The queue's real jobs run this.
    async fn separate(&self, song: &Song, found: &Found) -> Result<Vec<&'static str>> {
        let key = stems::item_key(song.id, &song.path);
        let n = self.0.jobs.fetch_add(1, Ordering::Relaxed);
        let scratch = Scratch(self.0.config.work_dir.join(format!("stems-{key}-{}-{n}", std::process::id())));
        tokio::fs::create_dir_all(&scratch.0).await?;
        if found.origin == Origin::Installed {
            install::refresh_scripts(&self.separator_dir())?;
        }
        let job = real_key(&key);
        let progress = |p: u8| self.set_progress(&job, Some(p));
        let tools = self.0.config.tools.as_ref();
        let separation = Separation {
            worker: &self.0.worker,
            ffmpeg_dir: tools.and_then(|t| t.ffmpeg.parent()),
            progress: &progress,
            timeout: Duration::from_secs(45 * 60),
        };
        let parts = scratch.0.join("parts");
        separation.song(found, &song.path, &parts).await?;
        if let Some(tools) = tools {
            stems::compact(tools, &parts).await;
        }
        let item = self.item_dir(song);
        let dst = item.join(stems::SEPARATED);
        let kept = blocking(move || stems::collect(&parts, &dst)).await??;
        // Real parts replace the quick pair.
        if kept.iter().any(|k| matches!(*k, "vocals" | "instrumental")) {
            let _ = tokio::fs::remove_dir_all(item.join(stems::APPROX)).await;
        }
        self.tidy(&key).await;
        Ok(kept)
    }

    fn start_real(&self, song: &Song, found: Found) -> Pushed {
        let job = real_key(&stems::item_key(song.id, &song.path));
        let (this, song) = (self.clone(), song.clone());
        self.0.queue.push(job.clone(), false, async move {
            let started = Instant::now();
            match this.separate(&song, &found).await {
                Ok(parts) => tracing::info!(cat = "extras", item = song.id, ?parts, took = ?started.elapsed(), "a song was separated into stems"),
                Err(e) => {
                    tracing::warn!(cat = "extras", item = song.id, error = %e, "the song couldn't be separated");
                    this.notes().skip.insert(job.clone());
                    this.fail(job.clone(), "failed", e.to_string());
                }
            }
            this.set_progress(&job, None);
        })
    }

    /// What a song's karaoke is now; with `prepare`, after starting what is missing. `prepare`'s
    /// value is whether the quick version is wanted: an app that makes its own as the song plays
    /// asks for the real one only.
    pub async fn state(&self, song: &Song, ask: Ask, prepare: Option<bool>) -> Result<State> {
        let settings = self.settings();
        let mut out = State::default();
        let found = self.separator(false).await;
        let key = stems::item_key(song.id, &song.path);
        let (quick_job, real_job) = (quick_key(&key), real_key(&key));
        let may = match settings.auto {
            Mode::Auto => true,
            Mode::Admin => ask.admin,
            Mode::Never => false,
        };
        // A MIDI song has no singing to take out: nothing is made of it.
        let midi = wms_midi::is_midi_name(&song.path);
        let is_file = tokio::fs::metadata(&song.path).await.is_ok_and(|m| m.is_file());
        let tools = self.0.config.tools.clone();
        let tiny = self.0.config.machine == MachineClass::Tiny;
        let queue = &self.0.queue;
        // What was being made when this answer began: a job that ends while it is worked out must not
        // leave it saying "nothing made", which would tell a player to stop asking.
        let was_making = queue.holds(&quick_job) || queue.holds(&real_job);
        let (mut quality, mut how, mut parts) = self.current(song, queue.holds(&real_job)).await?;
        let mut want_real =
            is_file && !midi && quality != "stems" && found.is_some() && !tiny && self.failure(&real_job).is_none();
        let mut why = "";
        if let Some(quick) = prepare
            && may
            && is_file
            && !midi
        {
            if quality.is_empty()
                && quick
                && let Some(tools) = tools.clone()
                && self.failure(&quick_job).is_none()
                && !queue.holds(&quick_job)
            {
                if !self.allow(true, ask.account) {
                    why = "rate-limited";
                } else if self.start_quick(song, tools) == Pushed::Full {
                    why = "busy";
                }
            }
            if want_real
                && !queue.holds(&real_job)
                && let Some(found) = found.clone()
            {
                if self.0.config.machine == MachineClass::Small && (self.0.config.busy)() {
                    why = "busy";
                } else if !ask.admin && !self.allow(false, ask.account) {
                    why = "rate-limited";
                } else if self.start_real(song, found) == Pushed::Full {
                    why = "busy";
                }
            }
        }
        let (real, quick) = (queue.holds(&real_job), queue.holds(&quick_job));
        if was_making && !real && !quick {
            // It finished meanwhile: what it made is there now.
            (quality, how, parts) = self.current(song, false).await?;
            want_real &= quality != "stems";
        }
        out.can_improve = want_real && may && !real;
        if quality != "stems" && found.is_none() && !midi {
            match self.installable() {
                Ok(()) => out.separator = "installable",
                Err((_, why)) => (out.separator, out.separator_note) = ("unsupported", why),
            }
        }
        let progress = self.notes().progress.get(&real_job).copied();
        if !parts.is_empty() {
            (out.state, out.quality, out.mix) = ("ready", quality, how);
            out.version = mix_version(&parts);
            out.stems = parts;
            let dir = self.item_dir(song);
            blocking(move || cache::touch(&dir)).await?;
            if real && quality != "stems" {
                (out.improving, out.progress, out.poll_seconds) = (true, progress, 5);
            }
            return Ok(out);
        }
        if real || quick {
            (out.state, out.poll_seconds) = ("preparing", 2);
            if !quick {
                (out.progress, out.poll_seconds) = (progress, 4);
            }
            return Ok(out);
        }
        let (quick_failed, real_failed) = (self.failure(&quick_job), self.failure(&real_job));
        let no_real = found.is_none() || tiny;
        let (reason, detail) = if !is_file {
            ("not-a-file", None)
        } else if midi {
            ("no-voice", None)
        } else if settings.auto == Mode::Never {
            ("off", None)
        } else if !may {
            ("admin-only", None)
        } else if !why.is_empty() {
            (why, None)
        } else if let Some((reason, detail)) = quick_failed.filter(|_| no_real || real_failed.is_some()) {
            (reason, Some(real_failed.map_or(detail, |f| f.1)))
        } else if let Some((_, detail)) = real_failed {
            // The quick one may still be asked for, and is then made.
            ("failed", Some(detail))
        } else if tools.is_none() && no_real {
            ("no-ffmpeg", None)
        } else {
            out.can_improve = may;
            ("not-made", None)
        };
        out.reason = reason;
        out.message = message(reason).to_owned();
        // Why a song failed, without where the server keeps things.
        if let (Some(detail), true) = (detail, ask.admin && reason == "failed") {
            out.message = format!("{} {detail}", out.message);
        }
        Ok(out)
    }

    /// The parts a song has.
    pub async fn stems(&self, song: &Song) -> Result<Vec<Stem>> {
        let (dir, media) = (self.item_dir(song), song.path.clone());
        blocking(move || stems::list(&dir, &media)).await
    }

    /// The file behind one part, or `full` (the whole song, to blend against an instrumental).
    pub async fn stem_file(&self, song: &Song, name: &str) -> Result<Option<Stem>> {
        let list = self.stems(song).await?;
        if name != "full" {
            return Ok(list.into_iter().find(|s| s.name == name));
        }
        let approximate = list.iter().any(|s| s.name == "instrumental" && s.source == Source::Approximate);
        let copy = self.item_dir(song).join(stems::APPROX).join(approx::FULL);
        let (path, source) = match stems::plain(&copy) {
            Some(_) if approximate => (copy, Source::Approximate),
            _ => (song.path.clone(), Source::Beside),
        };
        let Ok(m) = tokio::fs::metadata(&path).await else { return Ok(None) };
        let mime = stem_mime(&path.to_string_lossy());
        Ok(m.is_file().then_some(Stem { name: "full", size: m.len(), mime, path, source }))
    }

    /// Starts an upload of one part.
    pub async fn upload(&self, song: &Song, name: &str) -> Result<Upload> {
        let upload = Upload::begin(&self.item_dir(song), name).await?.made_for(&song.path);
        Ok(upload)
    }

    /// Removes an uploaded part. False when none was uploaded.
    pub async fn delete_upload(&self, song: &Song, name: &str) -> Result<bool> {
        let (dir, name) = (self.item_dir(song), name.to_owned());
        blocking(move || stems::remove_upload(&dir, &name)).await?
    }

    /// Separates at most one song of the library, if the setting asks for it and the server has
    /// nothing else to do. `songs` are the library's, in the order to take them. The server calls
    /// this now and then while the setting is on.
    pub async fn library_step(&self, songs: impl IntoIterator<Item = Song>) -> Result<LibraryStep> {
        let settings = self.settings();
        if !settings.library_when_idle || settings.auto == Mode::Never {
            return Ok(LibraryStep::Off);
        }
        if self.0.config.machine == MachineClass::Tiny {
            return Ok(LibraryStep::Waiting("this machine is too small"));
        }
        let Some(found) = self.separator(false).await else {
            return Ok(LibraryStep::Waiting("no separator is installed"));
        };
        if (self.0.config.busy)() {
            return Ok(LibraryStep::Waiting("someone is being served"));
        }
        if self.0.queue.busy() {
            return Ok(LibraryStep::Waiting("something else is being made"));
        }
        // It stops well before the space is full, so it never clears what people sang to make room
        // for what they might.
        let root = self.0.config.extras_dir.clone();
        let (used, _) = blocking(move || cache::usage(&root)).await?;
        if used * 100 >= (settings.cache_mb << 20) * LIBRARY_FILL {
            return Ok(LibraryStep::Waiting("the space for karaoke versions is nearly full"));
        }
        for song in songs {
            if wms_midi::is_midi_name(&song.path) {
                continue;
            }
            let job = real_key(&stems::item_key(song.id, &song.path));
            if self.notes().skip.contains(&job) || self.failure(&job).is_some() {
                continue;
            }
            if !tokio::fs::metadata(&song.path).await.is_ok_and(|m| m.is_file()) {
                continue;
            }
            if self.current(&song, false).await?.0 == "stems" {
                continue;
            }
            self.start_real(&song, found);
            return Ok(LibraryStep::Queued(song.id));
        }
        Ok(LibraryStep::Waiting("every song is done"))
    }

    /// Whether anything is being made.
    pub fn making(&self) -> bool {
        self.0.queue.busy()
    }

    /// What Settings shows. `again` looks for a separator afresh.
    pub async fn status(&self, again: bool) -> Result<Status> {
        let found = self.separator(again).await;
        let root = self.0.config.extras_dir.clone();
        let (used_bytes, songs) = blocking(move || cache::usage(&root)).await?;
        let settings = self.settings();
        let c = &self.0.config;
        Ok(Status {
            separator: SeparatorBrief {
                available: found.is_some(),
                name: found.as_ref().map(|f| f.name.clone()).unwrap_or_default(),
                version: found.as_ref().and_then(|f| f.version.clone()).unwrap_or_default(),
                source: found.as_ref().map(|f| f.origin),
                usable: found.is_some() && c.machine != MachineClass::Tiny,
            },
            approximate: c.tools.is_some(),
            machine: class(c.machine),
            auto: settings.auto,
            cache_mb: settings.cache_mb,
            used_bytes,
            songs,
        })
    }

    /// Whether a separator can be installed, is, or is being.
    pub async fn separator_state(&self) -> Result<SeparatorState> {
        let why = self.installable().err().map(|(_, why)| why).unwrap_or_default();
        let dir = self.separator_dir();
        let device = self.settings().device;
        let (machine, installed) = blocking(move || {
            let installed = install::read_info(&dir).map(|info| Installed {
                accel: install::installed(&dir, device).and_then(|f| f.accel).unwrap_or(info.accel),
                size_bytes: install::size(&dir),
                choices: info.choices(),
                auto: info.accel,
                version: info.version,
                model: info.model,
                installed: info.installed,
            });
            (accel::Machine::here(), installed)
        })
        .await?;
        Ok(SeparatorState {
            supported: why.is_empty(),
            why,
            machine: class(self.0.config.machine),
            install: self.notes().install.clone(),
            demucs: pins::DEMUCS_VERSION,
            model: pins::MODEL,
            uv: pins::UV_VERSION,
            python: pins::PYTHON_VERSION,
            accel: machine.best(),
            why_processor: machine.why_processor().unwrap_or_default().to_owned(),
            choices: machine.usable().into_iter().map(choice).collect(),
            installed,
        })
    }

    /// Installs Demucs in the background, for `accel` or the best this machine has.
    pub fn install(&self, accel: Option<Accel>) -> InstallAnswer {
        if let Err((reason, why)) = self.installable() {
            return InstallAnswer::Refused(reason, why);
        }
        if install::read_info(&self.separator_dir()).is_some() {
            return InstallAnswer::Refused("installed", "Demucs is already installed.".into());
        }
        let machine = accel::Machine::here();
        let accel = accel.unwrap_or_else(|| machine.best());
        if !machine.usable().contains(&accel) {
            return InstallAnswer::Refused("accel", format!("This machine can't use {}.", accel.name()));
        }
        let mut notes = self.notes();
        if notes.install.running {
            return InstallAnswer::Running;
        }
        notes.install = Progress { running: true, phase: "Starting".into(), percent: 0, failed: String::new() };
        let this = self.clone();
        let task = tokio::spawn(async move {
            let dir = this.separator_dir();
            let step = |phase: &str, percent: u8| {
                let mut notes = this.notes();
                notes.install.phase = phase.to_owned();
                notes.install.percent = percent;
            };
            let spec = install::Install {
                dir: &dir,
                downloader: this.0.config.downloader.as_ref(),
                ffmpeg_dir: this.0.config.tools.as_ref().and_then(|t| t.ffmpeg.parent()),
                accel,
                step: &step,
            };
            tracing::info!(cat = "extras", accel = accel.id(), "installing Demucs for karaoke");
            let result = spec.run().await;
            let mut notes = this.notes();
            notes.install.running = false;
            notes.install_task = None;
            match result {
                Ok(info) => tracing::info!(cat = "extras", accel = info.accel.id(), "Demucs is installed for karaoke"),
                Err(e) => {
                    tracing::error!(cat = "extras", error = %e, "installing Demucs failed");
                    notes.install.failed = e.to_string();
                }
            }
        });
        notes.install_task = Some(task.abort_handle());
        InstallAnswer::Started
    }

    /// Removes the installed Demucs, or stops its install and removes what that had done. True when
    /// an install was stopped.
    pub async fn remove_separator(&self) -> Result<bool> {
        let task = {
            let mut notes = self.notes();
            let task = notes.install_task.take();
            notes.install = Progress::default();
            task
        };
        let stopped = task.is_some();
        if let Some(task) = task {
            task.abort();
            // Its programs are killed as its future is dropped; wait for that before removing files.
            while !task.is_finished() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        self.0.worker.stop().await; // it holds the folder's files open while it runs
        let dir = self.separator_dir();
        blocking(move || install::remove(&dir)).await??;
        let mut notes = self.notes();
        notes.looked = None;
        notes.failed.clear();
        Ok(stopped)
    }

    /// Stops the worker and drops what is waiting: the server is stopping.
    pub async fn shutdown(&self) {
        self.0.queue.clear();
        if let Some(task) = self.notes().install_task.take() {
            task.abort();
        }
        self.0.worker.stop().await;
    }
}
