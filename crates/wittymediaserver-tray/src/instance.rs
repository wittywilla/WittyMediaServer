// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Finding the server that holds a data folder, the way the server publishes itself: `instance.lock`, held by the
//! running server for as long as it runs, and `instance.json`, which says where it answers.
//!
//! This is a small local reader, written against the format the 0.9 server used, because the instance area
//! (`wms-instance`) is being built at the same time. When it lands, swap this module for it: only [`read`], [`held`]
//! and [`Info`] are used.

use std::{
    fs::{File, OpenOptions, TryLockError},
    io::Read,
    path::Path,
};

use serde::Deserialize;

/// The lock the running server holds.
pub const LOCK_FILE: &str = "instance.lock";
/// Where the running server says where it is. Holds no secrets.
pub const INFO_FILE: &str = "instance.json";

/// What `instance.json` holds. Only what the tray reads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Info {
    /// The server's process number.
    #[serde(default)]
    pub pid: u32,
    /// Its version.
    #[serde(default)]
    pub version: String,
    /// The addresses it answers on.
    #[serde(default)]
    pub urls: Vec<String>,
    /// This run's id, which `/api/health` also gives.
    #[serde(default)]
    pub instance: String,
    /// It was started by a service manager.
    #[serde(default)]
    pub service: bool,
}

/// Reads `instance.json`, or none when it's missing, unreadable or too big to be one.
pub fn read(dir: &Path) -> Option<Info> {
    let mut text = Vec::new();
    File::open(dir.join(INFO_FILE)).ok()?.take(64 * 1024 + 1).read_to_end(&mut text).ok()?;
    if text.len() > 64 * 1024 {
        return None;
    }
    serde_json::from_slice(&text).ok()
}

/// Whether another process holds the data folder: the server running, however it was started.
pub fn held(dir: &Path) -> bool {
    let Ok(file) = OpenOptions::new().read(true).write(true).open(dir.join(LOCK_FILE)) else {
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

/// The first address in `instance.json` that the server running now answers on, to find a server that moved.
pub fn first_url(dir: &Path) -> Option<String> {
    read(dir)?.urls.into_iter().find(|u| u.starts_with("http://") && crate::probe::health(u).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_json_is_read_with_what_the_tray_needs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(INFO_FILE),
            r#"{"pid":42,"started":"2026-01-01T00:00:00Z","version":"0.10.0","urls":["http://localhost:9797"],"instance":"ab12","service":true}"#,
        )
        .unwrap();
        let info = read(dir.path()).unwrap();
        assert_eq!((info.pid, info.instance.as_str(), info.service), (42, "ab12", true));
        assert_eq!(info.urls, ["http://localhost:9797"]);
    }

    #[test]
    fn a_missing_broken_or_huge_file_is_no_information() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()), None);
        std::fs::write(dir.path().join(INFO_FILE), "{").unwrap();
        assert_eq!(read(dir.path()), None);
        std::fs::write(dir.path().join(INFO_FILE), vec![b' '; 70_000]).unwrap();
        assert_eq!(read(dir.path()), None);
    }

    #[test]
    fn a_folder_is_held_while_another_process_has_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!held(dir.path()), "no lock file yet");
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.path().join(LOCK_FILE))
            .unwrap();
        assert!(!held(dir.path()), "a lock file nobody holds");
        file.lock().unwrap();
        assert!(held(dir.path()));
        file.unlock().unwrap();
        assert!(!held(dir.path()));
    }
}
