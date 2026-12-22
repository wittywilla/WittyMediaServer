// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The program itself, as the apps and the server start it: its commands, and the server's way of starting and
//! stopping it (on Windows: the `.exe` beside the server, with no console window). Nothing here listens on a network
//! card or reaches the internet.

use std::{
    io::Write as _,
    process::{Command as Program, Stdio},
    time::{Duration, Instant},
};

use wms_p2p::{
    Helper, Layers, ProcessHelper, Seed,
    control::{Command, Event, HelperSettings, Limits},
};

const PROGRAM: &str = env!("CARGO_BIN_EXE_wittymediaserver-connect");

fn run(args: &[&str], input: &str) -> (Option<i32>, String) {
    let mut child = Program::new(PROGRAM)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("starts");
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.as_bytes());
    }
    let out = child.wait_with_output().expect("ends");
    (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned())
}

#[test]
fn keygen_gives_a_key_and_its_id() {
    let (code, out) = run(&["keygen"], "");
    assert_eq!(code, Some(0));
    let made: serde_json::Value = serde_json::from_str(out.trim()).expect("JSON");
    let seed = Seed::parse(made["key"].as_str().expect("a key")).expect("a key that reads");
    assert_eq!(made["deviceId"], seed.id());
}

#[test]
fn version_says_the_protocol() {
    let (code, out) = run(&["version"], "");
    assert_eq!(code, Some(0));
    assert!(out.starts_with("wittymediaserver-connect 2 "), "{out}");
}

#[test]
fn anything_else_is_refused() {
    assert_eq!(run(&["fly"], "").0, Some(2));
    assert_eq!(run(&["keygen", "more"], "").0, Some(2));
    // Client mode and join with a first line they can't read.
    assert_eq!(run(&[], "nonsense\n").0, Some(2));
    assert_eq!(run(&["join"], "nonsense\n").0, Some(2));
}

#[test]
fn the_server_mode_stops_when_its_input_closes() {
    let begun = Instant::now();
    let (code, _) = run(&["server"], "a-secret\n");
    assert_eq!(code, Some(0));
    assert!(begun.elapsed() < Duration::from_secs(10));
}

/// The server's own way of starting it: the program by its path (`wittymediaserver-connect.exe` on Windows, started
/// with no console window), the secret on its input, its events read back, and stopped for good.
#[test]
fn the_server_starts_and_stops_it() {
    let (tx, mut events) = tokio::sync::mpsc::unbounded_channel();
    let helper = ProcessHelper::new(Some(PROGRAM.into()), tx);
    let mut run = helper.start("a-per-start-secret").expect("starts");
    let seed = Seed::generate().expect("a seed");
    // Settings whose key isn't the ID's: the helper says so, and never listens anywhere.
    let settings = HelperSettings {
        key: seed.text(),
        id: Seed::generate().expect("a seed").id(),
        name: "Home".into(),
        port: 0,
        http_port: 1,
        layers: Layers { dht: false, relay: false, hole_punch: false, port_map: false, ipv6: false },
        devices_only: true,
        relay_kbps: 0,
        relay_for_others: false,
        share_kbps: 0,
        share_max_height: 0,
        static_relays: Vec::new(),
        own_relays: Vec::new(),
        devices: Vec::new(),
        enrol_ids: Vec::new(),
        joins: Vec::new(),
        limits: Limits::STANDARD,
    };
    run.send(&Command::Settings(Box::new(settings))).expect("sends");
    let end = Instant::now() + Duration::from_secs(20);
    let mut said = None;
    while said.is_none() && Instant::now() < end {
        match events.try_recv() {
            Ok(Event::Error(f)) => said = Some(f),
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    let said = said.expect("the helper answered");
    assert!(said.message.contains("key"), "{said:?}");

    let begun = Instant::now();
    run.stop();
    drop(run);
    drop(helper);
    // Every sender goes once the child has ended and its watcher with it.
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        match events.try_recv() {
            Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => break,
            _ if Instant::now() > end => panic!("the helper was still running"),
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    assert!(begun.elapsed() < Duration::from_secs(8));
}
