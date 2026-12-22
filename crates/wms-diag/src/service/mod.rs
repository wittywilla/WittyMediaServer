// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server's HTTP side asks of this area: the log settings and viewer, crash reports, support bundles, the
//! machine's facts and the statistics. One small handle holds it all; nothing in it runs until something asks.

mod logs;
mod sent;
mod stats;
mod system;
mod upkeep;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};

use tokio::sync::Semaphore;
use wms_db::Db;
use wms_log::{Logger, client_errors::ClientErrors};

pub use logs::{
    Attr, BundleAsked, BundlePreview, ClientEvent, ClientReport, CrashPart, EntriesAsked, EntriesPage, Entry, FileInfo,
    FolderSpace, HealthView, InstalledModule, KindCount, LevelView, LogChange, LogView, ModuleChange, ModuleView, PartView, Replaced,
    Summary,
};
pub use sent::{Peak, SENT_DAYS, Sent};
pub use stats::{Catalog, DriveReport, HistoryView, MetricsWatch, RANGES, Section, SeriesView, StreamSlot};
pub use system::{SystemFacts, home_address, home_urls};
pub use upkeep::Upkeep;
pub use wms_log::sanitize::Known;

/// The statistics are kept going for this long after someone last asked for them.
pub const STATS_KEEP: std::time::Duration = std::time::Duration::from_secs(600);

/// Why something couldn't be done.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A value can't be used.
    #[error("{message}")]
    Invalid {
        /// The value, as a JSON Pointer into the request.
        field: String,
        /// What's wrong with it.
        message: String,
    },
    /// Not there.
    #[error("There's nothing here.")]
    NotFound,
    /// Another search of the log files is running.
    #[error("Another search of the log files is running. Try again in a moment.")]
    Busy,
    /// Too soon after the last time.
    #[error("{0}")]
    TooSoon(&'static str),
    /// Too many of this person's reports, or everyone's.
    #[error("{0}")]
    Limited(String),
    /// The database refused.
    #[error(transparent)]
    Db(#[from] wms_db::Error),
    /// Something the system refused.
    #[error("{0}")]
    System(String),
}

impl Error {
    pub(crate) fn invalid(field: &str, message: impl Into<String>) -> Error {
        Error::Invalid { field: field.into(), message: message.into() }
    }
}

impl From<wms_db::rusqlite::Error> for Error {
    fn from(e: wms_db::rusqlite::Error) -> Self {
        Error::Db(e.into())
    }
}

/// What the area needs to know about this server.
#[derive(Clone)]
pub struct Setup {
    /// The running logger.
    pub logger: Logger,
    /// The database; the area keeps its own table in it.
    pub db: Db,
    /// The data folder.
    pub data_dir: PathBuf,
    /// The log folder the config gave, which is the default one.
    pub log_dir: PathBuf,
    /// Where crash reports are.
    pub crash_dir: PathBuf,
    /// Other folders the server uses, named so that a sanitized bundle hides them.
    pub folders: Vec<PathBuf>,
    /// The FFmpeg program, when one was named.
    pub ffmpeg: Option<PathBuf>,
    /// Whether the first look at `/system` may test the hardware encoders (it starts FFmpeg).
    pub probe_hardware: bool,
    /// Whether this is a roomy machine, for the execution trace's default.
    pub roomy: bool,
}

impl std::fmt::Debug for Diag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Diag").finish_non_exhaustive()
    }
}

/// The area's handle. Cloning it is cheap.
#[derive(Clone)]
pub struct Diag {
    inner: Arc<Inner>,
}

pub(crate) struct Inner {
    pub(crate) setup: Setup,
    pub(crate) client: ClientErrors,
    pub(crate) saved_at: Mutex<Option<Instant>>,
    pub(crate) search: Semaphore,
    pub(crate) stats: stats::Stats,
    pub(crate) hardware: Mutex<system::Hardware>,
    pub(crate) started: Instant,
    pub(crate) upkeep: Mutex<Option<(Instant, Upkeep)>>,
    /// The most streams at once since the start; what is written down may be more.
    pub(crate) most: std::sync::atomic::AtomicUsize,
}

const STEPS: &[&str] = &[
    "CREATE TABLE log_settings (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;",
    // What each account was sent, by day (days since 1970), and the most streams there have been at once.
    "CREATE TABLE stream_bytes (
       day        INTEGER NOT NULL,
       account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
       bytes      INTEGER NOT NULL,
       PRIMARY KEY (day, account_id)
     ) STRICT, WITHOUT ROWID;
     CREATE TABLE stream_peak (
       id      INTEGER PRIMARY KEY CHECK (id = 1),
       streams INTEGER NOT NULL,
       at      INTEGER NOT NULL
     ) STRICT;",
];

/// This crate's area of the database. A backup is only restored into a server that lists it.
pub fn area() -> wms_db::Area {
    wms_db::Area::new("diag", STEPS)
}

impl Diag {
    /// Opens the area's table, loads the saved log settings and applies them to the running logger. The levels the
    /// `--log` flag fixed stay as they are. What was wrong with a saved setting is logged, and the rest still applies.
    pub async fn start(setup: Setup) -> Result<Diag, Error> {
        setup.db.area(area()).await?;
        let stats = stats::Stats::new(setup.data_dir.join("statistics.json"));
        let inner = Inner {
            setup,
            client: ClientErrors::new(),
            saved_at: Mutex::new(None),
            search: Semaphore::new(1),
            stats,
            hardware: Mutex::new(system::Hardware::default()),
            started: Instant::now(),
            upkeep: Mutex::new(None),
            most: std::sync::atomic::AtomicUsize::new(0),
        };
        let diag = Diag { inner: Arc::new(inner) };
        diag.apply_saved().await?;
        Ok(diag)
    }

    pub(crate) fn inner(&self) -> &Inner {
        &self.inner
    }

    pub(crate) fn arc(&self) -> Arc<Inner> {
        Arc::clone(&self.inner)
    }
}

/// Seconds since 1970 as RFC 3339, in UTC.
pub(crate) fn rfc3339(t: jiff::Timestamp) -> String {
    t.to_string()
}
