// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Logging: readable text for whoever started the server, and a JSON line for each entry in a file.
//!
//! A new file is started each day and the newest [`KEPT`] are kept. Passwords and tokens are held in types that
//! print as `[hidden]`, so they can't reach a log by accident.

use std::{io::IsTerminal, path::Path};

use tracing_appender::{
    non_blocking::WorkerGuard,
    rolling::{RollingFileAppender, Rotation},
};
use tracing_subscriber::{EnvFilter, Layer, fmt, layer::SubscriberExt, util::SubscriberInitExt};

/// How many days of log files are kept.
pub const KEPT: usize = 14;

/// Why logging couldn't start.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The level or filter is wrong.
    #[error("`{0}` isn't a log level. Use error, warn, info or debug.")]
    Filter(String),
    /// The folder can't be used.
    #[error("Logs can't be written in {folder}: {message}")]
    Folder {
        /// The folder.
        folder: String,
        /// What went wrong.
        message: String,
    },
    /// Logging was started twice.
    #[error("Logging is already running.")]
    Twice,
}

/// Keeps the log file open. Dropping it writes whatever is still waiting.
#[derive(Debug)]
#[must_use = "the log file is closed when this is dropped"]
pub struct Log {
    _file: WorkerGuard,
}

/// Starts logging for the whole program.
pub fn start(folder: &Path, filter: &str) -> Result<Log, Error> {
    let filter = || EnvFilter::try_new(filter).map_err(|_| Error::Filter(filter.into()));
    let failed =
        |e: &dyn std::fmt::Display| Error::Folder { folder: folder.display().to_string(), message: e.to_string() };
    std::fs::create_dir_all(folder).map_err(|e| failed(&e))?;
    let file = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("server")
        .filename_suffix("log")
        .max_log_files(KEPT)
        .build(folder)
        .map_err(|e| failed(&e))?;
    // Writing happens on its own thread: a slow disk must not hold up a stream.
    let (file, guard) = tracing_appender::non_blocking(file);
    let to_file = fmt::layer().json().flatten_event(true).with_writer(file).with_filter(filter()?);
    let to_screen = fmt::layer()
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .with_target(false)
        .with_filter(filter()?);
    tracing_subscriber::registry().with(to_file).with(to_screen).try_init().map_err(|_| Error::Twice)?;
    Ok(Log { _file: guard })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_reach_the_file_as_json() {
        let dir = std::env::temp_dir().join(format!("wms-log-{}", std::process::id()));
        let log = start(&dir, "info").expect("start");
        tracing::info!(answer = 42, "hello");
        tracing::debug!("not this");
        drop(log);
        let file = std::fs::read_dir(&dir).expect("folder").next().expect("a file").expect("a file").path();
        let text = std::fs::read_to_string(file).expect("read");
        std::fs::remove_dir_all(&dir).expect("clean up");
        assert_eq!(text.lines().count(), 1);
        let line: serde_json::Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!((&line["message"], &line["answer"]), (&"hello".into(), &42.into()));
    }
}
