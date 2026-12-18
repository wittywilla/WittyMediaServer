// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What stops the server: signals and console events, and what the tray app says on standard input.
//!
//! Ctrl+C, `kill` and SIGTERM stop it cleanly, and so do SIGHUP (the terminal went away) and, on Windows, Ctrl+Break,
//! the console window closing, a sign-out and a shutdown. Each is noted as the reason, so the next start can say why.

use std::io::BufRead;

use crate::runlog::{RunRecorder, StopReason};

/// What a stop looks like from outside, to guess who sent it. Go didn't say which process sent a signal either, and
/// neither does the system: this reads the surroundings.
#[derive(Debug, Clone, Default)]
pub struct Surroundings {
    /// systemd started this process.
    pub systemd: bool,
    /// systemd says the whole system is on its way down.
    pub system_stopping: bool,
    /// In a container.
    pub container: bool,
    /// The process that started this one has gone, and init has it: a service manager started it.
    pub orphaned: bool,
    /// On macOS.
    pub macos: bool,
}

impl Surroundings {
    /// Reads the surroundings. `var` reads an environment variable.
    pub fn detect(var: &dyn Fn(&str) -> Option<String>) -> Surroundings {
        let systemd = var("INVOCATION_ID").is_some_and(|v| !v.is_empty());
        Surroundings {
            systemd,
            // Asked only when it matters, at the stop.
            system_stopping: false,
            container: std::path::Path::new("/.dockerenv").exists() || var("WITTY_DOCKER").as_deref() == Some("1"),
            orphaned: parent_is_init(),
            macos: cfg!(target_os = "macos"),
        }
    }

    /// Whether systemd says the whole system is on its way down. Asks `systemctl`, so it blocks for a moment.
    pub fn systemd_stopping() -> bool {
        std::process::Command::new("systemctl")
            .arg("is-system-running")
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "stopping")
            .unwrap_or(false)
    }
}

#[cfg(unix)]
fn parent_is_init() -> bool {
    std::os::unix::process::parent_id() == 1
}

#[cfg(not(unix))]
fn parent_is_init() -> bool {
    false
}

/// A signal or event that stops the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// SIGINT, or Ctrl+C.
    Interrupt,
    /// SIGTERM.
    Terminate,
    /// SIGHUP: the terminal went away.
    HangUp,
    /// Ctrl+Break (Windows).
    Break,
    /// The console window was closed (Windows).
    ConsoleClosed,
    /// Someone signed out (Windows).
    Logoff,
    /// The computer is shutting down (Windows).
    Shutdown,
}

/// What an event most likely means.
pub fn classify(event: Event, around: &Surroundings) -> (StopReason, String) {
    match event {
        Event::Interrupt => (StopReason::Signal, "SIGINT (Ctrl+C)".into()),
        Event::Break => (StopReason::Signal, "Ctrl+Break".into()),
        Event::ConsoleClosed => (StopReason::ConsoleClosed, String::new()),
        Event::Logoff => (StopReason::Logoff, String::new()),
        Event::Shutdown => (StopReason::Shutdown, String::new()),
        Event::HangUp => (StopReason::ConsoleClosed, "SIGHUP: the terminal was closed".into()),
        Event::Terminate if around.systemd && around.system_stopping => {
            (StopReason::Shutdown, "systemd: the system is shutting down".into())
        }
        Event::Terminate if around.systemd => (StopReason::Service, "systemd".into()),
        Event::Terminate if around.container => (StopReason::Service, "the container was stopped".into()),
        Event::Terminate if around.orphaned && around.macos => (StopReason::Service, "launchd".into()),
        Event::Terminate if around.orphaned => (StopReason::Service, "the service manager".into()),
        Event::Terminate => (StopReason::Signal, "SIGTERM".into()),
    }
}

/// The signals this process stops on, registered. Make it before anything that could receive one, then
/// [`wait`](Self::wait).
pub struct StopSignals {
    #[cfg(unix)]
    interrupt: tokio::signal::unix::Signal,
    #[cfg(unix)]
    terminate: tokio::signal::unix::Signal,
    #[cfg(unix)]
    hang_up: tokio::signal::unix::Signal,
    #[cfg(windows)]
    ctrl_c: tokio::signal::windows::CtrlC,
    #[cfg(windows)]
    ctrl_break: tokio::signal::windows::CtrlBreak,
    #[cfg(windows)]
    ctrl_close: tokio::signal::windows::CtrlClose,
    #[cfg(windows)]
    ctrl_logoff: tokio::signal::windows::CtrlLogoff,
    #[cfg(windows)]
    ctrl_shutdown: tokio::signal::windows::CtrlShutdown,
    /// A Windows service hears every account sign out, and carries on.
    #[cfg_attr(unix, allow(dead_code))]
    as_service: bool,
}

impl StopSignals {
    /// Registers the handlers. `as_service`: the service manager says when to stop, and someone else signing out must
    /// not stop it.
    #[cfg(unix)]
    pub fn new(as_service: bool) -> std::io::Result<StopSignals> {
        use tokio::signal::unix::{SignalKind, signal};
        Ok(StopSignals {
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
            hang_up: signal(SignalKind::hangup())?,
            as_service,
        })
    }

    /// Registers the handlers. `as_service`: the service manager says when to stop, and someone else signing out must
    /// not stop it.
    #[cfg(windows)]
    pub fn new(as_service: bool) -> std::io::Result<StopSignals> {
        use tokio::signal::windows;
        Ok(StopSignals {
            ctrl_c: windows::ctrl_c()?,
            ctrl_break: windows::ctrl_break()?,
            ctrl_close: windows::ctrl_close()?,
            ctrl_logoff: windows::ctrl_logoff()?,
            ctrl_shutdown: windows::ctrl_shutdown()?,
            as_service,
        })
    }

    /// Waits for the first event that stops the server.
    #[cfg(unix)]
    pub async fn next(&mut self) -> Event {
        tokio::select! {
            _ = self.interrupt.recv() => Event::Interrupt,
            _ = self.terminate.recv() => Event::Terminate,
            _ = self.hang_up.recv() => Event::HangUp,
        }
    }

    /// Waits for the first event that stops the server.
    #[cfg(windows)]
    pub async fn next(&mut self) -> Event {
        loop {
            tokio::select! {
                _ = self.ctrl_c.recv() => return Event::Interrupt,
                _ = self.ctrl_break.recv() => return Event::Break,
                _ = self.ctrl_close.recv() => return Event::ConsoleClosed,
                _ = self.ctrl_shutdown.recv() => return Event::Shutdown,
                _ = self.ctrl_logoff.recv() => {
                    if !self.as_service {
                        return Event::Logoff;
                    }
                }
            }
        }
    }

    /// Waits for a stop event, notes its reason in `recorder`, and returns the event. A second Ctrl+C after this ends the
    /// server at once, as it always has: call [`exit_on_second_interrupt`] after.
    pub async fn wait(&mut self, recorder: &RunRecorder) -> Event {
        let event = self.next().await;
        let mut around = Surroundings::detect(&|name| std::env::var(name).ok());
        if event == Event::Terminate && around.systemd {
            around.system_stopping = tokio::task::spawn_blocking(Surroundings::systemd_stopping).await.unwrap_or(false);
        }
        let (reason, detail) = classify(event, &around);
        recorder.note_stop(reason, &detail, "");
        event
    }
}

/// After a first Ctrl+C has begun a clean stop, a second ends the process at once.
pub fn exit_on_second_interrupt() {
    tokio::spawn(async {
        if tokio::signal::ctrl_c().await.is_ok() {
            std::process::exit(130);
        }
    });
}

// ---------------------------------------------------------------- the tray app

/// The reasons the tray app may give. Anything else it sends is ignored.
const TRAY_REASONS: [StopReason; 7] = [
    StopReason::TrayQuit,
    StopReason::TrayStop,
    StopReason::TrayRestart,
    StopReason::TrayClosed,
    StopReason::Shutdown,
    StopReason::Logoff,
    StopReason::Installer,
];

/// The longest line the tray app sends; a longer one isn't its.
const TRAY_LINE: usize = 256;

/// Reads one line from the tray app: a reason it may give (`stop <reason>`), or `None`.
pub fn tray_stop_reason(line: &str) -> Option<StopReason> {
    let reason = line.trim().strip_prefix("stop ")?;
    StopReason::parse(reason).filter(|r| TRAY_REASONS.contains(r))
}

/// Reads what the tray app says on the server's standard input until it closes: `stop <reason>` before it closes it on
/// purpose. It returns at the end of input, after noting the pipe closing as a guess if nothing said otherwise. The
/// caller then begins the stop.
pub fn watch_tray(input: impl BufRead, recorder: &RunRecorder) {
    read_tray_stop(input, recorder);
    recorder.note_stop_if_nothing_else(StopReason::TrayGone, "its pipe to the server closed");
}

/// For a server the tray app started (`--watch-stdin`, or `WITTY_WATCH_STDIN=1`): reads the tray's lines from standard
/// input on a thread of its own, which sleeps in `read` and costs nothing otherwise. Each `stop <reason>` is noted; when
/// the input closes with no reason, the stop is `tray-gone`. Then `on_stop` is called with the reason noted, and the
/// caller begins the stop. A server that doesn't finish within [`crate::runlog`]'s patience should be ended by the caller.
pub fn watch_stdin(
    recorder: RunRecorder,
    on_stop: impl FnOnce(StopReason) + Send + 'static,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        watch_tray(std::io::BufReader::new(std::io::stdin().lock()), &recorder);
        let reason = recorder.stop_noted().map_or(StopReason::TrayGone, |s| s.reason);
        on_stop(reason);
    })
}

/// [`watch_tray`] without the guess at the end.
pub fn read_tray_stop(mut input: impl BufRead, recorder: &RunRecorder) {
    let mut line = Vec::with_capacity(TRAY_LINE);
    let mut long = false; // in the middle of a line too long to be the tray's
    loop {
        let (done, used) = {
            let Ok(buf) = input.fill_buf() else { return };
            if buf.is_empty() {
                return;
            }
            match buf.iter().position(|b| *b == b'\n') {
                Some(end) => {
                    if !long {
                        line.extend_from_slice(&buf[..end]);
                    }
                    (true, end + 1)
                }
                None => {
                    if !long {
                        line.extend_from_slice(buf);
                    }
                    (false, buf.len())
                }
            }
        };
        input.consume(used);
        if line.len() > TRAY_LINE {
            long = true;
            line.clear();
        }
        if done {
            if !long && let Some(reason) = tray_stop_reason(&String::from_utf8_lossy(&line)) {
                recorder.note_stop(reason, "said by the tray app", "");
            }
            long = false;
            line.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{
        lock::{AcquireOptions, Instance},
        runlog::StartedBy,
    };

    fn recorder() -> (tempfile::TempDir, RunRecorder) {
        let dir = tempfile::tempdir().unwrap();
        let guard =
            Instance::acquire(dir.path(), &AcquireOptions { find: Duration::from_millis(50), ..Default::default() })
                .unwrap();
        let rec = RunRecorder::start(&guard, "1", StartedBy::Terminal).unwrap();
        (dir, rec)
    }

    #[test]
    fn read_tray_stop_lines() {
        for (line, want) in [
            ("stop tray-quit\n", Some(StopReason::TrayQuit)),
            ("stop os-shutdown", Some(StopReason::Shutdown)),
            ("stop tray-stop\r\n", Some(StopReason::TrayStop)),
            ("hello\n", None),
            ("stop something-made-up", None),
            ("stop api\n", None), // not the tray's to say
        ] {
            assert_eq!(tray_stop_reason(line), want, "{line:?}");
        }
        // A line far too long to be the tray's is skipped whole, and reading carries on.
        let (_dir, rec) = recorder();
        let input = format!("{}stop tray-quit\nstop tray-restart\n", "x".repeat(1000));
        read_tray_stop(input.as_bytes(), &rec);
        // The long line, with its text run on to the end, is skipped whole; the next is the first real one.
        assert_eq!(rec.stop_noted().unwrap().reason, StopReason::TrayRestart);
        // The pipe closing is only a guess.
        let (_dir, rec) = recorder();
        watch_tray("".as_bytes(), &rec);
        assert_eq!(rec.stop_noted().unwrap().reason, StopReason::TrayGone);
        let (_dir, rec) = recorder();
        watch_tray("stop tray-stop\n".as_bytes(), &rec);
        assert_eq!(rec.stop_noted().unwrap().reason, StopReason::TrayStop);
    }

    #[test]
    fn the_tray_apps_own_lines_are_read_back() {
        // The reasons and the line the tray writes: `stop <reason>` and a line break.
        for name in ["tray-quit", "tray-stop", "tray-restart", "tray-closed", "os-shutdown", "os-logoff", "installer"] {
            assert!(tray_stop_reason(&format!("stop {name}\n")).is_some_and(|r| r.as_str() == name));
        }
    }

    #[test]
    fn what_a_signal_means() {
        let plain = Surroundings::default();
        assert_eq!(classify(Event::Interrupt, &plain).0, StopReason::Signal);
        assert_eq!(classify(Event::Terminate, &plain), (StopReason::Signal, "SIGTERM".into()));
        assert_eq!(classify(Event::HangUp, &plain).0, StopReason::ConsoleClosed);
        assert_eq!(classify(Event::ConsoleClosed, &plain).0, StopReason::ConsoleClosed);
        assert_eq!(classify(Event::Logoff, &plain).0, StopReason::Logoff);
        assert_eq!(classify(Event::Shutdown, &plain).0, StopReason::Shutdown);
        assert_eq!(classify(Event::Break, &plain).1, "Ctrl+Break");
        let systemd = Surroundings { systemd: true, ..Default::default() };
        assert_eq!(classify(Event::Terminate, &systemd), (StopReason::Service, "systemd".into()));
        let going_down = Surroundings { systemd: true, system_stopping: true, ..Default::default() };
        assert_eq!(classify(Event::Terminate, &going_down).0, StopReason::Shutdown);
        let container = Surroundings { container: true, ..Default::default() };
        assert_eq!(classify(Event::Terminate, &container).1, "the container was stopped");
        let launchd = Surroundings { orphaned: true, macos: true, ..Default::default() };
        assert_eq!(classify(Event::Terminate, &launchd).1, "launchd");
        let service = Surroundings { orphaned: true, ..Default::default() };
        assert_eq!(classify(Event::Terminate, &service).1, "the service manager");
        // Ctrl+C is Ctrl+C wherever it comes from.
        assert_eq!(classify(Event::Interrupt, &systemd).0, StopReason::Signal);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_signal_stops_it_and_says_so() {
        let (_dir, rec) = recorder();
        let mut signals = StopSignals::new(false).unwrap();
        let status =
            std::process::Command::new("kill").args(["-HUP", &std::process::id().to_string()]).status().unwrap();
        assert!(status.success());
        let event = tokio::time::timeout(Duration::from_secs(5), signals.wait(&rec)).await.unwrap();
        assert_eq!(event, Event::HangUp);
        assert_eq!(rec.stop_noted().unwrap().reason, StopReason::ConsoleClosed);
    }
}
