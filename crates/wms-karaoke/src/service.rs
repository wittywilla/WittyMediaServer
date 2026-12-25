// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Karaoke as the server uses it. An app asks one thing, "the karaoke of this song", and the server
//! does what is right by itself: it uses the parts the song already has, else the quick version, made
//! the first time someone asks for one (and, when the owner named a separator program, the real one
//! behind it); and it keeps what it made under a size cap.
//!
//! The server decides who may see a song before asking here; this takes a [`Song`] already allowed.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest, Sha256};
use witty_voice::Strength;
use wms_config::MachineClass;
use wms_media::Tools;
use wms_scan::music::extras::{MULTITRACK, stem_mime};

use crate::command::CommandLine;
use crate::error::{Error, Result};
use crate::keep;
use crate::queue::{Pushed, Queue};
use crate::separate::Separation;
use crate::stems::{self, Source, Stem, Upload};
use crate::{approx, cache};

/// Real separations one account may start in an hour.
const REAL_PER_HOUR: usize = 30;
/// Quick versions one account may start in an hour.
const QUICK_PER_HOUR: usize = 40;
/// How long a song that failed isn't tried again by itself.
const FAILED_FOR: Duration = Duration::from_secs(6 * 60 * 60);
/// The most accounts and songs remembered.
const MAX_NOTES: usize = 512;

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

/// The karaoke settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// `karaokeAuto`.
    pub auto: Mode,
    /// `karaokeCacheMB`.
    pub cache_mb: u64,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { auto: Mode::Auto, cache_mb: 2048 }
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
        }
    }
}

/// What karaoke is set up with.
pub struct Config {
    /// Where uploads and what is made are kept.
    pub extras_dir: PathBuf,
    /// Where a separator works.
    pub work_dir: PathBuf,
    /// The separator program the owner named (`stemSeparator`), if any.
    pub command: Option<String>,
    /// FFmpeg, when there is one.
    pub tools: Option<Tools>,
    /// How small the machine is.
    pub machine: MachineClass,
    /// The settings as they are now.
    pub settings: Arc<dyn Fn() -> Settings + Send + Sync>,
    /// Whether people are being served work a separation should wait for.
    pub busy: Arc<dyn Fn() -> bool + Send + Sync>,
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
    /// Why nothing can be played: not-a-file, off, admin-only, mono, no-voice, no-ffmpeg, busy, rate-limited,
    /// failed or not-made.
    pub reason: &'static str,
    /// The same for people.
    pub message: String,
    /// Ask again after this many seconds; 0 when nothing will change by itself.
    pub poll_seconds: u32,
    /// The ways there are of taking the voice out, to choose from.
    pub ways: Vec<Way>,
    /// The way this answer is about: the one playing, else the one asked for; empty when neither.
    pub way: &'static str,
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
            reason: "",
            message: String::new(),
            poll_seconds: 0,
            ways: Vec::new(),
            way: "",
        }
    }
}

fn message(reason: &str) -> &'static str {
    match reason {
        "not-a-file" => "This isn't a file in a library, so there is nothing to make a karaoke version from.",
        "no-voice" => "A MIDI song has nobody singing, so there is nothing to take out. Play it as it is.",
        "off" => "Making karaoke versions is turned off on this server.",
        "admin-only" => "On this server, an administrator makes karaoke versions. Ask them for this song.",
        "mono" => "This song is mono, so the quick version has nothing to work with.",
        "no-ffmpeg" => "This server has no FFmpeg, so it can't make a karaoke version.",
        "no-parts" => "This song has no parts of its own.",
        "busy" => "The server is busy just now. Try again in a little while.",
        "rate-limited" => "You've asked for a lot of karaoke versions in the last hour. Try again later.",
        "failed" => "The karaoke version couldn't be made.",
        "not-made" => "No karaoke version has been made for this song yet.",
        _ => "",
    }
}

/// One way of taking the voice out of a song.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Way {
    /// What an app asks for it by.
    pub id: &'static str,
    /// What it is called.
    pub name: &'static str,
    /// It can be chosen.
    pub available: bool,
    /// Why it can't; empty when it can.
    pub reason: &'static str,
}

/// A way someone chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// The quick way.
    Quick,
    /// The quick way, taking more.
    Strong,
    /// The parts the song has.
    Own,
}

impl Pick {
    /// The way an app named.
    #[must_use]
    pub fn parse(id: &str) -> Option<Pick> {
        match id {
            "quick" => Some(Pick::Quick),
            "quick-strong" => Some(Pick::Strong),
            "own" => Some(Pick::Own),
            _ => None,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Pick::Quick => "quick",
            Pick::Strong => "quick-strong",
            Pick::Own => "own",
        }
    }

    /// The strength of a quick way; none for the song's own parts.
    fn strength(self) -> Option<Strength> {
        match self {
            Pick::Quick => Some(Strength::Normal),
            Pick::Strong => Some(Strength::Strong),
            Pick::Own => None,
        }
    }
}

/// The folder a quick version of a strength is kept in.
fn quick_dir(strength: Strength) -> &'static str {
    match strength {
        Strength::Normal => stems::APPROX,
        Strength::Strong => stems::APPROX_STRONG,
    }
}

/// A song's parts as one way has them; with no way chosen, its own and else the quick one.
fn parts_of(dir: &Path, media: &Path, pick: Option<Pick>) -> Vec<Stem> {
    let mut list = stems::list(dir, media);
    match pick {
        None => {}
        Some(Pick::Own) => list.retain(|s| s.source != Source::Approximate),
        Some(p) => {
            let strength = p.strength().unwrap_or_default();
            let path = dir.join(quick_dir(strength)).join(approx::INSTRUMENTAL);
            list.clear();
            if let Some(size) = stems::plain(&path) {
                let mime = stem_mime(approx::INSTRUMENTAL);
                list.push(Stem { name: "instrumental", size, mime, path, source: Source::Approximate });
            }
        }
    }
    list
}

/// Every way, the default first. Apps draw what is here, in this order. `own` says whether the song
/// asked about has parts of its own: ones beside it, or made by the program whoever runs the server named.
fn ways(ffmpeg: bool, own: bool) -> Vec<Way> {
    let quick = if ffmpeg { "" } else { "This server has no FFmpeg." };
    let parts = if own { "" } else { "This song has no parts of its own." };
    vec![
        Way { id: "quick", name: "Quick", available: ffmpeg, reason: quick },
        Way { id: "quick-strong", name: "Quick, stronger", available: ffmpeg, reason: quick },
        Way { id: "own", name: "Your own parts", available: own, reason: parts },
    ]
}

/// What became of a song that was to be ready ahead of time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Made {
    /// There is something to sing to, made now or before.
    Ready,
    /// Not now: making is turned off, or something else is being made.
    Later,
    /// The space for karaoke versions is used up.
    Full,
    /// It can't be made: the reason, as [`State::reason`] names it.
    Failed(&'static str),
}

/// What is left free of the space for karaoke versions, so that a song made ahead doesn't push out one that is sung.
const SPARE: u64 = 64 << 20;

/// What Settings shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Status {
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
    /// The ways there are of taking the voice out.
    pub ways: Vec<Way>,
}

#[derive(Default)]
struct Notes {
    asks: HashMap<(bool, i64), Vec<Instant>>,
    failed: HashMap<String, (&'static str, String, Instant)>,
    progress: HashMap<String, u8>,
}

struct Inner {
    config: Config,
    queue: Arc<Queue>,
    notes: Mutex<Notes>,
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

fn quick_key(key: &str, strength: Strength) -> String {
    format!("{}:{key}", quick_dir(strength))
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
fn mix(stems: &[Stem], media: &Path) -> (&'static str, &'static str, Vec<Part>) {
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
        let copy = i.path.with_file_name(approx::FULL);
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
    crate::stems::hex(&hash.finalize()[..8])
}

impl Karaoke {
    /// Karaoke with these settings. Nothing is started or looked for until it is asked.
    pub fn new(config: Config) -> Karaoke {
        Karaoke(Arc::new(Inner { config, queue: Arc::default(), notes: Mutex::default(), jobs: AtomicU64::new(0) }))
    }

    fn notes(&self) -> MutexGuard<'_, Notes> {
        self.0.notes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn settings(&self) -> Settings {
        (self.0.config.settings)()
    }

    fn item_dir(&self, song: &Song) -> PathBuf {
        self.0.config.extras_dir.join(stems::item_key(song.id, &song.path))
    }

    /// The numbers of the folders holding uploads made for a file like this song's: ask the library
    /// for their songs' paths and give those to [`Karaoke::adopt`].
    pub async fn like(&self, song: &Song) -> Result<HashSet<i64>> {
        let (root, id, media) = (self.0.config.extras_dir.clone(), song.id, song.path.clone());
        blocking(move || keep::like(&root, id, &media).into_iter().map(|(n, _)| n).collect()).await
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

    /// The separator program the owner named, when it can be run.
    fn command(&self) -> Option<CommandLine> {
        let line = self.0.config.command.as_deref().filter(|l| !l.trim().is_empty())?;
        CommandLine::parse(line).ok()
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
    async fn current(
        &self,
        song: &Song,
        making: bool,
        pick: Option<Pick>,
    ) -> Result<(&'static str, &'static str, Vec<Part>)> {
        let (dir, media) = (self.item_dir(song), song.path.clone());
        blocking(move || {
            let mut list = parts_of(&dir, &media, pick);
            list.retain(|s| s.name != MULTITRACK && !(making && s.source == Source::Separated));
            mix(&list, &media)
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

    fn start_quick(&self, song: &Song, tools: Tools, strength: Strength) -> Pushed {
        let key = stems::item_key(song.id, &song.path);
        let job = quick_key(&key, strength);
        let (this, song) = (self.clone(), song.clone());
        self.0.queue.push(job.clone(), true, async move {
            let dir = this.item_dir(&song).join(quick_dir(strength));
            let started = Instant::now();
            match approx::make(&tools, &song.path, &dir, strength).await {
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
    async fn separate(&self, song: &Song, command: &CommandLine) -> Result<Vec<&'static str>> {
        let key = stems::item_key(song.id, &song.path);
        let n = self.0.jobs.fetch_add(1, Ordering::Relaxed);
        let scratch = Scratch(self.0.config.work_dir.join(format!("stems-{key}-{}-{n}", std::process::id())));
        tokio::fs::create_dir_all(&scratch.0).await?;
        let job = real_key(&key);
        let progress = |p: u8| self.set_progress(&job, Some(p));
        let tools = self.0.config.tools.as_ref();
        let separation = Separation {
            ffmpeg_dir: tools.and_then(|t| t.ffmpeg.parent()),
            progress: &progress,
            timeout: Duration::from_secs(45 * 60),
        };
        let parts = scratch.0.join("parts");
        separation.song(command, &song.path, &parts).await?;
        if let Some(tools) = tools {
            stems::compact(tools, &parts).await;
        }
        let item = self.item_dir(song);
        let dst = item.join(stems::SEPARATED);
        let kept = blocking(move || stems::collect(&parts, &dst)).await??;
        // Real parts replace the quick pair.
        if kept.iter().any(|k| matches!(*k, "vocals" | "instrumental")) {
            for quick in [stems::APPROX, stems::APPROX_STRONG] {
                let _ = tokio::fs::remove_dir_all(item.join(quick)).await;
            }
        }
        self.tidy(&key).await;
        Ok(kept)
    }

    fn start_real(&self, song: &Song, command: CommandLine) -> Pushed {
        let job = real_key(&stems::item_key(song.id, &song.path));
        let (this, song) = (self.clone(), song.clone());
        self.0.queue.push(job.clone(), false, async move {
            let started = Instant::now();
            match this.separate(&song, &command).await {
                Ok(parts) => tracing::info!(cat = "extras", item = song.id, ?parts, took = ?started.elapsed(), "a song was separated into stems"),
                Err(e) => {
                    tracing::warn!(cat = "extras", item = song.id, error = %e, "the song couldn't be separated");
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
        self.state_of(song, ask, prepare, None).await
    }

    /// [`Karaoke::state`] for one way of taking the voice out.
    pub async fn state_of(&self, song: &Song, ask: Ask, prepare: Option<bool>, pick: Option<Pick>) -> Result<State> {
        let settings = self.settings();
        let mut out = State::default();
        let command = self.command();
        let strength = pick.and_then(Pick::strength);
        let quick_chosen = strength.is_some();
        let own = !self.current(song, false, Some(Pick::Own)).await?.2.is_empty();
        out.ways = ways(self.0.config.tools.is_some(), own);
        out.way = pick.map_or("", Pick::id);
        let key = stems::item_key(song.id, &song.path);
        let (quick_job, real_job) = (quick_key(&key, strength.unwrap_or_default()), real_key(&key));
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
        // A separator's work is nothing to who asked for a quick way.
        let separating = || !quick_chosen && queue.holds(&real_job);
        let was_making = queue.holds(&quick_job) || separating();
        let (mut quality, mut how, mut parts) = self.current(song, queue.holds(&real_job), pick).await?;
        let mut want_real = !quick_chosen
            && is_file
            && !midi
            && quality != "stems"
            && command.is_some()
            && !tiny
            && self.failure(&real_job).is_none();
        let mut why = "";
        if let Some(quick) = prepare
            && may
            && is_file
            && !midi
        {
            if quality.is_empty()
                && quick
                && pick != Some(Pick::Own)
                && let Some(tools) = tools.clone()
                && self.failure(&quick_job).is_none()
                && !queue.holds(&quick_job)
            {
                if !self.allow(true, ask.account) {
                    why = "rate-limited";
                } else if self.start_quick(song, tools, strength.unwrap_or_default()) == Pushed::Full {
                    why = "busy";
                }
            }
            if want_real
                && !queue.holds(&real_job)
                && let Some(command) = command.clone()
            {
                if self.0.config.machine == MachineClass::Small && (self.0.config.busy)() {
                    why = "busy";
                } else if !ask.admin && !self.allow(false, ask.account) {
                    why = "rate-limited";
                } else if self.start_real(song, command) == Pushed::Full {
                    why = "busy";
                }
            }
        }
        let (real, quick) = (separating(), queue.holds(&quick_job));
        if was_making && !real && !quick {
            // It finished meanwhile: what it made is there now.
            (quality, how, parts) = self.current(song, false, pick).await?;
            want_real &= quality != "stems";
        }
        out.can_improve = want_real && may && !real;
        let progress = self.notes().progress.get(&real_job).copied();
        if !parts.is_empty() {
            (out.state, out.quality, out.mix) = ("ready", quality, how);
            out.version = mix_version(&parts);
            out.way = match (quality, pick) {
                ("approximate", Some(p)) => p.id(),
                ("approximate", None) => Pick::Quick.id(),
                _ => Pick::Own.id(),
            };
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
        let no_real = command.is_none() || tiny;
        let (reason, detail) = if !is_file {
            ("not-a-file", None)
        } else if midi {
            ("no-voice", None)
        } else if settings.auto == Mode::Never {
            ("off", None)
        } else if pick == Some(Pick::Own) && command.is_none() {
            ("no-parts", None)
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

    /// Makes a song ready ahead of time and waits until it is: by the program whoever runs the server named, where there
    /// is one and the machine is up to it, else the quick way. Songs somebody waits for come first.
    pub async fn make_ahead(&self, song: &Song) -> Result<Made> {
        let settings = self.settings();
        let have = self.current(song, false, None).await?.0;
        let command = self.command().filter(|_| self.0.config.machine != MachineClass::Tiny);
        if have == "stems" || (have == "approximate" && command.is_none()) {
            return Ok(Made::Ready);
        }
        if settings.auto == Mode::Never || self.making() {
            return Ok(Made::Later);
        }
        if wms_midi::is_midi_name(&song.path) {
            return Ok(Made::Failed("no-voice"));
        }
        if !tokio::fs::metadata(&song.path).await.is_ok_and(|m| m.is_file()) {
            return Ok(Made::Failed("not-a-file"));
        }
        let root = self.0.config.extras_dir.clone();
        if blocking(move || cache::usage(&root)).await?.0 + SPARE > settings.cache_mb << 20 {
            return Ok(Made::Full);
        }
        let key = stems::item_key(song.id, &song.path);
        let job = match command {
            Some(command) => {
                self.start_real(song, command);
                real_key(&key)
            }
            None => {
                let Some(tools) = self.0.config.tools.clone() else { return Ok(Made::Failed("no-ffmpeg")) };
                self.start_quick(song, tools, Strength::Normal);
                quick_key(&key, Strength::Normal)
            }
        };
        while self.0.queue.holds(&job) {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        if !self.current(song, false, None).await?.2.is_empty() {
            return Ok(Made::Ready);
        }
        // Given up without a reason: the server is stopping.
        Ok(self.failure(&job).map_or(Made::Later, |(reason, _)| Made::Failed(reason)))
    }

    /// Whether people may have songs made on this server: everybody, or only administrators.
    pub fn may_make(&self, admin: bool) -> bool {
        match self.settings().auto {
            Mode::Auto => true,
            Mode::Admin => admin,
            Mode::Never => false,
        }
    }

    /// How far a song is that is being separated, 0 to 100.
    pub fn progress(&self, song: &Song) -> Option<u8> {
        self.notes().progress.get(&real_key(&stems::item_key(song.id, &song.path))).copied()
    }

    /// Which of these songs have something to sing to.
    pub async fn have(&self, songs: Vec<Song>) -> Result<HashSet<i64>> {
        let all: Vec<_> = songs.into_iter().map(|s| (s.id, self.item_dir(&s), s.path)).collect();
        blocking(move || {
            let there = |dir: &Path, media: &Path| stems::list(dir, media).iter().any(|s| s.name != MULTITRACK);
            all.into_iter().filter(|(_, dir, media)| there(dir, media)).map(|(id, _, _)| id).collect()
        })
        .await
    }

    /// The same words for people as [`State::message`] has.
    #[must_use]
    pub fn why(reason: &str) -> &'static str {
        message(reason)
    }

    /// The parts a song has.
    pub async fn stems(&self, song: &Song) -> Result<Vec<Stem>> {
        let (dir, media) = (self.item_dir(song), song.path.clone());
        blocking(move || stems::list(&dir, &media)).await
    }

    /// The file behind one part, or `full` (the whole song, to blend against an instrumental).
    pub async fn stem_file(&self, song: &Song, name: &str) -> Result<Option<Stem>> {
        self.stem_file_of(song, name, None).await
    }

    /// [`Karaoke::stem_file`] as one way of taking the voice out has it.
    pub async fn stem_file_of(&self, song: &Song, name: &str, pick: Option<Pick>) -> Result<Option<Stem>> {
        let (dir, media) = (self.item_dir(song), song.path.clone());
        let list = blocking(move || parts_of(&dir, &media, pick)).await?;
        if name != "full" {
            return Ok(list.into_iter().find(|s| s.name == name));
        }
        let copy = list
            .iter()
            .find(|s| s.name == "instrumental" && s.source == Source::Approximate)
            .map(|s| s.path.with_file_name(approx::FULL))
            .filter(|copy| stems::plain(copy).is_some());
        let (path, source) = match copy {
            Some(copy) => (copy, Source::Approximate),
            None => (song.path.clone(), Source::Beside),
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

    /// Whether anything is being made.
    pub fn making(&self) -> bool {
        self.0.queue.busy()
    }

    /// What Settings shows.
    pub async fn status(&self) -> Result<Status> {
        let root = self.0.config.extras_dir.clone();
        let (used_bytes, songs) = blocking(move || cache::usage(&root)).await?;
        let settings = self.settings();
        let c = &self.0.config;
        Ok(Status {
            approximate: c.tools.is_some(),
            machine: class(c.machine),
            auto: settings.auto,
            cache_mb: settings.cache_mb,
            used_bytes,
            songs,
            // For the server as a whole, a song's own parts are always a way.
            ways: ways(c.tools.is_some(), true),
        })
    }

    /// Drops what is waiting: the server is stopping.
    pub fn shutdown(&self) {
        self.0.queue.clear();
    }
}
