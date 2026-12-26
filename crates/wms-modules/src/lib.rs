// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Installed modules: their processes, their routes and the Host API they call.
//!
//! Modules are installed into `<data>/modules/<id>/<version>` from signed packages, and run only once an
//! administrator turns them on and agrees to what they ask for. Each process is started, limited and restarted by
//! `witty-hostkit`, as WittyHost does for one module, and calls the Host API on a local socket with a token this
//! server signed. A person's request to `/api/v2/modules/<id>/…` is checked against the module's own routes and
//! passed on, acting for them.
//!
//! What a module keeps through the Host API (its settings, each person's own and its store) is in the database, and
//! goes when the module is removed with its data. Events wait for each subscribing process in an outbox in
//! `<data>/module-events/<id>`, and are delivered at least once and in order.
//!
//! Modules transcode through the library's HLS engine once the server gives it ([`Modules::set_transcoding`]), and
//! read the library through what the server gives with [`Modules::set_library`]. What they ask about the server itself
//! comes from what is given with [`Modules::set_server`].
//!
//! Modules come from stores (`stores.rs`) or a file, and the manager (`manage.rs`) installs, updates and removes them.
//! Which of those that are on run is settled in one place (`registry.rs`).
//! Each follows a channel (`channels.rs`).

mod activities;
mod after_update;
mod ailing;
mod audit;
mod boxed;
mod channels;
mod copies;
mod data;
mod diagnose;
mod events;
mod failure;
mod features;
mod fetch;
mod files;
pub mod folder_places;
mod folders;
mod gathered;
mod guard;
mod host;
mod jobs;
mod library_calls;
mod lifecycle;
mod live;
mod local_store;
mod manage;
mod menus;
mod native;
mod open_play;
mod pictures;
mod plays;
mod reader;
mod registry;
mod relations;
pub mod rooms;
mod route_media;
mod routes;
mod said;
mod scan;
mod scan_files;
mod scans;
mod server_calls;
mod setup_steps;
mod sound_file;
mod start_guard;
mod stats;
mod stores;
mod system;
mod tasks;
mod transcode;
mod ui;
mod uploads;
mod views;
mod wakes;
#[cfg(windows)]
mod windows_box;

pub use after_update::{AfterUpdate, Choice, Situation, Standing};
pub use ailing::Ailing;
pub use channels::{Channels, Due, Followed, Installs, Moved, Newest, Wait, WaitReason};
pub use copies::Prepared;
pub use diagnose::{CheckStatus, Diagnosed, Diagnoses, Diagnosing};
pub use jobs::ModuleJob;
pub use local_store::{LOCAL, LocalStore};
pub use manage::{
    Actor, Kind, Line, Managed, Offer, Offered, Pending, Plan, Refusal, Renewed, Report, Risk, Run as UpdateRun, Step,
    StepState, Upload, Wanted, Warning,
};
pub use menus::{Entries, Entry, EntryRuns};
pub use reader::{BookAnswer, BookReader};
pub use relations::{Related, Shot};
pub use said::{Talks, Topic};
pub use stores::{NewStore, OFFICIAL, Preview, Store, fingerprint, trusts_test_key};
pub use views::{Address, BOOKS, BookPart, Changed, PICTURES, Pass, STREAMS, Sheet, Use, Views};

use axum::{
    body::Body,
    http::{Request, Response, request::Parts},
};
use jiff::Timestamp;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, PoisonError, RwLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{sync::Notify, task::JoinHandle};
use witty_api::{
    Operation, Problem, host as api,
    module::{RequestContext, RequestContextClock, RequestContextKind},
    socket,
};
use witty_hostkit::{
    egress::{Allowed, Egress},
    outbox::{Limits, Outbox},
    process::{self, Asked, Config, Helper, Policy, Process},
    routes::{self as calls, Routes},
    socket::{Limits as SocketLimits, Sockets},
    token::{self, Claims, Signer},
};
use witty_manifest::Manifest;
use wms_db::Db;

pub use activities::MOST_ACTIVITIES;
pub use data::{MOST_BYTES, MOST_KEY, MOST_KEYS, MOST_VALUE};
pub use failure::Failure;
pub use folders::room_for;
pub use gathered::ItemChange;
pub use guard::{PartsOff, Want, parts_off};
pub use library_calls::{Catalogue, FacetCounts, ItemsAsked, LibraryPlace, SortBy, kind_word, route_module};
pub use open_play::PlayReport;
pub use plays::{MOST_PLAYS, NowPlaying, Play};
pub use scan::{Claims as ScanClaims, ScannedBy, Unidentified};
pub use scan_files::Folders;
pub use scans::{ScanAsker, Scans};
pub use server_calls::{Answer, Cancel, LibraryFolders, Server, account};
pub use setup_steps::{DeclaredStep, StepRun};
pub use start_guard::{BoxPart, BoxState};
pub use tasks::MOST_TASKS;
pub use transcode::{
    ChannelKind, DISC_PLAYBACK, Found, Library, PLAYLIST, Place, STILL, Served, Transcoding, WORK, Watcher,
};
pub use ui::{Asker, Brought, CONFIRM, Found as SourceFound, ItemOffer, Unanswered};
pub use uploads::{UploadMeta, UploadReader};
pub use wakes::MOST_WAKES;
pub use witty_api::Problem as ModuleProblem;
pub use witty_api::host as host_api;
pub use witty_api::module::CommandRequest as ModuleCommand;
pub use witty_api::module::RequestContextClock as Clock;
pub use witty_api::module::{
    CheckResult, Describe, Described, Identified, Identify, JobResult, JobRunWhy, NowPlaying as PlayShows, Person,
    PersonChannelsOff, PersonKindsOff, PlayRef, Reached,
};
pub use witty_hostkit::process::{State, platform};
pub use wms_sandbox::{Launcher, Layers};
pub use wms_update::version::{Channel, shown};

/// The area of the database this crate keeps its tables in.
pub const AREA: &str = "modules";
const STEPS: &[&str] = &[
    include_str!("../migrations/0001_modules.sql"),
    include_str!("../migrations/0002_module_data.sql"),
    include_str!("../migrations/0003_manager.sql"),
    include_str!("../migrations/0004_person_store.sql"),
    include_str!("../migrations/0005_channels.sql"),
    include_str!("../migrations/0006_module_wakes.sql"),
    include_str!("../migrations/0007_module_notes.sql"),
    include_str!("../migrations/0008_module_libraries.sql"),
    include_str!("../migrations/0009_module_told.sql"),
    include_str!("../migrations/0010_moving_asked.sql"),
    include_str!("../migrations/0011_module_restored.sql"),
    include_str!("../migrations/0012_module_writes.sql"),
    include_str!("../migrations/0013_store_dates.sql"),
    include_str!("../migrations/0014_damaged.sql"),
    include_str!("../migrations/0015_play_places.sql"),
];

/// The modules' area of the database.
pub fn area() -> wms_db::Area {
    wms_db::Area::new(AREA, STEPS)
}

/// The longest a route of a module may take to answer.
const ROUTE_TIME: Duration = Duration::from_secs(30);

/// The most live streams at once. Most only copy their picture, so the limit is there for what goes wrong.
const MOST_LIVE: usize = 16;

/// How long a live stream goes on once nobody asks for it: longer than a player in the background waits between looks.
const LIVE_IDLE: Duration = Duration::from_secs(60);

/// The one module that may run the owner's own programs, and the variable that tells it so.
const TUNER: &str = "wittytuner";
const TUNER_COMMANDS: &str = "WMS_TUNER_COMMANDS";

/// The capability of a helper that opens items by their path.
const DIRECT: &str = "media.read.direct";

/// What tells WittyTuner that it may run the owner's own programs, when the owner allowed it. No other module hears it.
fn own_programs(module: &str, allowed: bool) -> Option<(String, String)> {
    (allowed && module == TUNER).then(|| (TUNER_COMMANDS.to_owned(), "1".to_owned()))
}

/// The module that plays games, and the variable that keeps cores somebody adds off in it.
const GAMES: &str = "wittyplay";
const NO_CUSTOM_CORES: &str = "WMS_GAMING_NO_CUSTOM_CORES";

/// What tells WittyPlay that cores somebody adds stay off, unless whoever runs the computer allowed them. A core is a
/// program, so an administrator's say alone isn't enough.
fn cores_lock(module: &str, allowed: bool) -> Option<(String, String)> {
    (!allowed && module == GAMES).then(|| (NO_CUSTOM_CORES.to_owned(), "1".to_owned()))
}

/// The time zone the server itself was started in, for a module to go by the same clock. A container's is set in this
/// variable alone.
fn started_in_zone(own: Option<String>) -> Option<(String, String)> {
    own.filter(|zone| !zone.trim().is_empty()).map(|zone| ("TZ".to_owned(), zone))
}

const TUNER_FILES: &str = "WMS_TUNER_FILES";

/// What tells WittyPlay to list its test console, when whoever started the server asked for it. No other module hears it.
fn test_console(module: &str, asked: bool) -> Option<(String, String)> {
    (asked && module == "wittyplay").then(|| ("WMS_GAMING_TESTCORE".to_owned(), "1".to_owned()))
}

/// Which of the folders named at the server WittyTuner may read, as they really are once links are followed. Nothing
/// that isn't an absolute path to a folder that is there, no file system's root, and nothing in, at or above the
/// server's own data folder.
fn tuner_folders(named: &[PathBuf], server: &Path) -> Vec<PathBuf> {
    if named.is_empty() {
        return Vec::new();
    }
    let Ok(server) = std::fs::canonicalize(server) else {
        tracing::warn!("WMS_TUNER_FILES is left out: where the server's own data is can't be told");
        return Vec::new();
    };
    let kept = |folder: &PathBuf| -> Result<PathBuf, &'static str> {
        if !folder.is_absolute() {
            return Err("it isn't an absolute path");
        }
        let real = std::fs::canonicalize(folder).map_err(|_| "there is no such folder")?;
        if !real.is_dir() {
            return Err("it isn't a folder");
        }
        if real.parent().is_none() {
            return Err("it is the root of a file system");
        }
        if real.starts_with(&server) || server.starts_with(&real) {
            return Err("it holds, or is in, the server's own data");
        }
        // It has to go into one variable with the others.
        std::env::join_paths([&real]).map_err(|_| "its name can't be passed on")?;
        Ok(real)
    };
    named
        .iter()
        .filter_map(|folder| {
            kept(folder)
                .inspect_err(|why| {
                    tracing::warn!(folder = %folder.display(), why, "a folder of WMS_TUNER_FILES is left out");
                })
                .ok()
        })
        .collect()
}

/// The folders of `WMS_TUNER_FILES` that are a module's to read: WittyTuner's, and no other's.
fn own_folders<'a>(module: &str, folders: &'a [PathBuf]) -> &'a [PathBuf] {
    if module == TUNER { folders } else { &[] }
}

/// What tells WittyTuner which they are.
fn own_files(module: &str, folders: &[PathBuf]) -> Option<(String, String)> {
    let folders = own_folders(module, folders);
    let all = std::env::join_paths(folders).ok()?.into_string().ok()?;
    (!all.is_empty()).then(|| (TUNER_FILES.to_owned(), all))
}

/// The longest a job may run when its manifest says nothing.
const JOB_TIME: Duration = Duration::from_secs(3600);
/// How long one of a module's own checks may take, how much longer when the module has to be started for it, and how
/// many of them are asked.
const CHECK_TIME: Duration = Duration::from_secs(5);
const CHECK_START_TIME: Duration = Duration::from_secs(10);
const MOST_CHECKS: usize = 32;

/// What can go wrong with the modules.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The database.
    #[error(transparent)]
    Db(#[from] wms_db::Error),
    /// A package that can't be installed, in the SDK's words.
    #[error("{0}")]
    Package(String),
    /// No module has that id.
    #[error("there is no module {0}")]
    NotFound(String),
    /// A request that can't be done, and why.
    #[error("{0}")]
    Invalid(String),
    /// The modules' folders.
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// A store that can't be reached, or doesn't have what it lists.
    #[error("{0}")]
    Network(String),
    /// A store that answered with an older catalogue than the one there is.
    #[error("{0}")]
    Older(String),
    /// A version an administrator has to accept something about first.
    #[error("{}", .0.iter().map(|w| w.words.as_str()).collect::<Vec<_>>().join(" "))]
    Risky(Vec<Warning>),
    /// A module that needs others, which aren't here.
    #[error("{module} needs other modules: {needs}.")]
    Needs {
        /// The module.
        module: String,
        /// The others, and which versions.
        needs: String,
    },
    /// Libraries or other modules can't do without it.
    #[error("{0}")]
    Needed(String),
    /// What was agreed to isn't what is there by now.
    #[error("{0}")]
    Changed(String),
    /// This system can't keep it in its box, and why that isn't let go.
    #[error("{0}")]
    Unboxed(String),
    /// Its files aren't the ones its publisher signed.
    #[error("Its files aren't the ones that were installed: {0}.")]
    Damaged(String),
}

impl Error {
    /// What whoever runs the server can do about it, when there is something.
    pub fn advice(&self) -> Option<&'static str> {
        use std::io::ErrorKind;
        match self {
            Error::Network(_) => {
                Some("Check that this server can reach the internet, then try again in a little while.")
            }
            Error::Package(_) => Some(
                "Nothing changed. A damaged download usually goes away when you try again. If it doesn't, tell whoever publishes the module.",
            ),
            Error::Needs { .. } => Some("Install those first."),
            Error::Damaged(_) => Some("Install it again."),
            Error::Io(e) if matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded) => {
                Some("Free some space on the disk that holds the server's data folder, then try again.")
            }
            Error::Io(e) if e.kind() == ErrorKind::PermissionDenied => Some(
                "Let the server write in its data folder, and run programs from it. A virus scanner can hold a new program for a moment too.",
            ),
            _ => None,
        }
    }

    /// What happened and what to do about it, fit to show. `None` for what only the log should say.
    pub fn told(&self) -> Option<String> {
        use std::io::ErrorKind;
        let what = match self {
            Error::Db(_) => return None,
            Error::Io(e) => match e.kind() {
                ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "The disk is full.".to_owned(),
                ErrorKind::PermissionDenied => "The server wasn't allowed to use a file of the module's.".to_owned(),
                _ => return None,
            },
            other => other.to_string(),
        };
        Some(match self.advice() {
            Some(advice) if what.ends_with(['.', '!', '?']) => format!("{what} {advice}"),
            Some(advice) => format!("{what}. {advice}"),
            None => what,
        })
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Db(e.into())
    }
}

/// A capability a module asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    /// Its name, such as `library.read`.
    pub capability: String,
    /// Why the module says it needs it.
    pub why: String,
    /// Whether the module works without it.
    pub optional: bool,
}

/// An installed module, as an administrator sees it.
#[derive(Debug, Clone)]
pub struct Installed {
    /// Its id, such as `wittydvd`.
    pub id: String,
    /// The version installed.
    pub version: String,
    /// Its name.
    pub name: String,
    /// What it does, in a line.
    pub summary: String,
    /// Whether an administrator turned it on.
    pub enabled: bool,
    /// What it asks for.
    pub asks: Vec<Ask>,
    /// What an administrator agreed to.
    pub grants: Vec<String>,
    /// How its main process is, while it's on, and why. One that couldn't be started says why too.
    pub state: Option<(State, String)>,
    /// Whether all it keeps can be taken away as a file now: it is on, and its manifest says it can
    /// ([`Modules::export`]).
    pub exports_data: bool,
}

/// The parental switches an installed module, on or off, declares in its manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switches {
    /// The module's id.
    pub module: String,
    /// Its name.
    pub name: String,
    /// Whether an administrator turned it on.
    pub enabled: bool,
    /// Each switch: its name as limits keep it, `<module id>.<id>`, and its label.
    pub switches: Vec<(String, String)>,
}

/// How the modules are run.
#[derive(Debug, Clone, Default)]
pub struct Setup {
    /// Puts every module's programs in their box.
    pub launcher: Option<Launcher>,
    /// Only modules this project's own store vouches for may be added or run, whatever an administrator chooses.
    pub only_official: bool,
    /// A module by someone else than the maker this server knows is neither offered, nor installed, nor started.
    pub no_forks: bool,
    /// Modules only change on disk, as the server isn't running: none is started.
    pub still: bool,
    /// A module store that is a folder on this computer. Only whoever starts the server names one.
    pub local_store: Option<LocalStore>,
    /// The server's own tools a module may ask to start, by name, such as its FFmpeg.
    pub tools: BTreeMap<String, PathBuf>,
    /// WittyTuner may run a program of the owner's as a tuner. Only the server's own environment says so.
    pub tuner_commands: bool,
    /// Cores somebody adds may be turned on in WittyPlay. Only whoever starts the server says so.
    pub custom_cores: bool,
    /// Whether WittyPlay is told to list its test console.
    pub gaming_testcore: bool,
    /// The folders whoever started the server named for WittyTuner to read. Those that won't do are left out.
    pub tuner_files: Vec<PathBuf>,
    /// Hears which parental switches a module has, before the module starts.
    pub knows: Option<Knows>,
    /// What makes the closed rooms modules have programs started in.
    pub rooms: rooms::Making,
    /// Every process runs this in place of its package's program: for tests, which run themselves as the module.
    #[doc(hidden)]
    pub command: Option<Vec<String>>,
    /// Which parts of the box there are, in place of trying them: for tests, which run on systems that lack some.
    #[doc(hidden)]
    pub layers: Option<Layers>,
}

type Noted = std::pin::Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

/// Notes the parental switches of a module, `<module id>.<id>`. A module whose switches can't be noted doesn't start.
#[derive(Clone)]
pub struct Knows(Arc<dyn Fn(Vec<String>) -> Noted + Send + Sync>);

impl Knows {
    /// Notes them with `f`, which says why when it can't.
    pub fn new<F>(f: impl Fn(Vec<String>) -> F + Send + Sync + 'static) -> Knows
    where
        F: Future<Output = Result<(), String>> + Send + 'static,
    {
        Knows(Arc::new(move |switches| Box::pin(f(switches))))
    }
}

impl std::fmt::Debug for Knows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Knows")
    }
}

/// The modules. Clones are the same ones.
#[derive(Clone)]
pub struct Modules(Arc<Inner>);

pub(crate) struct Inner {
    db: Db,
    /// Where packages are installed: `<id>/<version>`.
    root: PathBuf,
    /// Where each module keeps its own data: `<id>`.
    data: PathBuf,
    /// Where each module keeps what it can make again: `<id>`. Never in a backup.
    cache: PathBuf,
    /// Where the native files each module may run are kept: `<id>`.
    native: PathBuf,
    /// Where the events waiting for each module's processes are kept: `<id>/<process>.jsonl`.
    events: PathBuf,
    /// Where what modules tell people goes.
    notes: wms_notify::Notifications,
    /// The job runs going on, by their id.
    runs: Mutex<HashMap<String, Run>>,
    /// The files scans asked modules about, which those may read.
    scan_files: scan_files::ScanFiles,
    /// The server's version, which packages say they run on.
    version: String,
    signer: Arc<Signer>,
    /// The modules that are on but held back, and why.
    held: std::sync::Mutex<BTreeMap<String, String>>,
    /// The modules that are on but weren't started, for the box or for their files, and why.
    refused: std::sync::Mutex<BTreeMap<String, String>>,
    /// Held while modules are started and stopped.
    settling: tokio::sync::Mutex<()>,
    /// The Host API's socket.
    host: String,
    /// What answers the Host API, which each box on Windows has at an address of its own.
    #[cfg(windows)]
    router: OnceLock<axum::Router>,
    running: RwLock<BTreeMap<String, Arc<Running>>>,
    /// Goes up whenever a module starts or stops.
    generation: AtomicU64,
    /// What answers the Host API, and what fires wakes.
    serving: std::sync::Mutex<Vec<JoinHandle<()>>>,
    /// The changes of items that wait to be told together.
    gathered: Mutex<gathered::Gathered>,
    /// Where the server's tasks run: events are published from any thread.
    tasks: tokio::runtime::Handle,
    /// Rings when a wake is set, or a module starts whose wakes may be due.
    bell: Arc<Notify>,
    /// What modules show on the Tasks page.
    activities: Mutex<activities::Shown>,
    /// The tasks modules have going on.
    tasks_open: Mutex<tasks::OpenTasks>,
    /// What modules play for people.
    plays: Mutex<plays::Plays>,
    /// The folder the sockets are in, which goes with the modules.
    run: tempfile::TempDir,
    /// The program every process runs, in place of its package's, for tests.
    command: Option<Vec<String>>,
    /// Puts every process in its box. `None` starts them as they are: on a system with no box, and in tests.
    launcher: Option<Launcher>,
    /// Whether WittyTuner may run the owner's own programs.
    tuner_commands: bool,
    /// Whether cores somebody adds may be turned on in WittyPlay.
    custom_cores: bool,
    gaming_testcore: bool,
    tuner_files: Vec<PathBuf>,
    /// The server's own tools a module may ask to start, by name.
    tools: BTreeMap<String, PathBuf>,
    /// Only this project's own modules are used.
    only_official: bool,
    /// Which parts of the box this system has, once somebody asked.
    layers: tokio::sync::OnceCell<Layers>,
    /// Which parts a test says there are.
    given_layers: Option<Layers>,
    /// Where each process keeps temporary files: `<id>-<process>`. Emptied when the server starts.
    temporary: PathBuf,
    /// FFmpeg and the HLS engine, once the server gives them.
    transcoding: OnceLock<Transcoding>,
    /// What makes live streams, with that FFmpeg.
    live: OnceLock<wms_live::Engine>,
    /// The administrator's "low power" setting.
    low_power: Arc<std::sync::atomic::AtomicBool>,
    /// This, for what outlives a call.
    me: std::sync::Weak<Inner>,
    /// The library, once the server gives it.
    library: OnceLock<Arc<dyn Library>>,
    /// The library as modules list and change it, once the server gives it.
    catalogue: OnceLock<Arc<dyn Catalogue>>,
    /// Its scans.
    scans: OnceLock<Arc<dyn Scans>>,
    /// The libraries being removed by the module that holds them, which isn't told of it.
    removing: Mutex<HashMap<String, String>>,
    /// The log topics that are on, by module.
    topics: RwLock<BTreeMap<String, Vec<String>>>,
    /// The jobs a module was too busy for, by module and job, and when each runs again.
    put_off: Mutex<HashMap<(String, String), Timestamp>>,
    /// Hears which parental switches a module has, before it starts.
    knows: Option<Knows>,
    /// The server, once it gives itself.
    server: tokio::sync::SetOnce<Arc<dyn Server>>,
    /// The modules' transcode sessions, by id.
    transcodes: Mutex<HashMap<String, transcode::Owned>>,
    /// What is known of each token made for a person's request, so that what a module starts for them is bound to the
    /// app session, and to the part of the module, it was made for, and what goes on to another process or module hears
    /// the same of how the request came.
    tokens: Mutex<HashMap<String, Issued>>,
    /// What each stream was asked for with, by the stream's session and the app session it was asked in, while the
    /// stream is there.
    streams: Mutex<HashMap<String, HashMap<i64, AskedFor>>>,
    /// Told when what someone may do changed.
    people: tokio::sync::watch::Sender<()>,
    /// The disc detail of items disc modules hold, by item, until the item changes.
    discs: Mutex<HashMap<String, witty_api::host::ItemDisc>>,
    /// Where the files sent for modules' commands are read from, once the server has given it.
    uploads: RwLock<Option<Arc<dyn UploadReader>>>,
    /// Where each store's catalogue is kept: `<id>`.
    stores: PathBuf,
    /// Data kept for the versions before, when a newer one keeps it another way: `<id>/<version>`.
    before: PathBuf,
    fetcher: fetch::Fetcher,
    /// Held while what's installed is changed, so that it's one change at a time.
    changing: tokio::sync::Mutex<()>,
    /// When every store was last looked at.
    looked: tokio::sync::Mutex<Option<Instant>>,
    /// Packages sent, waiting for their sender to decide.
    sent: Mutex<Vec<manage::Held>>,
    /// When browsers said each module's page failed, administrators' apart.
    reports: Mutex<HashMap<(String, bool), Vec<Instant>>>,
    /// Told when a module was turned on or off.
    turned: tokio::sync::watch::Sender<()>,
    /// Whether nothing waits before it's done again, for tests.
    eager: bool,
    /// Signs the addresses views are given. Its own key: such an address is never a module's token.
    views: Signer,
    /// The socket addresses that were used.
    used: views::Used,
    /// A test's shorter life for addresses of books.
    book_lasts: OnceLock<Duration>,
    /// Who hears what changes about the modules.
    heard: OnceLock<Box<dyn Fn(Changed) + Send + Sync>>,
    /// The closed rooms modules had programs started in.
    rooms: rooms::Keeper,
    /// Whether modules only change on disk, as the server isn't running.
    still: bool,
    /// Whether a module by someone else than the maker this server knows is kept out.
    no_forks: bool,
}

/// A token made for a person's request.
struct Issued {
    /// How the request came, and so its app session.
    came: Came,
    at: Instant,
    /// The module it asks, and the part of it.
    part: Option<Part>,
}

/// A module, and one of its parts.
type Part = (String, guard::Kept);

/// How a stream was asked for.
#[derive(Clone)]
struct AskedFor {
    /// Through which part of a module.
    part: Option<Part>,
    /// The items of the library it plays.
    items: Vec<String>,
}

/// What a module answered to one of its own checks.
#[derive(Debug, Clone)]
pub struct Checked {
    /// The check, as the module's manifest names it.
    pub id: String,
    /// What it asks, in words.
    pub label: String,
    /// How it is, or why the module couldn't say.
    pub answer: Result<CheckResult, Problem>,
}

/// A module that is on.
struct Running {
    /// The library folders its helpers may read themselves.
    opened: Vec<PathBuf>,
    manifest: Manifest,
    /// The folder of the installed version.
    dir: PathBuf,
    routes: Option<Routes>,
    /// Which of its parts are there for whom.
    guards: guard::Guards,
    /// Its settings schema, when it has one.
    settings: Option<Arc<data::Schema>>,
    processes: BTreeMap<String, Process>,
    grants: Vec<String>,
    /// The events waiting for each process that subscribes to some, and what delivers them.
    outboxes: BTreeMap<String, Outbox>,
    /// The native files it may run, when it may run any.
    native: Option<Arc<native::Native>>,
    /// The address of the container engine its processes may reach, as the Host API says it.
    engine: Option<String>,
    /// The sockets between its processes, and those views and apps have open to it.
    sockets: Sockets,
    /// When it was turned on, or the server started with it on.
    since: Timestamp,
    delivering: Vec<JoinHandle<()>>,
    /// The box of each of its programs.
    #[cfg(windows)]
    boxes: BTreeMap<String, windows_box::Boxed>,
    _egress: Option<Egress>,
}

/// Call this first thing in `main`, before any thread starts. When this process was started to put a module's program in
/// its box, or to lead one to its way out, it does only that and never comes back.
pub fn run_if_asked() {
    #[cfg(windows)]
    witty_hostkit::contained::bridge_if_asked();
    wms_sandbox::run_if_asked();
}

/// A job run going on: whose it is, and who hears how far it got.
struct Run {
    module: String,
    report: Arc<dyn Fn(Option<f64>, Option<String>) + Send + Sync>,
}

impl std::fmt::Debug for Modules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Modules").field("root", &self.0.root).finish_non_exhaustive()
    }
}

/// The row of a module.
struct Row {
    id: String,
    version: String,
    enabled: bool,
    grants: Vec<String>,
}

fn rows(c: &rusqlite::Connection, id: Option<&str>) -> Result<Vec<Row>, Error> {
    let mut q = c.prepare(
        "SELECT id, version, enabled, grants FROM modules WHERE removed = 0 AND (?1 IS NULL OR id = ?1) ORDER BY id",
    )?;
    let read = |r: &rusqlite::Row<'_>| {
        let grants: String = r.get(3)?;
        Ok(Row {
            id: r.get(0)?,
            version: r.get(1)?,
            enabled: r.get(2)?,
            grants: serde_json::from_str(&grants).unwrap_or_default(),
        })
    };
    Ok(q.query_map([id], read)?.collect::<Result<_, rusqlite::Error>>()?)
}

/// The administrators' accounts.
fn administrators(c: &rusqlite::Connection) -> Result<Vec<i64>, rusqlite::Error> {
    let mut q = c.prepare_cached("SELECT id FROM accounts WHERE role = 'admin'")?;
    q.query_map([], |r| r.get(0))?.collect()
}

impl Modules {
    /// Gives the place the files sent for modules' commands are read from. The host route that serves them to a module
    /// asks it through [`Modules::upload_reader`].
    pub fn uploads(&self, reader: Arc<dyn UploadReader>) {
        *self.0.uploads.write().unwrap_or_else(PoisonError::into_inner) = Some(reader);
    }

    /// Where the files sent for modules' commands are read from, once [`Modules::uploads`] has been given it.
    pub fn upload_reader(&self) -> Option<Arc<dyn UploadReader>> {
        self.0.uploads.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Opens the modules in the data folder, and starts those that are on. One that can't start is logged and left
    /// off, so the server still starts.
    pub async fn open(db: Db, folder: &Path, version: &str) -> Result<Modules, Error> {
        Self::open_with(db, folder, version, Setup::default()).await
    }

    /// The same, on a computer whose owner allows no fork: a module by someone else than the maker this server knows
    /// is neither offered, nor installed, nor started.
    pub async fn open_without_forks(db: Db, folder: &Path, version: &str) -> Result<Modules, Error> {
        Self::open_with(db, folder, version, Setup { no_forks: true, ..Setup::default() }).await
    }

    /// Opens the modules while no server runs, to install, update and remove them. None of them is started.
    pub async fn open_still(db: Db, folder: &Path, version: &str) -> Result<Modules, Error> {
        Self::open_with(db, folder, version, Setup { still: true, ..Setup::default() }).await
    }

    /// The same, with every process running `command` in place of its package's program: for tests, which run
    /// themselves as the module.
    #[doc(hidden)]
    pub async fn open_running(
        db: Db,
        folder: &Path,
        version: &str,
        command: Option<Vec<String>>,
        no_forks: bool,
    ) -> Result<Modules, Error> {
        Self::open_with(db, folder, version, Setup { command, no_forks, ..Setup::default() }).await
    }

    /// Has what modules tell people go on the same ways as the server's own notifications.
    pub fn tell_as(&self, notes: &wms_notify::Notifications) {
        self.0.notes.tell_as(notes);
    }

    /// The same, set up as the server is.
    pub async fn open_with(db: Db, folder: &Path, version: &str, setup: Setup) -> Result<Modules, Error> {
        let Setup {
            launcher,
            only_official,
            no_forks,
            still,
            local_store,
            command,
            tools,
            tuner_commands,
            custom_cores,
            gaming_testcore,
            tuner_files,
            layers,
            knows,
            rooms,
        } = setup;
        // Tests that start themselves as the module, outside any box, say nothing of one.
        let given_layers = layers.or_else(|| (command.is_some() && launcher.is_none()).then_some(Layers::ALL));
        std::fs::create_dir_all(folder)?;
        let tuner_files = tuner_folders(&tuner_files, folder);
        db.area(wms_notify::area()).await?;
        db.area(area()).await?;
        let (root, data) = (folder.join("modules"), folder.join("module-data"));
        std::fs::create_dir_all(&root)?;
        // What modules keep there may be private, such as a key.
        let data = boxed::own(data)?;
        let temporary = folder.join("module-tmp");
        if temporary.exists() {
            stores::gone(&temporary)?;
        }
        // What an install that was cut off left behind.
        for entry in std::fs::read_dir(&root)?.flatten() {
            if entry.file_name().to_string_lossy().starts_with(".in-") {
                stores::gone(&entry.path())?;
            }
        }
        // Socket addresses must be short, and the system's folder for temporary files may not be.
        let base = if cfg!(unix) { PathBuf::from("/tmp") } else { std::env::temp_dir() };
        let run = tempfile::Builder::new().prefix("wms-").tempdir_in(base)?;
        let host = socket::address(run.path(), "host");
        let signer = Arc::new(Signer::default());
        let fetcher = fetch::Fetcher::new(version)?;
        let channels = boxed::own(rooms::channels(run.path()))?;
        let m = Modules(Arc::new_cyclic(|me| Inner {
            notes: wms_notify::Notifications::new(db.clone()),
            db,
            root,
            data,
            cache: folder.join("module-cache"),
            native: folder.join("module-native"),
            events: folder.join("module-events"),
            runs: Mutex::default(),
            scan_files: scan_files::ScanFiles::default(),
            version: version.into(),
            signer: signer.clone(),
            held: Default::default(),
            refused: Default::default(),
            settling: Default::default(),
            host: host.clone(),
            running: RwLock::default(),
            generation: AtomicU64::new(1),
            serving: std::sync::Mutex::default(),
            #[cfg(windows)]
            router: OnceLock::new(),
            gathered: Mutex::default(),
            tasks: tokio::runtime::Handle::current(),
            bell: Arc::default(),
            activities: Mutex::default(),
            tasks_open: Mutex::default(),
            plays: Mutex::default(),
            run,
            eager: command.is_some(),
            command,
            still,
            no_forks,
            launcher,
            tuner_commands,
            custom_cores,
            gaming_testcore,
            tuner_files,
            tools,
            only_official,
            layers: tokio::sync::OnceCell::new(),
            given_layers,
            temporary,
            stores: folder.join("module-stores"),
            before: folder.join("module-data-before"),
            fetcher,
            changing: tokio::sync::Mutex::default(),
            looked: tokio::sync::Mutex::default(),
            sent: Mutex::default(),
            reports: Mutex::default(),
            turned: tokio::sync::watch::Sender::new(()),
            transcoding: OnceLock::new(),
            live: OnceLock::new(),
            low_power: Arc::default(),
            me: me.clone(),
            library: OnceLock::new(),
            catalogue: OnceLock::new(),
            scans: OnceLock::new(),
            removing: Mutex::default(),
            topics: RwLock::default(),
            put_off: Mutex::default(),
            server: tokio::sync::SetOnce::new(),
            knows,
            transcodes: Mutex::default(),
            tokens: Mutex::default(),
            streams: Mutex::default(),
            people: tokio::sync::watch::Sender::new(()),
            discs: Mutex::default(),
            views: Signer::default(),
            used: views::Used::default(),
            book_lasts: OnceLock::new(),
            heard: OnceLock::new(),
            uploads: RwLock::default(),
            rooms: rooms::Keeper::new(&rooms, channels, me.clone()),
        }));
        if stores::trusts_test_key() {
            tracing::warn!(
                "THIS BUILD TRUSTS A TEST KEY: modules signed with it count as this project's own. Never use it for more than trying modules out"
            );
        }
        m.keep_official_store().await?;
        m.keep_local_store(local_store, !still).await?;
        m.0.db.read(data::hide_kept).await?;
        m.end_cut_off_run().await?;
        if still {
            return Ok(m);
        }
        let l = socket::Listener::bind(&host)?;
        let weak = Arc::downgrade(&m.0);
        let guard = move |op: &'static Operation, p: &Parts| {
            let claims = signer.guard(op, p)?;
            let came = host::token_of(&p.headers).zip(weak.upgrade()).map(|(t, i)| i.came_of(t)).unwrap_or_default();
            Ok(host::Call::of(claims, came))
        };
        let router = api::router(Arc::new(host::Api(Arc::downgrade(&m.0))), guard);
        let router = router.layer(axum::middleware::from_fn(host::with_token));
        #[cfg(windows)]
        let _ = m.0.router.set(router.clone());
        let serving = tokio::spawn(async move {
            if let Err(error) = axum::serve(l, router).await {
                tracing::error!(%error, "the Host API stopped");
            }
        });
        *m.0.serving.lock().unwrap_or_else(PoisonError::into_inner) = vec![serving];
        // A move of a module's data that was cut off can take a while, and the server doesn't wait for it.
        let mut moving = BTreeSet::new();
        for row in m.0.db.read(|c| rows(c, None)).await?.into_iter().filter(|r| r.enabled) {
            if m.has_to_move(&row).await {
                moving.insert(row.id);
            }
        }
        m.settle_but(&moving).await?;
        if !moving.is_empty() {
            let later = m.clone();
            tokio::spawn(async move {
                let _one = later.0.changing.lock().await;
                if let Err(error) = later.settle().await {
                    tracing::error!(%error, "the modules whose data has to move couldn't be started");
                }
            });
        }
        // Once the modules are on, so that wakes missed while the server was off find theirs.
        let timer = tokio::spawn(wakes::timer(Arc::downgrade(&m.0), m.0.bell.clone()));
        m.0.serving.lock().unwrap_or_else(PoisonError::into_inner).push(timer);
        Ok(m)
    }

    /// Stops every module and the Host API.
    pub async fn stop(&self) {
        // What waits to be told together is kept with the other events, for the next start.
        self.send_gathered();
        let all = std::mem::take(&mut *self.0.running.write().unwrap_or_else(PoisonError::into_inner));
        for (id, r) in all {
            self.0.halt(&id, &r).await;
        }
        let serving = std::mem::take(&mut *self.0.serving.lock().unwrap_or_else(PoisonError::into_inner));
        serving.iter().for_each(JoinHandle::abort);
    }

    /// A folder on the same disk as the installed modules, for a package on its way in.
    pub fn incoming(&self) -> &Path {
        &self.0.root
    }

    /// Every installed module.
    pub async fn list(&self) -> Result<Vec<Installed>, Error> {
        let rows = self.0.db.read(|c| rows(c, None)).await?;
        Ok(rows.into_iter().filter_map(|r| self.installed(r)).collect())
    }

    /// The parental switches of every installed module that has some, by the modules' ids. A module whose manifest
    /// can't be read is left out: what is off of it stays off.
    pub async fn parental_switches(&self) -> Result<Vec<Switches>, Error> {
        let mut all = Vec::new();
        for r in self.0.db.read(|c| rows(c, None)).await? {
            let m = match self.manifest(&r.id, &r.version) {
                Ok(m) => m,
                Err(error) => {
                    tracing::warn!(module = r.id, %error, "an installed module's manifest can't be read");
                    continue;
                }
            };
            // One that is off may never have started.
            self.know_switches(r.id.clone(), &m).await?;
            let named: Vec<_> =
                m.declares.parental.iter().map(|s| (format!("{}.{}", r.id, s.id), s.label.clone())).collect();
            if !named.is_empty() {
                all.push(Switches { name: m.name, enabled: r.enabled, switches: named, module: r.id });
            }
        }
        Ok(all)
    }

    /// Lets the server note a module's parental switches.
    pub(crate) async fn know_switches(&self, id: String, m: &Manifest) -> Result<(), Error> {
        let Some(Knows(note)) = self.0.knows.as_ref().filter(|_| !m.declares.parental.is_empty()) else {
            return Ok(());
        };
        let named = m.declares.parental.iter().map(|s| format!("{id}.{}", s.id)).collect();
        note(named).await.map_err(|why| Error::Invalid(format!("the parental switches of {id} can't be noted: {why}")))
    }

    /// One installed module.
    pub async fn get(&self, id: &str) -> Result<Installed, Error> {
        let asked = id.to_owned();
        let row = self.0.db.read(move |c| rows(c, Some(&asked))).await?.pop();
        row.and_then(|r| self.installed(r)).ok_or_else(|| Error::NotFound(id.into()))
    }

    fn installed(&self, r: Row) -> Option<Installed> {
        let manifest = match self.manifest(&r.id, &r.version) {
            Ok(m) => m,
            Err(error) => {
                tracing::warn!(module = r.id, %error, "an installed module's manifest can't be read");
                return None;
            }
        };
        let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(&r.id).cloned();
        let exports_data = running.as_ref().is_some_and(|m| {
            let main = m.manifest.main().unwrap_or("main");
            m.manifest.data.as_ref().is_some_and(|d| d.export) && m.processes.contains_key(main)
        });
        let state = running.and_then(|m| m.main().map(|p| (p.state(), p.why())));
        let state = state.or_else(|| self.held(&r.id).map(|why| (State::Stopped, why)));
        let state = state.or_else(|| self.refused(&r.id).filter(|_| r.enabled).map(|why| (State::Stopped, why)));
        Some(Installed {
            id: r.id,
            version: r.version,
            name: manifest.name.clone(),
            summary: manifest.summary.clone(),
            enabled: r.enabled,
            asks: asks(&manifest),
            grants: r.grants,
            state,
            exports_data,
        })
    }

    fn manifest(&self, id: &str, version: &str) -> Result<Manifest, Error> {
        let file = self.0.root.join(id).join(version).join(witty_manifest::FILE);
        let text = std::fs::read_to_string(&file)?;
        witty_manifest::parse(&text).map_err(said)
    }

    /// Why a module that is on wasn't started, for the box or for its files.
    fn refused(&self, id: &str) -> Option<String> {
        self.0.refused.lock().unwrap_or_else(PoisonError::into_inner).get(id).cloned()
    }

    /// Installs a package from a file. A new module is installed off: an administrator turns it on, agreeing to what
    /// it asks for. A newer version of one that is on runs at once, unless it asks for more than was agreed to.
    ///
    /// `accept` are the risks accepted: [`Risk::Publisher`] when its publisher isn't known here yet.
    pub async fn install(&self, file: &Path, accept: BTreeSet<Risk>, by: &Actor) -> Result<Installed, Error> {
        self.install_file(file, accept, by).await
    }

    /// The same, for tests, whose publisher nobody has heard of.
    #[doc(hidden)]
    pub async fn install_trusted(&self, file: &Path, by: &Actor) -> Result<Installed, Error> {
        self.install(file, BTreeSet::from([Risk::Publisher]), by).await
    }

    /// Turns a module on, agreeing to `grants`, or off. Every capability it can't do without has to be agreed to.
    pub async fn set(&self, id: &str, enabled: bool, grants: Vec<String>, by: &Actor) -> Result<Installed, Error> {
        let _one = self.0.changing.lock().await;
        self.set_now(id, enabled, grants, by).await
    }

    /// The same, when the module is still at the version `seen`: what was shown is what is agreed to.
    pub async fn set_seen(
        &self,
        id: &str,
        enabled: bool,
        grants: Vec<String>,
        seen: &str,
        by: &Actor,
    ) -> Result<Installed, Error> {
        let _one = self.0.changing.lock().await;
        let now = self.get(id).await?;
        if now.version != seen {
            let words = format!("{} is version {} by now. Look at what it asks for.", now.name, now.version);
            return Err(Error::Changed(words));
        }
        self.set_now(id, enabled, grants, by).await
    }

    /// The same, once nothing else is being changed.
    async fn set_now(&self, id: &str, enabled: bool, grants: Vec<String>, by: &Actor) -> Result<Installed, Error> {
        let was = self.get(id).await?;
        let manifest = self.manifest(id, &was.version)?;
        if enabled {
            may_run(id, &was.asks, &grants)?;
            self.may_stay(id).await?;
            if !self.runs_here(&manifest, &self.accepted(id).await?) {
                let words = format!("{} {} isn't made for this server. Update it first.", was.name, was.version);
                return Err(Error::Invalid(words));
            }
        } else {
            only_asked(id, &was.asks, &grants)?;
            if was.enabled {
                self.not_needed(id).await?;
            }
        }
        if enabled {
            self.check_offers(&self.manifest(id, &was.version)?, &grants)?;
        } else {
            self.turning_off(id).await?;
        }
        let (row, saved) = (id.to_owned(), serde_json::to_string(&grants).unwrap_or_else(|_| "[]".into()));
        let (by, what, agreed) = (by.clone(), if enabled { "turned-on" } else { "turned-off" }, grants.join(", "));
        self.0
            .db
            .write(move |tx| {
                tx.execute(
                    "UPDATE modules SET enabled = ?2, grants = ?3 WHERE id = ?1",
                    rusqlite::params![row, enabled, saved],
                )?;
                manage::note(tx, &row, what, None, &by, Some(&agreed).filter(|a| !a.is_empty()).map(String::as_str))
            })
            .await?;
        // Tokens it had are no good now: what it may do changed.
        self.halt(id).await;
        // This one, and those that were waiting for what it offers or can't do without it.
        if let Some(e) = self.settle().await?.remove(id) {
            // One that can't start or set itself up stays off.
            let (row, why) = (id.to_owned(), e.to_string());
            let off = move |tx: &rusqlite::Transaction<'_>| {
                tx.execute("UPDATE modules SET enabled = 0 WHERE id = ?1", [&row])?;
                manage::note(tx, &row, "turned-off", None, &Actor::default(), Some(&why))
            };
            self.0.db.write(off).await?;
            self.settle().await?;
            return Err(e);
        }
        self.get(id).await
    }

    /// The address of the container engine that answers now, for a module that may use one.
    async fn engine_for(&self, row: &Row) -> Option<String> {
        let m = self.manifest(&row.id, &row.version).ok()?;
        let p = m.permission("containers").filter(|_| row.grants.iter().any(|g| g == "containers"))?;
        witty_hostkit::containers::find(&p.engines).await.address
    }

    /// Makes everything a module that is on runs with, without starting it. Its programs run without the parts of the
    /// box in `waived`, and only from the files `key` signed.
    fn build(
        &self,
        row: &Row,
        folders: &folders::Picked,
        engine: Option<String>,
        waived: &[String],
        key: &str,
    ) -> Result<Running, Error> {
        let dir = self.0.root.join(&row.id).join(&row.version);
        let manifest = self.manifest(&row.id, &row.version)?;
        if self.0.running.read().unwrap_or_else(PoisonError::into_inner).contains_key(&row.id) {
            return Err(Error::Invalid(format!("{} runs already", row.id)));
        }
        let doc = guard::routes(&dir, &manifest)?;
        let guards = guard::Guards::new(&manifest, doc.as_ref(), &guard::screens(&dir, &manifest));
        let routes = doc.map(Routes::new);
        let settings = schema(&dir, &manifest)?.map(Arc::new);
        let (data, cache) = (self.0.data.join(&row.id), self.0.cache.join(&row.id));
        let may = |c: &str| manifest.permission(c).filter(|_| row.grants.iter().any(|g| g == c));
        let (network, internet) = (may("network"), may("network.internet").is_some());
        // The addresses an administrator types in a setting (`x-witty-egress`) don't open anything here yet.
        let allowed = (network.is_some() || internet).then(|| {
            let (hosts, any) = network.map_or((&[][..], false), |p| (&p.hosts[..], p.any));
            Allowed::for_module(hosts, any, may("network.listen.lan").is_some(), internet, &[])
        });
        let egress = match allowed {
            Some(allowed) => {
                let id = row.id.clone();
                let told = move |a: witty_hostkit::egress::Asked| {
                    if let Some(why) = a.refused {
                        tracing::info!(
                            module = id,
                            host = a.host,
                            port = a.port,
                            why,
                            "a module was refused the network"
                        );
                    }
                };
                Some(Egress::start(allowed, told)?)
            }
            None => None,
        };
        let mut outboxes = BTreeMap::new();
        for s in &manifest.events.subscribe {
            let name = events::subscriber(&manifest, s);
            if !outboxes.contains_key(name) {
                let folder = self.0.events.join(&row.id);
                std::fs::create_dir_all(&folder)?;
                let o = Outbox::open(Some(&folder.join(format!("{name}.jsonl"))), Limits::default())?;
                outboxes.insert(name.to_owned(), o);
            }
        }
        let native = native::Native::open(
            &manifest,
            &dir,
            self.0.native.join(&row.id),
            data.clone(),
            row.grants.iter().any(|g| g == "native.run"),
        )?;
        let native = native.map(Arc::new);
        let signed = |native| {
            let files = self.0.launcher.is_some() && !manifest.processes.is_empty();
            files.then(|| self.signed_files(&manifest, &dir, key, native)).transpose()
        };
        let (plain, with_native) = (signed(false)?, signed(native.is_some())?);
        let platform = platform();
        let mut processes = BTreeMap::new();
        #[cfg(windows)]
        let mut boxes = BTreeMap::new();
        for (name, p) in &manifest.processes {
            let capabilities = granted(&manifest, name, &row.grants);
            let mut env = vec![];
            if capabilities.iter().any(|c| c == "data") {
                std::fs::create_dir_all(&data)?;
                env.push((witty_api::wire::env::DATA.to_owned(), data.to_string_lossy().into_owned()));
                std::fs::create_dir_all(&cache)?;
                env.push((witty_api::wire::env::CACHE.to_owned(), cache.to_string_lossy().into_owned()));
            }
            if let Some(e) =
                egress.as_ref().filter(|_| capabilities.iter().any(|c| c == "network" || c == "network.internet"))
            {
                env.extend(e.env());
            }
            if let Some(n) = native.as_ref().filter(|_| capabilities.iter().any(|c| c == "native.run")) {
                env.push((witty_api::wire::env::NATIVE.to_owned(), n.dir().to_string_lossy().into_owned()));
            }
            env.extend(own_programs(&row.id, self.0.tuner_commands));
            env.extend(cores_lock(&row.id, self.0.custom_cores));
            env.extend(test_console(&row.id, self.0.gaming_testcore));
            env.extend(own_files(&row.id, &self.0.tuner_files));
            // No administrator can give a module a library of their own here yet, so a helper gets none.
            let helper = p.helper.then(|| Helper { dir: process::bundled_dir(&dir), user_library: None });
            let folder = helper.as_ref().map_or_else(|| dir.join("bin").join(&platform), |h| h.dir.clone());
            let file = p.program(name);
            let file = if cfg!(windows) { format!("{file}.exe") } else { file.to_owned() };
            let mut command = vec![folder.join(file).to_string_lossy().into_owned()];
            if let Some(h) = &helper {
                let data = capabilities.iter().any(|c| c == "data").then_some(data.as_path());
                command.extend(p.args.iter().map(|a| process::expand_arg(a, &h.dir, data)));
            }
            // Each has a folder of its own for its socket, so it can't take the place of another's.
            let sockets = if cfg!(unix) { self.0.run.path().join(&row.id) } else { self.0.run.path().to_owned() };
            std::fs::create_dir_all(&sockets)?;
            let temporary = boxed::own(self.0.temporary.join(format!("{}-{name}", row.id)))?;
            for variable in ["TMPDIR", "TEMP", "TMP"] {
                env.push((variable.to_owned(), temporary.to_string_lossy().into_owned()));
            }
            env.extend(started_in_zone(std::env::var("TZ").ok()));
            if let Some(c) = &self.0.command {
                command.clone_from(c);
            }
            // The libraries a helper brings are for it alone: the program that puts it in its box is the server's own,
            // and must not load them. So the box hands them on.
            let mut helper = helper;
            let mut libraries = None;
            if cfg!(not(windows))
                && self.0.launcher.is_some()
                && let Some(h) = helper.take()
            {
                env.push((witty_api::wire::env::BUNDLED.to_owned(), h.dir.to_string_lossy().into_owned()));
                libraries = Some(h.dir);
            }
            let files = if capabilities.iter().any(|c| c == "native.run") { &with_native } else { &plain };
            let mut policy = Policy::of(&manifest, name);
            policy.start += files.as_ref().map(start_guard::reading).unwrap_or_default();
            // There before the process starts, whose box opens it.
            let rooms =
                capabilities.iter().any(|c| c == "rooms.run").then(|| self.0.rooms.folder(&row.id)).transpose()?;
            #[cfg(windows)]
            let mut contained = None;
            if let Some(l) = &self.0.launcher {
                let given = boxed::Given {
                    package: &dir,
                    data: capabilities.iter().any(|c| c == "data").then_some(data.as_path()),
                    cache: capabilities.iter().any(|c| c == "data").then_some(cache.as_path()),
                    libraries: libraries.as_deref(),
                    temporary: &temporary,
                    sockets: &sockets,
                    rooms: rooms.as_deref(),
                    host: &self.0.host,
                    way_out: egress.as_ref().and_then(|e| boxed::port(&e.env())),
                    folders,
                    native: native.as_ref().map(|n| n.dir()),
                    tools: &self.0.tools,
                    others: row.id != TUNER || self.0.tuner_commands,
                    engine: engine.as_deref().and_then(|a| a.strip_prefix("unix://")).map(Path::new),
                    own_read: own_folders(&row.id, &self.0.tuner_files),
                };
                let mut limits = boxed::policy(&manifest, &capabilities, &platform, &given);
                // A helper that may open items itself reads the libraries the module is for, and never writes there.
                if p.helper && capabilities.iter().any(|c| c == DIRECT) {
                    limits.read.extend_from_slice(&folders.libraries);
                }
                #[cfg(not(windows))]
                {
                    limits.waived = waived.to_vec();
                    limits.files.clone_from(files);
                    command = l.wrap(&limits, command);
                }
                #[cfg(windows)]
                {
                    let ask = windows_box::Ask {
                        root: &self.0.root,
                        cache: &self.0.cache,
                        module: &row.id,
                        process: name,
                        program: Path::new(command.first().map_or("", String::as_str)),
                        policy: &limits,
                        sockets: &sockets,
                        server: l.program(),
                        way_out: egress.as_ref().filter(|_| given.way_out.is_some()),
                        router: self.0.router.get().cloned().unwrap_or_default(),
                    };
                    let made = windows_box::make(ask, waived)?;
                    contained = Some(made.contained.clone());
                    boxes.insert(name.clone(), made);
                }
            }
            #[cfg(windows)]
            let (host, before) = match boxes.get(name) {
                Some(b) => (b.host.clone(), windows_box::before(files.clone())),
                None => (self.0.host.clone(), None),
            };
            #[cfg(not(windows))]
            // The program that puts it in its box looks at its files.
            let (host, before, contained) = (self.0.host.clone(), None, None);
            let claims = Claims { module: row.id.clone(), process: name.clone(), person: None, capabilities };
            let signer = self.0.signer.clone();
            let (module, process) = (row.id.clone(), name.clone());
            let (module2, process2) = (module.clone(), process.clone());
            let waiting = outboxes.get(name).cloned();
            let (inner, version, files) = (Arc::downgrade(&self.0), row.version.clone(), files.clone());
            let declared: Vec<String> = manifest.declares.log_topics.iter().map(|t| t.id.clone()).collect();
            let topics = {
                let (inner, module, declared) = (inner.clone(), row.id.clone(), declared.clone());
                Arc::new(move || inner.upgrade().map(|i| i.topics_on(&module, &declared)).unwrap_or_default())
            };
            let topics_on = topics.clone();
            let c = Config {
                module: row.id.clone(),
                name: name.clone(),
                command,
                dir: dir.clone(),
                env,
                socket: if cfg!(unix) {
                    socket::address(&sockets, name)
                } else {
                    socket::address(&sockets, &format!("{}-{name}", row.id))
                },
                host,
                always: p.run == "always",
                // A process that runs only with an optional permission never starts while it isn't granted.
                unless: Some(p.opt_in.clone()).filter(|w| !w.is_empty() && !row.grants.iter().any(|g| g == w)),
                policy,
                helper,
                // On other systems than Windows the command goes through its box.
                sandbox: contained,
                before,
                token: Arc::new(move || signer.mint(claims.clone(), token::PROCESS)),
                log_topics: topics,
                log: Arc::new(move |line: String| said::log(&module, &process, &line, &declared, || topics_on())),
                changed: Arc::new(move |(state, why): (State, String)| {
                    tracing::info!(target: "modules", module = module2, process = process2, ?state, why, "a module's process changed");
                    // What waited for it to run can go now.
                    if let Some(o) = waiting.as_ref().filter(|_| state == State::Running) {
                        o.nudge();
                    }
                    if !matches!(state, State::Starting | State::Running)
                        && let Some(inner) = inner.upgrade()
                    {
                        inner.end_plays(&module2, &process2);
                        inner.end_rooms_of(&module2, &process2);
                        let crashed = matches!(state, State::Waiting | State::Disabled).then_some(why.as_str());
                        inner.end_activities(&module2, &process2, crashed);
                        inner.end_tasks(&module2, &process2, crashed);
                    }
                    // The module manager shows that it stopped, and why.
                    if matches!(state, State::Waiting | State::Disabled)
                        && let Some(inner) = inner.upgrade()
                    {
                        inner.say(Changed::Module(module2.clone()));
                    }
                    let damaged = files.as_ref().filter(|_| start_guard::says_damaged(&why));
                    if let Some(files) = damaged {
                        Modules::looks_damaged(&inner, module2.clone(), version.clone(), files.clone());
                    } else if state == State::Disabled {
                        Modules::gave_up(&inner, module2.clone(), version.clone(), why);
                    }
                }),
            };
            processes.insert(name.clone(), Process::new(c));
        }
        Ok(Running {
            manifest,
            dir,
            routes,
            guards,
            settings,
            processes,
            grants: row.grants.clone(),
            outboxes,
            native,
            engine,
            delivering: Vec::new(),
            #[cfg(windows)]
            boxes,
            sockets: Sockets::new(SocketLimits::default()),
            since: jobs::this_second(),
            opened: folders.libraries.clone(),
            _egress: egress,
        })
    }

    /// Starts what was built, and lets others reach it.
    fn go(&self, row: &Row, mut now: Running) {
        now.processes.values().for_each(Process::start);
        let deliver = |(name, o): (&String, &Outbox)| {
            tokio::spawn(events::deliver(Arc::downgrade(&self.0), row.id.clone(), name.clone(), o.clone()))
        };
        now.delivering = now.outboxes.iter().map(deliver).collect();
        self.0.running.write().unwrap_or_else(PoisonError::into_inner).insert(row.id.clone(), Arc::new(now));
        self.0.generation.fetch_add(1, Ordering::AcqRel);
        self.0.bell.notify_one();
        self.0.say(Changed::Module(row.id.clone()));
        self.0.turned.send_replace(());
    }

    /// Changes a module's settings for the server, as an administrator does, secrets among them. A null takes a value
    /// away, so its default applies again. The module hears which changed (`settings.changed`).
    pub async fn set_settings(&self, id: &str, values: BTreeMap<String, Value>, by: &Actor) -> Result<(), Error> {
        let row = self.get(id).await?;
        let s = schema(&self.0.root.join(id).join(&row.version), &self.manifest(id, &row.version)?)?;
        self.0.set_settings(id, s.map(Arc::new), values, Some(by.clone())).await.map_err(|f| match f {
            data::Failed::Db(e) => e,
            data::Failed::Said(p) => Error::Invalid(p.detail),
        })
    }

    /// What a module could still do on this system that it shouldn't, in plain words. Empty when the box around them
    /// is whole.
    pub async fn unprotected(&self) -> Vec<&'static str> {
        self.layers().await.missing()
    }

    /// Runs one of a module's jobs and waits for it. `report` hears how far the run has got, from 0 to 1, and what it
    /// is doing, as the module says (`jobProgress`).
    pub async fn run_job(
        &self,
        id: &str,
        job: &str,
        why: JobRunWhy,
        report: impl Fn(Option<f64>, Option<String>) + Send + Sync + 'static,
    ) -> Result<JobResult, Problem> {
        let off =
            || Problem::new(404, "WM5004", "The module is off", format!("{id} isn't installed, or is turned off"));
        let m = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned().ok_or_else(off)?;
        let none = || Problem::new(404, "WM3007", "There is no such operation", format!("the job {job}"));
        let j = m.manifest.extends.jobs.iter().find(|j| j.id == job).ok_or_else(none)?;
        let process = if j.process.is_empty() { m.manifest.main().unwrap_or("main") } else { &j.process };
        let p = m.processes.get(process).ok_or_else(off)?;
        let within = witty_manifest::duration(&j.timeout).unwrap_or(JOB_TIME);
        let run = witty_api::module::JobRun {
            run: format!("{job}-{}", &witty_hostkit::secret()[..8]),
            why,
            deadline: Some(Timestamp::now() + within),
        };
        let key = (id.to_owned(), job.to_owned());
        self.0.put_off.lock().unwrap_or_else(PoisonError::into_inner).remove(&key);
        let held = Held(&self.0, run.run.clone());
        let r = Run { module: id.into(), report: Arc::new(report) };
        self.0.runs.lock().unwrap_or_else(PoisonError::into_inner).insert(run.run.clone(), r);
        let l = p.acquire().await?;
        let asked = asked(&self.0, id, &m, None, None, process, within);
        let c = witty_api::module::ModuleClient(l.client(&asked)?.0.within(within));
        let began = std::time::Instant::now();
        let answer = c.run_job(job, &run).await;
        drop(held);
        match answer {
            Ok(done) => Ok(done),
            Err(e) => {
                let mut e = failure::explain(p, began, within, e).await;
                // One that is busy says until when, and the job runs again then.
                if let Some(again) = failure::busy_for(&e).and_then(|wait| Timestamp::now().checked_add(wait).ok()) {
                    self.0.put_off.lock().unwrap_or_else(PoisonError::into_inner).insert(key, again);
                    self.0.turned.send_replace(());
                }
                // Why it can't now, in the server's own words.
                if matches!(e.code.as_str(), "WM4053" | "WM4054" | "WM4055" | "WM4056") {
                    e.detail = ui::Unanswered::of(&m.manifest.name, &e).to_string();
                }
                Err(e)
            }
        }
    }

    /// Asks a module that is on every check it declares, one after another: the questions an administrator's
    /// diagnostics ask. One that rests is started for it. A module that is off, or has no checks, answers nothing.
    pub async fn run_checks(&self, id: &str) -> Vec<Checked> {
        let m = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned();
        let Some(m) = m else { return Vec::new() };
        let mut answers = Vec::new();
        for check in m.manifest.extends.checks.iter().take(MOST_CHECKS) {
            let process = if check.process.is_empty() { m.manifest.main().unwrap_or("main") } else { &check.process };
            let ask = async {
                let p = m.processes.get(process).ok_or_else(|| {
                    Problem::new(404, "WM5004", "The module is off", format!("{id} has no process {process}"))
                })?;
                let l = p.acquire().await?;
                let asked = asked(&self.0, id, &m, None, None, process, CHECK_TIME);
                let client = witty_api::module::ModuleClient(l.client(&asked)?.0.within(CHECK_TIME));
                let began = std::time::Instant::now();
                match client.run_check(&check.id).await {
                    Ok(found) => Ok(found),
                    Err(e) => Err(failure::explain(p, began, CHECK_TIME, e).await),
                }
            };
            let answer = tokio::time::timeout(CHECK_START_TIME + CHECK_TIME, ask).await.unwrap_or_else(|_| {
                Err(Problem::new(503, "WM5001", "The process didn't start", format!("{id} didn't start in time")))
            });
            // A module that hangs or can't start does so for each of its checks: once is enough to wait for.
            let stuck = answer.as_ref().is_err_and(|problem| (502..=504).contains(&problem.status));
            answers.push(Checked { id: check.id.clone(), label: check.label.clone(), answer });
            if stuck {
                break;
            }
        }
        answers
    }

    /// A client of the Host API as one of a module's processes, acting for `person` when there is one: for tests,
    /// which call the Host API as the module would.
    #[doc(hidden)]
    pub fn host_client(&self, id: &str, person: Option<Person>) -> Result<api::HostClient, Error> {
        let m = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned();
        let m = m.ok_or_else(|| Error::NotFound(id.into()))?;
        let process = m.manifest.main().unwrap_or("main").to_owned();
        let mut capabilities = granted(&m.manifest, &process, &m.grants);
        let kind = match &person {
            Some(p) => {
                capabilities.retain(|c| both_may(p, c));
                token::DELEGATED
            }
            None => token::PROCESS,
        };
        let claims = Claims { module: id.into(), process, person, capabilities };
        let headers =
            witty_api::rt::bearer(&self.0.signer.mint(claims, kind).0).map_err(|p| Error::Invalid(p.detail))?;
        Ok(api::HostClient(witty_api::Caller::new(witty_api::rt::Http::new(&self.0.host), headers)))
    }

    /// The same, with the person's token made for a request in their app session `session`, as a module's route
    /// gets: for tests.
    #[doc(hidden)]
    pub fn host_client_in(&self, id: &str, person: Person, session: i64) -> Result<api::HostClient, Error> {
        self.host_client_from(id, person, Some(session).into())
    }

    /// The same, for a request that came as `came` says: for tests.
    #[doc(hidden)]
    pub fn host_client_from(&self, id: &str, person: Person, came: Came) -> Result<api::HostClient, Error> {
        let m = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned();
        let m = m.ok_or_else(|| Error::NotFound(id.into()))?;
        let process = m.manifest.main().unwrap_or("main").to_owned();
        let asked = asked(&self.0, id, &m, Some(person), came, &process, ROUTE_TIME);
        let token = asked.token.unwrap_or_default();
        let headers = witty_api::rt::bearer(&token).map_err(|p| Error::Invalid(p.detail))?;
        Ok(api::HostClient(witty_api::Caller::new(witty_api::rt::Http::new(&self.0.host), headers)))
    }

    /// Whether the route a request is for asks for the person's password with it (`x-witty-confirm`). The server checks
    /// it, and says so in [`Came::confirmed`]: without that, the route isn't asked. A person who may not call the route
    /// is refused here already, so nobody's password is checked for one that isn't theirs.
    pub fn asks_password(
        &self,
        id: &str,
        person: Option<&Person>,
        method: &str,
        address: &axum::http::Uri,
    ) -> Result<bool, Problem> {
        let m = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned();
        let m = m.ok_or_else(|| module_off(id))?;
        let (op, _) = self.allowed(id, &m, person, method, address, false)?;
        Ok(calls::confirms(op))
    }

    /// The route of a request, when this person, the ticket in its address or the server's own signature may call it;
    /// and whom the ticket was made for.
    fn allowed<'m>(
        &self,
        id: &str,
        m: &'m Running,
        person: Option<&Person>,
        method: &str,
        address: &axum::http::Uri,
        signed: bool,
    ) -> Result<(&'m witty_doc::Op, Option<Option<Person>>), Problem> {
        let none = || Problem::new(404, "WM3007", "There is no such operation", format!("{id} has no routes"));
        let routes = m.routes.as_ref().ok_or_else(none)?;
        let ticket = address.query().into_iter().flat_map(|q| q.split('&')).find_map(|p| p.strip_prefix("ticket="));
        let given = ticket.and_then(|t| self.0.ticket(id, t, address.path()));
        let good = |_: &witty_doc::Op| signed || given.is_some();
        Ok((routes.allow(method, address.path(), person, good)?, given))
    }

    /// Answers a request to one of a module's own routes, acting for `person` (nobody when `None`), who asked as `came`
    /// says: at least in which app session. The path is the route's own, as `/discs/7`, without
    /// `/api/v2/modules/<id>`.
    pub async fn request(
        &self,
        id: &str,
        person: Option<Person>,
        came: impl Into<Came>,
        r: Request<Body>,
    ) -> Result<Response<Body>, Problem> {
        self.pass_on(id, person, came.into(), r, false).await
    }

    /// The same, for a request whose address this server `signed` for the route too.
    async fn pass_on(
        &self,
        id: &str,
        person: Option<Person>,
        mut came: Came,
        r: Request<Body>,
        signed: bool,
    ) -> Result<Response<Body>, Problem> {
        let off = || module_off(id);
        let m = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned().ok_or_else(off)?;
        let (op, given) = self.allowed(id, &m, person.as_ref(), r.method().as_str(), r.uri(), signed)?;
        // A route that asks for the password isn't called without it, however the request got here: neither a ticket
        // nor a signed address says that a person just gave theirs. Only such a route hears that it was given.
        came.confirmed = calls::confirmed(calls::confirms(op), came.confirmed.then_some(true))?;
        let r = calls::limit(op, r)?;
        // A ticket made for a person acts for them, as they are now, when nobody signed in.
        let person = match (person, given.flatten()) {
            (None, Some(p)) => Some(self.0.server().await?.person(account(&p.id)?).await?),
            (person, _) => person,
        };
        // Looked at once it is known whom it is for: a ticket's person isn't signed in here.
        if let Some(p) = &person {
            self.may_use(id, p, Want::Operation(&op.id))?;
        }
        let name = match calls::process(op) {
            "" => m.manifest.main().unwrap_or("main"),
            named => named,
        };
        let p = m.processes.get(name).ok_or_else(off)?;
        let within = calls::timeout(op).unwrap_or(ROUTE_TIME);
        // An answer that goes on, such as a stream, ends once the route's switch goes off.
        let guarded = m.guards.guarded(Want::Operation(&op.id)) || guard::about_games(&m.manifest);
        let watched = person.clone().filter(|_| guarded);
        let part = m.guards.keep(Want::Operation(&op.id));
        let asked = asked(&self.0, id, &m, person, came, name, within);
        self.0.made_for(&asked, &m.guards, Want::Operation(&op.id));
        // "Every call" in the log settings: without it, this line costs a level check.
        let (method, path, began) = (r.method().clone(), r.uri().path().to_owned(), std::time::Instant::now());
        let mut answer = match calls::forward(p.acquire().await?, &asked, r).await {
            Ok(answer) => Ok(answer),
            Err(e) => Err(failure::explain(p, began, within, e).await),
        };
        if let Some(who) = watched {
            let over = Box::pin(routes::turned_off(Arc::downgrade(&self.0), Some(who), part));
            answer = answer.map(|a| a.map(|body| calls::cut(body, over)));
        }
        tracing::debug!(
            module = id,
            topic = "calls",
            %method,
            path,
            status = answer.as_ref().map_or_else(|p| p.status, |a| a.status().as_u16()),
            took_ms = began.elapsed().as_millis() as u64,
            "a call to the module"
        );
        answer
    }
}

/// What is answered about a module that isn't running.
fn module_off(id: &str) -> Problem {
    Problem::new(404, "WM5004", "The module is off", format!("{id} isn't installed, or is turned off"))
}

/// How long the host remembers how the request came that a person's token was made for: longer than such a token lasts.
const TOKEN_SESSION: Duration = Duration::from_secs(2 * 3600);

impl Inner {
    /// Tells whoever listens that something about the modules changed.
    fn say(&self, what: Changed) {
        if let Some(f) = self.heard.get() {
            f(what);
        }
    }

    /// Remembers how the request came that a person's token was made for. That its password was right isn't kept: that
    /// was for the request alone.
    fn issued(&self, token: &str, came: &Came) {
        let came = Came { confirmed: false, ..came.clone() };
        if came == Came::default() {
            return;
        }
        let mut all = self.tokens.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, t| t.at.elapsed() < TOKEN_SESSION);
        all.insert(token.to_owned(), Issued { came, at: Instant::now(), part: None });
    }

    /// Remembers which part of a module a call for someone asks, for the streams it starts.
    fn made_for(&self, asked: &Asked, guards: &guard::Guards, part: Want<'_>) {
        let mut all = self.tokens.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(t) = asked.token.as_ref().and_then(|t| all.get_mut(t)) {
            t.part = Some(guards.keep(part));
        }
    }

    /// The same, for a call one module makes of another while it answers `token`: it is for the part the first was
    /// asked for.
    fn made_on(&self, asked: &Asked, token: &str) {
        let mut all = self.tokens.lock().unwrap_or_else(PoisonError::into_inner);
        let part = all.get(token).and_then(|t| t.part.clone());
        if let Some(t) = asked.token.as_ref().and_then(|t| all.get_mut(t)) {
            t.part = part;
        }
    }

    /// The app session and the part of a module a token was made for.
    fn token_for(&self, token: &str) -> Option<(i64, Option<Part>)> {
        let all = self.tokens.lock().unwrap_or_else(PoisonError::into_inner);
        all.get(token).and_then(|t| Some((t.came.session?, t.part.clone())))
    }

    /// Whether a part of a module is there for someone still. A module that isn't on has none.
    fn part_allowed(&self, (id, part): &Part, person: &Person) -> bool {
        let m = self.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned();
        m.is_some_and(|m| !guard::kept_out(&m.manifest, person) && m.guards.allow_kept(&guard::parts_off(person), part))
    }

    /// Remembers how a stream was asked for: the items, and by the token of the call that started it, the part of the
    /// module.
    fn stream_made(&self, stream: &str, token: &str, items: Vec<String>) {
        let Some((session, part)) = self.token_for(token) else { return };
        let going: BTreeSet<String> =
            self.transcodes.lock().unwrap_or_else(PoisonError::into_inner).keys().cloned().collect();
        let mut all = self.streams.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|id, _| going.contains(id));
        all.entry(stream.to_owned()).or_default().insert(session, AskedFor { part, items });
    }

    /// How the request came that a token was made for, as far as it's known.
    fn came_of(&self, token: &str) -> Came {
        let all = self.tokens.lock().unwrap_or_else(PoisonError::into_inner);
        all.get(token).filter(|t| t.at.elapsed() < TOKEN_SESSION).map(|t| t.came.clone()).unwrap_or_default()
    }

    /// Stops a module that is going: its processes, its rooms, and its transcode sessions.
    async fn halt(&self, id: &str, r: &Running) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        tokio::join!(r.stop(), self.end_rooms(id));
        self.end_transcodes(id).await;
        self.forget_discs();
    }
}

impl Modules {
    /// Lets modules transcode, with FFmpeg and the HLS engine the library plays with. Given once.
    pub fn set_transcoding(&self, t: Transcoding) -> Result<(), Error> {
        let cfg = t.sessions.config();
        let live = wms_live::Config {
            tools: t.tools.clone(),
            root: cfg.root.clone(),
            selector: cfg.selector.clone(),
            small: {
                let (low, small) = (self.0.low_power.clone(), cfg.small_machine.clone());
                Arc::new(move || low.load(Ordering::Relaxed) || small())
            },
            most: MOST_LIVE,
            idle: LIVE_IDLE,
            room: {
                let sessions = t.sessions.clone();
                Arc::new(move |load| sessions.slot(load).map(|s| Box::new(s) as wms_live::Slot))
            },
        };
        let _ = self.0.live.set(wms_live::Engine::new(live));
        self.0.transcoding.set(t).map_err(|_| Error::Invalid("transcoding was given already".into()))
    }

    /// The administrator's "low power" setting: while it is on, live streams are made as on a small computer. Running
    /// ones change over at once.
    pub fn set_low_power(&self, on: bool) {
        if self.0.low_power.swap(on, Ordering::Relaxed) != on
            && let Some(live) = self.0.live.get()
        {
            live.retune();
        }
    }

    /// What a module's stream is called now, and whether it is a live one: for the list of what is being watched.
    pub fn stream_shown(&self, session: &str) -> Option<(String, bool)> {
        self.0.stream_shown(session)
    }

    /// Lets modules read the library, for `getItem` and for transcoding its items. Given once.
    pub fn set_library(&self, l: Arc<dyn Library>) -> Result<(), Error> {
        self.0.library.set(l).map_err(|_| Error::Invalid("the library was given already".into()))
    }

    /// Answers what modules ask about the server: its libraries, its people, and what and where it is. Given once.
    pub fn set_server(&self, s: Arc<dyn Server>) -> Result<(), Error> {
        self.0.server.set(s).map_err(|_| Error::Invalid("the server was given already".into()))?;
        // A helper that opens items itself was started before the server could say where the libraries are.
        self.libraries_changed();
        Ok(())
    }

    /// Starts the modules again whose helpers may open the files of other libraries than when they started: what a
    /// program may reach is settled as it starts.
    pub fn libraries_changed(&self) {
        let opens: Vec<(String, Arc<Running>)> = {
            let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
            running.iter().filter(|(_, m)| m.opens_items()).map(|(id, m)| (id.clone(), m.clone())).collect()
        };
        if opens.is_empty() {
            return;
        }
        let m = self.clone();
        tokio::spawn(async move {
            for (id, running) in opens {
                // When they can't be read it starts again too, and then with none.
                if m.0.opened_libraries(&id, &running.manifest).await.ok().as_ref() != Some(&running.opened) {
                    m.start_again(&id);
                }
            }
        });
    }

    /// A file of a module's transcode session, `name` being the last part of the address `transcode` answered with
    /// ([`PLAYLIST`]), what the playlist names, or [`WORK`], for `who`. A stream is served only to the app session of
    /// the person whose request made the module start it, or, when nobody's did, only to the host itself: anyone else
    /// is told it isn't there (404), so its id alone gives nothing away and lets nobody in.
    pub async fn transcode_file(&self, session: &str, name: &str, who: Watcher) -> Result<Served, Problem> {
        self.0.served(session, name, who).await
    }

    /// Whether a module's stream is there for `who`. To anyone else it answers as [`Modules::transcode_file`] does:
    /// 404.
    pub fn transcode_for(&self, session: &str, who: Watcher) -> Result<(), Problem> {
        if self.0.there_for(session, who) { Ok(()) } else { Err(transcode::none("the stream")) }
    }

    /// The kind of channel a module's stream is, for the limits of whoever watches it. Nothing for a film.
    pub fn channel_of(&self, session: &str) -> Option<ChannelKind> {
        self.0.transcodes.lock().unwrap_or_else(PoisonError::into_inner).get(session).and_then(|o| o.channel)
    }

    /// Whether a person may still watch a module's stream in their app session `came`: the part of the module it was
    /// asked for through may have been turned off for them since. Asked for every file, so it holds from the next one.
    pub fn stream_allowed(&self, stream: &str, came: i64, person: &Person) -> Result<(), Problem> {
        let all = self.0.streams.lock().unwrap_or_else(PoisonError::into_inner);
        let part = all.get(stream).and_then(|s| s.get(&came)).and_then(|a| a.part.clone());
        drop(all);
        match part {
            Some(part) if !self.0.part_allowed(&part, person) => Err(transcode::none("the stream")),
            _ => Ok(()),
        }
    }

    /// An app session ended (its person signed out, or it was revoked): the streams modules started for it end, and
    /// their addresses stop working, and what modules play for it ends too.
    pub async fn session_ended(&self, session: i64) {
        self.0.tokens.lock().unwrap_or_else(PoisonError::into_inner).retain(|_, t| t.came.session != Some(session));
        self.0.end_plays_of(session);
        self.0.end_bound(session).await;
    }

    /// What a module's transcode session plays: for tests.
    #[doc(hidden)]
    pub fn transcode_spec(&self, session: &str) -> Option<wms_play::hls::Spec> {
        self.0.spec(session)
    }
}

/// How a request to a module's route came, as far as the server knows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Came {
    /// The app session it was made in. Streams the module starts for it are bound to that session.
    pub session: Option<i64>,
    /// Whether it came from outside the home network.
    pub away: Option<bool>,
    /// Where the device reached this server. Only an address the server accepts itself; `None` when it isn't known.
    pub reached: Option<Reached>,
    /// Whether the person's password came with it, and the server found it right.
    pub confirmed: bool,
    /// The time zone the person's app says it is in, as an IANA name.
    pub zone: Option<String>,
    /// The clock the person's app says they read.
    pub clock: Option<RequestContextClock>,
}

impl From<Option<i64>> for Came {
    /// In an app session, with nothing else known of it.
    fn from(session: Option<i64>) -> Came {
        Came { session, ..Came::default() }
    }
}

/// The time zone a person goes by: the one their app says, else the one their quiet hours are kept in, else the
/// server's.
fn time_zone(inner: &Inner, person: Option<&Person>, said: Option<&str>) -> Option<String> {
    let known = |z: &str| jiff::tz::TimeZone::get(z).is_ok().then(|| z.to_owned());
    let quiet = || {
        let account: i64 = person?.id.parse().ok()?;
        let kept: Result<String, wms_db::Error> = inner.db.read_now(|c| {
            Ok(c.query_row("SELECT quiet FROM notify_people WHERE account_id = ?1", [account], |r| r.get(0))?)
        });
        serde_json::from_str::<wms_notify::Quiet>(&kept.ok()?).ok().and_then(|q| known(&q.zone))
    };
    said.and_then(known).or_else(quiet).or_else(|| wms_settings::clock::zone().iana_name().map(str::to_owned))
}

/// What kind of profile a person has.
fn kind(p: &Person) -> RequestContextKind {
    match p.profile.as_deref() {
        Some("kids") => RequestContextKind::Kids,
        Some("guest") => RequestContextKind::Guest,
        _ => RequestContextKind::Adult,
    }
}

/// Whether a call for a person may use a capability the module has: some are only for administrators.
fn both_may(p: &Person, capability: &str) -> bool {
    p.admin || !["library.write", "library.files.write", "users.read"].contains(&capability)
}

/// A person as one module is told of them: of the modules' own parental switches that are off, only its own.
pub(crate) fn told_to(id: &str, mut p: Person) -> Person {
    p.limits.retain(|l| l.strip_prefix(id).is_some_and(|rest| rest.starts_with('.')));
    p
}

/// What a call for someone, or for nobody, says to the module, with a token to act for them. `person` is as the server
/// told of them, or as this same module was told: the person of another module's call has only that one's switches, so
/// they are asked for again first ([`Inner::person_now`]).
fn asked(
    inner: &Inner,
    id: &str,
    m: &Running,
    person: Option<Person>,
    came: impl Into<Came>,
    process: &str,
    within: Duration,
) -> Asked {
    let came = came.into();
    let person = person.map(|p| told_to(id, p));
    let context = RequestContext {
        request: witty_hostkit::secret()[..12].to_owned(),
        person: person.clone(),
        deadline: Some(Timestamp::now() + within),
        locale: Some("en".into()),
        // The app's device comes with the app session's client info (RS5b).
        device: None,
        kind: person.as_ref().map(kind),
        confirmed: came.confirmed.then_some(true),
        away: came.away,
        reached: came.reached.clone(),
        sign_in: person.as_ref().and(came.session).map(|s| format!("signin-{s}")),
        time_zone: time_zone(inner, person.as_ref(), came.zone.as_deref()),
        clock: came.clock,
    };
    let token = person.map(|p| {
        let mut capabilities = granted(&m.manifest, process, &m.grants);
        // What both the module and the person may do.
        capabilities.retain(|c| both_may(&p, c));
        let claims = Claims { module: id.into(), process: process.into(), person: Some(p), capabilities };
        let token = inner.signer.mint(claims, token::DELEGATED).0;
        inner.issued(&token, &came);
        token
    });
    Asked { context, token }
}

/// Takes a job run off the list when it ends, however it ends.
struct Held<'a>(&'a Inner, String);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.runs.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.1);
    }
}

/// Reads a module's settings schema, when it has one.
fn schema(dir: &Path, m: &Manifest) -> Result<Option<data::Schema>, Error> {
    match m.settings.as_str() {
        "" => Ok(None),
        file => {
            let text = std::fs::read_to_string(dir.join(file))?;
            let v = serde_json::from_str(&text).map_err(|e| Error::Invalid(format!("{}'s settings: {e}", m.id)))?;
            Ok(Some(data::Schema(v)))
        }
    }
}

impl Running {
    /// Whether a helper of it may open items by their path.
    fn opens_items(&self) -> bool {
        self.manifest
            .processes
            .iter()
            .any(|(name, p)| p.helper && granted(&self.manifest, name, &self.grants).iter().any(|c| c == DIRECT))
    }

    fn main(&self) -> Option<&Process> {
        self.processes.get(self.manifest.main().unwrap_or("main"))
    }

    async fn stop(&self) {
        self.delivering.iter().for_each(JoinHandle::abort);
        for p in self.processes.values() {
            p.stop().await;
        }
    }
}

/// What a capability lets a module do, in plain words.
pub fn means(capability: &str) -> String {
    let known = witty_schemas::capabilities().iter().find(|c| c.name == capability);
    known.map(|c| c.summary.clone()).unwrap_or_default()
}

/// What a manifest asks for.
fn asks(m: &Manifest) -> Vec<Ask> {
    let ask = |p: &witty_manifest::Permission| Ask {
        capability: p.capability.clone(),
        why: p.why.clone(),
        optional: p.optional,
    };
    m.permissions.iter().map(ask).collect()
}

/// Fails when something was agreed to that a module doesn't ask for.
fn only_asked(id: &str, asks: &[Ask], grants: &[String]) -> Result<(), Error> {
    match grants.iter().find(|g| !asks.iter().any(|a| &a.capability == *g)) {
        Some(g) => Err(Error::Invalid(format!("{id} doesn't ask for {g}"))),
        None => Ok(()),
    }
}

/// Fails unless everything a module can't do without was agreed to, and nothing else than it asks for.
fn may_run(id: &str, asks: &[Ask], grants: &[String]) -> Result<(), Error> {
    only_asked(id, asks, grants)?;
    match asks.iter().find(|a| !a.optional && !grants.contains(&a.capability)) {
        Some(a) => Err(Error::Invalid(format!("{id} can't run without {}", a.capability))),
        None => Ok(()),
    }
}

/// What the SDK found wrong, as one message.
fn said(found: Vec<witty_diag::Diagnostic>) -> Error {
    Error::Package(found.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))
}

/// What a process may do: what it asks for and was agreed to.
fn granted(m: &Manifest, process: &str, grants: &[String]) -> Vec<String> {
    m.capabilities(process).into_iter().filter(|c| grants.contains(c)).collect()
}

#[cfg(test)]
mod told {
    use super::{Person, told_to};

    #[test]
    fn a_module_hears_of_its_own_switches_only() {
        let limits = ["wittytv.live-tv", "wittytv.recordings", "wittytv2.live-tv", "wittyplay.shop", "wittytv", ""];
        let kim = Person { limits: limits.map(Into::into).into(), limited: true, ..Default::default() };
        let told = |id: &str| told_to(id, kim.clone());
        assert_eq!(told("wittytv").limits, ["wittytv.live-tv", "wittytv.recordings"]);
        assert_eq!(told("wittytv2").limits, ["wittytv2.live-tv"]);
        assert!(told("wittydvd").limits.is_empty() && told("wittydvd").limited, "limited all the same");
    }
}
