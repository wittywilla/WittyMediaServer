// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The program's command line, run as a person would. Nothing here starts a server.

use std::process::{Command, Output};

/// The program, with nothing of the real computer's to read or touch: every folder it looks for is in `dir`.
fn program(dir: &std::path::Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_wittymediaserver"));
    command
        .env_clear()
        .env("HOME", dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        // Windows keeps the user's folders in these, and needs its own folder to start a program.
        .env("APPDATA", dir.join("AppData/Roaming"))
        .env("LOCALAPPDATA", dir.join("AppData/Local"))
        .env("WITTY_POINTER_FILE", dir.join("pointer.toml"));
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", root);
    }
    command
}

fn run(args: &[&str]) -> Output {
    let dir = tempfile::tempdir().expect("folder");
    let out = program(dir.path()).args(args).output().expect("the program runs");
    drop(dir);
    out
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn the_version_is_printed() {
    for args in [&["version"][..], &["--version"], &["-v"]] {
        let out = run(args);
        assert!(out.status.success(), "{args:?}");
        assert_eq!(text(&out.stdout).trim(), concat!("wittymediaserver ", env!("CARGO_PKG_VERSION")), "{args:?}");
    }
}

#[test]
fn help_lists_the_commands() {
    for args in [&["help"][..], &["--help"], &["-h"]] {
        let out = run(args);
        assert!(out.status.success(), "{args:?}");
        let shown = text(&out.stdout);
        for word in ["serve", "version", "config", "reset-2fa", "--listen", "--data", "--watch-stdin", "--memory-limit"]
        {
            assert!(shown.contains(word), "{args:?} lacks {word}:\n{shown}");
        }
    }
}

#[test]
fn a_misspelt_command_is_refused_and_starts_nothing() {
    let out = run(&["serv"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(text(&out.stderr).contains("serv"));
}

#[test]
fn the_disc_commands_point_at_the_modules() {
    for command in ["disc", "dvd", "bluray", "cd"] {
        let out = run(&[command, "--anything", "x"]);
        assert_eq!(out.status.code(), Some(2), "{command}");
        let said = text(&out.stderr);
        assert!(said.contains("wittydvd") && said.contains(command), "{said}");
    }
}

#[test]
fn a_bad_setting_stops_the_start_in_words() {
    let out = run(&["serve", "--max-connections", "3"]);
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("max-connections must be at least 16"), "{}", text(&out.stderr));
}

#[test]
fn config_init_writes_a_starter_that_config_path_then_reads() {
    let dir = tempfile::tempdir().expect("folder");
    let program = |args: &[&str]| {
        program(dir.path())
            .args(args)
            .env("WITTY_DATA_DIR", dir.path().join("data"))
            .output()
            .expect("the program runs")
    };
    let first = program(&["config", "init"]);
    assert!(first.status.success(), "{}", text(&first.stderr));
    let again = program(&["config", "init"]);
    assert!(!again.status.success());
    assert!(text(&again.stderr).contains("already there"));
    let shown = program(&["config", "path"]);
    assert!(shown.status.success(), "{}", text(&shown.stderr));
    assert!(text(&shown.stdout).contains("Port:        9797"));
}

#[test]
fn the_service_flag_is_only_for_the_service_manager() {
    // Not first: refused everywhere, as the installer always puts it first.
    let out = run(&["--listen", "127.0.0.1:0", "--windows-service"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("--windows-service comes first"), "{}", text(&out.stderr));
    // First, outside the service manager: Windows says it wasn't started as a service, and nothing else runs.
    let out = run(&["--windows-service"]);
    if cfg!(windows) {
        assert_eq!(out.status.code(), Some(1));
        assert!(text(&out.stderr).contains("(os error 1063)"), "{}", text(&out.stderr));
    } else {
        assert_eq!(out.status.code(), Some(2));
    }
    assert!(!text(&out.stdout).contains("Listening"));
}

#[test]
fn the_service_flag_is_not_in_help() {
    assert!(!text(&run(&["--help"]).stdout).contains("windows-service"));
}
