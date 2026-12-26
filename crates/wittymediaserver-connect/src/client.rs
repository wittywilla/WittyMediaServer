// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The device's side: connecting to a server, showing it an invite or a code, and (client mode, for the desktop app)
//! keeping a connection and a local port that carries HTTP to it.

use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    task::{Context, Poll},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use futures::{
    FutureExt, StreamExt,
    io::{AsyncReadExt, AsyncWriteExt},
    stream::FuturesUnordered,
};
use libp2p::{Multiaddr, PeerId, StreamProtocol, identity::Keypair, multiaddr::Protocol};
use libp2p_stream::Stream;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt as _, ReadBuf},
    net::TcpListener,
    sync::{Notify, mpsc, watch},
    time::{sleep, sleep_until, timeout},
};
use tokio_util::compat::FuturesAsyncReadCompatExt;
use wms_p2p::{
    Layers, Seed,
    codes::{self, Keys},
    control::PROTOCOL,
    identity,
};

use crate::{
    frame::{SMALL, read_message, write_message},
    node::{Handle, Node, NodeConfig},
    slow::{Judge, Meter, Turn, WINDOW},
    wire::{
        EnrolRequest, EnrolResponse, JoinAnswer, JoinChallenge, JoinHello, NONCE_LEN, Offer, PROTO_ENROL, PROTO_HTTP,
        PROTO_JOIN, PROTO_RELAY_INFO, PROTO_WHERE, Where, join_proof,
    },
};

/// The address with the peer's ID at its end, as a dial needs it.
pub fn with_peer(addr: &Multiaddr, peer: PeerId) -> Multiaddr {
    match addr.iter().last() {
        Some(Protocol::P2p(id)) if id == peer => addr.clone(),
        _ => addr.clone().with(Protocol::P2p(peer)),
    }
}

/// Connects to a server at the first of these addresses that answers. `wait` is the most it takes in all.
pub async fn connect(handle: &Handle, server: PeerId, hints: &[Multiaddr], wait: Duration) -> Result<(), String> {
    connect_any(handle, server, hints, &[], wait).await
}

/// The server's address through each of these relays (each ending in `/p2p/` and the relay's ID).
pub fn circuits(relays: &[Multiaddr], server: PeerId) -> Vec<Multiaddr> {
    relays
        .iter()
        .filter(|r| crate::node::last_peer(r).is_some())
        .map(|r| r.clone().with(Protocol::P2pCircuit).with(Protocol::P2p(server)))
        .collect()
}

/// How long one round of the ways already known may take, and the pause before the next.
const ROUND: Duration = Duration::from_secs(12);
const PAUSE: Duration = Duration::from_secs(2);
/// How long the ways already known go alone before the public address book is asked too.
const BOOK_AFTER: Duration = Duration::from_secs(2);

/// Connects to a server the way an app does: at the addresses it was given and through its relays, again and again,
/// and at what the public address book says (when that is on) at the same time. It gives up when the book knows no
/// way either and the ways known have each had their turn. `wait` is the most it takes in all.
pub async fn connect_any(
    handle: &Handle,
    server: PeerId,
    hints: &[Multiaddr],
    relays: &[Multiaddr],
    wait: Duration,
) -> Result<(), String> {
    if handle.status.path_of(&server).is_some() {
        return Ok(());
    }
    let known: Vec<Multiaddr> = hints.iter().cloned().chain(circuits(relays, server)).collect();
    let given = async |first: bool| {
        if !first {
            sleep(PAUSE).await;
        }
        dial_ways(handle, server, &known, ROUND).await
    };
    let book = async {
        if !known.is_empty() {
            sleep(BOOK_AFTER).await;
        }
        let found = handle.find_peer(server, Duration::from_secs(30)).await;
        if found.is_empty() {
            return Err("it wasn't found in the public address book".to_owned());
        }
        dial_ways(handle, server, &found, Duration::from_secs(15)).await
    };
    let search = async {
        let mut round = Box::pin(given(true));
        let mut book = std::pin::pin!(book);
        let (mut asked, mut why) = (false, String::new());
        loop {
            tokio::select! {
                tried = &mut round => match tried {
                    Ok(()) => return Ok(()),
                    Err(e) => {
                        tell(&mut why, e);
                        if asked {
                            return Err(if why.is_empty() { "no address is known for the server yet".to_owned() } else { why });
                        }
                        round = Box::pin(given(false));
                    }
                },
                found = &mut book, if !asked => match found {
                    Ok(()) => return Ok(()),
                    Err(e) => {
                        asked = true;
                        if why.is_empty() {
                            why = e;
                        }
                    }
                },
            }
        }
    };
    timeout(wait, search).await.unwrap_or_else(|_| Err("it wasn't found in time".into()))
}

/// Keeps the reason that says the most: a relay's refusal stays over an address that didn't answer.
fn tell(last: &mut String, why: String) {
    if !why.is_empty() && last != crate::node::TURNED_AWAY {
        *last = why;
    }
}

/// How much of a start QUIC gets before TLS and TCP are tried beside it. A film over TCP crawls on a line that loses a
/// packet now and then, as mobile ones do, and a straight connection is made far more often from the address a relay saw
/// over UDP.
const QUIC_FIRST: Duration = Duration::from_millis(250);

/// Connects to a relay or a server at whichever of its addresses answers.
pub async fn quic_first(handle: &Handle, peer: PeerId, at: &[Multiaddr], wait: Duration) -> Result<(), String> {
    let (quic, rest): (Vec<_>, Vec<_>) =
        at.iter().cloned().partition(|a| a.iter().any(|p| matches!(p, Protocol::QuicV1)));
    if quic.is_empty() || rest.is_empty() {
        return handle.dial_any(at.to_vec(), peer, wait).await;
    }
    let mut first = std::pin::pin!(handle.dial_any(quic, peer, wait));
    let head = timeout(QUIC_FIRST, &mut first).await;
    if let Ok(Ok(())) = head {
        return Ok(());
    }
    let mut second = std::pin::pin!(handle.dial_any(rest, peer, wait));
    if head.is_ok() {
        // UDP is refused here: there is nothing to wait for on it.
        return second.await;
    }
    tokio::select! {
        done = &mut first => match done {
            Ok(()) => Ok(()),
            Err(_) => second.await,
        },
        done = &mut second => match done {
            Ok(()) => Ok(()),
            Err(_) => first.await,
        },
    }
}

/// How long a relay that says no, or nothing, is asked again within one round. When a relay or the server's network has
/// just started again, the device is often there a moment before the server.
const AGAIN_FOR: Duration = Duration::from_secs(5);

/// Tries every way in the list at once and keeps the first that gets through. A relay is connected to first, at
/// whichever of its addresses answers, and the server is then asked for through it: libp2p keeps only one such asking
/// at a time for a relay it isn't connected to yet.
async fn dial_ways(handle: &Handle, server: PeerId, list: &[Multiaddr], wait: Duration) -> Result<(), String> {
    // A dial made before the listeners are up leaves from another port than a hole is later punched from.
    let _ = timeout(Duration::from_secs(1), async {
        while handle.status.read(|s| s.listen.is_empty()) {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    let mut straight = Vec::new();
    let mut relays: Vec<(PeerId, Vec<Multiaddr>)> = Vec::new();
    for addr in list {
        let Some(relay) = crate::node::relay_of(addr) else {
            straight.push(with_peer(addr, server));
            continue;
        };
        let at = addr.iter().take_while(|p| !matches!(p, Protocol::P2p(_))).collect::<Multiaddr>();
        let at = with_peer(&at, relay);
        match relays.iter_mut().find(|(r, _)| *r == relay) {
            Some((_, known)) if !known.contains(&at) => known.push(at),
            Some(_) => {}
            None => relays.push((relay, vec![at])),
        }
    }
    let mut ways: FuturesUnordered<_> = relays
        .into_iter()
        .map(|(relay, at)| {
            async move {
                let (from, mut pause) = (tokio::time::Instant::now(), Duration::from_millis(300));
                loop {
                    let through = async {
                        quic_first(handle, relay, &at, wait).await?;
                        handle.dial(with_peer(&at[0].clone().with(Protocol::P2pCircuit), server), server, wait).await
                    };
                    match through.await {
                        Err(_) if from.elapsed() + pause < AGAIN_FOR => sleep(pause).await,
                        done => return done,
                    }
                    pause *= 2;
                }
            }
            .boxed()
        })
        .collect();
    if !straight.is_empty() {
        let straight = async move { quic_first(handle, server, &straight, wait).await };
        ways.push(straight.boxed());
    }
    let mut last = String::new();
    while let Some(way) = ways.next().await {
        match way {
            Ok(()) => return Ok(()),
            Err(e) => tell(&mut last, e),
        }
    }
    Err(last)
}

/// Asks the server where it can be found now. Its home's address changes, and relays come and go: a device that only
/// kept what it was given once would lose it one day.
async fn ask_where(handle: &Handle, server: PeerId) -> Option<Vec<Multiaddr>> {
    let mut control = handle.control.clone();
    let ask = async {
        let mut stream = control.open_stream(server, StreamProtocol::new(PROTO_WHERE)).await.ok()?;
        read_message::<_, Where>(&mut stream, SMALL).await.ok()
    };
    let said = timeout(Duration::from_secs(10), ask).await.ok()??;
    Some(parse_addrs(&said.addrs)).filter(|a| !a.is_empty())
}

/// A stream from the server that remembers when something last came.
struct Heard<S> {
    stream: S,
    at: Arc<Mutex<tokio::time::Instant>>,
    again: Arc<Notify>,
    /// Since when it is waited for.
    waits: Option<tokio::time::Instant>,
    /// Its own, and that of all requests.
    meters: [Arc<Meter>; 2],
}

impl<S: AsyncRead + Unpin> AsyncRead for Heard<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let read = Pin::new(&mut self.stream).poll_read(cx, buf);
        if read.is_pending() {
            self.waits.get_or_insert_with(tokio::time::Instant::now);
        } else {
            let waited = self.waits.take().map_or(Duration::ZERO, |since| since.elapsed());
            for meter in &self.meters {
                meter.came(buf.filled().len() - before, waited);
            }
            *self.at.lock().unwrap_or_else(PoisonError::into_inner) = tokio::time::Instant::now();
            self.again.notify_waiters();
        }
        read
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Heard<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

/// How long an open request may bring nothing before the connection itself is asked.
const QUIET: Duration = Duration::from_millis(1500);

/// Raises a doubt each time a request goes quiet. Many are quiet for good reasons: one doubt for each silence.
async fn doubt_when_quiet(at: Arc<Mutex<tokio::time::Instant>>, again: Arc<Notify>, doubt: &Notify) {
    loop {
        let due = *at.lock().unwrap_or_else(PoisonError::into_inner) + QUIET;
        if tokio::time::Instant::now() < due {
            sleep_until(due).await;
            continue;
        }
        let more = again.notified();
        doubt.notify_one();
        more.await;
    }
}

/// Asks the server for a sign of life when there is a doubt, and gives the connection up when none comes: its home got
/// another address, or something between stopped. libp2p would find out as well, some fifteen seconds later.
async fn check_life(handle: Handle, server: PeerId, doubt: Arc<Notify>) {
    loop {
        doubt.notified().await;
        let Some((_, through)) = handle.status.path_of(&server) else { continue };
        let second = async {
            sleep(Duration::from_millis(1000)).await;
            ask_where(&handle, server).await
        };
        let alive = async {
            let (first, second) = (ask_where(&handle, server), second);
            tokio::pin!(first, second);
            tokio::select! {
                Some(_) = &mut first => {}
                Some(_) = &mut second => {}
                else => std::future::pending::<()>().await,
            }
        };
        if timeout(Duration::from_millis(2500), alive).await.is_err() {
            handle.disconnect(server);
            if let Some(relay) = through {
                handle.disconnect(relay);
            }
        }
        // However many requests are quiet, one question at a time.
        sleep(Duration::from_secs(1)).await;
    }
}

/// Sends one request to the server's HTTP and reads its status code. A way to know the whole path works.
pub async fn probe(stream: &mut Stream, path: &str) -> io::Result<u16> {
    let request = format!("GET {path} HTTP/1.1\r\nHost: server\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await?;
    stream.flush().await?;
    let mut line = Vec::new();
    let mut byte = [0_u8; 1];
    while line.len() < 256 {
        if stream.read(&mut byte).await? == 0 {
            break;
        }
        if byte[0] == b'\n' {
            break;
        }
        line.push(byte[0]);
    }
    let text = String::from_utf8_lossy(&line).into_owned();
    text.split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "the answer wasn't HTTP"))
}

/// Shows the server an invite. The answer is the server's, yes or no, in its own words.
pub async fn enrol(handle: &Handle, server: PeerId, request: &EnrolRequest) -> Result<EnrolResponse, String> {
    let mut control = handle.control.clone();
    let talk = async {
        let mut stream = control
            .open_stream(server, StreamProtocol::new(PROTO_ENROL))
            .await
            .map_err(|_| "that isn't a server that takes invites".to_owned())?;
        write_message(&mut stream, request, SMALL)
            .await
            .map_err(|_| "the connection to the server broke off".to_owned())?;
        let response = read_message::<_, EnrolResponse>(&mut stream, SMALL)
            .await
            .map_err(|_| "the server didn't answer".to_owned())?;
        let _ = stream.close().await;
        Ok(response)
    };
    timeout(Duration::from_secs(25), talk).await.unwrap_or_else(|_| Err("the server didn't answer in time".into()))
}

/// How asking one server about a code went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Joined {
    /// The server that knows the code has spoken: its yes or its no is the answer.
    Done(EnrolResponse),
    /// Whoever this is doesn't know the code.
    NotIt,
    /// It couldn't be reached or asked just now.
    Later,
}

/// Asks one server whether it waits for this code, proving to each other that both know it without sending it.
/// `as_device` is the device's own key when this node runs with the code's own key and speaks for it.
pub async fn join_with(
    handle: &Handle,
    server: PeerId,
    keys: &Keys,
    name: &str,
    platform: &str,
    as_device: Option<&Seed>,
) -> Joined {
    let Some(proof_key) = codes::unhex(&keys.proof) else { return Joined::NotIt };
    let mut control = handle.control.clone();
    let talk = async {
        let mut stream = match control.open_stream(server, StreamProtocol::new(PROTO_JOIN)).await {
            Ok(s) => s,
            Err(libp2p_stream::OpenStreamError::UnsupportedProtocol(_)) => return Joined::NotIt,
            Err(_) => return Joined::Later,
        };
        let mut device_nonce = [0_u8; NONCE_LEN];
        if getrandom::fill(&mut device_nonce).is_err() {
            return Joined::Later;
        }
        let me = handle.peer_id;
        let mut hello = JoinHello {
            v: 1,
            find: keys.find.clone(),
            nonce: STANDARD.encode(device_nonce),
            name: name.to_owned(),
            platform: platform.to_owned(),
            ..JoinHello::default()
        };
        if let Some(seed) = as_device {
            hello.device = seed.id();
            hello.device_sig =
                STANDARD.encode(seed.sign(&identity::enrol_binding(&server.to_string(), &me.to_string())));
        }
        if write_message(&mut stream, &hello, SMALL).await.is_err() {
            return Joined::Later;
        }
        let Ok(challenge) = read_message::<_, JoinChallenge>(&mut stream, SMALL).await else { return Joined::Later };
        if !challenge.ok {
            return if challenge.reason == "too-many-tries" { Joined::Later } else { Joined::NotIt };
        }
        let server_nonce = STANDARD.decode(&challenge.nonce).unwrap_or_default();
        let theirs = STANDARD.decode(&challenge.proof).unwrap_or_default();
        let want = join_proof(&proof_key, "server", &device_nonce, &server_nonce, &server, &me);
        if server_nonce.len() != NONCE_LEN || want.is_empty() || !bool::from(theirs.as_slice().ct_eq(want.as_slice())) {
            // It announced itself under the code's key without knowing the code. It is told nothing more.
            return Joined::NotIt;
        }
        let proof = join_proof(&proof_key, "device", &device_nonce, &server_nonce, &server, &me);
        if write_message(&mut stream, &JoinAnswer { proof: STANDARD.encode(proof) }, SMALL).await.is_err() {
            return Joined::Later;
        }
        match read_message::<_, EnrolResponse>(&mut stream, SMALL).await {
            Ok(response) => Joined::Done(response),
            Err(_) => Joined::Later,
        }
    };
    timeout(Duration::from_secs(25), talk).await.unwrap_or(Joined::Later)
}

// ---------------------------------------------------------------- client mode

/// What requests to client mode's local port must carry, as this header or as the cookie below. New for each start.
pub const LOCAL_SECRET_HEADER: &str = "x-witty-connect";
/// The same, as a cookie: a web view and media players send cookies by themselves with every request.
pub const LOCAL_SECRET_COOKIE: &str = "wittyconnect";

/// What the app says first.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Hello {
    /// The device's key, base64.
    pub key: String,
    /// The server's ID.
    pub server: String,
    /// Where the server was last found, or came with an invite.
    pub addrs: Vec<String>,
    /// Relays to hold a place on, and to reach the server through.
    pub relays: Vec<String>,
    /// Which routes may be used. All, when not said.
    pub layers: Option<Layers>,
    /// The local port to use, if it is free: the one used last time, so that what a web view stored for the address
    /// is still there. Otherwise, and when 0, one is picked.
    pub port: u16,
}

/// What the app asks of client mode.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClientCommand {
    /// Show the server an invite.
    Enrol {
        /// What the invite's link held.
        secret: String,
        /// What to call this device.
        #[serde(default)]
        name: String,
        /// What kind of device.
        #[serde(default)]
        platform: String,
    },
    /// The device moved to another network.
    #[serde(alias = "network-changed")]
    NetworkChanged,
    /// Say where the server can be found, to keep for next time.
    Addrs,
    /// Stop.
    Quit,
}

/// The most a connection through a relay carries, as the relay says it. Nothing left out is limited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RelayAllows {
    /// Kilobits a second, each way.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kbps: Option<i64>,
    /// The tallest picture, in lines.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<i64>,
}

/// What a relay says it allows. `None` when it says nothing, as a relay that only introduces does.
async fn relay_allows(handle: &Handle, relay: PeerId) -> Option<RelayAllows> {
    let mut control = handle.control.clone();
    let ask = async {
        let mut stream = control.open_stream(relay, StreamProtocol::new(PROTO_RELAY_INFO)).await.ok()?;
        read_message::<_, Offer>(&mut stream, SMALL).await.ok()
    };
    let offer = timeout(Duration::from_secs(5), ask).await.ok()??.cleaned();
    let said = |v: i64| (v > 0).then_some(v);
    Some(RelayAllows { kbps: said(offer.kbps), height: said(offer.max_height) })
}

/// Why the server is reached the way it is, in words for the person.
fn why(path: &str, error: &str, limits: Option<RelayAllows>, knows_relay: bool, slow: bool) -> String {
    match path {
        "offline" if error == crate::node::TURNED_AWAY => {
            "The server can't be reached through its relay. Check that it is on. If it is, this device may have been \
             taken off its list: ask for a new invitation."
                .into()
        }
        "local" => "This device and the server are on the same network.".into(),
        "direct" => "Straight to the server, as fast as the two connections allow.".into(),
        "relayed" => {
            let mut words = if slow {
                "Through a relay for now, because the straight way is slow."
            } else {
                "Through a relay, because these two networks don't allow a straight connection."
            }
            .to_owned();
            if let Some(kbps) = limits.and_then(|l| l.kbps) {
                words.push_str(&format!(" The relay allows up to {} Mbit/s.", kbps as f64 / 1000.0));
            } else if !slow {
                words.push_str(" It may be slower than usual.");
            }
            words
        }
        "offline" if knows_relay => "The server can't be reached. Check that it is on and awake.".into(),
        "offline" => "The server can't be reached straight from this network, and it has no relay to go through. Add \
             one in the server's settings, under Private connections."
            .into(),
        _ => "Looking for the server.".into(),
    }
}

/// What client mode tells the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClientEvent {
    /// Up: this device's own ID, and the port on this computer that carries HTTP to the server.
    Ready {
        /// This device's ID.
        id: String,
        /// The version of the line protocol.
        protocol: u32,
        /// The helper's version.
        version: String,
        /// The loopback port.
        port: u16,
        /// What every request to the port must carry, as the `x-witty-connect` header or the `wittyconnect` cookie.
        secret: String,
    },
    /// How the server is reached.
    State {
        /// `connecting`, `local`, `direct`, `relayed` or `offline`.
        path: String,
        /// Why the last try failed.
        #[serde(skip_serializing_if = "String::is_empty")]
        error: String,
        /// Why it is this way, for the person: in particular why it may be slow.
        reason: String,
        /// What the relay it goes through allows, when it says.
        #[serde(skip_serializing_if = "Option::is_none", rename = "relayLimits")]
        relay_limits: Option<RelayAllows>,
    },
    /// Where the server can be found, to keep for next time.
    Addrs {
        /// The addresses.
        addrs: Vec<String>,
    },
    /// The server's answer to an invite.
    Enrol {
        /// It put the device on the list.
        ok: bool,
        /// Why not, for apps.
        #[serde(skip_serializing_if = "String::is_empty")]
        reason: String,
        /// Why not, in words.
        #[serde(skip_serializing_if = "String::is_empty")]
        error: String,
        /// While it waits for a yes (`reason` is `waiting`): what to show, for whoever says yes. This device goes on
        /// asking by itself, and another of these follows.
        #[serde(skip_serializing_if = "String::is_empty")]
        number: String,
        /// A code that signs this device in, once, within a few minutes.
        #[serde(skip_serializing_if = "String::is_empty")]
        code: String,
        /// The server's name.
        #[serde(skip_serializing_if = "String::is_empty", rename = "serverName")]
        server_name: String,
        /// Where the server can be found.
        addrs: Vec<String>,
        /// The server's own relays already let this device through.
        #[serde(rename = "relayReady")]
        relay_ready: bool,
    },
    /// Something went wrong.
    Error {
        /// What, in words.
        message: String,
        /// Client mode can't go on.
        fatal: bool,
    },
}

/// Reads addresses, leaving out what isn't one.
pub fn parse_addrs(list: &[String]) -> Vec<Multiaddr> {
    list.iter()
        .filter_map(|a| a.trim().parse().ok())
        // Those are for browsers.
        .filter(|a: &Multiaddr| !a.iter().any(|p| p == libp2p::multiaddr::Protocol::WebRTCDirect))
        .collect()
}

/// A device's node: listening anywhere (a hole is punched from a port that is listened on), and never asking a router.
fn device_node(keypair: Keypair, layers: Layers, relays: Vec<Multiaddr>, opts: &ClientOptions) -> Result<Node, String> {
    let listen = if opts.local {
        vec!["/ip4/127.0.0.1/tcp/0"]
    } else {
        vec!["/ip4/0.0.0.0/udp/0/quic-v1", "/ip4/0.0.0.0/tcp/0", "/ip6/::/udp/0/quic-v1", "/ip6/::/tcp/0"]
    };
    let listen = listen.iter().filter_map(|a| a.parse().ok()).collect();
    let layers = Layers { port_map: false, ipv6: false, ..layers };
    Node::start(NodeConfig {
        listen,
        static_relays: relays,
        local: opts.local,
        bootstrap: opts.bootstrap.clone(),
        ..NodeConfig::new(keypair, layers)
    })
}

/// Options of client mode, for tests.
#[derive(Debug, Clone, Default)]
pub struct ClientOptions {
    /// The helper's version.
    pub version: String,
    /// See [`crate::server::Options::local`].
    pub local: bool,
    /// See [`crate::server::Options::bootstrap`].
    pub bootstrap: Vec<Multiaddr>,
}

/// The server's addresses this device knows, shared by the tasks that use them: what it was given, and what the
/// server's answer to an invite added.
type Hints = Arc<std::sync::Mutex<Vec<Multiaddr>>>;

fn hints_now(hints: &Hints) -> Vec<Multiaddr> {
    hints.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

fn add_hints(hints: &Hints, more: &[String]) {
    let mut list = hints.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for addr in parse_addrs(more) {
        if !list.contains(&addr) {
            list.push(addr);
        }
    }
    list.truncate(24);
}

/// Puts where the server says it is before what was known, of which only a little is kept: an address that led to it
/// lately may do so again.
fn found_at(hints: &Hints, fresh: Vec<Multiaddr>) -> bool {
    let mut list = hints.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let before = list.clone();
    let old = std::mem::replace(&mut *list, fresh);
    for addr in old.into_iter().take(8) {
        if !list.contains(&addr) {
            list.push(addr);
        }
    }
    list.truncate(24);
    *list != before
}

/// A new secret for the local port: 24 random bytes, base64 for web addresses.
fn local_secret() -> Result<String, String> {
    let mut raw = [0_u8; 24];
    getrandom::fill(&mut raw).map_err(|e| e.to_string())?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw))
}

/// The local port: the one asked for when it is free, else any. Only this computer can reach it.
async fn local_port(wanted: u16) -> io::Result<TcpListener> {
    if wanted >= 1024
        && let Ok(listener) = TcpListener::bind(("127.0.0.1", wanted)).await
    {
        return Ok(listener);
    }
    TcpListener::bind(("127.0.0.1", 0)).await
}

/// How client mode ended, for the program's exit code: 0 when the app closed it, 1 when it couldn't start, 2 when
/// what it was given couldn't be read.
pub type Ended = u8;

/// Runs client mode over these streams until `quit` or the end of the input.
pub async fn run<R, W>(mut input: R, output: W, opts: ClientOptions) -> io::Result<Ended>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (out, mut events) = mpsc::unbounded_channel::<ClientEvent>();
    let writer = tokio::spawn(async move {
        let mut output = output;
        while let Some(event) = events.recv().await {
            let Ok(mut line) = serde_json::to_string(&event) else { continue };
            line.push('\n');
            if output.write_all(line.as_bytes()).await.is_err() || output.flush().await.is_err() {
                return;
            }
        }
    });
    let mut first = String::new();
    if input.read_line(&mut first).await? == 0 {
        return Ok(2);
    }
    let started = async {
        let hello: Hello =
            serde_json::from_str(first.trim()).map_err(|_| (2, "The first line wasn't what client mode needs."))?;
        let seed = Seed::parse(&hello.key).map_err(|_| (2, "The device key can't be read."))?;
        let server: PeerId = identity::check_id(&hello.server)
            .ok()
            .and_then(|id| id.parse().ok())
            .ok_or((2, "That isn't a server's ID."))?;
        let keypair = Keypair::ed25519_from_bytes(*seed.bytes()).map_err(|_| (2, "The device key can't be used."))?;
        let layers = hello.layers.unwrap_or_default();
        let relays = if layers.relay { parse_addrs(&hello.relays) } else { Vec::new() };
        let node =
            device_node(keypair, layers, relays.clone(), &opts).map_err(|_| (1, "The connection couldn't start."))?;
        let listener = local_port(hello.port).await.map_err(|_| (1, "No local port could be opened."))?;
        let secret = local_secret().map_err(|_| (1, "The system gave no random numbers."))?;
        Ok::<_, (Ended, &str)>((hello, seed, server, node, listener, secret, relays))
    };
    let (hello, seed, server, node, listener, secret, relays) = match started.await {
        Ok(all) => all,
        Err((code, words)) => {
            let _ = out.send(ClientEvent::Error { message: words.to_owned(), fatal: true });
            drop(out);
            let _ = writer.await;
            return Ok(code);
        }
    };
    let handle = node.handle();
    let hints: Hints = Arc::new(std::sync::Mutex::new(parse_addrs(&hello.addrs)));
    let port = listener.local_addr().map_or(0, |a| a.port());
    let _ = out.send(ClientEvent::Ready {
        id: seed.id(),
        protocol: PROTOCOL,
        version: opts.version.clone(),
        port,
        secret: secret.clone(),
    });
    let kick = Arc::new(Notify::new());
    let doubt = Arc::new(Notify::new());
    let (meter, turned) = (Arc::new(Meter::default()), watch::Sender::new(0_u64));
    let mut enrolling: Option<tokio::task::AbortHandle> = None;
    let tasks = [
        tokio::spawn(proxy(
            listener,
            handle.clone(),
            server,
            Arc::new(secret),
            doubt.clone(),
            (meter.clone(), turned.clone()),
        )),
        tokio::spawn(round_the_crawl(handle.clone(), server, hints.clone(), relays.clone(), meter, turned)),
        tokio::spawn(check_life(handle.clone(), server, doubt)),
        tokio::spawn(keep(handle.clone(), server, hints.clone(), relays.clone(), out.clone(), kick.clone())),
    ];
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line).await? == 0 {
            break;
        }
        let Ok(command) = serde_json::from_str::<ClientCommand>(line.trim()) else {
            if !line.trim().is_empty() {
                let _ = out.send(ClientEvent::Error { message: "A line wasn't understood.".into(), fatal: false });
            }
            continue;
        };
        match command {
            ClientCommand::Quit => break,
            ClientCommand::NetworkChanged => handle.network_changed(),
            ClientCommand::Addrs => {
                let _ = out.send(ClientEvent::Addrs { addrs: known_addrs(&handle, server, &hints_now(&hints)) });
            }
            ClientCommand::Enrol { secret, name, platform } => {
                // One at a time: a new one ends one that waits.
                if let Some(before) = enrolling.take() {
                    before.abort();
                }
                let (out, handle, hints, relays, seed, opts, kick) = (
                    out.clone(),
                    handle.clone(),
                    hints.clone(),
                    relays.clone(),
                    seed.clone(),
                    opts.clone(),
                    kick.clone(),
                );
                let task = tokio::spawn(async move {
                    let request = EnrolRequest { v: 1, secret, name, platform, ..EnrolRequest::default() };
                    let way = Way { handle: &handle, device: &seed, server, hints: hints_now(&hints), relays, opts };
                    let (answer, via_relay) = until_answered(&way, request, &out).await;
                    if let Ok(r) = &answer
                        && r.ok
                        && via_relay
                    {
                        // Where the server is now, from its answer, and a look at once: this device is listed with
                        // the relay, so a try still searching is given up for one that gets through.
                        add_hints(&hints, &r.addrs);
                        handle.disconnect(server);
                        kick.notify_one();
                    }
                    let _ = out.send(match answer {
                        Ok(r) => told(r),
                        Err(why) if why == crate::node::TURNED_AWAY => told(EnrolResponse::no(
                            "turned-away",
                            "The server didn't take this invitation. Check that the server is on. If it is, the \
                             invitation was used already or ran out: ask for a new one.",
                        )),
                        Err(why) => told(EnrolResponse::no(
                            "unreachable",
                            &format!(
                                "The server can't be reached: {why}. Check that it is on, then open the invitation again."
                            ),
                        )),
                    });
                });
                enrolling = Some(task.abort_handle());
            }
        }
    }
    for task in &tasks {
        task.abort();
    }
    drop(node);
    drop(out);
    let _ = timeout(Duration::from_secs(2), writer).await;
    Ok(0)
}

/// The server's answer, for the app.
fn told(r: EnrolResponse) -> ClientEvent {
    ClientEvent::Enrol {
        ok: r.ok,
        reason: r.reason,
        error: r.error,
        number: r.number,
        code: r.code,
        server_name: r.server_name,
        addrs: r.addrs,
        relay_ready: r.relay_ready,
    }
}

/// Shows an invite, and shows it again for as long as somebody still has to say yes.
async fn until_answered(
    way: &Way<'_>,
    request: EnrolRequest,
    out: &mpsc::UnboundedSender<ClientEvent>,
) -> (Result<EnrolResponse, String>, bool) {
    let waits = |r: &Result<EnrolResponse, String>| r.as_ref().is_ok_and(|r| r.reason == "waiting");
    let (mut answer, mut by_key) = show_invite(way, request.clone()).await;
    let mut number = String::new();
    let mut lost = 0;
    while waits(&answer) || (lost > 0 && lost < LOST) {
        if let Ok(r) = &answer
            && r.number != number
        {
            number.clone_from(&r.number);
            let _ = out.send(told(r.clone()));
        }
        // The server holds each of these for a while, so this is a few times a minute.
        tokio::time::sleep(Duration::from_secs(1 + 5 * lost)).await;
        answer = match &by_key {
            Some((node, request)) => enrol(&node.handle(), way.server, request).await,
            None => enrol(way.handle, way.server, &request).await,
        };
        if answer.is_err() {
            // The connection went, as it does when a phone sleeps: from the start.
            (answer, by_key) = show_invite(way, request.clone()).await;
        }
        lost = if answer.is_err() { lost + 1 } else { 0 };
    }
    (answer, by_key.is_some())
}

/// How many times in a row a device that waits may fail to reach the server before it gives up.
const LOST: u64 = 6;

/// The invite's own node, and what is said from it, to say it again.
type ByKey = Option<(Node, EnrolRequest)>;

/// The answer to one shown from its own key.
type Shown = Result<(EnrolResponse, (Node, EnrolRequest)), String>;

/// What showing an invite needs.
struct Way<'a> {
    handle: &'a Handle,
    device: &'a Seed,
    server: PeerId,
    hints: Vec<Multiaddr>,
    relays: Vec<Multiaddr>,
    opts: ClientOptions,
}

/// How long the device's own connection is waited for before the invite is shown through a relay too, when one is
/// known; and in all.
const RELAY_AFTER: Duration = Duration::from_secs(3);
const DIRECT_WAIT: Duration = Duration::from_secs(20);
/// How long an invite is tried again when no way takes it: the owner's relay hears of a new one within this.
const RELAY_HEARS: Duration = Duration::from_secs(12);

/// Shows an invite as an app does: with the device's own connection if that gets through, else from the invite's own
/// key (a relay of the owner's admits only keys the server lists, and this device isn't listed yet). With a relay
/// known, both ways go together after a few seconds, and the first answer that takes is kept: an invite shown again by
/// the same device is answered again, not spent twice. What comes with the answer is the invite's own key, when it
/// came through that.
async fn show_invite(way: &Way<'_>, request: EnrolRequest) -> (Result<EnrolResponse, String>, ByKey) {
    let knows_relay = !way.relays.is_empty() || way.hints.iter().any(|h| crate::node::relay_of(h).is_some());
    let first = if knows_relay { RELAY_AFTER } else { DIRECT_WAIT };
    let own = async {
        connect_any(way.handle, way.server, &way.hints, &way.relays, DIRECT_WAIT).await?;
        enrol(way.handle, way.server, &request).await
    };
    // A yes, or that somebody has to say it: nothing more to learn from another way.
    let settled = |r: &EnrolResponse| r.ok || r.reason == "waiting";
    let split = |answer: Shown| match answer {
        Ok((r, by_key)) => (Ok(r), Some(by_key)),
        Err(e) => (Err(e), None),
    };
    tokio::pin!(own);
    let mut own_done: Option<Result<EnrolResponse, String>> = None;
    // The device's own way, alone for a moment.
    match timeout(first, &mut own).await {
        Ok(answer) if answer.is_ok() || !knows_relay => return (answer, None),
        Ok(answer) => own_done = Some(answer),
        Err(_) => {}
    }
    let by_key = by_invite_key(way, request.clone());
    tokio::pin!(by_key);
    let mut key_done: Option<Shown> = None;
    while own_done.is_none() || key_done.is_none() {
        tokio::select! {
            answer = &mut own, if own_done.is_none() => {
                if answer.as_ref().is_ok_and(settled) {
                    return (answer, None);
                }
                own_done = Some(answer);
            }
            answer = &mut by_key, if key_done.is_none() => {
                if answer.as_ref().is_ok_and(|(r, _)| settled(r)) {
                    return split(answer);
                }
                key_done = Some(answer);
            }
        }
    }
    // Neither took. The server's own refusal (used, expired) says more than a connection that didn't come up.
    match (own_done, key_done) {
        (Some(Ok(r)), _) => (Ok(r), None),
        (_, Some(answer @ Ok(_))) => split(answer),
        // The device's own key is turned away by any relay before it is listed; the invite's own key says more.
        (_, Some(Err(e))) | (Some(Err(e)), _) => (Err(e), None),
        (None, None) => (Err("the server wasn't found".into()), None),
    }
}

/// Shows the invite from the invite's own key, speaking for the device, through whatever way in the addresses and
/// relays give.
async fn by_invite_key(way: &Way<'_>, mut request: EnrolRequest) -> Shown {
    let invite = identity::enrol_seed(&request.secret);
    let keypair = Keypair::ed25519_from_bytes(*invite.bytes()).map_err(|e| e.to_string())?;
    // It only goes where the device was told the server is: no address book.
    let layers = Layers { dht: false, ..Layers::default() };
    let node = device_node(keypair, layers, way.relays.clone(), &way.opts)?;
    let by_invite = node.handle();
    // A relay that was only just told of the invite may turn it away at first.
    let until = tokio::time::Instant::now() + RELAY_HEARS;
    while let Err(why) = connect_any(&by_invite, way.server, &way.hints, &way.relays, Duration::from_secs(40)).await {
        if tokio::time::Instant::now() >= until {
            return Err(why);
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    request.device = way.device.id();
    request.device_sig = STANDARD
        .encode(way.device.sign(&identity::enrol_binding(&way.server.to_string(), &by_invite.peer_id.to_string())));
    let answer = enrol(&by_invite, way.server, &request).await?;
    Ok((answer, (node, request)))
}

/// The server's addresses to keep: what was given, and where the connections to it are.
fn known_addrs(handle: &Handle, server: PeerId, hints: &[Multiaddr]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |a: &Multiaddr| {
        let mut bare = Multiaddr::empty();
        for p in a.iter() {
            match p {
                Protocol::P2p(id) if id == server => {}
                other => bare.push(other),
            }
        }
        let text = bare.to_string();
        if !text.is_empty() && !out.contains(&text) {
            out.push(text);
        }
    };
    handle.status.read(|s| {
        for (peer, addr) in s.conns.values() {
            if *peer == server {
                add(addr);
            }
        }
    });
    for hint in hints {
        add(hint);
    }
    out.truncate(16);
    out
}

/// How often a connected device asks the server where it is.
const WHERE_EVERY: Duration = Duration::from_secs(20 * 60);

/// The first pause between tries, which doubles.
const FIRST_WAIT: Duration = Duration::from_millis(500);

/// How long it tries before it says that the server can't be reached.
const SAY_AFTER: Duration = Duration::from_secs(10);

/// The longest a device waits between tries, while the app is open.
const MOST_WAIT: Duration = Duration::from_secs(10);

/// What `ask` says, unless the way to the server goes meanwhile: then nothing is waited for, another is to be found.
async fn while_there<T>(handle: &Handle, server: PeerId, ask: impl Future<Output = T>) -> Option<T> {
    let gone = async {
        while handle.status.path_of(&server).is_some() {
            sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::select! {
        said = ask => Some(said),
        () = gone => None,
    }
}

/// How long a request on the straight way has after the relay was turned to.
const CRAWLS_ON: Duration = Duration::from_secs(4);

/// Watches how fast the straight way is, and goes round it through a relay of the server's for as long as that is faster
/// (`crate::slow`).
async fn round_the_crawl(
    handle: Handle,
    server: PeerId,
    hints: Hints,
    relays: Vec<Multiaddr>,
    meter: Arc<Meter>,
    turned: watch::Sender<u64>,
) {
    let mut judge = Judge::default();
    let mut left = handle.status.left.subscribe();
    loop {
        let from = tokio::time::Instant::now();
        tokio::select! {
            () = sleep(WINDOW) => {}
            _ = left.changed() => {
                // Another network: nothing of what was learnt holds.
                handle.by_relay(server, false);
                judge = Judge::default();
            }
        }
        let seen = meter.take(from.elapsed());
        let relayed = handle.status.path_of(&server).is_some_and(|(path, _)| path == "relayed");
        if judge.on_relay() && !relayed {
            handle.by_relay(server, false);
            judge.relay_gone();
        }
        if !judge.on_relay() && handle.status.path_of(&server).is_none_or(|(path, _)| path != "direct") {
            judge.relay_gone();
            continue;
        }
        match judge.window(tokio::time::Instant::now(), seen) {
            Some(Turn::ToStraight) => handle.by_relay(server, false),
            Some(Turn::ToRelay) => {
                let through = hints_now(&hints).into_iter().filter(|a| crate::node::relay_of(a).is_some());
                let ways: Vec<Multiaddr> = circuits(&relays, server).into_iter().chain(through).collect();
                if relay_carries(&handle, server, &ways, judge.before()).await {
                    handle.by_relay(server, true);
                    turned.send_modify(|times| *times += 1);
                } else {
                    judge.in_vain(tokio::time::Instant::now());
                }
            }
            None => {}
        }
    }
}

/// Connects to the server through a relay as well, and says whether that relay lets more through than `mbit`. One that
/// only introduces doesn't.
async fn relay_carries(handle: &Handle, server: PeerId, ways: &[Multiaddr], mbit: f64) -> bool {
    if ways.is_empty() || dial_ways(handle, server, ways, Duration::from_secs(8)).await.is_err() {
        return false;
    }
    let relay = handle
        .status
        .read(|s| s.conns.values().filter(|(p, _)| *p == server).find_map(|(_, addr)| crate::node::relay_of(addr)));
    let Some(relay) = relay else { return false };
    let Some(allows) = relay_allows(handle, relay).await else { return false };
    allows.kbps.is_none_or(|kbps| kbps as f64 / 1000.0 > mbit * 1.3)
}

/// Keeps the connection to the server, and says how it is, and where the server is once it is reached.
async fn keep(
    handle: Handle,
    server: PeerId,
    hints: Hints,
    relays: Vec<Multiaddr>,
    out: mpsc::UnboundedSender<ClientEvent>,
    kick: Arc<Notify>,
) {
    let mut wait = FIRST_WAIT;
    // Since when it has been trying in vain.
    let mut lost: Option<tokio::time::Instant> = None;
    let mut last = String::new();
    let mut allows: Option<(PeerId, Option<RelayAllows>)> = None;
    // When the server is asked again where it is.
    let mut ask_again = tokio::time::Instant::now();
    let say = |path: &str, error: &str, limits: Option<RelayAllows>, last: &mut String| {
        let knows_relay = !relays.is_empty() || hints_now(&hints).iter().any(|h| crate::node::relay_of(h).is_some());
        let event = ClientEvent::State {
            path: path.into(),
            error: error.into(),
            reason: why(path, error, limits, knows_relay, handle.status.read(|s| s.by_relay.contains(&server))),
            relay_limits: limits,
        };
        let key = format!("{event:?}");
        if *last == key {
            return false;
        }
        *last = key;
        let _ = out.send(event);
        true
    };
    loop {
        if let Some((path, through)) = handle.status.path_of(&server) {
            let limits = match through {
                Some(relay) => {
                    if allows.is_none_or(|(asked, _)| asked != relay) {
                        let said = while_there(&handle, server, relay_allows(&handle, relay)).await;
                        let Some(said) = said else { continue };
                        allows = Some((relay, said));
                    }
                    allows.and_then(|(_, said)| said)
                }
                None => None,
            };
            let mut news = say(path, "", limits, &mut last);
            if news || tokio::time::Instant::now() >= ask_again {
                if let Some(fresh) = while_there(&handle, server, ask_where(&handle, server)).await.flatten() {
                    news |= found_at(&hints, fresh);
                }
                ask_again = tokio::time::Instant::now() + WHERE_EVERY;
            }
            if news {
                let _ = out.send(ClientEvent::Addrs { addrs: known_addrs(&handle, server, &hints_now(&hints)) });
            }
            wait = FIRST_WAIT;
            lost = None;
            tokio::select! {
                () = handle.status.changed.notified() => {}
                () = kick.notified() => {}
                () = handle.status.moved.notified() => {}
                () = tokio::time::sleep_until(ask_again) => {}
            }
            // Several things change together. But when the way is gone, another is looked for at once.
            for _ in 0..15 {
                if handle.status.path_of(&server).is_none() {
                    break;
                }
                sleep(Duration::from_millis(20)).await;
            }
            continue;
        }
        if lost.is_none_or(|at| at.elapsed() < SAY_AFTER) {
            say("connecting", "", None, &mut last);
        }
        // What ended the last connection is no reason to end the new try.
        let _ = handle.status.moved.notified().now_or_never();
        let known = hints_now(&hints);
        let connecting = connect_any(&handle, server, &known, &relays, Duration::from_secs(90));
        let tried = tokio::select! {
            tried = connecting => Some(tried),
            // A change of network ends this try wherever it is.
            () = kick.notified() => None,
            () = handle.status.moved.notified() => None,
        };
        match tried {
            Some(Ok(())) | None => wait = FIRST_WAIT,
            Some(Err(e)) => {
                // A relay or router that starts again is back in a moment: no word of it until it takes longer.
                if lost.get_or_insert_with(tokio::time::Instant::now).elapsed() >= SAY_AFTER {
                    say("offline", &e, None, &mut last);
                }
                tokio::select! {
                    () = sleep(wait) => {}
                    () = kick.notified() => {}
                    () = handle.status.moved.notified() => {}
                }
                wait = (wait * 2).min(MOST_WAIT);
            }
        }
    }
}

/// The longest a request waits for a way to the server.
const OPEN_WAIT: Duration = Duration::from_secs(10);

const FORBIDDEN: &str = "This address is for the WittyMediaServer app on this device only.";

/// Whether a request's `Host` names this computer on this port: `127.0.0.1`, `localhost`, or a name under `.localhost`
/// (an app may use one for each server, so that each server's cookies stay its own). A page elsewhere can make a browser
/// send requests to this port under a name of its own, but not under one of these.
pub fn local_host(host: &str, port: u16) -> bool {
    let Some((name, p)) = host.rsplit_once(':') else { return false };
    if p.parse::<u16>().ok() != Some(port) {
        return false;
    }
    if name == "127.0.0.1" || name == "localhost" {
        return true;
    }
    let Some(label) = name.strip_suffix(".localhost") else { return false };
    !label.is_empty()
        && label.len() <= 63
        && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Checks a request's head for the local port: it is meant for this computer and carries the secret. Returns the head
/// with the secret taken out (it is between the app and this program, and none of the server's business), or `None`.
pub fn guard_head(head: &[u8], port: u16, secret: &str) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(head).ok()?;
    let mut lines = text.split("\r\n");
    let request_line = lines.next()?;
    let mut out = String::with_capacity(head.len());
    out.push_str(request_line);
    out.push_str("\r\n");
    let mut host_ok = false;
    let mut presented: Option<String> = None;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (name, value) = line.split_once(':')?;
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
        match name.as_str() {
            "host" => host_ok = local_host(value, port),
            n if n == LOCAL_SECRET_HEADER => {
                presented = Some(value.to_owned());
                continue;
            }
            "cookie" => {
                let mut kept = Vec::new();
                for part in value.split(';').map(str::trim).filter(|p| !p.is_empty()) {
                    match part.split_once('=') {
                        Some((k, v)) if k.trim() == LOCAL_SECRET_COOKIE => {
                            presented.get_or_insert_with(|| v.trim().to_owned());
                        }
                        _ => kept.push(part),
                    }
                }
                if !kept.is_empty() {
                    out.push_str("Cookie: ");
                    out.push_str(&kept.join("; "));
                    out.push_str("\r\n");
                }
                continue;
            }
            _ => {}
        }
        out.push_str(line);
        out.push_str("\r\n");
    }
    out.push_str("\r\n");
    let good = presented.is_some_and(|p| bool::from(p.as_bytes().ct_eq(secret.as_bytes())));
    (host_ok && good).then(|| out.into_bytes())
}

/// Carries each request to the local port to a new stream to the server, once it has shown it is the app's.
async fn proxy(
    listener: TcpListener,
    handle: Handle,
    server: PeerId,
    secret: Arc<String>,
    doubt: Arc<Notify>,
    (meter, turned): (Arc<Meter>, watch::Sender<u64>),
) {
    let port = listener.local_addr().map_or(0, |a| a.port());
    loop {
        let Ok((mut local, _)) = listener.accept().await else { return };
        let (handle, secret, doubt) = (handle.clone(), secret.clone(), doubt.clone());
        let (meter, turned) = (meter.clone(), turned.clone());
        tokio::spawn(async move {
            let Ok(Ok((head, rest))) = timeout(crate::forward::HEAD_WAIT, crate::forward::read_head(&mut local)).await
            else {
                return;
            };
            let Some(head) = guard_head(&head, port, &secret) else {
                let answer = format!(
                    "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{FORBIDDEN}",
                    FORBIDDEN.len()
                );
                let _ = local.write_all(answer.as_bytes()).await;
                return;
            };
            // While there is no way through, a request waits for one rather than for a stream that leads nowhere.
            let open = async {
                loop {
                    while handle.status.path_of(&server).is_none() {
                        sleep(Duration::from_millis(20)).await;
                    }
                    let mut left = handle.status.left.subscribe();
                    let mut control = handle.control.clone();
                    let opening = control.open_stream(server, StreamProtocol::new(PROTO_HTTP));
                    tokio::pin!(opening);
                    let opening = async {
                        match timeout(QUIET, &mut opening).await {
                            Ok(opened) => opened,
                            Err(_) => {
                                doubt.notify_one();
                                opening.await
                            }
                        }
                    };
                    let opened = tokio::select! {
                        opened = opening => opened,
                        // Asked on a network left behind: once more, on the new one.
                        _ = left.changed() => continue,
                    };
                    match opened {
                        Ok(stream) => return (stream, left),
                        // The connection went while it was asked: there is another in a moment.
                        Err(_) => sleep(Duration::from_millis(100)).await,
                    }
                }
            };
            let Ok((stream, mut left)) = timeout(OPEN_WAIT, open).await else {
                let answer = crate::forward::refusal(
                    "502 Bad Gateway",
                    "server_away",
                    "Your server can't be reached right now",
                    "The app keeps trying. Check that the server is on.",
                );
                let _ = local.write_all(&answer).await;
                return;
            };
            let (at, again) = (Arc::new(Mutex::new(tokio::time::Instant::now())), Arc::new(Notify::new()));
            let own = Arc::new(Meter::default());
            let mut turned = turned.subscribe();
            let mut remote = Heard {
                stream: stream.compat(),
                at: at.clone(),
                again: again.clone(),
                waits: None,
                meters: [own.clone(), meter],
            };
            // The relay was turned to: a request that still crawls on the straight way ends, and the app asks again.
            let crawls = async {
                loop {
                    if turned.changed().await.is_err() {
                        std::future::pending::<()>().await;
                    }
                    own.take(CRAWLS_ON);
                    sleep(CRAWLS_ON).await;
                    if own.take(CRAWLS_ON).hungry {
                        return;
                    }
                }
            };
            // A request from a network left behind is ended at once, so that the app asks again.
            tokio::select! {
                _ = crate::forward::pipe(&mut local, &mut remote, &head, &rest) => {}
                _ = left.changed() => {}
                () = crawls => {}
                () = doubt_when_quiet(at, again, &doubt) => {}
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_computer_on_this_port_is_local() {
        assert!(local_host("127.0.0.1:4000", 4000));
        assert!(local_host("localhost:4000", 4000));
        assert!(local_host("home-2.localhost:4000", 4000));
        assert!(!local_host("127.0.0.1:4001", 4000));
        assert!(!local_host("127.0.0.1", 4000));
        assert!(!local_host("example.com:4000", 4000));
        assert!(!local_host("localhost.example.com:4000", 4000));
        assert!(!local_host(".localhost:4000", 4000));
        assert!(!local_host("a.b.localhost:4000", 4000));
        assert!(!local_host("Home.localhost:4000", 4000));
    }

    #[test]
    fn the_secret_is_needed_and_taken_out() {
        let ok = guard_head(
            b"GET / HTTP/1.1\r\nHost: 127.0.0.1:9\r\nx-witty-connect: s3cret\r\nAccept: */*\r\n\r\n",
            9,
            "s3cret",
        );
        assert_eq!(ok.as_deref(), Some(&b"GET / HTTP/1.1\r\nHost: 127.0.0.1:9\r\nAccept: */*\r\n\r\n"[..]));
        let cookie =
            guard_head(b"GET / HTTP/1.1\r\nHost: localhost:9\r\nCookie: wittyconnect=s3cret\r\n\r\n", 9, "s3cret");
        assert_eq!(cookie.as_deref(), Some(&b"GET / HTTP/1.1\r\nHost: localhost:9\r\n\r\n"[..]));
        assert_eq!(guard_head(b"GET / HTTP/1.1\r\nHost: localhost:9\r\n\r\n", 9, "s3cret"), None);
        assert_eq!(
            guard_head(b"GET / HTTP/1.1\r\nHost: localhost:9\r\nX-Witty-Connect: s3cre\r\n\r\n", 9, "s3cret"),
            None
        );
        assert_eq!(guard_head(b"GET / HTTP/1.1\r\nX-Witty-Connect: s3cret\r\n\r\n", 9, "s3cret"), None);
        assert_eq!(guard_head(b"GET / HTTP/1.1\r\nbroken line\r\n\r\n", 9, "s3cret"), None);
    }
}
