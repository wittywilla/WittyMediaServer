// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A program in the box tries to get out. Each thing is tried outside the box too, so a test can't pass because the
//! thing never works.
#![cfg(any(target_os = "linux", target_os = "macos"))]
#![allow(clippy::unwrap_used)]

use std::{
    net::{TcpListener, UdpSocket},
    os::unix::net::UnixListener,
    path::{Path, PathBuf},
    process::Command,
};
use wms_sandbox::{Files, Launcher, Layers, Network, Policy};

struct Place {
    dir: tempfile::TempDir,
    launcher: Launcher,
}

impl Place {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for d in ["package", "data", "others"] {
            std::fs::create_dir(dir.path().join(d)).unwrap();
        }
        // The module's program is a file of its package.
        std::fs::copy(env!("CARGO_BIN_EXE_wms-sandbox-probe"), dir.path().join("package/main")).unwrap();
        std::fs::write(dir.path().join("others/secret"), "secret").unwrap();
        Self { dir, launcher: Launcher::new(env!("CARGO_BIN_EXE_wms-sandbox-probe").into()) }
    }

    fn at(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }

    /// A test skips what this system lacks, so every part is waived here.
    fn policy(&self) -> Policy {
        let waived = Layers::NAMES.map(Into::into).into();
        Policy { read: vec![self.at("package")], write: vec![self.at("data")], waived, ..Policy::default() }
    }

    /// Whether the program could, in the box.
    fn may(&self, p: &Policy, args: &[&str]) -> bool {
        let program = self.at("package/main").to_string_lossy().into_owned();
        let all = [program].into_iter().chain(args.iter().map(ToString::to_string)).collect();
        tried(&self.launcher.wrap(p, all))
    }

    /// Whether it can, out of it.
    fn can(&self, args: &[&str]) -> bool {
        let program = self.at("package/main").to_string_lossy().into_owned();
        tried(&[program].into_iter().chain(args.iter().map(ToString::to_string)).collect::<Vec<_>>())
    }
}

fn tried(command: &[String]) -> bool {
    let o = Command::new(&command[0]).args(&command[1..]).output().unwrap();
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    match o.status.code() {
        Some(0) => true,
        Some(1) => {
            eprintln!("{:?}: {}", &command[command.len().saturating_sub(3)..], said.trim());
            false
        }
        other => panic!("{command:?} ended with {other:?}: {said}"),
    }
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

/// The parts this system has, so an older kernel fails no test for what it lacks.
async fn layers(p: &Place) -> Layers {
    let l = p.launcher.check().await;
    eprintln!("{l:?}");
    // An environment that must have all of it says so, and then nothing is skipped.
    if std::env::var_os("WMS_REQUIRE_SANDBOX").is_some() {
        assert_eq!(l, Layers::ALL);
    }
    l
}

#[tokio::test]
async fn it_reads_and_changes_only_its_own_files() {
    let p = Place::new();
    if !layers(&p).await.files {
        return;
    }
    let policy = p.policy();
    let (secret, own) = (p.at("others/secret"), p.at("data/own"));
    assert!(p.may(&policy, &["read", s(&p.at("package/main"))]));
    assert!(p.may(&policy, &["write", s(&own)]) && p.may(&policy, &["read", s(&own)]));
    assert!(p.may(&policy, &["copy", s(&own), s(&p.at("data/copy"))]), "copying keeps a file's mode");
    assert!(!p.may(&policy, &["write", s(&p.at("package/new"))]), "its package stays as it was signed");
    for what in ["read", "write", "empty", "remove"] {
        assert!(!p.may(&policy, &[what, s(&secret)]), "{what}");
    }
    assert!(!p.may(&policy, &["list", s(&p.at("others"))]));
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "secret");
    for what in ["read", "list"] {
        assert!(p.can(&[what, s(if what == "read" { &secret } else { p.dir.path() })]), "{what}");
    }
    assert!(p.can(&["write", s(&secret)]));
}

#[cfg(target_os = "linux")]
#[test]
fn who_may_use_a_file_stays() {
    let p = Place::new();
    assert!(!p.may(&p.policy(), &["chmod", s(&p.at("others/secret"))]));
    assert!(p.can(&["chmod", s(&p.at("others/secret"))]));
}

#[tokio::test]
async fn it_starts_only_the_programs_it_may() {
    let p = Place::new();
    if !layers(&p).await.programs {
        return;
    }
    let sh = "/bin/sh";
    let second = p.at("package/second");
    std::fs::copy(p.at("package/main"), &second).unwrap();
    assert!(!p.may(&p.policy(), &["run", sh]) && !p.may(&p.policy(), &["run", s(&second)]));
    let listed = Policy { run: vec![second.clone()], ..p.policy() };
    assert!(p.may(&listed, &["run", s(&second)]) && !p.may(&listed, &["run", sh]));
    let tools = Policy { tools: true, ..p.policy() };
    assert!(p.may(&tools, &["run", sh]) && !p.may(&tools, &["run", s(&second)]));
    // What it wrote itself never runs.
    let made = p.at("data/made");
    std::fs::copy(p.at("package/main"), &made).unwrap();
    assert!(!p.may(&tools, &["run", s(&made)]) && p.can(&["run", s(&made)]));
}

#[tokio::test]
async fn it_has_the_network_it_was_granted() {
    let p = Place::new();
    let l = layers(&p).await;
    if !l.network {
        return;
    }
    let (proxy, other) = (TcpListener::bind("127.0.0.1:0").unwrap(), TcpListener::bind("127.0.0.1:0").unwrap());
    let (a, b) = (proxy.local_addr().unwrap().port(), other.local_addr().unwrap().port());
    let (proxy, other) = (a.to_string(), b.to_string());

    let none = p.policy();
    assert!(!p.may(&none, &["connect", &proxy]) && !p.may(&none, &["packets", "0"]) && p.can(&["packets", "0"]));
    let through = Policy { network: Network::Proxy(a), ..p.policy() };
    assert!(p.may(&through, &["connect", &proxy]) && !p.may(&through, &["packets", "0"]));
    let open = Policy { network: Network::Open { tcp: vec![], udp: vec![] }, ..p.policy() };
    assert!(p.may(&open, &["connect", &other]) && p.may(&open, &["packets", "0"]));
    if l.ports {
        assert!(!p.may(&through, &["connect", &other]) && !p.may(&through, &["listen", "0"]));
    }
}

#[tokio::test]
async fn listening_at_home_opens_no_other_way_out() {
    let p = Place::new();
    let l = layers(&p).await;
    if !l.network || !l.ports {
        return;
    }
    let (proxy, other) = (TcpListener::bind("127.0.0.1:0").unwrap(), TcpListener::bind("127.0.0.1:0").unwrap());
    let (a, b) = (proxy.local_addr().unwrap().port(), other.local_addr().unwrap().port());
    let free = || UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let (udp, udp2) = (free(), free());
    let network = Network::Listen { proxy: Some(a), tcp: vec![], udp: vec![(udp, udp)] };
    let policy = Policy { network, ..p.policy() };
    assert!(p.may(&policy, &["connect", &a.to_string()]) && !p.may(&policy, &["connect", &b.to_string()]));
    assert!(p.may(&policy, &["packets", &udp.to_string()]) && !p.may(&policy, &["listen", "0"]));
    if l.packets {
        assert!(!p.may(&policy, &["packets", &udp2.to_string()]));
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn it_answers_only_on_the_ports_it_was_granted() {
    let p = Place::new();
    let l = layers(&p).await;
    if !l.ports {
        return;
    }
    // Free ones, let go of just before they are used.
    let free = |tcp: bool| {
        if tcp {
            TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
        } else {
            UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
        }
    };
    let (tcp, tcp2, udp, udp2) = (free(true), free(true), free(false), free(false));
    let granted = Network::Open { tcp: vec![(tcp, tcp)], udp: vec![(udp, udp)] };
    let policy = Policy { network: granted, ..p.policy() };
    assert!(p.may(&policy, &["listen", &tcp.to_string()]) && !p.may(&policy, &["listen", &tcp2.to_string()]));
    assert!(p.may(&policy, &["packets", &udp.to_string()]) && p.may(&policy, &["packets", "0"]));
    if l.packets {
        assert!(!p.may(&policy, &["packets", &udp2.to_string()]));
    }
}

#[tokio::test]
async fn it_reaches_the_server_and_no_other_program() {
    // An address must be short, and the folder for temporary files on a Mac isn't.
    let p = Place { dir: tempfile::Builder::new().prefix("wms-").tempdir_in("/tmp").unwrap(), ..Place::new() };
    std::fs::create_dir_all(p.at("package")).unwrap();
    std::fs::create_dir_all(p.at("data")).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_wms-sandbox-probe"), p.at("package/main")).unwrap();
    let l = layers(&p).await;
    let (host, other) = (p.at("host.sock"), p.at("other.sock"));
    let _listening = (UnixListener::bind(&host).unwrap(), UnixListener::bind(&other).unwrap());
    let policy = Policy { sockets: vec![host.clone()], ..p.policy() };
    assert!(p.may(&policy, &["reach", s(&host)]));
    assert!(p.may(&policy, &["answer", s(&p.at("data/own.sock"))]));
    // A folder of the server's sockets: it reaches what is in it, and makes nothing there.
    std::fs::create_dir_all(p.at("rooms")).unwrap();
    let room = p.at("rooms/one.sock");
    let _room = UnixListener::bind(&room).unwrap();
    let rooms = Policy { sockets: vec![host.clone(), p.at("rooms")], ..p.policy() };
    assert!(p.may(&rooms, &["reach", s(&room)]) && p.may(&rooms, &["reach", s(&host)]));
    if l.files {
        assert!(!p.may(&rooms, &["answer", s(&p.at("rooms/own.sock"))]));
    }
    if l.sockets {
        let ports = vec![(9, 9)];
        for network in [
            Network::None,
            Network::Proxy(9),
            Network::Listen { proxy: Some(9), tcp: ports.clone(), udp: ports },
            Network::Open { tcp: vec![], udp: vec![] },
        ] {
            let policy = Policy { network, ..policy.clone() };
            assert!(p.may(&policy, &["reach", s(&host)]), "{policy:?}");
            assert!(!p.may(&policy, &["reach", s(&other)]), "{policy:?}");
        }
        assert!(p.can(&["reach", s(&other)]));
    }
    if l.others {
        let me = std::process::id().to_string();
        assert!(!p.may(&policy, &["signal", &me]) && p.can(&["signal", &me]));
    }
}

#[test]
fn a_box_that_cant_be_read_starts_nothing() {
    let p = Place::new();
    let main = p.at("package/main");
    let o = Command::new(env!("CARGO_BIN_EXE_wms-sandbox-probe"))
        .args([wms_sandbox::FLAG, "not a policy", s(&main), "write", s(&p.at("data/x"))])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(126));
    assert!(!p.at("data/x").exists());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn nothing_starts_without_a_part_that_wasnt_waived() {
    let p = Place::new();
    let l = layers(&p).await;
    let policy = Policy { waived: vec![], ..p.policy() };
    let program = p.at("package/main");
    let made = p.at("data/x");
    let command = Launcher::new(env!("CARGO_BIN_EXE_wms-sandbox-probe").into())
        .wrap(&policy, vec![s(&program).into(), "write".into(), s(&made).into()]);
    let o = Command::new(&command[0]).args(&command[1..]).output().unwrap();
    let whole = l.lacking(&[]).is_empty();
    assert_eq!((o.status.code(), made.exists()), if whole { (Some(0), true) } else { (Some(126), false) });
}

#[test]
fn a_program_whose_files_were_changed_isnt_started() {
    let p = Place::new();
    let main = p.at("package/main");
    let list = format!("{}  main\n", wms_sandbox::digest(&std::fs::read(&main).unwrap()));
    std::fs::create_dir(p.at("package/META-INF")).unwrap();
    std::fs::write(p.at("package").join(wms_sandbox::DIGESTS), &list).unwrap();
    let files = Files { package: p.at("package"), list: wms_sandbox::digest(list.as_bytes()), native: None };
    let policy = Policy { files: Some(files), ..p.policy() };
    assert!(p.may(&policy, &["true"]));
    let mut bytes = std::fs::read(&main).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(&main, bytes).unwrap();
    let command = p.launcher.wrap(&policy, vec![s(&main).into(), "true".into()]);
    let o = Command::new(&command[0]).args(&command[1..]).output().unwrap();
    assert_eq!(o.status.code(), Some(wms_sandbox::DAMAGED));
}
