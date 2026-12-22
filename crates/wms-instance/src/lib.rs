// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! One server per data folder, and how a server starts and stops.
//!
//! * [`identity`]: the server's random ID and Ed25519 key, and the answer to a challenge.
//! * [`lock`]: the lock the running server holds on its data folder, and `instance.json`, which says where it is.
//! * [`probe`]: finding a running server by its health answer, `wittymediaserver health`, and the local question.
//! * [`runlog`]: why each run stopped, what started the next one, and how the last one ended.
//! * [`signals`]: signals and console events that stop the server, and what the tray app says on standard input.
//! * [`restart`]: restart requests, and starting again.
//! * [`watchdog`]: the crash and hang watch.
//! * [`datahome`]: where a data folder may be, which can be moved, and its README. Its default places are the configuration's.
//! * [`movedata`]: moving the data folder at start.
//! * [`start`]: the work done before the server listens.

#![cfg_attr(test, allow(clippy::unwrap_used))]

pub mod commands;
pub mod datahome;
pub mod identity;
pub mod lock;
pub mod movedata;
pub mod probe;
pub mod restart;
pub mod runlog;
pub mod signals;
pub mod start;
pub mod watchdog;

pub use lock::{AcquireError, AcquireOptions, Guard, Info, Instance, PublishInfo};
pub use probe::Running;
pub use runlog::{LastRun, RunRecorder, StartedBy, Stop, StopReason};

/// The exit code of a start that found its data folder in use. Service managers are told not to restart on it.
pub const EXIT_RUNNING: i32 = 3;

/// The exit code with which the server asks the program that started it (the tray app, systemd, a container) to start
/// it again.
pub const EXIT_RESTART: i32 = 75;

/// Where the server answers its health check, which names this run's instance.
pub const HEALTH_PATH: &str = "/api/v2/health";

/// A random hex string of `bytes` random bytes, from the system's own source.
pub(crate) fn random_hex(bytes: usize) -> std::io::Result<String> {
    let mut raw = vec![0u8; bytes];
    getrandom::fill(&mut raw).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(hex(&raw))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Writes a file whole or not at all: to a neighbour first, then renamed over.
pub(crate) fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)?;
    let mut result = Ok(());
    for attempt in 0..10 {
        result = std::fs::rename(&tmp, path);
        if result.is_ok() {
            return Ok(());
        }
        // Another program reading the file at this moment, on Windows.
        if attempt < 9 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    let _ = std::fs::remove_file(&tmp);
    result
}
