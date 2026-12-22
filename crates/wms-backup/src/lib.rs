// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Backup, restore, reset and repair: a server's data in one ZIP, and back.
//!
//! An archive is treated as hostile the whole way through, even one this server made: it may have been changed since,
//! or come from someone else.
//!
//! Making one needs nothing stopped: the database is copied with SQLite's online backup. Bringing one back happens in
//! two steps, as with a reset: it is checked and unpacked beside the data while the server runs ([`Inspection::stage`]),
//! and the swap is made as the server next starts ([`apply`]), before anything has these files open. What was there
//! before is moved aside first, and is moved back if anything goes wrong.
//!
//! Code is never part of a backup. Modules, game cores and helpers come from their signed releases, so an archive can't
//! put a program on this machine.
//!
//! Crates hold rules and never HTTP. The commands (`backup ...` and `reset ...`) are [`commands::Backup`] and
//! [`commands::Reset`], each with a `run`. The server's first start calls [`start`] before opening the database.

mod create;
mod crypt;
mod folder;
mod inspect;
mod module_data;
mod parts;
mod restore;
mod stage_db;
mod text;

pub mod commands;
pub mod repair;
pub mod reset;
pub mod schedule;
mod service;
pub mod zipsafe;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub use create::{Options, PartSize, create, estimate};
pub use crypt::{Key, MIN_PASSWORD};
pub use folder::{FolderRules, MARKER_NAME, check_folder};
pub use inspect::{AccountInfo, Inspection, LibraryInfo, PartContent, inspect};
pub use module_data::{ModuleFiles, ModulesTold};
pub use parts::{
    DEFAULT_PARTS, FileEntry, Info, Manifest, NEVER_TABLES, Part, PartSummary, TABLE_PARTS, clean_parts, default_parts,
    delete, list, parts, prune, valid_name,
};
pub use restore::{
    Request, RestoreResult, SafetyCopy, StageOptions, apply, ask_undo, cancel, clean_leftovers, interrupted, last,
    pending, safety_copies,
};
pub use service::{Busy, CreateRequest, Job, JobKind, Rules, Service, Slot, UPLOAD_PREFIX, Upload, UploadError, View};

/// The layout of an archive. An archive with a higher one is refused.
pub const FORMAT_VERSION: u32 = 1;
/// The manifest's name inside an archive.
pub const MANIFEST_NAME: &str = "manifest.json";
/// The README's name inside an archive.
pub const README_NAME: &str = "README.txt";
/// The whole inner archive, when protected with a password.
pub const PAYLOAD_NAME: &str = "payload.wmsenc";
/// The database's place inside an archive.
pub const DB_ENTRY: &str = "database/server.db";
/// The folder in the data folder that holds backups. A reset leaves it alone.
pub const DIR_NAME: &str = "backups";

/// Why something can't be done, in words a person can act on.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The archive won't be used.
    #[error("{}", match file { Some(file) => format!("This backup can't be used: {file}: {reason}."), None => format!("This backup can't be used: {reason}.") })]
    Refused {
        /// The file inside it, if one is to blame.
        file: Option<String>,
        /// Why.
        reason: String,
    },
    /// The archive is protected and no password was given.
    #[error("This backup is protected: enter its password.")]
    PasswordNeeded,
    /// The password doesn't open the archive.
    #[error("That password doesn't open this backup.")]
    WrongPassword,
    /// The work was stopped.
    #[error("It was stopped.")]
    Cancelled,
    /// A file or folder couldn't be used.
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// SQLite refused something.
    #[error("the database: {0}")]
    Sqlite(wms_db::rusqlite::Error),
    /// The server's database couldn't be opened.
    #[error(transparent)]
    Db(#[from] wms_db::Error),
    /// The ZIP couldn't be read or written.
    #[error("the ZIP: {0}")]
    Zip(#[from] zip::result::ZipError),
    /// Anything else, with words to say it.
    #[error("{0}")]
    Failed(String),
}

impl From<zipsafe::Refusal> for Error {
    fn from(r: zipsafe::Refusal) -> Self {
        match r {
            zipsafe::Refusal::Entry { name, why } => refused(&name, &why),
            other => Error::Refused { file: None, reason: other.to_string() },
        }
    }
}

/// An archive that won't be used because of what's in one of its files.
pub(crate) fn refused(file: &str, reason: &str) -> Error {
    Error::Refused { file: Some(zipsafe::printable(file)), reason: reason.into() }
}

/// An archive that won't be used as a whole.
pub(crate) fn refused_whole(reason: impl Into<String>) -> Error {
    Error::Refused { file: None, reason: reason.into() }
}

impl Error {
    /// Whether this is a password that didn't open the archive, or none given for a protected one.
    pub fn is_wrong_password(&self) -> bool {
        matches!(self, Error::WrongPassword | Error::PasswordNeeded)
    }
}

/// Progress: which stage, how much of how much, what it's on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Step {
    /// The stage, in words.
    pub phase: String,
    /// Bytes done.
    pub done: u64,
    /// Bytes expected, or 0 when not known.
    pub total: u64,
    /// The file it's on.
    pub item: String,
}

/// Told which file had a problem, and why.
type ProblemFn = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// What a running piece of work tells the caller, and how the caller stops it.
#[derive(Clone, Default)]
pub struct Hooks {
    progress: Option<Arc<dyn Fn(Step) + Send + Sync>>,
    problem: Option<ProblemFn>,
    stop: Option<Arc<AtomicBool>>,
}

impl std::fmt::Debug for Hooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Hooks")
    }
}

impl Hooks {
    /// Calls `f` with how far along it is. It may be called often.
    pub fn on_progress(mut self, f: impl Fn(Step) + Send + Sync + 'static) -> Self {
        self.progress = Some(Arc::new(f));
        self
    }

    /// Calls `f(file, why)` for something left out that the work carries on without.
    pub fn on_problem(mut self, f: impl Fn(&str, &str) + Send + Sync + 'static) -> Self {
        self.problem = Some(Arc::new(f));
        self
    }

    /// Stops the work, at its next safe place, once `flag` is set.
    pub fn stop_with(mut self, flag: Arc<AtomicBool>) -> Self {
        self.stop = Some(flag);
        self
    }

    pub(crate) fn step(&self, phase: &str, done: u64, total: u64, item: &str) {
        if let Some(f) = &self.progress {
            f(Step { phase: phase.into(), done, total, item: item.into() });
        }
    }

    pub(crate) fn problem(&self, file: &str, why: &str) {
        if let Some(f) = &self.problem {
            f(file, why);
        }
    }

    pub(crate) fn check(&self) -> Result<(), Error> {
        match &self.stop {
            Some(flag) if flag.load(Ordering::Relaxed) => Err(Error::Cancelled),
            _ => Ok(()),
        }
    }
}

/// Where the things a backup covers live.
#[derive(Debug, Clone)]
pub struct Folders {
    /// The server's data folder.
    pub data: PathBuf,
    /// Artwork; usually `<data>/cache/images`.
    pub images: PathBuf,
    /// A folder an administrator chose for archives, such as a second drive. `None`: the data folder's own.
    pub store: Option<PathBuf>,
    /// Marks this server's scheduled backups in their names (see [`owner_tag`]), so that two servers saving to one
    /// folder each prune only their own. `None`: no mark.
    pub owner: Option<String>,
}

impl Folders {
    /// The folders of a data folder with everything in its usual place.
    pub fn new(data: impl Into<PathBuf>) -> Folders {
        let data = data.into();
        Folders { images: data.join("cache").join("images"), data, store: None, owner: None }
    }

    /// The backups folder in the data folder.
    pub fn dir(&self) -> PathBuf {
        self.data.join(DIR_NAME)
    }

    /// Where new archives go: the chosen folder, or the data folder's.
    pub fn archive_dir(&self) -> PathBuf {
        self.store.clone().unwrap_or_else(|| self.dir())
    }

    /// Every folder archives are listed from: the chosen one first, then the data folder's, so the ones made before a
    /// change of folder can still be used.
    pub(crate) fn archive_dirs(&self) -> Vec<PathBuf> {
        match &self.store {
            Some(store) if !folder::same_path(store, &self.dir()) => vec![store.clone(), self.dir()],
            _ => vec![self.dir()],
        }
    }

    /// Says whether the chosen folder can take a backup now. Fine when there is no chosen folder.
    pub fn store_ready(&self) -> Result<(), Error> {
        folder::store_ready(self)
    }

    /// Finds a backup by name.
    pub fn path_of(&self, name: &str) -> Result<PathBuf, Error> {
        parts::path_of(self, name)
    }
}

/// The mark a server's scheduled backups carry, made from the server's own ID: an "s" and eight letters and digits,
/// which says nothing about the server to someone reading names.
pub fn owner_tag(server_id: &str) -> Option<String> {
    use sha2::{Digest, Sha256};
    if server_id.is_empty() {
        return None;
    }
    let sum = Sha256::digest(format!("backup-owner:{server_id}"));
    Some(format!("s{}", sum[..4].iter().map(|b| format!("{b:02x}")).collect::<String>()))
}

/// What carrying out a waiting restore, reset or repair at the start came to.
#[derive(Debug, Default)]
pub struct StartReport {
    /// A restore, or the undoing of one.
    pub restore: Option<RestoreResult>,
    /// A reset.
    pub reset: Option<reset::ResetResult>,
    /// A repair.
    pub repair: Option<repair::RepairResult>,
}

/// Carries out what's waiting for the next start, in the order that is safe: a reset first, then a restore, then a
/// repair. Call it once, before the database is opened. On any failure everything is put back as it was and the server
/// starts as usual; what happened is in the report and in the `*-result.json` files.
pub fn start(folders: &Folders, reset_folders: &reset::Folders) -> StartReport {
    StartReport { reset: reset::apply(reset_folders), restore: apply(folders), repair: repair::apply(&folders.data) }
}

/// A file name's directory, or `.`.
pub(crate) fn parent_of(path: &Path) -> &Path {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

impl From<wms_db::rusqlite::Error> for Error {
    fn from(error: wms_db::rusqlite::Error) -> Self {
        wms_db::report(&error);
        Error::Sqlite(error)
    }
}
