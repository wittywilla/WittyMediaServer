// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! One server per data folder.
//!
//! The first start takes a lock that the system lets go of when the process ends, however it ends, so a crash never
//! leaves anything behind to block the next start. A second start finds the first one through `instance.json` and its
//! health check, and says so.

use std::{
    fs::{File, TryLockError},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::probe::{self, Running};

/// Held by the running server for as long as it runs. It's never removed: removing a lock file is how two processes end
/// up each holding one.
pub const LOCK_FILE: &str = "instance.lock";
/// The running server's process number. Beside the lock file, not in it: Windows won't let another process read a file
/// that's locked, and a tool has to be able to ask who holds it.
pub const PID_FILE: &str = "instance.pid";
/// Says where the running server is. No secrets: it's only how a second start finds the first.
pub const INFO_FILE: &str = "instance.json";

/// What `instance.json` holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    /// The server's process number.
    pub pid: u32,
    /// When this run began.
    #[serde(with = "time::serde::rfc3339", default = "epoch")]
    pub started: OffsetDateTime,
    /// The server's version.
    pub version: String,
    /// The addresses it answers on, such as `http://127.0.0.1:9797`.
    pub urls: Vec<String>,
    /// This run's own random ID, which the health answer repeats.
    pub instance: String,
    /// Started by a service manager, which the tray app attaches to rather than asking.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub service: bool,
}

fn epoch() -> OffsetDateTime {
    OffsetDateTime::UNIX_EPOCH
}

/// What a server tells others about itself once it listens.
#[derive(Debug, Clone, Default)]
pub struct PublishInfo {
    /// The server's version.
    pub version: String,
    /// The addresses it answers on.
    pub urls: Vec<String>,
    /// Started by a service manager.
    pub service: bool,
}

/// Why a data folder couldn't be taken.
#[derive(Debug, thiserror::Error)]
pub enum AcquireError {
    /// Another process is using the folder, and has not said where it is.
    #[error("Another server is using the data folder {}.", .0.display())]
    Busy(PathBuf),
    /// Another server is running on the folder. Say where, and stop.
    #[error("{}", crate::probe::line(.running, .dir))]
    AlreadyRunning {
        /// What is known of it.
        running: Box<Running>,
        /// The folder.
        dir: PathBuf,
    },
    /// The folder can't be made or opened.
    #[error("The data folder {} can't be used: {source}", .dir.display())]
    Folder {
        /// The folder.
        dir: PathBuf,
        /// What the system said.
        source: std::io::Error,
    },
}

impl AcquireError {
    /// Where the other server answers, when it does.
    pub fn address(&self) -> Option<&str> {
        match self {
            AcquireError::AlreadyRunning { running, .. } if running.answering => Some(&running.url),
            _ => None,
        }
    }
}

/// How to take a data folder.
#[derive(Debug, Clone)]
pub struct AcquireOptions {
    /// How long a busy folder is waited for before giving up: a start after a restart, where the process before this one
    /// may still be closing. Zero for a plain start.
    pub wait: Duration,
    /// How long, when the folder is busy, to look for where the other server answers.
    pub find: Duration,
}

impl Default for AcquireOptions {
    fn default() -> Self {
        AcquireOptions { wait: Duration::ZERO, find: Duration::from_secs(10) }
    }
}

impl AcquireOptions {
    /// For a start that follows a restart.
    pub fn after_restart() -> Self {
        AcquireOptions { wait: Duration::from_secs(30), ..Default::default() }
    }
}

/// The lock on a data folder and what goes with it. Dropping it lets go.
#[derive(Debug)]
pub struct Guard {
    dir: PathBuf,
    id: String,
    started: OffsetDateTime,
    /// None when the folder's file system can't lock.
    file: Option<File>,
    warning: Option<String>,
}

/// The functions that ask about a data folder, for the server and for tools.
#[derive(Debug, Clone, Copy)]
pub struct Instance;

impl Instance {
    /// Takes the data folder for this process. A busy folder is waited for as long as `options.wait` says; if it stays
    /// busy, [`AcquireError::AlreadyRunning`] says where the other server is.
    ///
    /// A folder whose file system can't lock (some network shares, container file sharing) is taken unguarded, as
    /// nothing must stop a start for want of a lock: [`Guard::warning`] says so.
    pub fn acquire(dir: &Path, options: &AcquireOptions) -> Result<Guard, AcquireError> {
        let deadline = Instant::now() + options.wait;
        loop {
            match try_acquire(dir) {
                Ok(guard) => return Ok(guard),
                Err(Attempt::Folder(source)) => return Err(AcquireError::Folder { dir: dir.to_owned(), source }),
                Err(Attempt::Busy) => {}
            }
            if Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let running = probe::find(dir, options.find);
        Err(AcquireError::AlreadyRunning { running: Box::new(running), dir: dir.to_owned() })
    }

    /// Whether another process holds `dir`, for tools that mustn't change its files under a running server.
    pub fn held(dir: &Path) -> bool {
        let Ok(file) = File::options().read(true).write(true).open(dir.join(LOCK_FILE)) else {
            return false;
        };
        match file.try_lock() {
            Ok(()) => {
                let _ = file.unlock();
                false
            }
            Err(TryLockError::WouldBlock) => true,
            Err(TryLockError::Error(_)) => false,
        }
    }

    /// The process number of the server holding `dir`, or `None` when none does or it can't be told.
    pub fn holder(dir: &Path) -> Option<u32> {
        if !Self::held(dir) {
            return None;
        }
        let text = std::fs::read_to_string(dir.join(PID_FILE)).ok()?;
        text.trim().parse().ok().filter(|_| text.len() <= 20)
    }

    /// Whether another process is running as a server on `dir`, and its process number when that's known. This process
    /// holding it doesn't count, for the repairs a server runs on itself. `known` is false for a folder no server of this
    /// version has used.
    pub fn held_by(dir: &Path) -> HeldBy {
        if !dir.join(LOCK_FILE).exists() {
            return HeldBy { pid: None, running: false, known: false };
        }
        let pid = Self::holder(dir);
        if pid == Some(std::process::id()) || !Self::held(dir) {
            return HeldBy { pid: None, running: false, known: true };
        }
        HeldBy { pid, running: true, known: true }
    }

    /// Reads `instance.json`.
    pub fn read_info(dir: &Path) -> std::io::Result<Info> {
        let bytes = std::fs::read(dir.join(INFO_FILE))?;
        if bytes.len() > 64 << 10 {
            return Err(std::io::Error::other("instance.json is too large"));
        }
        serde_json::from_slice(&bytes).map_err(std::io::Error::other)
    }
}

/// The answer of [`Instance::held_by`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeldBy {
    /// The holder's process number, when known.
    pub pid: Option<u32>,
    /// Another process holds the folder.
    pub running: bool,
    /// Some server of this version has used the folder; if not, a tool has to fall back on what it did before.
    pub known: bool,
}

enum Attempt {
    Busy,
    Folder(std::io::Error),
}

fn try_acquire(dir: &Path) -> Result<Guard, Attempt> {
    std::fs::create_dir_all(dir).map_err(Attempt::Folder)?;
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(LOCK_FILE))
        .map_err(Attempt::Folder)?;
    let (file, warning) = match file.try_lock() {
        Ok(()) => (Some(file), None),
        Err(TryLockError::WouldBlock) => return Err(Attempt::Busy),
        Err(TryLockError::Error(e)) => {
            (None, Some(format!("This data folder can't be locked, so a second server on it can't be stopped: {e}")))
        }
    };
    if warning.is_some() {
        // Unguarded: if a server answers from here, it has the folder.
        if let Some(info) = Instance::read_info(dir).ok().filter(|i| i.pid != std::process::id())
            && info.urls.iter().any(|u| probe::health_id(u).is_some_and(|id| !id.is_empty() && id == info.instance))
        {
            return Err(Attempt::Busy);
        }
    }
    // The holder's process number is always this run's: instance.json can be one left by a run that was killed, until
    // this one writes its own.
    let _ = std::fs::write(dir.join(PID_FILE), std::process::id().to_string());
    let id = crate::random_hex(12).map_err(Attempt::Folder)?;
    Ok(Guard { dir: dir.to_owned(), id, started: OffsetDateTime::now_utc(), file, warning })
}

impl Guard {
    /// This run's own random ID, which the health answer gives out so that a second start knows it's talking to this
    /// server and not some other program on the port.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The data folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// When this run took the folder.
    pub fn started(&self) -> OffsetDateTime {
        self.started
    }

    /// Words to log once the log is up, when the folder couldn't be locked.
    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    /// Writes `instance.json` once the server is listening. Its instance ID is this lock's.
    pub fn publish(&self, what: &PublishInfo) -> std::io::Result<()> {
        let info = Info {
            pid: std::process::id(),
            started: self.started,
            version: what.version.clone(),
            urls: what.urls.clone(),
            instance: self.id.clone(),
            service: what.service,
        };
        let bytes = serde_json::to_vec_pretty(&info).map_err(std::io::Error::other)?;
        crate::write_atomic(&self.dir.join(INFO_FILE), &bytes)
    }

    /// Lets go of the folder, at the very end of a run. Dropping the guard does the same.
    pub fn release(self) {}
}

impl Drop for Guard {
    fn drop(&mut self) {
        // Only this run's own instance.json: a later run's is not ours to remove.
        if Instance::read_info(&self.dir).is_ok_and(|info| info.instance == self.id) {
            let _ = std::fs::remove_file(self.dir.join(INFO_FILE));
        }
        if let Some(file) = self.file.take() {
            let _ = file.unlock();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quick() -> AcquireOptions {
        AcquireOptions { wait: Duration::ZERO, find: Duration::from_millis(100) }
    }

    #[test]
    fn lock_busy_and_released() {
        let dir = tempfile::tempdir().unwrap();
        let a = Instance::acquire(dir.path(), &quick()).unwrap();
        assert!(matches!(Instance::acquire(dir.path(), &quick()), Err(AcquireError::AlreadyRunning { .. })));
        assert!(Instance::held(dir.path()));
        assert_eq!(Instance::holder(dir.path()), Some(std::process::id()));
        a.publish(&PublishInfo { version: "1".into(), urls: vec!["http://localhost:1".into()], service: false })
            .unwrap();
        let info = Instance::read_info(dir.path()).unwrap();
        assert_eq!(info.instance, a.id());
        assert!(!info.instance.is_empty());
        assert_eq!(info.pid, std::process::id());
        a.release();
        assert!(!Instance::held(dir.path()));
        assert!(!dir.path().join(INFO_FILE).exists(), "instance.json left after release");
        assert!(dir.path().join(LOCK_FILE).exists(), "the lock file is never removed");
        Instance::acquire(dir.path(), &quick()).unwrap();
    }

    #[test]
    fn release_keeps_others_info() {
        let dir = tempfile::tempdir().unwrap();
        let a = Instance::acquire(dir.path(), &quick()).unwrap();
        a.publish(&PublishInfo::default()).unwrap();
        std::fs::write(dir.path().join(INFO_FILE), r#"{"instance":"someone-else","pid":1,"version":"","urls":[]}"#)
            .unwrap();
        a.release();
        assert!(dir.path().join(INFO_FILE).exists(), "removed an instance.json that wasn't this run's");
    }

    #[test]
    fn acquire_wait() {
        let dir = tempfile::tempdir().unwrap();
        let a = Instance::acquire(dir.path(), &quick()).unwrap();
        let path = dir.path().to_owned();
        let later = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            a.release();
        });
        let options = AcquireOptions { wait: Duration::from_secs(5), find: Duration::from_millis(100) };
        let b = Instance::acquire(&path, &options).expect("after the first let go");
        later.join().unwrap();
        // Still busy: gives up after the wait.
        let started = Instant::now();
        let options = AcquireOptions { wait: Duration::from_millis(300), find: Duration::from_millis(50) };
        assert!(Instance::acquire(&path, &options).is_err());
        assert!(started.elapsed() < Duration::from_secs(3));
        drop(b);
    }

    #[test]
    fn held_by_ignores_this_process() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Instance::held_by(dir.path()), HeldBy { pid: None, running: false, known: false });
        let _a = Instance::acquire(dir.path(), &quick()).unwrap();
        // This process holding it doesn't count.
        let held = Instance::held_by(dir.path());
        assert!(held.known && held.pid.is_none());
    }

    #[test]
    fn a_stale_instance_json_is_not_a_holder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(INFO_FILE), r#"{"instance":"old","pid":4242,"version":"","urls":[]}"#).unwrap();
        assert_eq!(Instance::holder(dir.path()), None);
        let a = Instance::acquire(dir.path(), &quick()).unwrap();
        assert_eq!(Instance::holder(dir.path()), Some(std::process::id()));
        drop(a);
    }
}
