// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The program itself, only in the ways that remove nothing and open nothing.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    let home = tempfile::tempdir().expect("a home");
    Command::new(env!("CARGO_BIN_EXE_wittymediaserver-uninstall"))
        .args(args)
        .env("HOME", home.path())
        .env("WITTY_NO_BROWSER", "1")
        .output()
        .expect("run")
}

#[test]
fn a_dry_run_says_what_would_go_and_changes_nothing() {
    let out = run(&["/S", "--dry-run"]);
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Nothing was changed.") || text.contains("Nothing of WittyMediaServer was found"), "{text}");
}

#[test]
fn flags_that_make_no_sense_are_refused_in_words() {
    for (args, words) in [
        (&["--dry-run", "/Nonsense"][..], "isn't an option"),
        (&["--dry-run", "/RemoveData", "/KeepData"][..], "can't go together"),
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains(words), "{out:?}");
    }
}
