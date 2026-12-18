// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The device's side: connecting to a server, showing it an invite or a code, and (client mode, for the desktop app)
//! keeping a connection and a local port that carries HTTP to it.

use std::{io, sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use futures::io::{AsyncReadExt, AsyncWriteExt};
use libp2p::{Multiaddr, PeerId, Stream, StreamProtocol, identity::Keypair, multiaddr::Protocol};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt as _},
    net::TcpListener,
    sync::{Notify, mpsc},
    time::{sleep, timeout},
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
    wire::{
        EnrolRequest, EnrolResponse, JoinAnswer, JoinChallenge, JoinHello, NONCE_LEN, PROTO_ENROL, PROTO_HTTP,
        PROTO_JOIN, join_proof,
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
    if handle.status.path_of(&server).is_some() {
        return Ok(());
    }
    let try_all = async {
        let mut last = "there is no address to try".to_owned();
        for hint in hints {
            match handle.dial(with_peer(hint, server), server, Duration::from_secs(20)).await {
                Ok(()) => return Ok(()),
                Err(e) => last = e,
            }
        }
        Err(last)
    };
    timeout(wait, try_all).await.unwrap_or_else(|_| Err("it wasn't found in time".into()))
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
        write_message(&mut stream, request, SMALL).await.map_err(|e| e.to_string())?;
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
    /// Relays to hold a place on.
    pub relays: Vec<String>,
    /// Which routes may be used. All, when not said.
    pub layers: Option<Layers>,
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
    },
    /// How the server is reached.
    State {
        /// `connecting`, `local`, `direct`, `relayed` or `offline`.
        path: String,
        /// Why the last try failed.
        #[serde(skip_serializing_if = "String::is_empty")]
        error: String,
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
        /// The server's name.
        #[serde(skip_serializing_if = "String::is_empty", rename = "serverName")]
        server_name: String,
        /// Where the server can be found.
        addrs: Vec<String>,
    },
    /// Something went wrong.
    Error {
        /// What, in words.
        message: String,
        /// Client mode can't go on.
        fatal: bool,
    },
}

fn parse_addrs(list: &[String]) -> Vec<Multiaddr> {
    list.iter().filter_map(|a| a.trim().parse().ok()).collect()
}

/// A device's node: listening anywhere (a hole is punched from a port that is listened on), and never asking a router.
fn device_node(keypair: Keypair, layers: Layers, relays: Vec<Multiaddr>, local: bool) -> Result<Node, String> {
    let listen = ["/ip4/0.0.0.0/udp/0/quic-v1", "/ip4/0.0.0.0/tcp/0", "/ip6/::/udp/0/quic-v1", "/ip6/::/tcp/0"]
        .iter()
        .filter_map(|a| a.parse().ok())
        .collect();
    let layers = Layers { port_map: false, ipv6: false, ..layers };
    Node::start(NodeConfig { keypair, listen, layers, static_relays: relays, local })
}

/// Options of client mode, for tests.
#[derive(Debug, Clone, Default)]
pub struct ClientOptions {
    /// The helper's version.
    pub version: String,
    /// See [`crate::server::Options::local`].
    pub local: bool,
}

/// Runs client mode over these streams until `quit` or the end of the input.
pub async fn run<R, W>(mut input: R, output: W, opts: ClientOptions) -> io::Result<()>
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
    let fail = |message: &str| {
        let _ = out.send(ClientEvent::Error { message: message.to_owned(), fatal: true });
    };
    let mut first = String::new();
    if input.read_line(&mut first).await? == 0 {
        return Ok(());
    }
    let started = async {
        let hello: Hello =
            serde_json::from_str(first.trim()).map_err(|_| "The first line wasn't what client mode needs.")?;
        let seed = Seed::parse(&hello.key).map_err(|_| "The device key can't be read.")?;
        let server: PeerId =
            identity::check_id(&hello.server).ok().and_then(|id| id.parse().ok()).ok_or("That isn't a server's ID.")?;
        let keypair = Keypair::ed25519_from_bytes(*seed.bytes()).map_err(|_| "The device key can't be used.")?;
        let layers = hello.layers.unwrap_or_default();
        let node = device_node(keypair, layers, parse_addrs(&hello.relays), opts.local)?;
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| e.to_string())?;
        Ok::<_, String>((hello, seed, server, node, listener))
    };
    let (hello, seed, server, node, listener) = match started.await {
        Ok(all) => all,
        Err(words) => {
            fail(&words);
            drop(out);
            let _ = writer.await;
            return Ok(());
        }
    };
    let handle = node.handle();
    let hints = parse_addrs(&hello.addrs);
    let port = listener.local_addr().map_or(0, |a| a.port());
    let _ = out.send(ClientEvent::Ready { id: seed.id(), protocol: PROTOCOL, version: opts.version.clone(), port });
    let kick = Arc::new(Notify::new());
    let tasks = [
        tokio::spawn(proxy(listener, handle.clone(), server)),
        tokio::spawn(keep(handle.clone(), server, hints.clone(), out.clone(), kick.clone())),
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
            ClientCommand::NetworkChanged => {
                handle.network_changed();
                handle.disconnect(server);
                kick.notify_one();
            }
            ClientCommand::Addrs => {
                let _ = out.send(ClientEvent::Addrs { addrs: known_addrs(&handle, server, &hints) });
            }
            ClientCommand::Enrol { secret, name, platform } => {
                let (out, handle, hints, relays, seed, local) = (
                    out.clone(),
                    handle.clone(),
                    hints.clone(),
                    parse_addrs(&hello.relays),
                    Seed::parse(&hello.key),
                    opts.local,
                );
                tokio::spawn(async move {
                    let Ok(seed) = seed else { return };
                    let request = EnrolRequest { v: 1, secret, name, platform, ..EnrolRequest::default() };
                    let answer = show_invite(&handle, &seed, server, &hints, relays, request, local).await;
                    let _ = out.send(match answer {
                        Ok(r) => ClientEvent::Enrol {
                            ok: r.ok,
                            reason: r.reason,
                            error: r.error,
                            server_name: r.server_name,
                            addrs: r.addrs,
                        },
                        Err(words) => ClientEvent::Enrol {
                            ok: false,
                            reason: "unreachable".into(),
                            error: words,
                            server_name: String::new(),
                            addrs: Vec::new(),
                        },
                    });
                });
            }
        }
    }
    for task in &tasks {
        task.abort();
    }
    drop(node);
    drop(out);
    let _ = timeout(Duration::from_secs(2), writer).await;
    Ok(())
}

/// Shows an invite: with the device's own key if the server can be reached with it, else from the invite's own key
/// through whatever way in the addresses give (a relay that admits only keys the server lists), speaking for the device.
async fn show_invite(
    handle: &Handle,
    device: &Seed,
    server: PeerId,
    hints: &[Multiaddr],
    relays: Vec<Multiaddr>,
    mut request: EnrolRequest,
    local: bool,
) -> Result<EnrolResponse, String> {
    if connect(handle, server, hints, Duration::from_secs(20)).await.is_ok() {
        return enrol(handle, server, &request).await;
    }
    let invite = identity::enrol_seed(&request.secret);
    let keypair = Keypair::ed25519_from_bytes(*invite.bytes()).map_err(|e| e.to_string())?;
    let node = device_node(keypair, Layers::default(), relays, local)?;
    let by_invite = node.handle();
    connect(&by_invite, server, hints, Duration::from_secs(40)).await?;
    request.device = device.id();
    request.device_sig =
        STANDARD.encode(device.sign(&identity::enrol_binding(&server.to_string(), &by_invite.peer_id.to_string())));
    enrol(&by_invite, server, &request).await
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
    out.truncate(12);
    out
}

/// Keeps the connection to the server, and says how it is.
async fn keep(
    handle: Handle,
    server: PeerId,
    hints: Vec<Multiaddr>,
    out: mpsc::UnboundedSender<ClientEvent>,
    kick: Arc<Notify>,
) {
    let mut wait = Duration::from_secs(1);
    let mut last = String::new();
    let say = |path: &str, error: &str, last: &mut String| {
        let key = format!("{path}|{error}");
        if *last != key {
            *last = key;
            let _ = out.send(ClientEvent::State { path: path.into(), error: error.into() });
        }
    };
    loop {
        if let Some((path, _)) = handle.status.path_of(&server) {
            say(path, "", &mut last);
            wait = Duration::from_secs(1);
            tokio::select! {
                () = handle.status.changed.notified() => {}
                () = kick.notified() => {}
            }
            sleep(Duration::from_millis(300)).await;
            continue;
        }
        say("connecting", "", &mut last);
        match connect(&handle, server, &hints, Duration::from_secs(60)).await {
            Ok(()) => wait = Duration::from_secs(1),
            Err(e) => {
                say("offline", &e, &mut last);
                tokio::select! {
                    () = sleep(wait) => {}
                    () = kick.notified() => {}
                }
                wait = (wait * 2).min(Duration::from_secs(60));
            }
        }
    }
}

/// Carries each connection to the local port to a new stream to the server.
async fn proxy(listener: TcpListener, handle: Handle, server: PeerId) {
    loop {
        let Ok((mut local, _)) = listener.accept().await else { return };
        let mut control = handle.control.clone();
        tokio::spawn(async move {
            let Ok(stream) = control.open_stream(server, StreamProtocol::new(PROTO_HTTP)).await else { return };
            let mut remote = stream.compat();
            let _ = tokio::io::copy_bidirectional(&mut local, &mut remote).await;
        });
    }
}
