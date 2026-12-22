// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Logging: readable text for whoever started the server, and a line of JSON for each entry in a file.
//!
//! Every entry belongs to an area (a [`Category`]) with its own level, can be an audit record that no level silences,
//! and passes through [`redact::redact`] so secrets never reach a file. The last minutes of everything are kept in
//! memory by the flight recorder for crash reports. Support bundles, sanitizing and the viewer's search live here too.

pub mod bundle;
pub mod calls;
pub mod client_errors;
pub mod crash;
pub mod crashes;
pub mod explain;
mod hub;
pub mod level;
pub mod limits;
pub mod proc;
pub mod query;
pub mod record;
pub mod redact;
pub mod request;
pub mod sanitize;
pub mod settings;
pub mod trace;
pub mod writer;

use std::path::Path;

use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

pub use hub::{HubLayer, Logger, ModuleActivity, ModuleLog, logger};
pub use level::{CATEGORIES, Category, Level};
pub use limits::Limits;
pub use record::Record;
pub use settings::Settings;

/// How many days of log files are kept, unless the owner chose.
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

/// Keeps the log going. Dropping it writes whatever is still waiting.
#[must_use = "the log file is closed when this is dropped"]
pub struct Log {
    logger: Logger,
}

impl std::fmt::Debug for Log {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Log")
    }
}

impl Log {
    /// The handle for changing logging while the server runs.
    pub fn logger(&self) -> Logger {
        self.logger.clone()
    }
}

impl Drop for Log {
    fn drop(&mut self) {
        self.logger.stop();
    }
}

/// What a filter says: the general level and the levels of single areas.
pub type Filter = (Level, Vec<(&'static str, Level)>);

/// Reads the level or filter given with `--log`: a level (`debug`, `info`, ...) for the general area, and
/// `area=level` for others, separated by commas. `debug` as a plain level also makes every area detailed.
pub fn parse_filter(filter: &str) -> Result<Filter, Error> {
    let mut general = Level::Info;
    let mut per = Vec::new();
    for part in filter.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        match part.split_once('=') {
            Some((area, level)) => {
                let l = Level::parse(level).ok_or_else(|| Error::Filter(level.into()))?;
                if let Some(c) = CATEGORIES.iter().find(|c| c.id == area.trim()) {
                    per.push((c.id, l));
                }
            }
            None => general = Level::parse(part).ok_or_else(|| Error::Filter(part.into()))?,
        }
    }
    Ok((general, per))
}

/// Makes the logger without installing it, for tests and for programs that install it themselves.
pub fn build(folder: &Path, filter: &str, console: bool) -> Result<(Log, HubLayer), Error> {
    let (general, per) = parse_filter(filter)?;
    writer::check_dir(folder).map_err(|message| Error::Folder { folder: folder.display().to_string(), message })?;
    let (logger, layer) = Logger::new(Some(folder), console);
    logger.set_level(level::DEFAULT_CATEGORY, general);
    // A level the flag names outranks the saved settings. `info` is also what no flag gives, so it fixes nothing.
    if general != Level::Info {
        logger.pin(level::DEFAULT_CATEGORY, general);
    }
    for (c, l) in per {
        logger.pin(c, l);
    }
    if general == Level::Debug {
        logger.set_floor(Level::Debug);
    }
    Ok((Log { logger }, layer))
}

/// Starts logging for the whole program.
pub fn start(folder: &Path, filter: &str) -> Result<Log, Error> {
    let (log, layer) = build(folder, filter, true)?;
    tracing_subscriber::registry().with(layer).try_init().map_err(|_| Error::Twice)?;
    hub::set_active(&log.logger);
    Ok(log)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(dir: &Path) -> Vec<Record> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).expect("folder").flatten() {
            if let Ok(text) = std::fs::read_to_string(e.path()) {
                out.extend(text.lines().filter_map(Record::parse));
            }
        }
        out
    }

    #[test]
    fn the_flag_outranks_the_saved_level_and_debug_shows_everything() {
        let dir = tempfile::tempdir().expect("dir");
        let level = |log: &Log| log.logger().levels()[level::DEFAULT_CATEGORY].clone();
        // No flag: what was saved counts.
        let (log, _layer) = build(dir.path(), "info", false).expect("start");
        log.logger().set_level(level::DEFAULT_CATEGORY, Level::Warn);
        assert_eq!(level(&log), "warn");
        // A flag: saving another level changes nothing until the server starts without it.
        let (log, _layer) = build(dir.path(), "error", false).expect("start");
        log.logger().set_level(level::DEFAULT_CATEGORY, Level::Info);
        assert_eq!(level(&log), "error");
        // `debug`: every area is written, whatever was saved for it.
        let folder = tempfile::tempdir().expect("dir");
        let (log, layer) = build(folder.path(), "debug", false).expect("start");
        log.logger().set_level("auth", Level::Off);
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
            tracing::debug!(target: "auth", "a detail of an area that was turned off");
        });
        log.logger().flush();
        assert_eq!(lines(folder.path()).len(), 1);
    }

    #[test]
    fn entries_reach_the_file_as_json_and_levels_apply() {
        let dir = tempfile::tempdir().expect("dir");
        let (log, layer) = build(dir.path(), "info", false).expect("start");
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
            tracing::info!(answer = 42, "hello");
            tracing::debug!("not this");
            tracing::info!(target: "auth", "quiet at warn");
            tracing::warn!(target: "auth", user = "ann", password = "hunter2", "bad sign-in");
        });
        log.logger().flush();
        let got = lines(dir.path());
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!((got[0].msg.as_str(), got[0].attr("answer")), ("hello", Some("42")));
        assert_eq!(got[1].cat, "auth");
        assert_eq!(got[1].attr("password"), Some("[hidden]"));
    }

    #[test]
    fn audit_records_are_never_silenced() {
        let dir = tempfile::tempdir().expect("dir");
        let (log, layer) = build(dir.path(), "off", false).expect("start");
        let logger = log.logger();
        logger.set_level("auth", Level::Off);
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
            tracing::error!(target: "auth", "silenced");
            tracing::error!(target: "auth", audit = true, by = "ann", "override set");
            tracing::error!(crash = true, "a part crashed");
        });
        logger.flush();
        let got = lines(dir.path());
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got[0].audit && got[0].attr("by") == Some("ann"));
        assert_eq!(got[1].level, Level::Crash);
    }

    #[test]
    fn a_bad_level_is_refused() {
        let dir = tempfile::tempdir().expect("dir");
        assert!(matches!(build(dir.path(), "loud", false), Err(Error::Filter(_))));
        let (g, per) = parse_filter("debug,auth=warn").expect("filter");
        assert_eq!((g, per), (Level::Debug, vec![("auth", Level::Warn)]));
    }

    #[test]
    fn the_flight_recorder_keeps_what_levels_threw_away() {
        let dir = tempfile::tempdir().expect("dir");
        let (log, layer) = build(dir.path(), "warn", false).expect("start");
        let logger = log.logger();
        logger.set_flight(true);
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
            tracing::debug!("detail");
            tracing::error!("boom");
        });
        logger.flush();
        assert_eq!(lines(dir.path()).len(), 1);
        let mut out = Vec::new();
        assert_eq!(logger.write_flight(&mut out).expect("write"), 2);
        logger.set_flight(false);
        assert!(logger.flight_records().is_empty());
    }

    #[test]
    fn recording_everything_ends_by_itself() {
        let dir = tempfile::tempdir().expect("dir");
        let (log, layer) = build(dir.path(), "warn", false).expect("start");
        let logger = log.logger();
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
            assert!(logger.record_everything(std::time::Duration::from_millis(150)).is_some());
            tracing::debug!("while recording");
            std::thread::sleep(std::time::Duration::from_millis(600));
            tracing::debug!("after");
        });
        assert!(logger.recording_until().is_none());
        logger.flush();
        let msgs: Vec<_> = lines(dir.path()).into_iter().map(|r| r.msg).collect();
        assert!(msgs.contains(&"while recording".to_string()) && !msgs.contains(&"after".to_string()), "{msgs:?}");
    }

    #[test]
    fn what_each_module_logged_lately_is_counted() {
        let dir = tempfile::tempdir().expect("dir");
        let (log, layer) = build(dir.path(), "info", false).expect("start");
        let logger = log.logger();
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
            tracing::info!(module = "Tuner", "up");
            tracing::warn!(module = "tuner", "weak signal");
            tracing::error!(module = "karaoke", "failed");
        });
        let a = logger.module_activity();
        assert_eq!(a["tuner"], ModuleActivity { lines: 2, warnings: 1, errors: 0 });
        assert_eq!(a["karaoke"].errors, 1);
        let mine = query::Query { module: Some("tuner".into()), ..query::Query::default() }.run(&logger.recent());
        assert_eq!(mine.len(), 2);
    }
}
