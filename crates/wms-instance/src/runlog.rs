// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Why each run stopped, what started the next one, and how the last one ended.
//!
//! Each run leaves a marker in `run/` of the data folder while it runs. A clean stop writes the run into
//! `last-run.json` and `runs.json` and removes the marker; a run that was killed leaves its marker behind, and the next
//! start finds it and records the run as one that did not stop cleanly. The marker also holds the reason once one is
//! given, so a stop that hangs and is then ended by force still says what it was doing.
//!
//! The crash reports (SYS-193, the diagnostics area) read [`RunRecorder::previous`] and attach what they wrote with
//! [`RunRecorder::attach_report`].

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::lock::Guard;

const LAST_RUN_FILE: &str = "last-run.json";
const RUNS_FILE: &str = "runs.json";
const KEEP_RUNS: usize = 20;

/// Why a server stops, from a fixed list, so that a person reading the log, or the page that reads it for them, can
/// always tell which it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StopReason {
    /// Quit in the tray or menu-bar icon.
    #[serde(rename = "tray-quit")]
    TrayQuit,
    /// Stop server in that menu.
    #[serde(rename = "tray-stop")]
    TrayStop,
    /// Restart server in that menu.
    #[serde(rename = "tray-restart")]
    TrayRestart,
    /// The desktop closed the tray app, without a shutdown.
    #[serde(rename = "tray-closed")]
    TrayClosed,
    /// The tray app ended without saying why (it was ended, or crashed).
    #[serde(rename = "tray-gone")]
    TrayGone,
    /// The Windows service, systemd, launchd or rc.d was told to stop.
    #[serde(rename = "service-stop")]
    Service,
    /// The computer is shutting down or restarting.
    #[serde(rename = "os-shutdown")]
    Shutdown,
    /// The person signed out.
    #[serde(rename = "os-logoff")]
    Logoff,
    /// An installer asked it to close.
    #[serde(rename = "installer")]
    Installer,
    /// This server's own updater, restarting into the new version.
    #[serde(rename = "update")]
    Update,
    /// A reset, restore or repair that needs a restart.
    #[serde(rename = "restart-setting")]
    RestartSetting,
    /// A new time zone, which the server only takes on at start.
    #[serde(rename = "time-zone")]
    TimeZone,
    /// SIGINT or SIGTERM: Ctrl+C, kill.
    #[serde(rename = "signal")]
    Signal,
    /// Its console window was closed.
    #[serde(rename = "console-closed")]
    ConsoleClosed,
    /// An admin pressed Restart in Settings.
    #[serde(rename = "api")]
    Api,
    /// It couldn't carry on.
    #[serde(rename = "fatal-error")]
    Fatal,
}

impl StopReason {
    /// Every reason, in the order of the list above.
    pub const ALL: [StopReason; 16] = [
        StopReason::TrayQuit,
        StopReason::TrayStop,
        StopReason::TrayRestart,
        StopReason::TrayClosed,
        StopReason::TrayGone,
        StopReason::Service,
        StopReason::Shutdown,
        StopReason::Logoff,
        StopReason::Installer,
        StopReason::Update,
        StopReason::RestartSetting,
        StopReason::TimeZone,
        StopReason::Signal,
        StopReason::ConsoleClosed,
        StopReason::Api,
        StopReason::Fatal,
    ];

    /// The reason as it's written in the log and in `last-run.json`.
    pub fn as_str(self) -> &'static str {
        match self {
            StopReason::TrayQuit => "tray-quit",
            StopReason::TrayStop => "tray-stop",
            StopReason::TrayRestart => "tray-restart",
            StopReason::TrayClosed => "tray-closed",
            StopReason::TrayGone => "tray-gone",
            StopReason::Service => "service-stop",
            StopReason::Shutdown => "os-shutdown",
            StopReason::Logoff => "os-logoff",
            StopReason::Installer => "installer",
            StopReason::Update => "update",
            StopReason::RestartSetting => "restart-setting",
            StopReason::TimeZone => "time-zone",
            StopReason::Signal => "signal",
            StopReason::ConsoleClosed => "console-closed",
            StopReason::Api => "api",
            StopReason::Fatal => "fatal-error",
        }
    }

    /// The reason written as [`as_str`](Self::as_str) writes it.
    pub fn parse(text: &str) -> Option<StopReason> {
        Self::ALL.into_iter().find(|r| r.as_str() == text)
    }

    /// The reason in a few plain words.
    pub fn words(self) -> &'static str {
        match self {
            StopReason::TrayQuit => "Quit was chosen in the tray icon",
            StopReason::TrayStop => "Stop server was chosen in the tray icon",
            StopReason::TrayRestart => "Restart server was chosen in the tray icon",
            StopReason::TrayClosed => "the desktop closed the tray app",
            StopReason::TrayGone => "the tray app ended without saying why",
            StopReason::Service => "the service was stopped",
            StopReason::Shutdown => "the computer shut down or restarted",
            StopReason::Logoff => "the person signed out",
            StopReason::Installer => "an installer closed it",
            StopReason::Update => "it restarted to finish an update",
            StopReason::RestartSetting => "it restarted for a reset, restore or repair",
            StopReason::TimeZone => "it restarted to use a new time zone",
            StopReason::Signal => "it was told to stop (a signal)",
            StopReason::ConsoleClosed => "its console window was closed",
            StopReason::Api => "an admin restarted it in Settings",
            StopReason::Fatal => "of an error it couldn't carry on from",
        }
    }
}

impl std::fmt::Display for StopReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why this run is stopping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stop {
    /// The reason.
    pub reason: StopReason,
    /// More about it: the signal, the error.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// The account, for one pressed in Settings.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
    /// When it was said.
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// Only a guess, such as the tray app's pipe closing: anything more exact that follows replaces it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub weak: bool,
}

impl Stop {
    /// The reason in a few plain words.
    pub fn words(&self) -> String {
        if self.reason == StopReason::Fatal && !self.detail.is_empty() {
            return format!("of an error: {}", self.detail);
        }
        self.reason.words().to_owned()
    }

    /// The reason as a log value: `tray-quit` or `signal: SIGTERM`.
    pub fn short(&self) -> String {
        if self.detail.is_empty() {
            self.reason.to_string()
        } else {
            format!("{}: {}", self.reason, self.detail.trim())
        }
    }
}

/// What started this run, where that's known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartedBy {
    /// The tray app, after the server stopped unexpectedly.
    TrayRestart,
    /// The tray app, on the person's own asking.
    Tray,
    /// The server itself, restarting.
    SelfRestart,
    /// The Windows service manager.
    WindowsService,
    /// systemd.
    Systemd,
    /// launchd.
    Launchd,
    /// A container.
    Container,
    /// A double-click or a start from a desktop with no terminal.
    Desktop,
    /// A terminal.
    Terminal,
    /// A script or anything else with no terminal and no desktop.
    Script,
}

impl StartedBy {
    /// Works out what started this run from what the process can see. `var` reads an environment variable.
    pub fn detect(env: &Env<'_>) -> StartedBy {
        if env.var("WITTY_TRAY_RESTART").as_deref() == Some("1") {
            StartedBy::TrayRestart
        } else if env.watch_stdin {
            StartedBy::Tray
        } else if env.var("WITTY_RESTARTED").as_deref() == Some("1") {
            StartedBy::SelfRestart
        } else if env.as_service {
            StartedBy::WindowsService
        } else if env.var("INVOCATION_ID").is_some() {
            StartedBy::Systemd
        } else if env.var("WITTY_SUPERVISED").as_deref() == Some("1") && cfg!(target_os = "macos") {
            StartedBy::Launchd
        } else if env.in_container {
            StartedBy::Container
        } else if env.terminal {
            StartedBy::Terminal
        } else if env.desktop {
            StartedBy::Desktop
        } else {
            StartedBy::Script
        }
    }

    /// In words, for the first line of the log.
    pub fn words(self) -> &'static str {
        match self {
            StartedBy::TrayRestart => "the tray app, after the server stopped unexpectedly",
            StartedBy::Tray => "the tray app",
            StartedBy::SelfRestart => "the server itself, restarting",
            StartedBy::WindowsService => "the Windows service manager",
            StartedBy::Systemd => "systemd",
            StartedBy::Launchd => "launchd",
            StartedBy::Container => "a container",
            StartedBy::Desktop => "the desktop",
            StartedBy::Terminal => "a terminal",
            StartedBy::Script => "a script or another program",
        }
    }
}

/// What the process can see of how it was started.
pub struct Env<'a> {
    /// Reads an environment variable.
    pub var: &'a dyn Fn(&str) -> Option<String>,
    /// Started with `--watch-stdin`, as the tray app runs the server.
    pub watch_stdin: bool,
    /// Running as a Windows service.
    pub as_service: bool,
    /// In a container.
    pub in_container: bool,
    /// Standard input is a terminal.
    pub terminal: bool,
    /// A desktop is there to show a window.
    pub desktop: bool,
}

impl Env<'_> {
    fn var(&self, name: &str) -> Option<String> {
        (self.var)(name).filter(|v| !v.is_empty())
    }
}

/// How a run went, as kept in `last-run.json` and `runs.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastRun {
    /// The server's process number.
    pub pid: u32,
    /// The server's version.
    pub version: String,
    /// When it began.
    #[serde(with = "time::serde::rfc3339")]
    pub started: OffsetDateTime,
    /// When it ended, or was last seen.
    #[serde(with = "time::serde::rfc3339")]
    pub ended: OffsetDateTime,
    /// It stopped by itself and said so.
    pub clean: bool,
    /// Why it stopped, when anything said.
    pub stop: Option<Stop>,
    /// What started it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_by: Option<StartedBy>,
    /// The crash report made for an unclean end.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub report: String,
    /// The last line it logged, for an unclean end.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_log: String,
}

impl LastRun {
    /// The run in one line: `stopped 2026-12-16 14:33 UTC (tray-quit), ran 2h38m`.
    pub fn summary(&self) -> String {
        let ran = format!(", ran {}", uptime(self.ended - self.started));
        let when = format!(
            "{:04}-{:02}-{:02} {:02}:{:02} UTC",
            self.ended.year(),
            u8::from(self.ended.month()),
            self.ended.day(),
            self.ended.hour(),
            self.ended.minute()
        );
        match (&self.stop, self.clean) {
            (Some(stop), true) => format!("stopped {when} ({}){ran}", stop.reason),
            (Some(stop), false) => format!("was stopping at {when} ({}) but didn't finish{ran}", stop.reason),
            (None, true) => format!("stopped {when} (no reason was given){ran}"),
            (None, false) => format!("ended without stopping cleanly, last seen {when}{ran}"),
        }
    }
}

/// A duration as people say it: `2h38m`, `4d3h`, `12s`.
pub fn uptime(d: time::Duration) -> String {
    let secs = d.whole_seconds().max(0);
    let (mins, hours, days) = (secs / 60, secs / 3600, secs / 86400);
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{mins}m"),
        3600..=172_799 => format!("{hours}h{:02}m", mins % 60),
        _ => format!("{days}d{}h", hours % 24),
    }
}

/// What a run keeps in `run/` while it runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Marker {
    pid: u32,
    version: String,
    #[serde(with = "time::serde::rfc3339")]
    started: OffsetDateTime,
    #[serde(default)]
    started_by: Option<StartedBy>,
    #[serde(default)]
    stopping: Option<Stop>,
    #[serde(default)]
    log_dir: String,
}

struct State {
    marker: Option<PathBuf>,
    data: Marker,
    stop: Option<Stop>,
}

/// This run's record: how the last one ended, and why this one stops. Cheap to clone; every clone is the same run.
#[derive(Clone)]
pub struct RunRecorder {
    dir: PathBuf,
    previous: Option<LastRun>,
    state: Arc<Mutex<State>>,
}

impl std::fmt::Debug for RunRecorder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunRecorder").field("dir", &self.dir).finish_non_exhaustive()
    }
}

impl RunRecorder {
    /// Reads what the last run left, records it, and starts this run's marker. The data folder's `guard` is the proof
    /// that no other server is running: every other marker is from a run that ended without stopping.
    pub fn start(guard: &Guard, version: &str, started_by: StartedBy) -> std::io::Result<RunRecorder> {
        let dir = guard.dir().join("run");
        std::fs::create_dir_all(&dir)?;
        let me = std::process::id();
        let mut left: Vec<(Marker, OffsetDateTime)> = Vec::new();
        for entry in std::fs::read_dir(&dir)?.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !(name.starts_with("run-") && name.ends_with(".json")) {
                continue;
            }
            if let Some(marker) =
                std::fs::read(entry.path()).ok().and_then(|b| serde_json::from_slice::<Marker>(&b).ok())
            {
                // The marker was written last when the run was last seen.
                let seen =
                    entry.metadata().and_then(|m| m.modified()).map(OffsetDateTime::from).unwrap_or(marker.started);
                left.push((marker, seen));
            }
            let _ = std::fs::remove_file(entry.path());
        }
        left.sort_by_key(|(m, _)| m.started);
        let mut previous = None;
        for (marker, seen) in left {
            let run = LastRun {
                pid: marker.pid,
                version: marker.version,
                started: marker.started,
                ended: seen.max(marker.started),
                clean: false,
                stop: marker.stopping,
                started_by: marker.started_by,
                report: String::new(),
                last_log: String::new(),
            };
            record(&dir, &run);
            previous = Some(run);
        }
        let previous = previous.or_else(|| read_json::<LastRun>(&dir.join(LAST_RUN_FILE)));
        let data = Marker {
            pid: me,
            version: version.to_owned(),
            started: guard.started(),
            started_by: Some(started_by),
            stopping: None,
            log_dir: String::new(),
        };
        let marker = dir.join(format!("run-{me}.json"));
        let state = State { marker: Some(marker), data, stop: None };
        let recorder = RunRecorder { dir, previous, state: Arc::new(Mutex::new(state)) };
        recorder.write_marker()?;
        Ok(recorder)
    }

    fn write_marker(&self) -> std::io::Result<()> {
        let state = self.state.lock().map_err(|_| std::io::Error::other("the run record is in use"))?;
        let Some(path) = &state.marker else { return Ok(()) };
        let bytes = serde_json::to_vec(&state.data).map_err(std::io::Error::other)?;
        std::fs::write(path, bytes)
    }

    /// How the run before this one ended, as found at this start.
    pub fn previous(&self) -> Option<&LastRun> {
        self.previous.as_ref()
    }

    /// Notes the crash report the diagnostics made for the previous run, in `last-run.json` and `runs.json`.
    pub fn attach_report(&mut self, report: &str, last_log: &str) {
        let Some(run) = self.previous.as_mut() else { return };
        run.report = report.to_owned();
        run.last_log = last_log.to_owned();
        let run = run.clone();
        write_json(&self.dir.join(LAST_RUN_FILE), &run);
        let mut runs = runs(&self.dir);
        if let Some(first) = runs.first_mut().filter(|r| r.pid == run.pid && r.started == run.started) {
            *first = run;
            write_json(&self.dir.join(RUNS_FILE), &runs);
        }
    }

    /// Says why the server is about to stop. The first reason given is the one kept: whatever asked first is what started
    /// it. Returns false if a reason was already kept.
    pub fn note_stop(&self, reason: StopReason, detail: &str, by: &str) -> bool {
        self.note(Stop {
            reason,
            detail: detail.to_owned(),
            by: by.to_owned(),
            at: OffsetDateTime::now_utc(),
            weak: false,
        })
    }

    /// For a reason that's only a guess, such as the tray app's pipe closing: anything more exact that follows replaces
    /// it.
    pub fn note_stop_if_nothing_else(&self, reason: StopReason, detail: &str) -> bool {
        self.note(Stop {
            reason,
            detail: detail.to_owned(),
            by: String::new(),
            at: OffsetDateTime::now_utc(),
            weak: true,
        })
    }

    fn note(&self, stop: Stop) -> bool {
        {
            let Ok(mut state) = self.state.lock() else { return false };
            if state.stop.as_ref().is_some_and(|kept| !kept.weak || stop.weak) {
                return false;
            }
            state.stop = Some(stop.clone());
            state.data.stopping = Some(stop);
        }
        // A stop that hangs, and is then ended by force, still says what it was doing.
        let _ = self.write_marker();
        true
    }

    /// The reason kept, if any.
    pub fn stop_noted(&self) -> Option<Stop> {
        self.state.lock().ok()?.stop.clone()
    }

    /// Notes where this run's logs are, for a report if it ends badly.
    pub fn set_log_dir(&self, dir: &Path) {
        if let Ok(mut state) = self.state.lock() {
            state.data.log_dir = dir.display().to_string();
        }
        let _ = self.write_marker();
    }

    /// The fatal stop: said and kept for the next start.
    pub fn stop_on_error(&self, what: &str, error: &dyn std::fmt::Display) -> Stop {
        self.note_stop(StopReason::Fatal, &format!("{what}: {error}"), "");
        self.stop_noted().unwrap_or_else(|| Stop {
            reason: StopReason::Fatal,
            detail: what.to_owned(),
            by: String::new(),
            at: OffsetDateTime::now_utc(),
            weak: false,
        })
    }

    /// A clean end of this run: how it ended goes into `last-run.json`, and the marker goes.
    pub fn finish(&self) {
        let Ok(mut state) = self.state.lock() else { return };
        let Some(marker) = state.marker.take() else { return };
        let run = LastRun {
            pid: state.data.pid,
            version: state.data.version.clone(),
            started: state.data.started,
            ended: OffsetDateTime::now_utc(),
            clean: true,
            stop: state.stop.clone(),
            started_by: state.data.started_by,
            report: String::new(),
            last_log: String::new(),
        };
        drop(state);
        record(&self.dir, &run);
        let _ = std::fs::remove_file(marker);
    }

    /// Logs the first line of the run: how the last one ended, and what started this one.
    pub fn log_start(&self, version: &str) {
        let by = self.state.lock().ok().and_then(|s| s.data.started_by);
        let by = by.map(StartedBy::words).unwrap_or("unknown");
        match self.previous() {
            None => tracing::info!(
                cat = "server",
                version,
                pid = std::process::id(),
                by,
                previous = "none recorded",
                "started"
            ),
            Some(prev) if prev.clean => {
                tracing::info!(cat = "server", version, pid = std::process::id(), by, previous = %prev.summary(), "started");
            }
            Some(prev) => {
                tracing::error!(cat = "server", previous = %prev.summary(), report = %prev.report, last_log = %prev.last_log, "the last run ended without stopping cleanly");
                tracing::info!(cat = "server", version, pid = std::process::id(), by, previous = %prev.summary(), "started");
            }
        }
    }

    /// Logs why the server is stopping, with how long it ran. Call it when the stop begins.
    pub fn log_stopping(&self) {
        let Some(stop) = self.stop_noted() else {
            tracing::warn!(cat = "server", why = "no reason was given", "stopping");
            return;
        };
        let ran =
            self.state.lock().ok().map(|s| uptime(OffsetDateTime::now_utc() - s.data.started)).unwrap_or_default();
        tracing::warn!(cat = "server", reason = %stop.reason, why = %stop.words(), uptime = %ran, detail = %stop.detail, by = %stop.by, "stopping");
    }

    /// The last run, from `last-run.json`, for the log page and the support bundle.
    pub fn last_run(data_dir: &Path) -> Option<LastRun> {
        read_json(&data_dir.join("run").join(LAST_RUN_FILE))
    }

    /// The last runs, newest first.
    pub fn runs(data_dir: &Path) -> Vec<LastRun> {
        runs(&data_dir.join("run"))
    }
}

fn runs(dir: &Path) -> Vec<LastRun> {
    std::fs::read(dir.join(RUNS_FILE))
        .ok()
        .filter(|b| b.len() <= 1 << 20)
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn record(dir: &Path, run: &LastRun) {
    write_json(&dir.join(LAST_RUN_FILE), run);
    let mut all = runs(dir);
    all.insert(0, run.clone());
    all.truncate(KEEP_RUNS);
    write_json(&dir.join(RUNS_FILE), &all);
}

fn write_json<T: Serialize>(path: &Path, value: &T) {
    if let Ok(bytes) = serde_json::to_vec_pretty(value) {
        let _ = crate::write_atomic(path, &bytes);
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok().filter(|b| b.len() <= 64 << 10)?;
    serde_json::from_slice(&bytes).ok()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::lock::{AcquireOptions, Instance};

    fn guard(dir: &Path) -> Guard {
        Instance::acquire(dir, &AcquireOptions { find: Duration::from_millis(50), ..Default::default() }).unwrap()
    }

    #[test]
    fn reasons_round_trip() {
        for reason in StopReason::ALL {
            assert_eq!(StopReason::parse(reason.as_str()), Some(reason));
            assert!(!reason.words().is_empty());
            let json = serde_json::to_string(&reason).unwrap();
            assert_eq!(json, format!("\"{}\"", reason.as_str()));
        }
        assert_eq!(StopReason::ALL.len(), 16);
        assert_eq!(StopReason::parse("made-up"), None);
    }

    #[test]
    fn first_reason_wins_and_a_guess_gives_way() {
        let dir = tempfile::tempdir().unwrap();
        let rec = RunRecorder::start(&guard(dir.path()), "1.0", StartedBy::Terminal).unwrap();
        assert!(rec.note_stop_if_nothing_else(StopReason::TrayGone, "its pipe closed"));
        assert!(rec.note_stop(StopReason::TrayQuit, "", ""), "a real reason replaces a guess");
        assert!(!rec.note_stop(StopReason::Signal, "SIGTERM", ""), "the first is kept");
        assert!(!rec.note_stop_if_nothing_else(StopReason::TrayGone, ""));
        assert_eq!(rec.stop_noted().unwrap().reason, StopReason::TrayQuit);
    }

    // What a stop says, and what the next start says about it: a clean stop, then a kill that leaves no time to say anything.
    #[test]
    fn stop_and_start_say_why() {
        let dir = tempfile::tempdir().unwrap();
        {
            let g = guard(dir.path());
            let first = RunRecorder::start(&g, "1.0", StartedBy::Tray).unwrap();
            assert!(first.previous().is_none());
            first.note_stop(StopReason::TrayQuit, "", "");
            first.finish();
        }
        let g = guard(dir.path());
        let second = RunRecorder::start(&g, "1.1", StartedBy::Systemd).unwrap();
        let prev = second.previous().unwrap();
        assert!(prev.clean);
        assert_eq!(prev.version, "1.0");
        assert!(prev.summary().contains("(tray-quit), ran "), "{}", prev.summary());
        assert_eq!(prev.started_by, Some(StartedBy::Tray));
        // No finish: the run is killed.
        drop(second);
        drop(g);
        let g = guard(dir.path());
        let third = RunRecorder::start(&g, "1.2", StartedBy::Desktop).unwrap();
        let prev = third.previous().unwrap();
        assert!(!prev.clean);
        assert_eq!(prev.version, "1.1");
        assert!(prev.summary().starts_with("ended without stopping cleanly"), "{}", prev.summary());
        assert_eq!(RunRecorder::last_run(dir.path()).unwrap().version, "1.1");
        let runs = RunRecorder::runs(dir.path());
        assert_eq!(runs.iter().map(|r| r.version.as_str()).collect::<Vec<_>>(), ["1.1", "1.0"]);
    }

    #[test]
    fn a_stop_that_never_finished_keeps_its_reason() {
        let dir = tempfile::tempdir().unwrap();
        let g = guard(dir.path());
        let rec = RunRecorder::start(&g, "1.0", StartedBy::Terminal).unwrap();
        rec.note_stop(StopReason::Update, "", "");
        drop(rec);
        drop(g);
        let g = guard(dir.path());
        let mut next = RunRecorder::start(&g, "2.0", StartedBy::SelfRestart).unwrap();
        let prev = next.previous().unwrap();
        assert!(!prev.clean);
        assert_eq!(prev.stop.as_ref().unwrap().reason, StopReason::Update);
        assert!(prev.summary().contains("was stopping"), "{}", prev.summary());
        next.attach_report("crash-1", "the last line");
        assert_eq!(RunRecorder::last_run(dir.path()).unwrap().report, "crash-1");
        assert_eq!(RunRecorder::runs(dir.path())[0].last_log, "the last line");
    }

    #[test]
    fn runs_are_kept_in_a_bounded_list() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..25 {
            let g = guard(dir.path());
            let rec = RunRecorder::start(&g, &format!("v{i}"), StartedBy::Script).unwrap();
            rec.finish();
        }
        let runs = RunRecorder::runs(dir.path());
        assert_eq!(runs.len(), KEEP_RUNS);
        assert_eq!(runs[0].version, "v24");
    }

    #[test]
    fn what_started_this_run() {
        let vars = |pairs: &'static [(&str, &str)]| {
            move |name: &str| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
        };
        let env = |var: &dyn Fn(&str) -> Option<String>, f: &dyn Fn(&mut [bool; 5])| -> StartedBy {
            let mut flags = [false; 5];
            f(&mut flags);
            StartedBy::detect(&Env {
                var,
                watch_stdin: flags[0],
                as_service: flags[1],
                in_container: flags[2],
                terminal: flags[3],
                desktop: flags[4],
            })
        };
        let none = vars(&[]);
        assert_eq!(env(&vars(&[("WITTY_TRAY_RESTART", "1")]), &|_| ()), StartedBy::TrayRestart);
        assert_eq!(env(&none, &|f| f[0] = true), StartedBy::Tray);
        assert_eq!(env(&vars(&[("WITTY_RESTARTED", "1")]), &|_| ()), StartedBy::SelfRestart);
        assert_eq!(env(&none, &|f| f[1] = true), StartedBy::WindowsService);
        assert_eq!(env(&vars(&[("INVOCATION_ID", "x")]), &|_| ()), StartedBy::Systemd);
        assert_eq!(env(&none, &|f| f[2] = true), StartedBy::Container);
        assert_eq!(env(&none, &|f| f[3] = true), StartedBy::Terminal);
        assert_eq!(env(&none, &|f| f[4] = true), StartedBy::Desktop);
        assert_eq!(env(&none, &|_| ()), StartedBy::Script);
    }

    #[test]
    fn uptime_words() {
        let secs = time::Duration::seconds;
        assert_eq!(uptime(secs(12)), "12s");
        assert_eq!(uptime(secs(300)), "5m");
        assert_eq!(uptime(secs(2 * 3600 + 38 * 60)), "2h38m");
        assert_eq!(uptime(secs(4 * 86400 + 3 * 3600)), "4d3h");
    }
}
