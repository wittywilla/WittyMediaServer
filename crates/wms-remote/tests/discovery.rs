// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Finding the server on the home network: the UDP question, the setting, announcing and saying
//! goodbye, the answer limit, and sockets that hear nothing. Everything runs on 127.0.0.1.

#![allow(clippy::unwrap_used, clippy::type_complexity, clippy::assertions_on_constants)]

use std::{
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use tokio::{net::UdpSocket, sync::watch};
use wms_remote::{
    discovery::{
        Config, DEAF_AFTER, Ended, Info, LocalNet, MdnsConn, NetSlot, Service, UDP_LIMIT, UDP_QUESTION, ask, keep,
        reachable, reopen_wait, udp_reply,
    },
    settings::lan_discovery_on,
};

fn info() -> Info {
    Info {
        id: "0123456789abcdef0123456789abcdef".into(),
        name: "Home.Server".into(),
        version: "0.5.0".into(),
        api: 1,
        port: 9797,
        tls: false,
    }
}

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

#[test]
fn the_udp_question() {
    let home = ip("192.168.1.9");
    assert!(udp_reply(UDP_QUESTION.as_bytes(), home, &info()).is_some());
    assert!(udp_reply(UDP_QUESTION.as_bytes(), ip("8.8.8.8"), &info()).is_none(), "not the internet");
    assert!(udp_reply(UDP_QUESTION.as_bytes(), ip("127.0.0.1"), &info()).is_some());
    for q in ["", "WMS-DISCOVER/2", "WMS-DISCOVER/1x", "GET / HTTP/1.1"] {
        assert!(udp_reply(q.as_bytes(), home, &info()).is_none(), "{q:?}");
    }
}

#[test]
fn the_udp_answer_says_only_what_was_agreed() {
    let v: serde_json::Value =
        serde_json::from_slice(&udp_reply(UDP_QUESTION.as_bytes(), ip("192.168.1.9"), &info()).unwrap()).unwrap();
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["api", "id", "name", "port", "service", "tls", "version"]);
    assert_eq!(v["service"], "wittymediaserver");
}

#[test]
fn reachable_listen_addresses() {
    for (a, want) in [
        (":9797", true),
        ("0.0.0.0:9797", true),
        ("[::]:9797", true),
        ("192.168.1.2:80", true),
        ("127.0.0.1:9797", false),
        ("[::1]:9797", false),
        ("localhost:9797", false),
    ] {
        assert_eq!(reachable(a).0, want, "{a}");
    }
    assert_eq!(reachable("192.168.1.2:80").1, Some(ip("192.168.1.2")));
    assert_eq!(reachable("[::]:9797").1, None);
}

#[test]
fn reopen_waits_grow_then_hold() {
    let got: Vec<u64> = (0..7).map(|i| reopen_wait(i).as_secs()).collect();
    assert_eq!(got, [5, 10, 20, 40, 60, 60, 60]);
}

fn config(info: Info, enabled: Arc<Mutex<bool>>) -> Config {
    Config {
        info: Arc::new(move || info.clone()),
        enabled: Arc::new(move || *enabled.lock().unwrap()),
        bind: Some(Ipv4Addr::LOCALHOST),
        udp_port: 0,
        mdns: false,
    }
}

async fn until<F: FnMut() -> bool>(what: &str, mut f: F) {
    for _ in 0..250 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("gave up waiting for {what}");
}

/// The tray app asks the server on this computer where it is, whatever port that is. The setting
/// turns it off, and Refresh applies a change without a restart.
#[tokio::test]
async fn ask_local_follows_the_setting() {
    let on = Arc::new(Mutex::new(true));
    let svc = Service::spawn(config(Info { port: 8123, ..info() }, on.clone()));
    until("the UDP port", || svc.udp_addr().is_some()).await;
    let addr = svc.udp_addr().unwrap();
    assert_eq!(ask(addr, Duration::from_secs(3)).await, Some((8123, false)));
    *on.lock().unwrap() = false;
    svc.refresh();
    until("the port to close", || svc.udp_addr().is_none()).await;
    assert_eq!(ask(addr, Duration::from_millis(300)).await, None, "nobody's there");
    *on.lock().unwrap() = true;
    svc.refresh();
    until("the port to open again", || svc.udp_addr().is_some()).await;
    assert!(ask(svc.udp_addr().unwrap(), Duration::from_secs(3)).await.is_some());
    svc.stop().await;
}

#[tokio::test]
async fn the_setting_is_read_as_the_database_holds_it() {
    assert!(lan_discovery_on(None) && !lan_discovery_on(Some("0")));
}

#[tokio::test]
async fn at_most_forty_answers_per_window() {
    let svc = Service::spawn(config(info(), Arc::new(Mutex::new(true))));
    until("the UDP port", || svc.udp_addr().is_some()).await;
    let addr = svc.udp_addr().unwrap();
    let c = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    c.connect(addr).await.unwrap();
    for _ in 0..(UDP_LIMIT + 20) {
        c.send(UDP_QUESTION.as_bytes()).await.unwrap();
    }
    let mut got = 0;
    let mut buf = [0u8; 2048];
    while tokio::time::timeout(Duration::from_millis(400), c.recv(&mut buf)).await.is_ok_and(|r| r.is_ok()) {
        got += 1;
    }
    assert_eq!(got, UDP_LIMIT, "the rest are dropped");
    svc.stop().await;
}

// ------------------------------------------------- one network's socket, on loopback

fn net() -> LocalNet {
    LocalNet { name: "test".into(), nets: vec!["127.0.0.0/8".parse().unwrap()], addrs: vec![Ipv4Addr::LOCALHOST] }
}

/// A socket on loopback standing in for one network's: its "multicast" goes to `to`, or back to
/// itself when there is none, as with loopback on.
async fn conn(to: Option<SocketAddr>) -> MdnsConn {
    let s = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let group = to.unwrap_or_else(|| s.local_addr().unwrap());
    MdnsConn::with_socket(net(), s, group)
}

async fn sink() -> (UdpSocket, SocketAddr) {
    let s = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let a = s.local_addr().unwrap();
    (s, a)
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[tokio::test]
async fn announces_twice_answers_and_says_goodbye() {
    let (listener, to) = sink().await;
    let c = Arc::new(conn(Some(to)).await);
    let (stop, rx) = watch::channel(false);
    let serving = {
        let c = c.clone();
        tokio::spawn(async move { c.serve(&info(), rx, Duration::ZERO, false).await })
    };
    let mut buf = vec![0u8; 2000];
    for _ in 0..2 {
        let (n, _) = tokio::time::timeout(Duration::from_secs(3), listener.recv_from(&mut buf))
            .await
            .expect("an announcement")
            .unwrap();
        assert!(buf[2] & 0x80 != 0 && contains(&buf[..n], b"_wittymedia"), "a response about this service");
    }
    // A question from this network is answered, straight back when asked from an ordinary port.
    let asker = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut q = vec![0x12, 0x34, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for l in ["_wittymedia", "_tcp", "local"] {
        q.push(l.len() as u8);
        q.extend_from_slice(l.as_bytes());
    }
    q.extend_from_slice(&[0, 0, 12, 0, 1]);
    // The responder listens on its own socket; find where by asking the conn.
    asker.send_to(&q, c.local_addr()).await.unwrap();
    let (n, _) =
        tokio::time::timeout(Duration::from_secs(3), asker.recv_from(&mut buf)).await.expect("an answer").unwrap();
    assert_eq!(&buf[..2], &[0x12, 0x34]);
    assert!(n > 12);
    // Goodbye: the same records with no lifetime.
    c.goodbye(&info()).await;
    let (n, _) =
        tokio::time::timeout(Duration::from_secs(3), listener.recv_from(&mut buf)).await.expect("a goodbye").unwrap();
    assert!(contains(&buf[..n], b"_wittymedia"));
    stop.send(true).unwrap();
    assert_eq!(serving.await.unwrap(), Ended::Stopped);
}

#[tokio::test]
async fn a_deaf_socket_gives_up_only_when_told_to() {
    let (_keep, to) = sink().await;
    // Deaf: it sends into a sink and hears nothing.
    let (_stop_a, rx) = watch::channel(false);
    let c = conn(Some(to)).await;
    assert_eq!(c.serve(&info(), rx, Duration::from_millis(200), false).await, Ended::Deaf);
    // Hearing its own announcement it never does, and one told to wait doesn't either.
    for (name, c, deaf) in [
        ("hearing itself", conn(None).await, Duration::from_millis(200)),
        ("told to wait", conn(Some(to)).await, Duration::ZERO),
    ] {
        let (stop, rx) = watch::channel(false);
        let c = Arc::new(c);
        let t = {
            let c = c.clone();
            tokio::spawn(async move { c.serve(&info(), rx, deaf, false).await })
        };
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert!(!t.is_finished(), "{name}: gave up");
        stop.send(true).unwrap();
        assert_eq!(t.await.unwrap(), Ended::Stopped, "{name}");
    }
}

#[tokio::test]
async fn keep_opens_a_deaf_socket_again_until_one_hears() {
    let (_s, to) = sink().await;
    let opens = Arc::new(AtomicUsize::new(0));
    let waits: Arc<Mutex<Vec<u64>>> = Arc::default();
    let hearing = Arc::new(Mutex::new(Vec::new()));
    // Pre-build what open() hands out: one that fails, one deaf, one that hears.
    let again = conn(Some(to)).await;
    let ok = conn(None).await;
    let spare = Arc::new(Mutex::new(vec![ok, again]));
    let o = opens.clone();
    let h = hearing.clone();
    let open: Arc<dyn Fn(&LocalNet) -> io::Result<MdnsConn> + Send + Sync> = Arc::new(move |_| {
        let n = o.fetch_add(1, Ordering::SeqCst) + 1;
        if n == 1 {
            return Err(io::Error::other("not yet"));
        }
        let c = spare.lock().unwrap().pop().unwrap();
        h.lock().unwrap().push(n);
        Ok(c)
    });
    let w = waits.clone();
    let wait: Arc<dyn Fn(Duration) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send + Sync> =
        Arc::new(move |d| {
            w.lock().unwrap().push(d.as_secs());
            Box::pin(std::future::ready(()))
        });
    let first = conn(Some(to)).await;
    let slot = Arc::new(NetSlot::new(first));
    let (stop, rx) = watch::channel(false);
    let task = tokio::spawn(keep(slot.clone(), info(), rx, Duration::from_millis(300), open, wait));
    until("three opens", || opens.load(Ordering::SeqCst) == 3).await;
    tokio::time::sleep(Duration::from_millis(800)).await; // it stays with the one that hears
    assert!(!task.is_finished());
    stop.send(true).unwrap();
    task.await.unwrap();
    assert_eq!(opens.load(Ordering::SeqCst), 3);
    assert_eq!(*waits.lock().unwrap(), [5, 10, 20]);
    assert_eq!(hearing.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_quiet_network_is_fine_where_deaf_is_off() {
    if cfg!(target_os = "macos") {
        assert!(!DEAF_AFTER.is_zero());
        return;
    }
    assert_eq!(DEAF_AFTER, Duration::ZERO);
    let (_s, to) = sink().await;
    let opens = Arc::new(AtomicUsize::new(0));
    let o = opens.clone();
    let open: Arc<dyn Fn(&LocalNet) -> io::Result<MdnsConn> + Send + Sync> = Arc::new(move |_| {
        o.fetch_add(1, Ordering::SeqCst);
        Err(io::Error::other("no"))
    });
    let wait: Arc<dyn Fn(Duration) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send + Sync> =
        Arc::new(|_| Box::pin(std::future::pending()));
    let slot = Arc::new(NetSlot::new(conn(Some(to)).await));
    let (stop, rx) = watch::channel(false);
    let task = tokio::spawn(keep(slot, info(), rx, DEAF_AFTER, open, wait));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!task.is_finished(), "gave up on a quiet network");
    stop.send(true).unwrap();
    task.await.unwrap();
    assert_eq!(opens.load(Ordering::SeqCst), 0);
}
