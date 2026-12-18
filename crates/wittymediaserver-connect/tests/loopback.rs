// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The helper and devices, as plain libp2p nodes on this computer's loopback address. Nothing here reaches the internet,
//! and nothing plays sound. The server's own HTTP listener is a few lines of TCP that remember what they were sent.
//!
//! The owner's WittyRelay is a test double that speaks the same framing (the program itself is a separate project with
//! its own tests; its crate isn't a dependency here, so that this workspace doesn't take its whole tree with it).

use std::time::{Duration, Instant};

use futures::{AsyncReadExt, AsyncWriteExt, StreamExt};
use libp2p::{
    Multiaddr, PeerId, StreamProtocol, SwarmBuilder, identify,
    identity::Keypair,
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
    node::{Handle, Node, NodeConfig},
    server,
    wire::{EnrolRequest, Offer, PROTO_HTTP, PROTO_REGISTER, PROTO_RELAY_INFO, RegisterRequest, RegisterResponse},
};
use wms_p2p::{
    Layers, Seed, codes,
    control::{
        Ask, Command, EnrolAnswer, Event, HelperSettings, Limits, RelayAsk, RelayKey, read_event, write_command,
    },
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
    done: tokio::task::JoinHandle<std::io::Result<()>>,
}

async fn start_helper(secret: &str, listen: bool) -> Run {
    let (input, theirs) = tokio::io::duplex(1 << 16);
    let (ours, output) = tokio::io::duplex(1 << 16);
    let options = server::Options {
        version: "test".into(),
        listen: listen.then(|| vec!["/ip4/127.0.0.1/tcp/0".parse().expect("address")]),
        local: true,
    };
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
    let mut run = Run { input, events, done };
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
                if let Event::Addrs(a) = event
                    && let Some(first) = a.addrs.iter().find(|a| a.contains("/127.0.0.1/tcp/"))
                {
                    return first.parse().expect("an address");
                }
            }
        }
        panic!("the helper never listened");
    }
}

fn device_node(byte: u8) -> (Node, Handle, PeerId) {
    let keypair = Keypair::ed25519_from_bytes([byte; 32]).expect("key");
    let id = keypair.public().to_peer_id();
    let node =
        Node::start(NodeConfig { keypair, listen: Vec::new(), layers: off(), static_relays: Vec::new(), local: true })
            .expect("a node");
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
    assert!(answer.is_empty(), "{}", String::from_utf8_lossy(&answer));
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
            server_name: "Home".into(),
            addrs: Vec::new(),
        }))
        .await;
    let response = shown.await.expect("joins").expect("an answer");
    assert!(response.ok && response.server_name == "Home" && !response.addrs.is_empty(), "{response:?}");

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
                server_name: String::new(),
                addrs: Vec::new(),
            };
            helper.send(&Command::Enrol(no)).await;
        }
        let response = shown.await.expect("joins").expect("an answer");
        assert_eq!(response.reason == "too-many-tries", n >= 4, "try {n}: {response:?}");
    }
    helper
        .wait_for(10, |e| if let Event::Counters(c) = e { (c.enrols_refused >= 1).then_some(()) } else { None })
        .await;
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
        .with_tcp(tcp::Config::default(), noise::Config::new, yamux::Config::default)
        .expect("tcp")
        .with_behaviour(|_| Double {
            relay: relay::Behaviour::new(id, relay::Config::default()),
            stream: streams,
            identify: identify::Behaviour::new(identify::Config::new("/test/1".into(), public)),
        })
        .expect("behaviour")
        .with_swarm_config(|c| c.with_idle_connection_timeout(Duration::from_secs(60)))
        .build();
    swarm.listen_on("/ip4/127.0.0.1/tcp/0".parse().expect("address")).expect("listens");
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

#[tokio::test]
async fn the_owners_relay_is_registered_with_first() {
    let (http, _seen) = tiny_http().await;
    let server_seed = seed_of(1);
    let (relay_addr, _relay_id, mut registered) = relay_double(RegisterResponse {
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
    s.own_relays = vec![RelayKey { addr: relay_addr.to_string(), key: "the-operators-key".into() }];
    let _addr = helper.up(s).await;

    let request = timeout(Duration::from_secs(20), registered.recv()).await.expect("in time").expect("a registration");
    assert_eq!((request.v, request.key.as_str(), request.name.as_str()), (1, "the-operators-key", "Home"));
    assert!(request.devices.contains(&seed_of(2).id()) && request.devices.contains(&seed_of(3).id()), "{request:?}");

    let state = helper
        .wait_for(30, |e| {
            if let Event::State(s) = e { s.own_relays.iter().any(|r| r.state == "ok").then(|| s.clone()) } else { None }
        })
        .await;
    assert_eq!(state.own_relays[0].addr, relay_addr.to_string());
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
    let (relay_addr, _, _registered) = relay_double(RegisterResponse {
        ok: false,
        reason: "key".into(),
        error: "This relay needs an access key from whoever runs it.".into(),
        ..RegisterResponse::default()
    })
    .await;
    let mut helper = start_helper("s", true).await;
    let mut s = settings(&seed_of(1), http, Vec::new());
    s.own_relays = vec![RelayKey { addr: relay_addr.to_string(), key: String::new() }];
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
async fn the_relay_check_and_the_connection_test_answer() {
    let (http, _seen) = tiny_http().await;
    let (relay_addr, _, _registered) = relay_double(RegisterResponse { ok: true, ..RegisterResponse::default() }).await;
    let mut helper = start_helper("s", true).await;
    helper.up(settings(&seed_of(1), http, Vec::new())).await;

    helper.send(&Command::RelayCheck(RelayAsk { reference: 11, addr: format!("wittyrelay://{relay_addr}") })).await;
    let checked = helper.wait_for(30, |e| if let Event::RelayChecked(c) = e { Some(c.clone()) } else { None }).await;
    assert!(checked.ok && checked.reference == 11, "{checked:?}");
    assert!(checked.allows.contains("4 Mbit/s") && checked.allows.contains("720p"), "{checked:?}");

    helper.send(&Command::RelayCheck(RelayAsk { reference: 12, addr: "nonsense".into() })).await;
    let bad = helper
        .wait_for(10, |e| if let Event::RelayChecked(c) = e { (c.reference == 12).then(|| c.clone()) } else { None })
        .await;
    assert!(!bad.ok && !bad.error.is_empty());

    helper.send(&Command::Test(Ask { reference: 21 })).await;
    let tested = helper.wait_for(90, |e| if let Event::Tested(t) = e { Some(t.clone()) } else { None }).await;
    assert_eq!(tested.reference, 21);
    assert!(tested.steps.iter().all(|s| s.state == "ok"), "{tested:?}");
    assert!(tested.steps.iter().any(|s| s.name == "A request"), "{tested:?}");
}
