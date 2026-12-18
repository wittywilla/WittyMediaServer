// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A process that dies without letting go (kill -9, TerminateProcess) leaves nothing that blocks the next start, and a
//! second program is refused while the first runs.

#![allow(clippy::unwrap_used)]

use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    time::Duration,
};

use wms_instance::{AcquireOptions, Instance, PublishInfo};

fn quick() -> AcquireOptions {
    AcquireOptions { wait: Duration::ZERO, find: Duration::from_millis(100) }
}

/// The helper: when asked to, takes the folder, says so, and waits to be killed.
#[test]
fn helper_holds_the_folder() {
    let Some(dir) = std::env::var_os("WITTY_INSTANCE_HOLD") else { return };
    let guard = Instance::acquire(dir.as_ref(), &quick()).expect("the helper takes the folder");
    guard.publish(&PublishInfo::default()).unwrap();
    println!("locked");
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn lock_freed_when_process_killed() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["helper_holds_the_folder", "--exact", "--nocapture", "--test-threads=1"])
        .env("WITTY_INSTANCE_HOLD", dir.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert!(lines.any(|l| l.is_ok_and(|l| l.contains("locked"))), "the helper never locked");
    assert!(Instance::held(dir.path()));
    assert_eq!(Instance::holder(dir.path()), Some(child.id()));
    assert!(Instance::acquire(dir.path(), &quick()).is_err(), "refused while the helper holds it");
    child.kill().unwrap();
    child.wait().unwrap();
    // The killed run's instance.json is still there, and harmless.
    let guard = Instance::acquire(dir.path(), &quick()).expect("free after the holder was killed");
    assert_eq!(Instance::holder(dir.path()), Some(std::process::id()));
    drop(guard);
}
