// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The helper and devices, as plain libp2p nodes on this computer's loopback address. Nothing here reaches the internet,
//! and nothing plays sound. The server's own HTTP listener is a few lines of TCP that remember what they were sent.
//!
//! The owner's WittyRelay is a test double that speaks the same framing (the program itself is a separate project with
//! its own tests; its crate isn't a dependency here, so that this workspace doesn't take its whole tree with it).

// libp2p's NetworkBehaviour derive writes calls after ones that never return.
#![allow(unreachable_code)]

use std::time::{Duration, Instant};

use futures::{AsyncReadExt, AsyncWriteExt, StreamExt};
use libp2p::{
    Multiaddr, PeerId, StreamProtocol, SwarmBuilder, identify,
    identity::Keypair,
    kad,
    multiaddr::Protocol,
    noise, relay,
    swarm::{NetworkBehaviour, SwarmEvent},
    tcp, yamux,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt as _, BufReader, DuplexStream},
    net::TcpListener,
    sync::mpsc,
    time::timeout,
};
use wms_connect::{
    client::{self, Joined},
    frame::{REGISTER, SMALL, read_message, write_message},
    joiner,
    node::{Handle, Node, NodeConfig, RelayLimits},
    server,
    wire::{
        EnrolRequest, Offer, PROTO_HTTP, PROTO_REGISTER, PROTO_RELAY, PROTO_RELAY_INFO, RegisterRequest,
        RegisterResponse,
    },
};
use wms_p2p::{
    Layers, Seed, codes,
    control::{Ask, Command, EnrolAnswer, Event, HelperSettings, Limits, read_event, write_command},
};

fn off() -> Layers {
    Layers { dht: false, relay: false, hole_punch: false, port_map: false, ipv6: false }
}

fn settings(seed: &Seed, http_port: u16, devices: Vec<String>) -> HelperSettings {
    HelperSettings {
        key: seed.text(),
        id: seed.id(),
        name: "Home".into(),
        port: 0,
        http_port,
        layers: off(),
        devices_only: true,
        relay_kbps: 0,
        relay_for_others: false,
        share_kbps: 0,
        share_max_height: 0,
        static_relays: Vec::new(),
        own_relays: Vec::new(),
        devices,
        enrol_ids: Vec::new(),
        joins: Vec::new(),
        limits: Limits::STANDARD,
    }
}

/// A tiny HTTP server: answers every request with `hi`, and passes on the head of each it was sent.
async fn tiny_http() -> (u16, mpsc::UnboundedReceiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("binds");
    let port = listener.local_addr().expect("address").port();
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut got = Vec::new();
                let mut chunk = [0_u8; 1024];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match tokio::io::AsyncReadExt::read(&mut socket, &mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => got.extend_from_slice(&chunk[..n]),
                    }
                }
                let _ = tx.send(String::from_utf8_lossy(&got).into_owned());
                let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi").await;
            });
        }
    });
    (port, rx)
}

/// The helper in server mode, run in this process over pipes.
struct Run {
    input: DuplexStream,
    events: mpsc::UnboundedReceiver<Event>,
    /// Events read while waiting for something else, looked at first by the next wait.
    kept: std::collections::VecDeque<Event>,
    done: tokio::task::JoinHandle<std::io::Result<()>>,
}

async fn start_helper(secret: &str, listen: bool) -> Run {
    let options = server::Options {
        version: "test".into(),
        listen: listen.then(|| vec!["/ip4/127.0.0.1/tcp/0".parse().expect("address")]),
        local: true,
        bootstrap: Vec::new(),
    };
    start_helper_with(secret, options).await
}

async fn start_helper_with(secret: &str, options: server::Options) -> Run {
    let (input, theirs) = tokio::io::duplex(1 << 16);
    let (ours, output) = tokio::io::duplex(1 << 16);
    let done = tokio::spawn(server::run(BufReader::new(theirs), ours, options));
    let (tx, events) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut lines = BufReader::new(output).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Ok(event) = read_event(&line) {
                let _ = tx.send(event);
            }
        }
    });
    let mut run = Run { input, events, kept: std::collections::VecDeque::new(), done };
    run.input.write_all(format!("{secret}\n").as_bytes()).await.expect("secret");
    run
}

impl Run {
    async fn send(&mut self, command: &Command) {
        let line = write_command(command).expect("writes");
        self.input.write_all(format!("{line}\n").as_bytes()).await.expect("sends");
    }

    async fn maybe<T>(&mut self, seconds: u64, mut pick: impl FnMut(&Event) -> Option<T>) -> Option<T> {
        let mut seen = Vec::new();
        while let Some(event) = self.kept.pop_front() {
            if let Some(found) = pick(&event) {
                return Some(found);
            }
            seen.push(format!("{event:?}"));
        }
        let end = Instant::now() + Duration::from_secs(seconds);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match timeout(left, self.events.recv()).await {
                Ok(Some(event)) => {
                    if let Some(found) = pick(&event) {
                        return Some(found);
                    }
                    seen.push(format!("{event:?}"));
                }
                _ => {
                    eprintln!("not what was waited for, but seen meanwhile: {seen:#?}");
                    return None;
                }
            }
        }
    }

    async fn wait_for<T>(&mut self, seconds: u64, pick: impl FnMut(&Event) -> Option<T>) -> T {
        self.maybe(seconds, pick).await.expect("the helper never said what the test waited for")
    }

    /// Starts it with these settings and waits until it listens: its first address.
    async fn up(&mut self, settings: HelperSettings) -> Multiaddr {
        let id = settings.id.clone();
        self.send(&Command::Settings(Box::new(settings))).await;
        let ready = self.wait_for(20, |e| if let Event::Ready(r) = e { Some(r.clone()) } else { None }).await;
        assert_eq!(ready.id, id);
        for _ in 0..50 {
            self.send(&Command::Addrs).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
            while let Ok(event) = self.events.try_recv() {
                match event {
                    Event::Addrs(a) => {
                        if let Some(first) = a.addrs.iter().find(|a| a.contains("/127.0.0.1/tcp/")) {
                            return first.parse().expect("an address");
                        }
                    }
                    other => self.kept.push_back(other),
                }
            }
        }
        panic!("the helper never listened");
    }
}

fn device_node(byte: u8) -> (Node, Handle, PeerId) {
    let keypair = Keypair::ed25519_from_bytes([byte; 32]).expect("key");
    let id = keypair.public().to_peer_id();
    let node = Node::start(NodeConfig { local: true, ..NodeConfig::new(keypair, off()) }).expect("a node");
    let handle = node.handle();
    (node, handle, id)
}

fn seed_of(byte: u8) -> Seed {
    Seed::parse(&base64_of([byte; 32])).expect("a seed")
}

fn base64_of(bytes: [u8; 32]) -> String {
    use base64::{Engine, engine::general_purpose::STANDARD};
    STANDARD.encode(bytes)
}

async fn ask(handle: &Handle, server: PeerId, request: &str) -> Vec<u8> {
    let mut control = handle.control.clone();
    let mut stream = control.open_stream(server, StreamProtocol::new(PROTO_HTTP)).await.expect("a stream");
    // A device that is turned away may find the stream closed before it has written.
    let _ = stream.write_all(request.as_bytes()).await;
    let mut got = Vec::new();
    let _ = timeout(Duration::from_secs(10), stream.read_to_end(&mut got)).await;
    got
}

#[tokio::test]
async fn a_listed_device_reaches_the_server_with_the_three_headers() {
    let (http, mut seen) = tiny_http().await;
    let server_seed = seed_of(1);
    let server = server_seed.id().parse::<PeerId>().expect("an id");
    let (_node, device, device_id) = device_node(2);
    let mut helper = start_helper("per-start-secret", true).await;
    let addr = helper.up(settings(&server_seed, http, vec![device_id.to_string()])).await;
    client::connect(&device, server, &[addr], Duration::from_secs(10)).await.expect("connects");

    let answer = ask(
        &device,
        server,
        "GET /api/v2/me HTTP/1.1\r\nHost: x\r\nX-Witty-Device: forged\r\nX-Witty-Secret: guess\r\n\r\n",
    )
    .await;
    let answer = String::from_utf8_lossy(&answer).into_owned();
    assert!(answer.starts_with("HTTP/1.1 200") && answer.ends_with("hi"), "{answer}");
    let head = seen.recv().await.expect("the server was asked").to_lowercase();
    assert!(head.starts_with("get /api/v2/me http/1.1"), "{head}");
    assert!(head.contains("x-witty-secret: per-start-secret\r\n"), "{head}");
    assert!(head.contains(&format!("x-witty-device: {}\r\n", device_id.to_string().to_lowercase())), "{head}");
    assert!(head.contains("x-witty-path: local\r\n"), "{head}");
    assert!(!head.contains("forged") && !head.contains("guess"), "{head}");
    assert!(head.contains("connection: close"), "{head}");

    // The first connection of a listed device is told to the server, and the counts follow.
    let attempt = helper.wait_for(10, |e| if let Event::Attempt(a) = e { Some(a.clone()) } else { None }).await;
    assert!((attempt.kind.as_str(), attempt.ok, attempt.path.as_str()) == ("connect", true, "local"));
    let counters = helper
        .wait_for(10, |e| if let Event::Counters(c) = e { (c.streams_direct == 1).then_some(*c) } else { None })
        .await;
    assert_eq!(counters.refused_not_listed, 0);
}

#[tokio::test]
async fn a_device_that_is_not_listed_is_refused() {
    let (http, mut seen) = tiny_http().await;
    let server_seed = seed_of(1);
    let server = server_seed.id().parse::<PeerId>().expect("an id");
    let (_node, stranger, stranger_id) = device_node(3);
    let mut helper = start_helper("s", true).await;
    let addr = helper.up(settings(&server_seed, http, vec![seed_of(9).id()])).await;
    client::connect(&stranger, server, &[addr], Duration::from_secs(10)).await.expect("connects");

    let answer = ask(&stranger, server, "GET /api/v2/me HTTP/1.1\r\nHost: x\r\n\r\n").await;
    // It is told so by the helper itself: nothing of the server's is in the answer.
    let answer = String::from_utf8_lossy(&answer);
    assert!(
        answer.starts_with("HTTP/1.1 403") && answer.contains("X-Witty-Connect-Error: device_not_listed"),
        "{answer}"
    );
    assert!(timeout(Duration::from_millis(500), seen.recv()).await.is_err(), "the server was asked");
    let attempt = helper
        .wait_for(10, |e| if let Event::Attempt(a) = e { (a.code == "not-listed").then(|| a.clone()) } else { None })
        .await;
    assert_eq!(attempt.device, stranger_id.to_string());
    helper
        .wait_for(10, |e| if let Event::Counters(c) = e { (c.refused_not_listed == 1).then_some(()) } else { None })
        .await;

    // With the list turned off, anyone who knows the ID gets through to the server (which then asks them to sign in).
    let mut open = settings(&server_seed, http, Vec::new());
    open.devices_only = false;
    helper.send(&Command::Settings(Box::new(open))).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let answer = ask(&stranger, server, "GET /api/v2/health HTTP/1.1\r\nHost: x\r\n\r\n").await;
    assert!(String::from_utf8_lossy(&answer).starts_with("HTTP/1.1 200"));
}

#[tokio::test]
async fn a_device_taken_off_the_list_is_cut_off_at_once() {
    let (http, _seen) = tiny_http().await;
    let server_seed = seed_of(1);
    let server = server_seed.id().parse::<PeerId>().expect("an id");
    let (_node, device, device_id) = device_node(2);
    let mut helper = start_helper("s", true).await;
    let addr = helper.up(settings(&server_seed, http, vec![device_id.to_string()])).await;
    client::connect(&device, server, &[addr], Duration::from_secs(10)).await.expect("connects");
    assert!(device.status.path_of(&server).is_some());
    // An answer shows that the helper has the connection too: the device's end of one is up a moment earlier.
    let answer = ask(&device, server, "GET /api/v2/me HTTP/1.1\r\nHost: x\r\n\r\n").await;
    assert!(String::from_utf8_lossy(&answer).starts_with("HTTP/1.1 200"));
    helper.send(&Command::Settings(Box::new(settings(&server_seed, http, Vec::new())))).await;
    timeout(Duration::from_secs(3), async {
        while device.status.path_of(&server).is_some() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the connection was closed");
}

#[tokio::test]
async fn a_device_that_sends_nothing_is_cut_off() {
    let (http, _seen) = tiny_http().await;
    let server_seed = seed_of(1);
    let server = server_seed.id().parse::<PeerId>().expect("an id");
    let (_node, device, _) = device_node(4);
    let mut helper = start_helper("s", true).await;
    let mut s = settings(&server_seed, http, Vec::new());
    s.limits = Limits { enrol_secs: 1, join_secs: 1, ..Limits::STANDARD };
    let addr = helper.up(s).await;
    client::connect(&device, server, &[addr], Duration::from_secs(10)).await.expect("connects");

    // An invite's conversation that is started and never goes on: the helper stops waiting after the limit.
    let mut control = device.control.clone();
    let mut stream =
        control.open_stream(server, StreamProtocol::new("/wittymedia/enrol/1.0.0")).await.expect("a stream");
    let begun = Instant::now();
    let mut buffer = [0_u8; 16];
    let read = timeout(Duration::from_secs(8), stream.read(&mut buffer)).await.expect("it was cut off in time");
    assert!(matches!(read, Ok(0) | Err(_)), "{read:?}");
    assert!(
        begun.elapsed() >= Duration::from_millis(900) && begun.elapsed() < Duration::from_secs(5),
        "{:?}",
        begun.elapsed()
    );
}

#[tokio::test]
async fn an_invite_is_passed_to_the_server_and_its_answer_back() {
    let (http, _seen) = tiny_http().await;
    let server_seed = seed_of(1);
    let server = server_seed.id().parse::<PeerId>().expect("an id");
    let (_node, device, device_id) = device_node(5);
    let mut helper = start_helper("s", true).await;
    let addr = helper.up(settings(&server_seed, http, Vec::new())).await;
    client::connect(&device, server, &[addr], Duration::from_secs(10)).await.expect("connects");

    let request = EnrolRequest {
        v: 1,
        secret: "an-invite-secret-0123".into(),
        name: "Phone".into(),
        platform: "android".into(),
        ..EnrolRequest::default()
    };
    let shown = tokio::spawn({
        let device = device.clone();
        async move { client::enrol(&device, server, &request).await }
    });
    let event = helper.wait_for(10, |e| if let Event::Enrol(e) = e { Some(e.clone()) } else { None }).await;
    assert_eq!(
        (event.kind.as_str(), event.secret.as_str(), event.name.as_str()),
        ("invite", "an-invite-secret-0123", "Phone")
    );
    assert_eq!(event.id, device_id.to_string());
    assert!(!event.from.is_empty());
    helper
        .send(&Command::Enrol(EnrolAnswer {
            reference: event.reference,
            ok: true,
            reason: String::new(),
            error: String::new(),
            code: "ABCDEFGH".into(),
            server_name: "Home".into(),
            addrs: Vec::new(),
        }))
        .await;
    let response = shown.await.expect("joins").expect("an answer");
    assert!(response.ok && response.server_name == "Home" && !response.addrs.is_empty(), "{response:?}");
    assert_eq!(response.code, "ABCDEFGH", "what signs the device in arrives with its place on the list");

    // Too many tries from one key are refused by the helper itself, without bothering the server: the sixth within a
    // minute never becomes an event.
    for n in 0..6 {
        let again = EnrolRequest { v: 1, secret: format!("another-secret-{n:04}"), ..EnrolRequest::default() };
        let device = device.clone();
        let shown = tokio::spawn(async move { client::enrol(&device, server, &again).await });
        let asked = helper.maybe(3, |e| if let Event::Enrol(e) = e { Some(e.clone()) } else { None }).await;
        if let Some(e) = asked {
            let no = EnrolAnswer {
                reference: e.reference,
                ok: false,
                reason: "wrong".into(),
                error: "No.".into(),
                code: String::new(),
                server_name: String::new(),
                addrs: Vec::new(),
            };
            helper.send(&Command::Enrol(no)).await;
        }
        let response = shown.await.expect("joins").expect("an answer");
        assert_eq!(response.reason == "too-many-tries", n >= 4, "try {n}: {response:?}");
    }
}

#[tokio::test]
async fn a_code_is_proved_both_ways_before_the_server_hears_of_it() {
    let (http, _seen) = tiny_http().await;
    let server_seed = seed_of(1);
    let server = server_seed.id().parse::<PeerId>().expect("an id");
    let (_node, device, _) = device_node(6);
    let code = codes::clean("K7QM-2XHD").expect("a code");
    let keys = codes::keys(&code).expect("keys");
    let mut s = settings(&server_seed, http, Vec::new());
    s.joins = vec![wms_p2p::control::Join {
        find: keys.find.clone(),
        proof: keys.proof.clone(),
        enrol_id: "e".into(),
        expires_at: i64::MAX / 2,
    }];
    let mut helper = start_helper("s", true).await;
    let addr = helper.up(s).await;
    client::connect(&device, server, &[addr], Duration::from_secs(10)).await.expect("connects");

    // Somebody who doesn't know the code gets nowhere: the server's own proof doesn't fit theirs.
    let wrong = codes::keys(&codes::clean("0000-0000").expect("a code")).expect("keys");
    let wrong = codes::Keys { find: keys.find.clone(), proof: wrong.proof };
    assert_eq!(client::join_with(&device, server, &wrong, "Phone", "android", None).await, Joined::NotIt);

    let joined = tokio::spawn({
        let (device, keys) = (device.clone(), keys.clone());
        async move { client::join_with(&device, server, &keys, "TV", "apple", None).await }
    });
    let event = helper.wait_for(20, |e| if let Event::Enrol(e) = e { Some(e.clone()) } else { None }).await;
    assert_eq!((event.kind.as_str(), event.find.as_str(), event.proved), ("code", keys.find.as_str(), true));
    helper
        .send(&Command::Enrol(EnrolAnswer {
            reference: event.reference,
            ok: true,
            reason: String::new(),
            error: String::new(),
            code: "ABCDEFGH".into(),
            server_name: "Home".into(),
            addrs: Vec::new(),
        }))
        .await;
    match joined.await.expect("joins") {
        Joined::Done(r) => assert!(r.ok, "{r:?}"),
        other => panic!("{other:?}"),
    }
    // A code nobody waits for is refused before any proof.
    let unknown = codes::keys(&codes::clean("1234-5678").expect("a code")).expect("keys");
    assert_eq!(client::join_with(&device, server, &unknown, "TV", "apple", None).await, Joined::NotIt);
}

#[tokio::test]
async fn the_control_loop_follows_its_script() {
    // The secret, a line that isn't a command, settings with a key that isn't the server's, and the end.
    let script = format!(
        "a-secret\nnot json\n{}\n{{\"type\":\"quit\"}}\n",
        write_command(&Command::Settings(Box::new(HelperSettings {
            id: "12D3KooWwrong".into(),
            ..settings(&seed_of(1), 1, Vec::new())
        })))
        .expect("writes")
    );
    let (ours, mut output) = tokio::io::duplex(1 << 16);
    server::run(BufReader::new(script.as_bytes()), ours, server::Options { local: true, ..Default::default() })
        .await
        .expect("ends at quit");
    let mut text = String::new();
    tokio::io::AsyncReadExt::read_to_string(&mut output, &mut text).await.expect("reads");
    let events: Vec<Event> = text.lines().filter_map(|l| read_event(l).ok()).collect();
    assert_eq!(events.len(), 2, "{text}");
    assert!(matches!(&events[0], Event::Error(f) if !f.fatal));
    assert!(matches!(&events[1], Event::Error(f) if f.fatal && f.message.contains("key")), "{text}");

    // An input that ends is as good as quit, and an empty one is not even a start.
    server::run(BufReader::new(&b"secret\n"[..]), tokio::io::sink(), server::Options::default()).await.expect("ends");
    server::run(BufReader::new(&b""[..]), tokio::io::sink(), server::Options::default()).await.expect("ends");
}

#[tokio::test]
async fn the_helper_stops_when_its_input_closes() {
    let mut helper = start_helper("s", true).await;
    drop(std::mem::replace(&mut helper.input, tokio::io::duplex(1).0));
    let ended = timeout(Duration::from_secs(5), helper.done).await.expect("it ended");
    assert!(ended.expect("joins").is_ok());
}

// ---------------------------------------------------------------- the owner's WittyRelay, as a test double

#[derive(NetworkBehaviour)]
struct Double {
    relay: relay::Behaviour,
    stream: libp2p_stream::Behaviour,
    identify: identify::Behaviour,
}

/// A relay that takes registrations: `relay::Behaviour` passes circuits on, and the registration and relay-info streams
/// speak the same framing as the real one. It tells the test what each registration said.
async fn relay_double(answer: RegisterResponse) -> (Multiaddr, PeerId, mpsc::UnboundedReceiver<RegisterRequest>) {
    let keypair = Keypair::ed25519_from_bytes([8; 32]).expect("key");
    let id = keypair.public().to_peer_id();
    let streams = libp2p_stream::Behaviour::new();
    let mut control = streams.new_control();
    let public = keypair.public();
    let mut swarm = SwarmBuilder::with_existing_identity(keypair)
        .with_tokio()
        .with_other_transport(wittyrelay::quic::transport)
        .expect("quic")
        .with_behaviour(|_| Double {
            relay: relay::Behaviour::new(id, relay::Config::default()),
            stream: streams,
            identify: identify::Behaviour::new(identify::Config::new("/test/1".into(), public)),
        })
        .expect("behaviour")
        .with_swarm_config(|c| c.with_idle_connection_timeout(Duration::from_secs(60)))
        .build();
    swarm.listen_on("/ip4/127.0.0.1/udp/0/quic-v1".parse().expect("address")).expect("listens");
    let (tx, rx) = mpsc::unbounded_channel();
    let mut registrations = control.accept(StreamProtocol::new(PROTO_REGISTER)).expect("accepts");
    tokio::spawn(async move {
        while let Some((_, mut stream)) = registrations.next().await {
            if let Ok(request) = read_message::<_, RegisterRequest>(&mut stream, REGISTER).await {
                let _ = tx.send(request);
                let _ = write_message(&mut stream, &answer, SMALL).await;
            }
        }
    });
    let mut info = control.accept(StreamProtocol::new(PROTO_RELAY_INFO)).expect("accepts");
    tokio::spawn(async move {
        while let Some((_, mut stream)) = info.next().await {
            let offer = Offer { v: 1, access: "key".into(), kbps: 4000, max_height: 720, ..Offer::default() };
            let _ = write_message(&mut stream, &offer, SMALL).await;
        }
    });
    let mut listening = None;
    while listening.is_none() {
        if let SwarmEvent::NewListenAddr { address, .. } = swarm.select_next_some().await {
            listening = Some(address);
        }
    }
    let address = listening.expect("an address");
    // A relay hands out places only when it knows an address it can be reached at.
    swarm.add_external_address(address.clone());
    tokio::spawn(async move {
        loop {
            swarm.select_next_some().await;
        }
    });
    let address = address.with(Protocol::P2p(id));
    (address, id, rx)
}

/// The key in the codes these tests make, and the code of a relay on this computer.
const RELAY_KEY: [u8; 16] = [7; 16];
fn relay_code(addr: &Multiaddr, id: PeerId) -> String {
    use wittyrelay::code::{Place, RelayCode, relay_of};
    let port =
        addr.iter().find_map(|p| if let Protocol::Tcp(port) | Protocol::Udp(port) = p { Some(port) } else { None });
    let places = vec![Place::read("127.0.0.1").expect("an address")];
    let relay = relay_of(&id.to_string()).expect("an Ed25519 key");
    RelayCode { relay, key: RELAY_KEY, port: port.expect("a port"), places }.text()
}

#[tokio::test]
async fn the_owners_relay_is_registered_with_first() {
    let (http, _seen) = tiny_http().await;
    let server_seed = seed_of(1);
    let (relay_addr, relay_id, mut registered) = relay_double(RegisterResponse {
        ok: true,
        ttl_sec: 900,
        offer: Offer { v: 1, access: "key".into(), kbps: 4000, ..Offer::default() },
        ..RegisterResponse::default()
    })
    .await;
    let mut helper = start_helper("s", true).await;
    let mut s = settings(&server_seed, http, vec![seed_of(2).id()]);
    s.layers.relay = true;
    s.enrol_ids = vec![seed_of(3).id()];
    s.own_relays = vec![relay_code(&relay_addr, relay_id)];
    let _addr = helper.up(s).await;

    let request = timeout(Duration::from_secs(20), registered.recv()).await.expect("in time").expect("a registration");
    assert_eq!(
        (request.v, request.key.as_str(), request.name.as_str()),
        (1, wittyrelay::code::key_text(&RELAY_KEY).as_str(), "Home")
    );
    assert!(request.devices.contains(&seed_of(2).id()) && request.devices.contains(&seed_of(3).id()), "{request:?}");

    let state = helper
        .wait_for(30, |e| {
            if let Event::State(s) = e { s.own_relays.iter().any(|r| r.state == "ok").then(|| s.clone()) } else { None }
        })
        .await;
    assert_eq!(state.own_relays[0].id, relay_id.to_string());
    assert!(state.relays.iter().any(|r| r.community), "{state:?}");
    helper
        .wait_for(10, |e| {
            if let Event::Counters(c) = e {
                (c.registrations >= 1 && c.registrations_failed == 0).then_some(())
            } else {
                None
            }
        })
        .await;
}

#[tokio::test]
async fn a_relay_that_refuses_is_said_so() {
    let (http, _seen) = tiny_http().await;
    let (relay_addr, relay_id, _registered) = relay_double(RegisterResponse {
        ok: false,
        reason: "key".into(),
        error: "This relay needs an access key from whoever runs it.".into(),
        ..RegisterResponse::default()
    })
    .await;
    let mut helper = start_helper("s", true).await;
    let mut s = settings(&seed_of(1), http, Vec::new());
    s.own_relays = vec![relay_code(&relay_addr, relay_id)];
    helper.up(s).await;
    let state = helper
        .wait_for(30, |e| {
            if let Event::State(s) = e {
                s.own_relays.iter().any(|r| r.state == "fail").then(|| s.clone())
            } else {
                None
            }
        })
        .await;
    assert!(state.own_relays[0].error.contains("access key"), "{state:?}");
}

#[tokio::test]
async fn the_connection_test_answers() {
    let (http, _seen) = tiny_http().await;
    let mut helper = start_helper("s", true).await;
    helper.up(settings(&seed_of(1), http, Vec::new())).await;

    helper.send(&Command::Test(Ask { reference: 21 })).await;
    let tested = helper.wait_for(90, |e| if let Event::Tested(t) = e { Some(t.clone()) } else { None }).await;
    assert_eq!(tested.reference, 21);
    assert!(tested.steps.iter().all(|s| s.state == "ok"), "{tested:?}");
    assert!(tested.steps.iter().any(|s| s.name == "A request"), "{tested:?}");
}

// ---------------------------------------------------------------- relay_ready: the owner's relays hear first

#[tokio::test]
async fn an_answer_waits_until_the_owners_relays_have_the_new_list() {
    let (http, _seen) = tiny_http().await;
    let server_seed = seed_of(1);
    let server = server_seed.id().parse::<PeerId>().expect("an id");
    let (relay_addr, relay_id, mut registered) =
        relay_double(RegisterResponse { ok: true, ttl_sec: 900, ..RegisterResponse::default() }).await;
    let mut helper = start_helper("s", true).await;
    let mut s = settings(&server_seed, http, Vec::new());
    s.own_relays = vec![relay_code(&relay_addr, relay_id)];
    let addr = helper.up(s.clone()).await;
    timeout(Duration::from_secs(20), registered.recv()).await.expect("in time").expect("a registration");
    helper
        .wait_for(30, |e| {
            if let Event::State(s) = e { s.own_relays.iter().any(|r| r.state == "ok").then_some(()) } else { None }
        })
        .await;

    let (_node, device, device_id) = device_node(30);
    client::connect(&device, server, &[addr], Duration::from_secs(10)).await.expect("connects");
    let request = EnrolRequest { v: 1, secret: "an-invite-secret-4567".into(), ..EnrolRequest::default() };
    let shown = tokio::spawn({
        let device = device.clone();
        async move { client::enrol(&device, server, &request).await }
    });
    let event = helper.wait_for(10, |e| if let Event::Enrol(e) = e { Some(e.clone()) } else { None }).await;
    // As the server does it: the list with the device on it first, then the answer.
    s.devices = vec![device_id.to_string()];
    helper.send(&Command::Settings(Box::new(s))).await;
    helper
        .send(&Command::Enrol(EnrolAnswer {
            reference: event.reference,
            ok: true,
            reason: String::new(),
            error: String::new(),
            code: "ABCDEFGH".into(),
            server_name: "Home".into(),
            addrs: Vec::new(),
        }))
        .await;
    let again = timeout(Duration::from_secs(8), registered.recv()).await.expect("at once").expect("a registration");
    assert!(again.devices.contains(&device_id.to_string()), "{again:?}");
    let response = shown.await.expect("joins").expect("an answer");
    assert!(response.ok && response.relay_ready, "{response:?}");
}

// ---------------------------------------------------------------- lending this server as a relay

#[tokio::test]
async fn a_server_that_lends_holds_places_and_says_what_it_allows() {
    let (http, _seen) = tiny_http().await;
    let server_seed = seed_of(1);
    let server = server_seed.id().parse::<PeerId>().expect("an id");
    let mut helper = start_helper("s", true).await;
    let mut s = settings(&server_seed, http, Vec::new());
    s.layers.relay = true;
    s.relay_for_others = true;
    s.share_kbps = 3000;
    s.share_max_height = 720;
    let addr = helper.up(s).await;
    let state =
        helper.wait_for(20, |e| if let Event::State(s) = e { s.relay_service.then(|| s.clone()) } else { None }).await;
    assert!(state.offer.contains("3 Mbit/s") && state.offer.contains("720"), "{state:?}");

    // Another server, a stranger to this one, holds a place on it.
    let keypair = Keypair::ed25519_from_bytes([31; 32]).expect("key");
    let relays = Layers { relay: true, ..off() };
    let other = Node::start(NodeConfig {
        local: true,
        listen: vec!["/ip4/127.0.0.1/tcp/0".parse().expect("address")],
        ..NodeConfig::new(keypair, relays)
    })
    .expect("a node");
    let other = other.handle();
    other.reserve(addr.clone().with(Protocol::P2p(server)), server, Duration::from_secs(20)).await.expect("a place");

    let mut control = other.control.clone();
    let mut stream = control.open_stream(server, StreamProtocol::new(PROTO_RELAY_INFO)).await.expect("a stream");
    let offer: Offer = read_message(&mut stream, SMALL).await.expect("an offer");
    assert_eq!((offer.access.as_str(), offer.kbps, offer.total_kbps, offer.max_height), ("open", 3000, 3000, 720));
    let marker = control.open_stream(server, StreamProtocol::new(PROTO_RELAY)).await;
    assert!(marker.is_ok(), "the relay marker is served");
}

/// What passes through a server that lends its connection keeps to the speed its owner chose.
#[tokio::test]
async fn what_a_server_lends_is_no_faster_than_its_owner_chose() {
    const FILM: StreamProtocol = StreamProtocol::new("/wittytest/film/1.0.0");
    const BYTES: usize = 300_000;
    let listen = || vec!["/ip4/127.0.0.1/tcp/0".parse().expect("address")];
    let node = |key: u8, config: fn(NodeConfig) -> NodeConfig| {
        let keypair = Keypair::ed25519_from_bytes([key; 32]).expect("key");
        let config = config(NodeConfig { local: true, ..NodeConfig::new(keypair, Layers { relay: true, ..off() }) });
        Node::start(NodeConfig { listen: listen(), ..config }).expect("a node")
    };
    // 800 kbit/s is 100,000 bytes a second, two seconds of which go at once.
    let lending = node(41, |c| NodeConfig { relay_service: Some(RelayLimits::lending(800, 0)), ..c });
    let lender = lending.handle();
    let relay = lender.peer_id;
    let addr = loop {
        if let Some(addr) = lender.status.read(|s| s.listen.first().cloned()) {
            break addr.with(Protocol::P2p(relay));
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let home_node = node(42, |c| c);
    let home = home_node.handle();
    home.reserve(addr.clone(), relay, Duration::from_secs(20)).await.expect("a place");
    let mut incoming = home.control.clone().accept(FILM).expect("accepts");
    tokio::spawn(async move {
        while let Some((_, mut stream)) = incoming.next().await {
            let _ = stream.write_all(&vec![7; BYTES]).await;
            let _ = stream.close().await;
        }
    });

    let device_node = node(43, |c| c);
    let device = device_node.handle();
    client::connect(&device, home.peer_id, &[addr.with(Protocol::P2pCircuit)], Duration::from_secs(20))
        .await
        .expect("connects");
    let began = Instant::now();
    let mut stream = device.control.clone().open_stream(home.peer_id, FILM).await.expect("a stream");
    let mut film = Vec::new();
    timeout(Duration::from_secs(20), stream.read_to_end(&mut film)).await.expect("in time").expect("read");
    assert_eq!(film.len(), BYTES);
    assert!(began.elapsed() >= Duration::from_millis(700), "{:?}", began.elapsed());
}

#[tokio::test]
async fn a_device_that_only_a_relay_can_reach_is_served_and_said_to_be_relayed() {
    // One server lends itself, and another holds a place on it.
    let (http, _never) = tiny_http().await;
    let relay_seed = seed_of(1);
    let relay = relay_seed.id().parse::<PeerId>().expect("an id");
    let mut lender = start_helper("s", true).await;
    let mut s = settings(&relay_seed, http, Vec::new());
    s.layers.relay = true;
    s.relay_for_others = true;
    let relay_addr = lender.up(s).await.with(Protocol::P2p(relay));

    let (http, mut seen) = tiny_http().await;
    let server_seed = seed_of(3);
    let server = server_seed.id().parse::<PeerId>().expect("an id");
    let keypair = Keypair::ed25519_from_bytes([4; 32]).expect("key");
    let device_id = keypair.public().to_peer_id();
    let mut helper = start_helper("s", true).await;
    let mut s = settings(&server_seed, http, vec![device_id.to_string()]);
    s.layers.relay = true;
    s.relay_kbps = 1000;
    s.static_relays = vec![relay_addr.to_string()];
    helper.up(s).await;
    helper.wait_for(30, |e| if let Event::State(s) = e { (!s.relays.is_empty()).then_some(()) } else { None }).await;

    // The device knows only the way through the relay.
    let node = Node::start(NodeConfig { local: true, ..NodeConfig::new(keypair, Layers { relay: true, ..off() }) });
    let node = node.expect("a node");
    let device = node.handle();
    let way = relay_addr.with(Protocol::P2pCircuit);
    client::connect(&device, server, &[way], Duration::from_secs(20)).await.expect("connects");
    assert_eq!(device.status.path_of(&server), Some(("relayed", Some(relay))));

    let answer = ask(&device, server, "GET /api/v2/me HTTP/1.1\r\nHost: x\r\n\r\n").await;
    assert!(answer.starts_with(b"HTTP/1.1 200") && answer.ends_with(b"hi"), "{}", String::from_utf8_lossy(&answer));
    let head = seen.recv().await.expect("the server was asked").to_lowercase();
    assert!(head.contains("x-witty-path: relayed\r\n"), "{head}");
    let counters = helper
        .wait_for(10, |e| if let Event::Counters(c) = e { (c.relayed_bytes_sent > 0).then_some(*c) } else { None })
        .await;
    assert_eq!((counters.streams_relayed, counters.streams_direct), (1, 0));
    assert_eq!(counters.relayed_bytes_sent, answer.len() as u64);
}

// ---------------------------------------------------------------- the public address book, as a test double

#[derive(NetworkBehaviour)]
struct Book {
    kad: kad::Behaviour<kad::store::MemoryStore>,
    identify: identify::Behaviour,
}

/// An address book in server mode on loopback, under the tests' own protocol name. Like the public one it learns the
/// addresses of whoever it meets, though they are in client mode.
async fn address_book() -> Multiaddr {
    let keypair = Keypair::ed25519_from_bytes([40; 32]).expect("key");
    let id = keypair.public().to_peer_id();
    let public = keypair.public();
    let mut swarm = SwarmBuilder::with_existing_identity(keypair)
        .with_tokio()
        .with_tcp(tcp::Config::default(), noise::Config::new, yamux::Config::default)
        .expect("tcp")
        .with_behaviour(|_| {
            let config = kad::Config::new(StreamProtocol::new("/wittytest/kad/1.0.0"));
            let mut kad = kad::Behaviour::with_config(id, kad::store::MemoryStore::new(id), config);
            kad.set_mode(Some(kad::Mode::Server));
            Book { kad, identify: identify::Behaviour::new(identify::Config::new("/test/1".into(), public)) }
        })
        .expect("behaviour")
        .with_swarm_config(|c| c.with_idle_connection_timeout(Duration::from_secs(120)))
        .build();
    swarm.listen_on("/ip4/127.0.0.1/tcp/0".parse().expect("address")).expect("listens");
    let address = loop {
        if let SwarmEvent::NewListenAddr { address, .. } = swarm.select_next_some().await {
            break address;
        }
    };
    tokio::spawn(async move {
        loop {
            if let SwarmEvent::Behaviour(BookEvent::Identify(identify::Event::Received { peer_id, info, .. })) =
                swarm.select_next_some().await
            {
                for addr in info.listen_addrs.into_iter().filter(|a| a.to_string().contains("/127.0.0.1/")) {
                    swarm.behaviour_mut().kad.add_address(&peer_id, addr);
                }
            }
        }
    });
    address.with(Protocol::P2p(id))
}

fn dht_only() -> Layers {
    Layers { dht: true, ..off() }
}

async fn helper_in_the_book(book: &Multiaddr, s: HelperSettings) -> Run {
    let options = server::Options {
        version: "test".into(),
        listen: Some(vec!["/ip4/127.0.0.1/tcp/0".parse().expect("address")]),
        local: true,
        bootstrap: vec![book.clone()],
    };
    let mut helper = start_helper_with("s", options).await;
    helper.up(s).await;
    helper
}

#[tokio::test]
async fn a_server_is_found_by_its_id_alone() {
    let book = address_book().await;
    let (http, mut seen) = tiny_http().await;
    let server_seed = seed_of(1);
    let server = server_seed.id().parse::<PeerId>().expect("an id");
    let keypair = Keypair::ed25519_from_bytes([41; 32]).expect("key");
    let device_id = keypair.public().to_peer_id();
    let mut s = settings(&server_seed, http, vec![device_id.to_string()]);
    s.layers = dht_only();
    let _helper = helper_in_the_book(&book, s).await;
    let node = Node::start(NodeConfig {
        local: true,
        listen: vec!["/ip4/127.0.0.1/tcp/0".parse().expect("address")],
        bootstrap: vec![book],
        ..NodeConfig::new(keypair, dht_only())
    })
    .expect("a node");
    let device = node.handle();
    // No address and no relay: only the address book knows where the server is.
    let mut reached = Err(String::new());
    for _ in 0..6 {
        reached = client::connect_any(&device, server, &[], &[], Duration::from_secs(20)).await;
        if reached.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    reached.expect("found and reached");
    let answer = ask(&device, server, "GET /api/v2/me HTTP/1.1\r\nHost: x\r\n\r\n").await;
    assert!(String::from_utf8_lossy(&answer).ends_with("hi"));
    assert!(seen.recv().await.expect("asked").contains("/api/v2/me"));
}

/// Reads JSON lines from a pipe into a channel.
fn json_lines(output: DuplexStream) -> mpsc::UnboundedReceiver<serde_json::Value> {
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut lines = BufReader::new(output).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Ok(value) = serde_json::from_str(&line) {
                let _ = tx.send(value);
            }
        }
    });
    rx
}

async fn next_of(rx: &mut mpsc::UnboundedReceiver<serde_json::Value>, kind: &str, seconds: u64) -> serde_json::Value {
    let end = Instant::now() + Duration::from_secs(seconds);
    let mut seen = Vec::new();
    loop {
        match timeout(end.saturating_duration_since(Instant::now()), rx.recv()).await {
            Ok(Some(v)) if v["type"] == kind => return v,
            Ok(Some(v)) => seen.push(v),
            _ => panic!("no {kind} in time; seen: {seen:#?}"),
        }
    }
}

#[tokio::test]
async fn a_code_is_found_through_the_address_book_and_taken() {
    let book = address_book().await;
    let (http, _seen) = tiny_http().await;
    let server_seed = seed_of(1);
    let mut s = settings(&server_seed, http, Vec::new());
    s.layers = dht_only();
    let mut helper = helper_in_the_book(&book, s.clone()).await;

    let (mut input, theirs) = tokio::io::duplex(1 << 16);
    let (ours, output) = tokio::io::duplex(1 << 16);
    let mut out = json_lines(output);
    let options = joiner::JoinOptions { local: true, bootstrap: vec![book], ttl: Some(Duration::from_secs(120)) };
    let joining = tokio::spawn(joiner::run(BufReader::new(theirs), ours, options));
    let device = seed_of(42);
    let hello = serde_json::json!({ "key": device.text(), "name": "TV", "platform": "apple", "layers": dht_only() });
    input.write_all(format!("{hello}\n").as_bytes()).await.expect("writes");
    let shown = next_of(&mut out, "code", 20).await;
    let code = codes::clean(shown["code"].as_str().expect("a code")).expect("a code");
    let keys = codes::keys(&code).expect("keys");

    // The owner types the code in: the server waits for it.
    s.joins = vec![wms_p2p::control::Join {
        find: keys.find.clone(),
        proof: keys.proof.clone(),
        enrol_id: wms_p2p::identity::join_enrol_id(&codes::unhex(&keys.find).expect("hex")),
        expires_at: i64::MAX / 2,
    }];
    helper.send(&Command::Settings(Box::new(s))).await;
    let event = helper.wait_for(90, |e| if let Event::Enrol(e) = e { Some(e.clone()) } else { None }).await;
    assert_eq!((event.kind.as_str(), event.id.as_str(), event.proved), ("code", device.id().as_str(), true));
    helper
        .send(&Command::Enrol(EnrolAnswer {
            reference: event.reference,
            ok: true,
            reason: String::new(),
            error: String::new(),
            code: "ABCDEFGH".into(),
            server_name: "Home".into(),
            addrs: Vec::new(),
        }))
        .await;
    let joined = next_of(&mut out, "joined", 20).await;
    assert_eq!((joined["ok"].as_bool(), joined["serverId"].as_str()), (Some(true), Some(server_seed.id().as_str())));
    let ended = timeout(Duration::from_secs(5), joining).await.expect("it ended").expect("joins").expect("no error");
    assert_eq!(ended, 0);
}

#[tokio::test]
async fn join_wants_a_request_it_can_read() {
    let (ours, output) = tokio::io::duplex(1 << 16);
    let mut out = json_lines(output);
    let ended = joiner::run(BufReader::new(&b"not json\n"[..]), ours, joiner::JoinOptions::default()).await;
    assert_eq!(ended.expect("no error"), 2);
    assert!(next_of(&mut out, "error", 5).await["message"].as_str().is_some_and(|m| !m.is_empty()));

    // Given up when the app closes its input, and expired when nobody takes the code in time.
    let hello = format!("{}\n", serde_json::json!({ "key": seed_of(43).text(), "layers": dht_only() }));
    let local = || joiner::JoinOptions { local: true, ..Default::default() };
    let ended = joiner::run(BufReader::new(hello.as_bytes()), tokio::io::sink(), local()).await;
    assert_eq!(ended.expect("no error"), 0);
    let (_keep_open, theirs) = tokio::io::duplex(1 << 10);
    let (ours, output) = tokio::io::duplex(1 << 16);
    let mut out = json_lines(output);
    let short = joiner::JoinOptions { ttl: Some(Duration::from_secs(2)), ..local() };
    let mut input = BufReader::new(tokio::io::AsyncReadExt::chain(hello.as_bytes(), theirs));
    let ended = timeout(Duration::from_secs(60), joiner::run(&mut input, ours, short)).await.expect("in time");
    assert_eq!(ended.expect("no error"), 1);
    next_of(&mut out, "code", 5).await;
    assert_eq!(next_of(&mut out, "error", 5).await["message"], "expired");
}

// ---------------------------------------------------------------- client mode: the desktop app's connection

/// Sends one request to client mode's local port as it is written, and gives the whole answer.
async fn local_request(port: u16, request: &str) -> String {
    let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("connects");
    socket.write_all(request.as_bytes()).await.expect("writes");
    let mut got = Vec::new();
    let _ = timeout(Duration::from_secs(15), tokio::io::AsyncReadExt::read_to_end(&mut socket, &mut got)).await;
    String::from_utf8_lossy(&got).into_owned()
}

#[tokio::test]
async fn client_mode_carries_the_apps_requests_and_turns_others_away() {
    let (http, mut seen) = tiny_http().await;
    let server_seed = seed_of(1);
    let device = seed_of(50);
    let mut helper = start_helper("s", true).await;
    let addr = helper.up(settings(&server_seed, http, vec![device.id()])).await;

    let (mut input, theirs) = tokio::io::duplex(1 << 16);
    let (ours, output) = tokio::io::duplex(1 << 16);
    let mut out = json_lines(output);
    let options = client::ClientOptions { version: "test".into(), local: true, bootstrap: Vec::new() };
    let running = tokio::spawn(client::run(BufReader::new(theirs), ours, options));
    let hello = serde_json::json!({
        "key": device.text(),
        "server": server_seed.id(),
        "addrs": [addr.to_string()],
        "layers": off(),
    });
    input.write_all(format!("{hello}\n").as_bytes()).await.expect("writes");
    let ready = next_of(&mut out, "ready", 10).await;
    assert_eq!(ready["id"], device.id());
    let port = u16::try_from(ready["port"].as_u64().expect("a port")).expect("a port");
    let secret = ready["secret"].as_str().expect("a secret").to_owned();
    assert!(secret.len() >= 32);
    let state = next_of(&mut out, "state", 20).await;
    let state = if state["path"] == "connecting" { next_of(&mut out, "state", 30).await } else { state };
    assert_eq!(state["path"], "local", "{state}");
    let addrs = next_of(&mut out, "addrs", 10).await;
    assert!(addrs["addrs"].as_array().is_some_and(|a| !a.is_empty()), "{addrs}");

    // The app's own request: the secret is taken out before the server sees it.
    let answer = local_request(
        port,
        &format!("GET /api/v2/me HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Witty-Connect: {secret}\r\n\r\n"),
    )
    .await;
    assert!(answer.starts_with("HTTP/1.1 200") && answer.ends_with("hi"), "{answer}");
    let head = seen.recv().await.expect("the server was asked").to_lowercase();
    assert!(!head.contains(&secret.to_lowercase()) && !head.contains("x-witty-connect"), "{head}");
    assert!(head.contains(&format!("x-witty-device: {}", device.id().to_lowercase())), "{head}");

    // A web view's: the secret as a cookie, the other cookies kept; a name under .localhost is this computer too.
    let answer = local_request(
        port,
        &format!(
            "GET /a HTTP/1.1\r\nHost: home.localhost:{port}\r\nCookie: theme=dark; wittyconnect={secret}; lang=en\r\n\r\n"
        ),
    )
    .await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    let head = seen.recv().await.expect("the server was asked");
    assert!(head.contains("Cookie: theme=dark; lang=en\r\n") && !head.contains(&secret), "{head}");

    // Anyone else on this computer, and a page that points its own name at the port, are turned away.
    for request in [
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"),
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Witty-Connect: guess\r\n\r\n"),
        format!("GET / HTTP/1.1\r\nHost: attacker.example:{port}\r\nX-Witty-Connect: {secret}\r\n\r\n"),
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:1\r\nX-Witty-Connect: {secret}\r\n\r\n"),
    ] {
        let answer = local_request(port, &request).await;
        assert!(answer.starts_with("HTTP/1.1 403"), "{request}: {answer}");
    }
    assert!(timeout(Duration::from_millis(300), seen.recv()).await.is_err(), "the server was asked");

    // An invite is shown with the device's own key, and the answer comes back.
    input
        .write_all(
            b"{\"type\":\"enrol\",\"secret\":\"an-invite-secret-8901\",\"name\":\"Laptop\",\"platform\":\"desktop\"}\n",
        )
        .await
        .expect("writes");
    let event = helper.wait_for(30, |e| if let Event::Enrol(e) = e { Some(e.clone()) } else { None }).await;
    assert_eq!((event.id.as_str(), event.name.as_str()), (device.id().as_str(), "Laptop"));
    helper
        .send(&Command::Enrol(EnrolAnswer {
            reference: event.reference,
            ok: true,
            reason: String::new(),
            error: String::new(),
            code: "ABCDEFGH".into(),
            server_name: "Home".into(),
            addrs: Vec::new(),
        }))
        .await;
    let answered = next_of(&mut out, "enrol", 20).await;
    assert_eq!((answered["ok"].as_bool(), answered["serverName"].as_str()), (Some(true), Some("Home")));
    assert_eq!(answered["code"], "ABCDEFGH");
    assert_eq!(answered["relayReady"], true);

    input.write_all(b"{\"type\":\"quit\"}\n").await.expect("writes");
    let ended = timeout(Duration::from_secs(5), running).await.expect("it ended").expect("joins").expect("no error");
    assert_eq!(ended, 0);
}

#[tokio::test]
async fn client_mode_wants_a_hello_it_can_read() {
    for first in ["not json\n", "{\"key\":\"x\",\"server\":\"y\"}\n", ""] {
        let (ours, output) = tokio::io::duplex(1 << 16);
        let _out = json_lines(output);
        let ended = client::run(BufReader::new(first.as_bytes()), ours, client::ClientOptions::default()).await;
        assert_eq!(ended.expect("no error"), 2, "{first:?}");
    }
}

// ---------------------------------------------------------------- finding a community relay

/// A server in the address book that lends its connection, once it has said it does.
async fn lender_in_the_book(book: &Multiaddr, byte: u8, kbps: u32) -> Run {
    let (http, _never) = tiny_http().await;
    let mut s = settings(&seed_of(byte), http, Vec::new());
    s.layers = Layers { dht: true, relay: true, ..off() };
    s.relay_for_others = true;
    s.share_kbps = kbps;
    let mut lender = helper_in_the_book(book, s).await;
    lender.wait_for(20, |e| if let Event::State(s) = e { s.relay_service.then_some(()) } else { None }).await;
    lender
}

#[tokio::test]
async fn a_server_finds_a_community_relay_that_offers_enough_and_passes_over_one_that_does_not() {
    let book = address_book().await;
    let _slow = lender_in_the_book(&book, 51, 300).await;
    let _good = lender_in_the_book(&book, 52, 3000).await;
    let (http, _seen) = tiny_http().await;
    let mut s = settings(&seed_of(53), http, Vec::new());
    s.layers = Layers { dht: true, relay: true, ..off() };
    let mut helper = helper_in_the_book(&book, s).await;
    let state =
        helper.wait_for(60, |e| if let Event::State(s) = e { (!s.relays.is_empty()).then(|| s.clone()) } else { None });
    let state = state.await;
    let ids: Vec<&str> = state.relays.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, [seed_of(52).id()], "{state:?}");
    assert!(state.relays[0].community && state.relays[0].allows.contains("3 Mbit/s"), "{state:?}");
    // It keeps looking, and still doesn't take the slow one.
    let slow = seed_of(51).id();
    let taken = helper
        .maybe(4, |e| if let Event::State(s) = e { s.relays.iter().any(|r| r.id == slow).then_some(()) } else { None })
        .await;
    assert!(taken.is_none());
}

#[tokio::test]
async fn community_relays_are_left_alone_while_the_owners_own_relay_works() {
    let book = address_book().await;
    let _lender = lender_in_the_book(&book, 54, 3000).await;
    let answer = RegisterResponse { ok: true, ttl_sec: 900, ..RegisterResponse::default() };
    let (own, own_id, _registered) = relay_double(answer).await;
    let (http, _seen) = tiny_http().await;
    let mut s = settings(&seed_of(55), http, Vec::new());
    s.layers = Layers { dht: true, relay: true, ..off() };
    s.own_relays = vec![relay_code(&own, own_id)];
    let mut helper = helper_in_the_book(&book, s).await;
    helper
        .wait_for(30, |e| {
            if let Event::State(s) = e { s.own_relays.iter().any(|r| r.state == "ok").then_some(()) } else { None }
        })
        .await;
    // One found in the first moments is let go; after that only the owner's is held.
    tokio::time::sleep(Duration::from_secs(5)).await;
    let mut last = None;
    while let Ok(event) = helper.events.try_recv() {
        if let Event::State(s) = event {
            last = Some(s);
        }
    }
    if let Some(state) = last {
        let ids: Vec<&str> = state.relays.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, [own_id.to_string()], "{state:?}");
    }
}

#[tokio::test]
async fn a_device_comes_back_when_the_server_does_and_when_its_network_changes() {
    // The server's place stays the same through its restart, as a home's does.
    let port = TcpListener::bind("127.0.0.1:0").await.expect("binds").local_addr().expect("address").port();
    let at = |port: u16| server::Options {
        version: "test".into(),
        listen: Some(vec![format!("/ip4/127.0.0.1/tcp/{port}").parse().expect("address")]),
        local: true,
        bootstrap: Vec::new(),
    };
    let (http, _seen) = tiny_http().await;
    let device = seed_of(56);
    let mut helper = start_helper_with("s", at(port)).await;
    let addr = helper.up(settings(&seed_of(1), http, vec![device.id()])).await;

    let (mut input, theirs) = tokio::io::duplex(1 << 16);
    let (ours, output) = tokio::io::duplex(1 << 16);
    let mut out = json_lines(output);
    let options = client::ClientOptions { version: "test".into(), local: true, bootstrap: Vec::new() };
    let _running = tokio::spawn(client::run(BufReader::new(theirs), ours, options));
    let hello = serde_json::json!({
        "key": device.text(), "server": seed_of(1).id(), "addrs": [addr.to_string()], "layers": off(),
    });
    input.write_all(format!("{hello}\n").as_bytes()).await.expect("writes");
    path_is(&mut out, "local").await;
    // What to try first next time: where the server was reached.
    let known = next_of(&mut out, "addrs", 10).await;
    let known = known["addrs"].as_array().expect("a list").clone();
    assert!(known.len() <= 12 && known.iter().any(|a| a.as_str().is_some_and(|a| a.contains(&port.to_string()))));

    // And the app may ask for it.
    while out.try_recv().is_ok() {}
    input.write_all(b"{\"type\":\"addrs\"}\n").await.expect("writes");
    let asked = next_of(&mut out, "addrs", 10).await;
    assert!(asked["addrs"].as_array().is_some_and(|a| !a.is_empty()), "{asked}");

    // The server goes away, and the app is told so.
    helper.send(&Command::Quit).await;
    timeout(Duration::from_secs(10), helper.done).await.expect("it ended").expect("joins").expect("no error");
    path_is(&mut out, "offline").await;

    // It comes back. The device moving to another network doesn't wait for the next try.
    let mut helper = start_helper_with("s", at(port)).await;
    helper.up(settings(&seed_of(1), http, vec![device.id()])).await;
    input.write_all(b"{\"type\":\"networkChanged\"}\n").await.expect("writes");
    path_is(&mut out, "local").await;
}

/// Waits until the app is told that the way to the server is this one.
async fn path_is(rx: &mut mpsc::UnboundedReceiver<serde_json::Value>, path: &str) {
    loop {
        if next_of(rx, "state", 60).await["path"] == path {
            return;
        }
    }
}
