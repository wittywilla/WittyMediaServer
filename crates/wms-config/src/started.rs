// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How the server was started, from the markers the system, a supervisor, the tray app or the server itself left.

use crate::Environment;
use std::path::PathBuf;

/// How strong this computer is. Chosen by measuring, unless `WITTY_MACHINE` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MachineClass {
    /// A very small computer: a single board or a router.
    Tiny,
    /// A modest one: a small NAS or an old laptop.
    Small,
    /// A computer with room to spare.
    Roomy,
}

impl MachineClass {
    /// Reads `tiny`, `small`, `roomy` or `large`, in any case. Anything else is none, so the measured class stays.
    pub fn parse(text: &str) -> Option<MachineClass> {
        match text.trim().to_ascii_lowercase().as_str() {
            "tiny" => Some(MachineClass::Tiny),
            "small" => Some(MachineClass::Small),
            "roomy" | "large" => Some(MachineClass::Roomy),
            _ => None,
        }
    }
}

/// What started this run, when that's known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartedBy {
    /// The tray app, after the server stopped unexpectedly.
    TrayRestart,
    /// The server itself, restarting.
    Restart,
    /// systemd.
    Systemd,
    /// Windows' service manager.
    WindowsService,
}

impl StartedBy {
    /// Words for the log.
    pub fn describe(self) -> &'static str {
        match self {
            StartedBy::TrayRestart => "the tray app, after the server stopped unexpectedly",
            StartedBy::Restart => "the server itself, restarting",
            StartedBy::Systemd => "systemd",
            StartedBy::WindowsService => "Windows' service manager",
        }
    }
}

/// `WMS_TUNER_FILES`: the folders WittyTuner may read playlists, guide files and demo clips in, separated as `PATH` is
/// on this system. Only here: no setting, page or module adds one. Which of them will do is for whoever passes them on.
pub(crate) fn tuner_files(env: &Environment) -> Vec<PathBuf> {
    let Some(all) = env.path("WMS_TUNER_FILES") else { return Vec::new() };
    std::env::split_paths(all.as_os_str()).filter(|p| !p.as_os_str().is_empty()).collect()
}

/// The markers a start carries. Each is `WITTY_*=1` or something the system leaves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Started {
    /// `WITTY_NO_DIALOG=1`: no dialog when another copy is already running; a quiet copy starts.
    pub no_dialog: bool,
    /// `WITTY_SUPERVISED=1`, or systemd started it: a service manager starts the server again after it stops.
    pub supervised: bool,
    /// `WITTY_DOCKER=1`, or a file at the root that containers leave: the server runs in a container.
    pub docker: bool,
    /// `WITTY_RESTARTED=1`: this start follows a restart, so the last run's lock is waited for, up to 30 seconds.
    pub restarted: bool,
    /// `WITTY_TRAY_RESTART=1`: the tray app restarted the server.
    pub tray_restart: bool,
    /// Started by systemd (`INVOCATION_ID`).
    pub systemd: bool,
    /// Started by Windows' service manager (`--windows-service`).
    pub windows_service: bool,
    /// Runs in Kubernetes (`KUBERNETES_SERVICE_HOST`).
    pub kubernetes: bool,
    /// `WITTY_NO_MODULE_FORKS=1`: modules from other publishers stay off, whatever an administrator asks. The module
    /// store reads this.
    pub no_module_forks: bool,
    /// `WMS_TUNER_COMMANDS=1`: WittyTuner may run a program of the owner's as a tuner. Only `1`, and only here: no
    /// setting, page or module turns it on.
    pub tuner_commands: bool,
    /// : WittyPlay lists its test console, for trying games out without any.
    pub gaming_testcore: bool,
    /// Whether the computer has a screen to show a window on: a desktop session on Linux and the BSDs, no remote
    /// login on a Mac, always on Windows.
    pub desktop: bool,
}

impl Started {
    /// Reads the markers.
    pub fn read(env: &Environment) -> Started {
        let systemd = env.var("INVOCATION_ID").is_some();
        let desktop = if cfg!(windows) {
            true
        } else if cfg!(target_os = "macos") {
            env.var("SSH_CONNECTION").is_none()
        } else {
            env.var("DISPLAY").is_some() || env.var("WAYLAND_DISPLAY").is_some()
        };
        Started {
            no_dialog: env.is_on("WITTY_NO_DIALOG"),
            supervised: env.is_on("WITTY_SUPERVISED") || systemd,
            docker: env.in_container(),
            restarted: env.is_on("WITTY_RESTARTED"),
            tray_restart: env.is_on("WITTY_TRAY_RESTART"),
            systemd,
            windows_service: false,
            kubernetes: env.var("KUBERNETES_SERVICE_HOST").is_some(),
            no_module_forks: env.is_on("WITTY_NO_MODULE_FORKS"),
            tuner_commands: env.var("WMS_TUNER_COMMANDS").as_deref() == Some("1"),
            gaming_testcore: env.var("WMS_GAMING_TESTCORE").as_deref() == Some("1"),
            desktop,
        }
    }

    /// What started this run, when it's known.
    pub fn by(&self) -> Option<StartedBy> {
        if self.tray_restart {
            Some(StartedBy::TrayRestart)
        } else if self.restarted {
            Some(StartedBy::Restart)
        } else if self.systemd {
            Some(StartedBy::Systemd)
        } else if self.windows_service {
            Some(StartedBy::WindowsService)
        } else {
            None
        }
    }

    /// Marks a run Windows' service manager started. It is supervised (the service's recovery rule starts it again),
    /// and has no desktop to open a browser on, whatever Windows says of the account's.
    pub fn service(mut self, windows_service: bool) -> Started {
        if windows_service {
            self.windows_service = true;
            self.supervised = true;
            self.desktop = false;
        }
        self
    }

    /// Whether something starts the server again after it stops, so that a restart can be a stop. `watch_stdin` is the
    /// tray app's way of running it.
    pub fn restarts_on_stop(&self, watch_stdin: bool) -> bool {
        watch_stdin || self.supervised || self.docker
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_class_is_read_loosely() {
        assert_eq!(MachineClass::parse(" Tiny "), Some(MachineClass::Tiny));
        assert_eq!(MachineClass::parse("SMALL"), Some(MachineClass::Small));
        assert_eq!(MachineClass::parse("large"), Some(MachineClass::Roomy));
        assert_eq!(MachineClass::parse("roomy"), Some(MachineClass::Roomy));
        assert_eq!(MachineClass::parse("huge"), None);
    }

    #[test]
    fn markers_are_read_and_ranked() {
        let none = Started::read(&Environment::empty("/p"));
        assert_eq!((none.by(), none.supervised, none.docker, none.no_dialog), (None, false, false, false));
        let env = Environment::empty("/p")
            .with("WITTY_RESTARTED", "1")
            .with("WITTY_TRAY_RESTART", "1")
            .with("WITTY_NO_DIALOG", "1")
            .with("WITTY_DOCKER", "1")
            .with("INVOCATION_ID", "x");
        let all = Started::read(&env);
        assert_eq!(all.by(), Some(StartedBy::TrayRestart));
        assert!(all.supervised && all.docker && all.no_dialog && all.restarted && all.systemd);
        assert!(all.restarts_on_stop(false));
        assert!(!none.restarts_on_stop(false) && none.restarts_on_stop(true));
        assert_eq!(Started::read(&Environment::empty("/p").with("INVOCATION_ID", "1")).by(), Some(StartedBy::Systemd));
    }

    #[test]
    fn forks_are_locked_off_only_by_the_variable() {
        assert!(!Started::read(&Environment::empty("/p")).no_module_forks);
        assert!(Started::read(&Environment::empty("/p").with("WITTY_NO_MODULE_FORKS", "1")).no_module_forks);
        assert!(!Started::read(&Environment::empty("/p").with("WITTY_NO_MODULE_FORKS", "0")).no_module_forks);
    }

    #[test]
    fn tuner_commands_are_on_only_with_a_one() {
        let with = |v: &str| Started::read(&Environment::empty("/p").with("WMS_TUNER_COMMANDS", v)).tuner_commands;
        assert!(with("1"));
        for off in ["", "0", "true", "yes", "11", " 1"] {
            assert!(!with(off), "{off:?}");
        }
        assert!(!Started::read(&Environment::empty("/p")).tuner_commands);
    }

    #[test]
    fn tuner_folders_are_told_apart_as_in_path() {
        let all = std::env::join_paths(["/a/lists", "/b b/clips"]).expect("paths without a separator");
        let env = Environment::empty("/p").with("WMS_TUNER_FILES", all.to_str().expect("UTF-8"));
        assert_eq!(tuner_files(&env), [PathBuf::from("/a/lists"), PathBuf::from("/b b/clips")]);
        assert!(tuner_files(&Environment::empty("/p")).is_empty());
        assert!(tuner_files(&Environment::empty("/p").with("WMS_TUNER_FILES", "")).is_empty());
    }

    #[test]
    fn a_windows_service_is_supervised_and_has_no_desktop() {
        let plain = Started::read(&Environment::empty("/p"));
        assert_eq!(plain.service(false), plain);
        let s = plain.service(true);
        assert!(s.windows_service && s.supervised && !s.desktop && s.restarts_on_stop(false));
        assert_eq!(s.by(), Some(StartedBy::WindowsService));
        let restarted = Started::read(&Environment::empty("/p").with("WITTY_RESTARTED", "1")).service(true);
        assert_eq!(restarted.by(), Some(StartedBy::Restart), "a restart says so first");
    }
}
