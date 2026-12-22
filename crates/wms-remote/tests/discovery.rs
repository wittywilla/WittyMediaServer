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
        Config, DEAF_AFTER, Ended, Info, LocalNet, MdnsConn, NetSlot, Network, Open, Service, UDP_LIMIT, UDP_QUESTION,
        ask, keep, local_nets, reachable, reopen_wait, udp_reply,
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
        network: None,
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

// ------------------------------------------------- what is sent, read back

/// One packet read back: the type and lifetime of each answer and each extra record.
struct Packet {
    id: u16,
    answers: Vec<(u16, u32)>,
    extra: Vec<(u16, u32)>,
}

fn name_end(b: &[u8], mut at: usize) -> usize {
    loop {
        match b[at] {
            0 => return at + 1,
            l if l & 0xc0 == 0xc0 => return at + 2,
            l => at += 1 + usize::from(l),
        }
    }
}

fn read_packet(b: &[u8]) -> Packet {
    let count = |at: usize| usize::from(u16::from_be_bytes([b[at], b[at + 1]]));
    let mut at = 12;
    for _ in 0..count(4) {
        at = name_end(b, at) + 4;
    }
    let mut records = |n: usize| {
        let mut out = Vec::new();
        for _ in 0..n {
            let n = name_end(b, at);
            let typ = u16::from_be_bytes([b[n], b[n + 1]]);
            let ttl = u32::from_be_bytes([b[n + 4], b[n + 5], b[n + 6], b[n + 7]]);
            at = n + 10 + usize::from(u16::from_be_bytes([b[n + 8], b[n + 9]]));
            out.push((typ, ttl));
        }
        out
    };
    let answers = records(count(6));
    let _ = records(count(8));
    let extra = records(count(10));
    Packet { id: u16::from_be_bytes([b[0], b[1]]), answers, extra }
}

fn browse_question(id: u16, class: u16) -> Vec<u8> {
    let mut q = id.to_be_bytes().to_vec();
    q.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    for l in ["_wittymedia", "_tcp", "local"] {
        q.push(l.len() as u8);
        q.extend_from_slice(l.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&[0, 12]);
    q.extend_from_slice(&class.to_be_bytes());
    q
}

const PTR: u16 = 12;
const TXT: u16 = 16;
const A: u16 = 1;
const SRV: u16 = 33;

/// A browser asks with the unicast-response bit set, as the apps do, and the answer comes straight back to it:
/// the pointer, and with it the service, the text and the address, and nothing goes to the group.
#[tokio::test]
async fn a_unicast_question_gets_a_unicast_answer_with_everything() {
    let (listener, to) = sink().await;
    let c = Arc::new(conn(Some(to)).await);
    let (stop, rx) = watch::channel(false);
    let serving = {
        let c = c.clone();
        tokio::spawn(async move { c.serve(&info(), rx, Duration::ZERO, false).await })
    };
    let mut buf = vec![0u8; 2000];
    for _ in 0..2 {
        tokio::time::timeout(Duration::from_secs(3), listener.recv_from(&mut buf))
            .await
            .expect("an announcement")
            .unwrap();
    }
    let asker = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    asker.send_to(&browse_question(0x4242, 0x8001), c.local_addr()).await.unwrap();
    let (n, from) =
        tokio::time::timeout(Duration::from_secs(3), asker.recv_from(&mut buf)).await.expect("an answer").unwrap();
    assert_eq!(from, c.local_addr());
    let got = &buf[..n];
    let p = read_packet(got);
    assert_eq!(p.id, 0x4242, "a plain DNS asker gets its own question number back");
    assert_eq!(p.answers.iter().map(|r| r.0).collect::<Vec<_>>(), [PTR]);
    let mut extra: Vec<u16> = p.extra.iter().map(|r| r.0).collect();
    extra.sort_unstable();
    assert_eq!(extra, [A, TXT, SRV], "the service, its text and its address come with the pointer");
    // The text says the ID and the name, as the apps read them, and the address is this network's.
    assert!(contains(got, b"id=0123456789abcdef0123456789abcdef"));
    assert!(contains(got, b"name=Home.Server"));
    assert!(contains(got, &[127, 0, 0, 1]));
    // It went to the asker only.
    let again = tokio::time::timeout(Duration::from_millis(300), listener.recv_from(&mut buf)).await;
    assert!(again.is_err(), "nothing was said to the group");
    stop.send(true).unwrap();
    assert_eq!(serving.await.unwrap(), Ended::Stopped);
}

/// Turning the setting off says goodbye on the network and stops answering; turning it on announces again, and
/// stopping the server says goodbye once more.
#[tokio::test]
async fn turning_the_setting_off_says_goodbye_and_stops_answering() {
    let (listener, to) = sink().await;
    let opened: Arc<Mutex<Vec<SocketAddr>>> = Arc::default();
    let open: Open = {
        let opened = opened.clone();
        Arc::new(move |n: &LocalNet| {
            let s = std::net::UdpSocket::bind("127.0.0.1:0")?;
            s.set_nonblocking(true)?;
            let s = UdpSocket::from_std(s)?;
            opened.lock().unwrap().push(s.local_addr()?);
            Ok(MdnsConn::with_socket(n.clone(), s, to))
        })
    };
    let on = Arc::new(Mutex::new(true));
    let mut cfg = config(info(), on.clone());
    cfg.network = Some(Network { nets: Arc::new(|| vec![net()]), open });
    let svc = Service::spawn(cfg);
    let mut buf = vec![0u8; 2000];
    let next = |what: &'static str| {
        let listener = &listener;
        let mut buf = vec![0u8; 2000];
        async move {
            let (n, _) =
                tokio::time::timeout(Duration::from_secs(5), listener.recv_from(&mut buf)).await.expect(what).unwrap();
            read_packet(&buf[..n])
        }
    };
    for _ in 0..2 {
        let p = next("an announcement").await;
        assert!(p.answers.iter().all(|r| r.1 > 0) && !p.answers.is_empty());
    }
    *on.lock().unwrap() = false;
    svc.refresh();
    let bye = next("a goodbye").await;
    assert!(!bye.answers.is_empty() && bye.answers.iter().all(|r| r.1 == 0), "the same records with no lifetime");
    // Nobody answers on the network's socket any more.
    let asker = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let was = opened.lock().unwrap()[0];
    asker.send_to(&browse_question(1, 0x8001), was).await.unwrap();
    let heard = tokio::time::timeout(Duration::from_millis(400), asker.recv_from(&mut buf)).await;
    assert!(!matches!(heard, Ok(Ok(_))), "it answered after being turned off");
    // On again: it announces again, and stopping says goodbye.
    *on.lock().unwrap() = true;
    svc.refresh();
    assert!(next("an announcement again").await.answers.iter().all(|r| r.1 > 0));
    let _ = next("the second announcement").await;
    svc.stop().await;
    let bye = next("a goodbye at stop").await;
    assert!(bye.answers.iter().all(|r| r.1 == 0));
}

/// A server that answers on this computer only is never announced: there is no network to announce on.
#[test]
fn nothing_is_announced_when_the_server_listens_on_loopback_only() {
    for listen in ["127.0.0.1:9797", "[::1]:9797", "localhost:9797"] {
        assert!(!reachable(listen).0, "{listen}");
    }
    assert!(local_nets(Some(Ipv4Addr::LOCALHOST)).is_empty(), "loopback is not a network to announce on");
}
