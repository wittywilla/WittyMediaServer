// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The words a scan is talked about in: its mode, its phases, its progress and its settings.

use std::sync::Arc;
use std::time::Duration;

use wms_media::Tools;

use super::modules::ScanModules;

/// How much a scan reads again (LIB-002).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScanMode {
    /// Reads again only what changed.
    #[default]
    Changes,
    /// Reads every file and describes every item again.
    Full,
}

impl ScanMode {
    /// The word kept in the database and sent.
    pub fn word(self) -> &'static str {
        match self {
            ScanMode::Changes => "changes",
            ScanMode::Full => "full",
        }
    }

    /// The mode a word names. Nothing is the usual one.
    pub fn from_word(word: &str) -> Option<ScanMode> {
        match word.trim() {
            "" | "changes" => Some(ScanMode::Changes),
            "full" => Some(ScanMode::Full),
            _ => None,
        }
    }
}

/// Part of a library a scan is kept to, when a watched folder changed (LIB-008): the rest is left as it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Scope {
    /// A folder and everything under it, or a file or folder that is gone.
    Tree(std::path::PathBuf),
    /// The files straight inside a folder, not its folders: a library folder that holds titles' files beside each
    /// other.
    Files(std::path::PathBuf),
}

impl Scope {
    /// Whether a file the library knows of lies in it. A track of a CUE sheet is the sheet's file.
    pub fn holds(&self, path: &std::path::Path) -> bool {
        let text = path.to_string_lossy();
        let file = std::path::Path::new(text.split("#track=").next().unwrap_or(&text));
        match self {
            Scope::Tree(top) => file.starts_with(top),
            Scope::Files(dir) => file.parent() == Some(dir.as_path()),
        }
    }

    /// Whether scanning it scans all of another.
    pub fn covers(&self, other: &Scope) -> bool {
        match (self, other) {
            (Scope::Tree(top), _) => other.path().starts_with(top),
            (Scope::Files(dir), Scope::Files(other)) => dir == other,
            (Scope::Files(_), Scope::Tree(_)) => false,
        }
    }

    /// The folder or file it starts from.
    pub fn path(&self) -> &std::path::Path {
        match self {
            Scope::Tree(p) | Scope::Files(p) => p,
        }
    }
}

/// The phases of a scan, as the activity panel names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Waiting for its turn: one library's folders are listed at a time.
    Waiting,
    /// Listing the folders and storing the titles their names give, one folder at a time.
    Looking,
    /// Marking what has gone, putting albums together, reading playlists.
    Tidying,
    /// Reading what is inside new and changed files.
    Reading,
    /// Reading sound formats of older videos.
    Sound,
    /// Handing what's new to be identified and described.
    Describing,
}

impl Phase {
    /// The phase in a person's words.
    pub fn words(self) -> &'static str {
        match self {
            Phase::Waiting => "Waiting for its turn",
            Phase::Looking => "Listing its folders",
            Phase::Reading => "Reading file details",
            Phase::Tidying => "Tidying up",
            Phase::Sound => "Reading sound formats",
            Phase::Describing => "Finding out about what's new",
        }
    }
}

/// Where a library's scan is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// No scan.
    Idle,
    /// Waiting for its turn at the disk.
    Queued,
    /// Under way.
    Running,
    /// Waiting to be resumed; the disk is given up meanwhile.
    Paused,
}

/// How far a scan has got.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    /// The library.
    pub library: i64,
    /// The phase.
    pub phase: Phase,
    /// The file or folder it is on.
    pub current: String,
    /// Files looked at so far.
    pub done: u64,
    /// What the phase has to get through, when known (describing counts its own); 0 when not.
    pub total: u64,
    /// When it began, Unix seconds.
    pub started_at: i64,
    /// How much it reads again.
    pub mode: ScanMode,
    /// A restart cut it short and it is carrying on.
    pub resumed: bool,
    /// The scan's own id, the same through its events and for as long as it runs.
    pub scan: String,
    /// Files looked at so far in the whole scan (`done` counts the phase's own).
    pub looked: u64,
    /// Items taken in so far.
    pub found: u64,
}

impl Progress {
    /// How many files the whole scan looks at: known when it has been through the folders, which it doesn't count first.
    pub fn counted(&self) -> Option<u64> {
        (!matches!(self.phase, Phase::Waiting | Phase::Looking)).then_some(self.looked)
    }
}

/// A thing that went wrong with a file or folder, without stopping the scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The file or folder; empty when it is about the scan as a whole.
    pub path: String,
    /// What to tell the owner, in plain words.
    pub message: String,
    /// How many times the same thing happened.
    pub count: u64,
}

/// What a library's scan looks like now (LIB-005).
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    /// The library.
    pub library: i64,
    /// Where it is.
    pub state: State,
    /// Its progress, while there is a scan.
    pub progress: Option<Progress>,
    /// What went wrong so far, or in the last scan.
    pub problems: Vec<Problem>,
    /// How the last scan went, in a sentence.
    pub result: Option<String>,
    /// How many files the last scan looked at.
    pub files: u64,
}

/// How a scan ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    /// It got to the end.
    Done,
    /// Someone cancelled it. What it did stays.
    Cancelled,
    /// Nothing moved for too long (LIB-004).
    Stuck(String),
    /// The server stopping cut it short; it carries on at the next start (LIB-006).
    Stopped,
    /// It failed.
    Failed(String),
}

/// What asking for a scan did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    /// A scan is under way now.
    Started,
    /// This library is being scanned already.
    AlreadyRunning,
    /// This kind of library has nothing in folders to scan, such as a radio.
    NothingToScan,
    /// The module that scans this kind of library is off, so nothing was scanned and the items are kept as they are.
    ModuleOff {
        /// The module's id.
        id: String,
        /// Its name.
        name: String,
    },
}

/// Told when a scan ends: the library and how.
pub type Ended = Arc<dyn Fn(i64, &Ending) + Send + Sync>;

/// What a scan is told about the machine and the server around it.
#[derive(Clone)]
pub struct ScanConfig {
    /// ffprobe, for reading files. Without it, files are added with what their names say.
    pub tools: Option<Tools>,
    /// Whether anyone is being served right now; a scan waits while they are (LIB-009).
    pub busy: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Told whenever a scan's progress changes.
    pub progress: Arc<dyn Fn(&Progress) + Send + Sync>,
    /// Told when a scan ends.
    pub ended: Ended,
    /// The modules that scan kinds of library, or take files in those the server scans itself.
    pub modules: Option<Arc<dyn ScanModules>>,
    /// How long a module that is offered files may say nothing before the server scans the rest itself. Less than
    /// `stuck_after`, so that a module never ends such a scan.
    pub module_patience: Duration,
    /// Nothing moving for this long ends a scan as stuck (LIB-004).
    pub stuck_after: Duration,
    /// How often to look.
    pub stuck_check: Duration,
    /// How many new files are read ahead while one is indexed (LIB-013).
    pub lookahead: usize,
    /// A probe that takes longer is given up (LIB-013).
    pub probe_timeout: Duration,
    /// How long a busy server is waited on before looking again.
    pub busy_wait: Duration,
    /// How long one piece of work waits for people being served before it goes through anyway.
    pub busy_max: Duration,
    /// Whether batches run one at a time: a small machine, or somebody is being served.
    pub alone: Arc<dyn Fn() -> bool + Send + Sync>,
    /// How long a scan reads or describes before the next library has its turn.
    pub batch: Duration,
}

impl std::fmt::Debug for ScanConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScanConfig")
            .field("stuck_after", &self.stuck_after)
            .field("lookahead", &self.lookahead)
            .finish_non_exhaustive()
    }
}

/// Ten minutes: how long nothing may move before a scan is ended as stuck.
pub const STUCK_AFTER: Duration = Duration::from_secs(600);

/// Four at most, fewer on a small machine: how many new files are read ahead.
pub fn default_lookahead() -> usize {
    let cpus = std::thread::available_parallelism().map_or(1, usize::from);
    (cpus / 2).clamp(1, 4)
}

impl Default for ScanConfig {
    fn default() -> Self {
        ScanConfig {
            tools: None,
            busy: Arc::new(|| false),
            progress: Arc::new(|_| {}),
            ended: Arc::new(|_, _| {}),
            modules: None,
            module_patience: Duration::from_secs(120),
            stuck_after: STUCK_AFTER,
            stuck_check: Duration::from_secs(15),
            lookahead: default_lookahead(),
            probe_timeout: Duration::from_secs(60),
            busy_wait: Duration::from_secs(1),
            busy_max: Duration::from_secs(20),
            alone: Arc::new(|| false),
            batch: Duration::from_secs(6),
        }
    }
}
