// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the doctor needs to know, and the hooks other parts of the server fill in.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use wms_db::rusqlite::{Connection, OpenFlags};

use super::{
    install::AppControl,
    metadata::{MetadataSource, NoMetadata},
};

/// A running server's own way of changing modules, which it keeps in memory.
pub trait ModuleOps: Send + Sync {
    /// Goes back to the version before.
    fn rollback(&self, id: &str) -> Result<(), String>;
    /// Turns a module off.
    fn turn_off(&self, id: &str) -> Result<(), String>;
    /// Starts installing a module again.
    fn install(&self, id: &str) -> Result<(), String>;
}

/// The module host, for the one thing the doctor does that goes online: installing a module again. The host
/// implements it when it exists; without one, `doctor reinstall` says so.
pub trait ModuleHost: Send + Sync {
    /// Installs the newest version of `id` that fits this server, from its publisher.
    fn reinstall(&self, data: &Path, id: &str) -> Result<(), String>;
}

/// Why the database couldn't be opened for looking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// There is no database file.
    NoDatabase,
    /// There is one, and it can't be opened.
    Failed(String),
}

type Opened = Result<Connection, OpenError>;

/// What the doctor needs to know. None of it needs a running server.
pub struct DoctorEnv {
    /// The data folder.
    pub data: PathBuf,
    /// The cache folder.
    pub cache: PathBuf,
    /// The artwork folder.
    pub images: PathBuf,
    /// The folder of converted video.
    pub transcode: PathBuf,
    /// The log folder.
    pub log_dir: PathBuf,
    /// The config file, whether it's there or not.
    pub config_file: Option<PathBuf>,
    /// The folder of the program.
    pub program: Option<PathBuf>,
    /// The install is meant to keep everything in one folder.
    pub portable: bool,
    /// The address the server listens on.
    pub listen: Option<String>,
    /// The FFmpeg the settings name.
    pub ffmpeg: Option<PathBuf>,
    /// The ffprobe the settings name.
    pub ffprobe: Option<PathBuf>,
    /// This program's version.
    pub version: String,
    /// What was wrong with the config file, if the settings here are second best.
    pub config_error: Option<String>,
    /// This is the running server itself, in Settings.
    pub in_server: bool,
    /// Allows a short bind on 127.0.0.1 to see if the port is free.
    pub try_port: bool,
    /// Set in a running server: changes modules in memory.
    pub modules: Option<Arc<dyn ModuleOps>>,
    /// Set in a running server: how its newer features are doing.
    pub features: Option<Arc<dyn super::features::Features>>,
    /// The titles, artwork and matches, which the metadata area provides.
    pub metadata: Arc<dyn MetadataSource>,
    /// Every part of the database the server keeps tables in, so that a rebuilt one has them all.
    pub areas: Vec<wms_db::Area>,
    /// Windows' Smart App Control. Set on Windows by the program; see the install checks.
    pub app_control: Option<Arc<dyn AppControl>>,

    read: Mutex<Option<Opened>>,
    damaged: Mutex<Option<String>>,
    features_state: Mutex<Option<Option<super::features::FeatureState>>>,
}

impl DoctorEnv {
    /// An environment for a data folder, with the other folders where the server keeps them by default.
    pub fn new(data: impl Into<PathBuf>, version: impl Into<String>) -> DoctorEnv {
        let data = data.into();
        DoctorEnv {
            cache: data.join("cache"),
            images: data.join("cache").join("images"),
            transcode: data.join("transcode"),
            log_dir: data.join("logs"),
            data,
            config_file: None,
            program: None,
            portable: false,
            listen: None,
            ffmpeg: None,
            ffprobe: None,
            version: version.into(),
            config_error: None,
            in_server: false,
            try_port: false,
            modules: None,
            features: None,
            metadata: Arc::new(NoMetadata),
            areas: Vec::new(),
            app_control: None,
            read: Mutex::new(None),
            damaged: Mutex::new(None),
            features_state: Mutex::new(None),
        }
    }

    /// The modules folder.
    pub fn modules_dir(&self) -> PathBuf {
        self.data.join("modules")
    }

    /// The database file.
    pub fn db_path(&self) -> PathBuf {
        self.data.join(wms_db::FILE)
    }

    /// A server has the files open, whether that's this process or another one.
    pub fn server_up(&self) -> bool {
        if self.in_server {
            return true;
        }
        server_running(&self.data)
    }

    /// Looks at the database, read only. It's opened once a run. Errors say why not.
    pub fn with_read<T>(&self, f: impl FnOnce(&Connection) -> T) -> Result<T, OpenError> {
        let mut slot = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        let opened = slot.get_or_insert_with(|| open_database(&self.db_path(), true));
        match opened {
            Ok(c) => Ok(f(c)),
            Err(e) => Err(e.clone()),
        }
    }

    /// Opens the database for one fix.
    pub fn open_write(&self) -> Result<Connection, OpenError> {
        open_database(&self.db_path(), false)
    }

    /// Lets go of the reading connection: before the file moves, and at the end of a run.
    pub fn close_db(&self) {
        *self.read.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    pub(super) fn reset_run(&self) {
        *self.damaged.lock().unwrap_or_else(PoisonError::into_inner) = None;
        *self.features_state.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Why the database can't be believed, if the database check has said so.
    pub fn damaged(&self) -> Option<String> {
        self.damaged.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(super) fn set_damaged(&self, why: Option<String>) {
        *self.damaged.lock().unwrap_or_else(PoisonError::into_inner) = why;
    }

    /// Asks the running server how its features are doing, once a run.
    pub(super) fn feature_state(&self) -> Option<super::features::FeatureState> {
        let mut slot = self.features_state.lock().unwrap_or_else(PoisonError::into_inner);
        slot.get_or_insert_with(|| self.features.as_ref().map(|f| f.state())).clone()
    }
}

/// Whether a server holds the lock on this data folder.
pub fn server_running(data: &Path) -> bool {
    let Ok(file) = std::fs::File::open(data.join("server.lock")) else { return false };
    match file.try_lock_shared() {
        Ok(()) => {
            let _ = file.unlock();
            false
        }
        Err(std::fs::TryLockError::WouldBlock) => true,
        Err(std::fs::TryLockError::Error(_)) => false,
    }
}

fn open_database(path: &Path, read_only: bool) -> Opened {
    if !path.exists() {
        return Err(OpenError::NoDatabase);
    }
    let flags = if read_only {
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX
    };
    let failed = |e: wms_db::rusqlite::Error| OpenError::Failed(e.to_string());
    let c = Connection::open_with_flags(path, flags).map_err(failed)?;
    c.busy_timeout(Duration::from_secs(5)).map_err(failed)?;
    // Don't believe the file: a crafted one could otherwise run functions from its schema.
    c.pragma_update(None, "trusted_schema", false).map_err(failed)?;
    if !read_only {
        c.pragma_update(None, "foreign_keys", true).map_err(failed)?;
    }
    // Reading the first page is the first thing that fails on a file that is no database.
    c.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get::<_, i64>(0)).map_err(failed)?;
    Ok(c)
}
