// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Restart requests from the server itself: a reset, restore or repair waiting, a new time zone, an update, or Restart in
//! Settings. The server stops, exits with [`EXIT_RESTART`], and the program that started it starts it again. When nothing
//! does, it starts itself.

use std::{
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use tokio::sync::Notify;

use crate::{
    EXIT_RESTART,
    runlog::{RunRecorder, StopReason},
};

/// Where a restart is asked for. Cheap to clone; every clone is the same request.
#[derive(Clone, Debug, Default)]
pub struct Restarter {
    asked: Arc<AtomicBool>,
    wake: Arc<Notify>,
}

impl Restarter {
    /// A restarter with nothing asked.
    pub fn new() -> Restarter {
        Restarter::default()
    }

    /// Asks for a restart, for `reason`: [`StopReason::Update`], [`RestartSetting`](StopReason::RestartSetting),
    /// [`TimeZone`](StopReason::TimeZone), [`Api`](StopReason::Api) (with the account in `by`) or
    /// [`TrayRestart`](StopReason::TrayRestart). The reason is noted for the next start.
    pub fn request(&self, recorder: &RunRecorder, reason: StopReason, detail: &str, by: &str) {
        recorder.note_stop(reason, detail, by);
        self.asked.store(true, Ordering::SeqCst);
        self.wake.notify_waiters();
        self.wake.notify_one();
    }

    /// Whether a restart was asked for.
    pub fn requested(&self) -> bool {
        self.asked.load(Ordering::SeqCst)
    }

    /// Completes when a restart is asked for.
    pub async fn wait(&self) {
        loop {
            let notified = self.wake.notified();
            if self.requested() {
                return;
            }
            notified.await;
        }
    }
}

/// How a server that was asked to restart makes sure it is started again.
#[derive(Debug, Clone, Default)]
pub struct Supervision {
    /// Started by the tray app (`--watch-stdin`).
    pub tray: bool,
    /// Running as a Windows service.
    pub service: bool,
    /// Started by systemd.
    pub systemd: bool,
    /// Started by launchd or another supervisor that said so (`WITTY_SUPERVISED=1`).
    pub supervised: bool,
    /// In a container, where the restart policy does it.
    pub container: bool,
}

impl Supervision {
    /// Reads it from the surroundings.
    pub fn detect(tray: bool, service: bool, var: &dyn Fn(&str) -> Option<String>) -> Supervision {
        Supervision {
            tray,
            service,
            systemd: var("INVOCATION_ID").is_some_and(|v| !v.is_empty()),
            supervised: var("WITTY_SUPERVISED").as_deref() == Some("1"),
            container: std::path::Path::new("/.dockerenv").exists() || var("WITTY_DOCKER").as_deref() == Some("1"),
        }
    }

    /// Something starts the server again when it exits with [`EXIT_RESTART`]; a copy started here as well would fight it
    /// for the port.
    pub fn restarts_it(&self) -> bool {
        self.tray || self.service || self.systemd || self.supervised || self.container
    }
}

/// Makes sure the server is started again, after the stop that a restart request began, and returns the exit code.
/// Something that supervises it does it on [`EXIT_RESTART`]; otherwise the program is started here, with the same
/// arguments and `WITTY_RESTARTED=1`, before this one exits (code 0).
pub fn relaunch(supervision: &Supervision, exe: &std::path::Path, args: &[std::ffi::OsString]) -> i32 {
    if supervision.restarts_it() {
        tracing::info!(cat = "server", "restarting");
        return EXIT_RESTART;
    }
    let mut command = Command::new(exe);
    command.args(args).env("WITTY_RESTARTED", "1").stdin(Stdio::null());
    detach(&mut command);
    match command.spawn() {
        Ok(child) => {
            tracing::info!(cat = "server", pid = child.id(), "started the server again");
            0
        }
        Err(e) => {
            tracing::error!(cat = "server", error = %e, "could not start the server again; start it by hand");
            EXIT_RESTART
        }
    }
}

/// The new process must outlive this one, and not share its console.
#[cfg(unix)]
fn detach(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(windows)]
fn detach(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{
        lock::{AcquireOptions, Instance},
        runlog::StartedBy,
    };

    #[tokio::test]
    async fn a_restart_request_wakes_the_waiter_and_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let guard =
            Instance::acquire(dir.path(), &AcquireOptions { find: Duration::from_millis(50), ..Default::default() })
                .unwrap();
        let rec = RunRecorder::start(&guard, "1", StartedBy::Terminal).unwrap();
        let restarter = Restarter::new();
        assert!(!restarter.requested());
        let waiter = tokio::spawn({
            let restarter = restarter.clone();
            async move { restarter.wait().await }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        restarter.request(&rec, StopReason::Api, "", "alex");
        tokio::time::timeout(Duration::from_secs(5), waiter).await.unwrap().unwrap();
        let stop = rec.stop_noted().unwrap();
        assert_eq!((stop.reason, stop.by.as_str()), (StopReason::Api, "alex"));
        // A request made before anyone waits is not lost.
        tokio::time::timeout(Duration::from_secs(1), restarter.wait()).await.unwrap();
    }

    #[test]
    fn supervised_servers_exit_with_the_restart_code() {
        let none = |_: &str| None;
        let alone = Supervision::detect(false, false, &none);
        assert!(!alone.restarts_it() || alone.container, "a bare process restarts itself");
        for s in [
            Supervision { tray: true, ..Default::default() },
            Supervision { service: true, ..Default::default() },
            Supervision { systemd: true, ..Default::default() },
            Supervision { supervised: true, ..Default::default() },
            Supervision { container: true, ..Default::default() },
        ] {
            assert_eq!(relaunch(&s, std::path::Path::new("never-run"), &[]), EXIT_RESTART);
        }
        let launchd = Supervision::detect(false, false, &|n| (n == "WITTY_SUPERVISED").then(|| "1".to_owned()));
        assert!(launchd.restarts_it());
    }

    #[cfg(unix)]
    #[test]
    fn an_unsupervised_server_starts_itself_again() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out.txt");
        let args: [std::ffi::OsString; 4] = [
            "-c".into(),
            format!("echo \"$WITTY_RESTARTED $1\" > {}", out.display()).into(),
            "sh".into(),
            "again".into(),
        ];
        assert_eq!(relaunch(&Supervision::default(), std::path::Path::new("/bin/sh"), &args), 0);
        for _ in 0..100 {
            if out.exists() && std::fs::metadata(&out).map(|m| m.len() > 0).unwrap_or(false) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(std::fs::read_to_string(&out).unwrap().trim(), "1 again");
        let missing = relaunch(&Supervision::default(), std::path::Path::new("/no/such/program"), &[]);
        assert_eq!(missing, EXIT_RESTART, "when it can't, the exit code asks whoever can");
    }
}
