// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `join`: a device with no keyboard and no camera shows a short code and waits for someone signed in to type it into
//! the server. Both turn the code into two keys, find each other on the public address book by the first, and prove to
//! each other that they know the second without sending it.
//!
//! While the code is shown, a phone on the same network can set the device up with it too ([`crate::tv`]).

use std::{collections::HashMap, io, time::Duration};

use libp2p::{Multiaddr, PeerId, identity::Keypair};
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt},
    sync::mpsc,
    time::{Instant, sleep, sleep_until},
};
use wms_p2p::{Layers, Seed, codes, identity};

use crate::{
    client::{Joined, connect_any, join_with},
    node::{Handle, Node, NodeConfig},
    tv::{self, Gift},
    wire::{EnrolResponse, join_key},
};

/// What `join` writes, a line at a time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum JoinEvent {
    /// The code to show. Good for `expires_in_secs`.
    Code {
        /// As it is typed: `K7QM-2XHD`.
        code: String,
        /// What to show as a QR code beside it: the code, and where this device is on its network.
        link: String,
        /// How long it waits.
        #[serde(rename = "expiresInSecs")]
        expires_in_secs: i64,
    },
    /// For an app that asked with `systemNearby`: what to announce through the system's own service discovery while the
    /// code is shown. Again when this device's addresses changed: it replaces what was announced.
    Announce {
        /// The service's type, `_p2p._udp`.
        service: String,
        /// Its instance name.
        name: String,
        /// Its port.
        port: u16,
        /// The strings of its TXT record.
        txt: Vec<String>,
    },
    /// A server took the code, and answered.
    Joined {
        /// Which server.
        #[serde(rename = "serverId")]
        server_id: String,
        /// It put the device on the list.
        ok: bool,
        /// Why not, for apps.
        reason: String,
        /// Why not, in words.
        error: String,
        /// A code that signs this device in, once, within a few minutes.
        code: String,
        /// The server's name.
        #[serde(rename = "serverName")]
        server_name: String,
        /// Where it can be found.
        addrs: Vec<String>,
        /// The server's own relays already let this device through.
        #[serde(rename = "relayReady")]
        relay_ready: bool,
    },
    /// A phone nearby knows the code: show this until something else comes. The person compares it with the phone.
    Compare {
        /// One of [`tv::PICTURES`].
        picture: String,
        /// Four digits.
        digits: String,
    },
    /// The phone hands this over: say whose server it is, and ask for OK. The app answers `{"type":"answer","ok":true}`.
    Offered {
        /// What it hands over.
        #[serde(flatten)]
        gift: Gift,
    },
    /// The app said yes: it goes on with what was offered, and this program ends.
    Taken {},
    /// Nothing came of the phone: show the code again.
    Stopped {},
    /// Too many phones tried a wrong code. Typing it into a server still works; a phone nearby needs a new one.
    NearbyOff {},
    /// Nothing came of it: `expired` when no server took the code in time.
    Error {
        /// What, in words.
        message: String,
    },
}

async fn say<W: AsyncWrite + Unpin>(out: &mut W, event: &JoinEvent) -> io::Result<()> {
    let mut line = serde_json::to_string(event).map_err(io::Error::other)?;
    line.push('\n');
    out.write_all(line.as_bytes()).await?;
    out.flush().await
}

/// What the app says first: the device's key, and what to call it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JoinRequest {
    /// The device's key, base64.
    pub key: String,
    /// What to call the device in the server's list.
    pub name: String,
    /// `desktop`, `android`, `apple` and so on.
    pub platform: String,
    /// Relays to reach a server through, each ending in `/p2p/` and the relay's ID.
    pub relays: Vec<String>,
    /// Which routes may be used. The address book can't be left out: it is how the server is found.
    pub layers: Option<Layers>,
    /// The app announces this device itself, through the system (Bonjour): on iPhone, iPad and Apple TV a program may not
    /// speak mDNS on a socket of its own. It is told what to announce.
    pub system_nearby: bool,
}

/// What the app may say while the code is shown.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum JoinCommand {
    /// The person's answer to what was offered.
    Answer { ok: bool },
}

/// Options of `join`, for tests.
#[derive(Debug, Clone, Default)]
pub struct JoinOptions {
    /// See [`crate::server::Options::local`].
    pub local: bool,
    /// See [`crate::server::Options::bootstrap`].
    pub bootstrap: Vec<Multiaddr>,
    /// How long the code waits. The code's own fifteen minutes when not said.
    pub ttl: Option<Duration>,
}

/// The node `join` runs, and the one with the code's own key, made when first wanted: for a server found but not
/// reached with the device's own key, whose only way in is its own relay, which admits the device only once it is
/// listed. That relay admits the code's own key while the code waits.
struct Search<'a> {
    handle: Handle,
    code: String,
    /// The code's keys, by the hour that is in them.
    keys: HashMap<i64, codes::Keys>,
    shown: i64,
    seed: &'a Seed,
    request: &'a JoinRequest,
    layers: Layers,
    relays: Vec<Multiaddr>,
    opts: &'a JoinOptions,
    by_code: HashMap<String, Node>,
}

/// A node for `join`: listening (a hole is punched from a port that is listened on), and never asking a router.
fn make_node(
    opts: &JoinOptions,
    relays: &[Multiaddr],
    keypair: Keypair,
    layers: Layers,
    nearby: bool,
) -> Result<Node, String> {
    let listen = if opts.local { "/ip4/127.0.0.1/tcp/0" } else { "/ip4/0.0.0.0/tcp/0" };
    let mut listen: Vec<Multiaddr> = listen.parse::<Multiaddr>().into_iter().collect();
    if !opts.local {
        listen.extend("/ip4/0.0.0.0/udp/0/quic-v1".parse::<Multiaddr>());
    }
    Node::start(NodeConfig {
        listen,
        static_relays: relays.to_vec(),
        local: opts.local,
        bootstrap: opts.bootstrap.clone(),
        nearby: nearby && !opts.local,
        ..NodeConfig::new(keypair, layers)
    })
}

impl Search<'_> {
    /// Asks a server found under the code with the code's own key, speaking for the device.
    async fn by_code(&mut self, found: PeerId, keys: &codes::Keys) -> Joined {
        if !self.by_code.contains_key(&keys.find) {
            let Some(find) = codes::unhex(&keys.find) else { return Joined::NotIt };
            let seed = identity::join_enrol_seed(&find);
            let Ok(keypair) = Keypair::ed25519_from_bytes(*seed.bytes()) else { return Joined::Later };
            // It only goes where the device's own node found the server.
            let layers = Layers { dht: false, ..self.layers };
            match make_node(self.opts, &self.relays, keypair, layers, false) {
                Ok(node) => self.by_code.insert(keys.find.clone(), node),
                Err(_) => return Joined::Later,
            };
        }
        let Some(node) = self.by_code.get(&keys.find) else { return Joined::Later };
        let by_code = node.handle();
        let addrs = self.handle.status.addrs_of(&found);
        if connect_any(&by_code, found, &addrs, &self.relays, Duration::from_secs(25)).await.is_err() {
            return Joined::Later;
        }
        join_with(&by_code, found, keys, &self.request.name, &self.request.platform, Some(self.seed)).await
    }

    /// The code's keys for one hour. They cost a moment, so each is made once.
    async fn keys(&mut self, hour: i64) -> Option<codes::Keys> {
        if let Some(keys) = self.keys.get(&hour) {
            return Some(keys.clone());
        }
        let code = self.code.clone();
        let keys = tokio::task::spawn_blocking(move || codes::keys(&code, hour)).await.ok()??;
        self.keys.insert(hour, keys.clone());
        Some(keys)
    }

    /// Looks for the server until one took the code.
    async fn until_found(&mut self) -> (PeerId, EnrolResponse) {
        let mut liars = Vec::new();
        let mut every = Duration::from_secs(4);
        loop {
            for hour in codes::hours(self.shown, unix()) {
                let Some(keys) = self.keys(hour).await else { continue };
                if let Some(found) = self.look(&keys, &mut liars).await {
                    return found;
                }
            }
            sleep(every).await;
            every = (every + Duration::from_secs(1)).min(Duration::from_secs(10));
        }
    }

    /// Looks for the server that waits for this code, once: who the address book says is under it, tried one by one.
    /// A node that announced itself under the code's key and couldn't prove it knows the code is not asked twice.
    async fn look(&mut self, keys: &codes::Keys, liars: &mut Vec<PeerId>) -> Option<(PeerId, EnrolResponse)> {
        let find = codes::unhex(&keys.find)?;
        // A device that has only just started may know nobody yet: the address book is asked to fill its table.
        if self.handle.status.read(|s| s.dht_peers == 0) {
            self.handle.network_changed();
        }
        for found in self.handle.providers(join_key(&find), Duration::from_secs(30)).await {
            if found == self.handle.peer_id || liars.contains(&found) {
                continue;
            }
            let mut verdict = Joined::Later;
            if self.handle.dial_peer(found, Duration::from_secs(25)).await.is_ok() {
                verdict = join_with(&self.handle, found, keys, &self.request.name, &self.request.platform, None).await;
            }
            if verdict == Joined::Later {
                verdict = self.by_code(found, keys).await;
            }
            match verdict {
                Joined::Done(response) => return Some((found, response)),
                Joined::NotIt => liars.push(found),
                Joined::Later => {}
            }
        }
        None
    }
}

/// How `join` ended, for the program's exit code: 0 when a server answered or the app gave up, 1 when the time ran
/// out or something failed, 2 when what it was given couldn't be read.
pub type Ended = u8;

/// Runs `join`: the first line of the input is a [`JoinRequest`]. Ends when a server answered, when the code's time is
/// up, or when the input closes.
pub async fn run<R, W>(mut input: R, mut output: W, opts: JoinOptions) -> io::Result<Ended>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut first = String::new();
    input.read_line(&mut first).await?;
    let error = |message: &str| JoinEvent::Error { message: message.to_owned() };
    let request: JoinRequest = match serde_json::from_str(first.trim()) {
        Ok(r) => r,
        Err(_) => {
            say(&mut output, &error("The first line wasn't a join request with a key.")).await?;
            return Ok(2);
        }
    };
    let Ok(seed) = Seed::parse(&request.key) else {
        say(&mut output, &error("The device key can't be read.")).await?;
        return Ok(2);
    };
    let Ok(code) = codes::generate() else {
        say(&mut output, &error("The system gave no random numbers.")).await?;
        return Ok(1);
    };
    let Some(clean) = codes::clean(&code) else {
        say(&mut output, &error("The code couldn't be made.")).await?;
        return Ok(1);
    };
    let Ok(keypair) = Keypair::ed25519_from_bytes(*seed.bytes()) else {
        say(&mut output, &error("The device key can't be used.")).await?;
        return Ok(2);
    };
    // The address book is how the server is found; relays and hole punching are how one behind a router is reached.
    let asked = request.layers.unwrap_or_default();
    let layers = Layers { dht: true, port_map: false, ipv6: false, ..asked };
    let relays = if layers.relay { crate::client::parse_addrs(&request.relays) } else { Vec::new() };
    let node = match make_node(&opts, &relays, keypair, layers, !request.system_nearby) {
        Ok(node) => node,
        Err(e) => {
            say(&mut output, &error(&e)).await?;
            return Ok(1);
        }
    };
    let handle = node.handle();
    let mut search = Search {
        handle: node.handle(),
        code: clean.clone(),
        keys: HashMap::new(),
        shown: unix(),
        seed: &seed,
        request: &request,
        layers,
        relays,
        opts: &opts,
        by_code: HashMap::new(),
    };
    let ttl = opts.ttl.unwrap_or(Duration::from_secs(codes::TTL.unsigned_abs()));
    let mut at = own_addrs(&handle, opts.local).await;
    let link = tv::link(&handle.peer_id, &code, &at);
    let expires_in_secs = i64::try_from(ttl.as_secs()).unwrap_or(codes::TTL);
    say(&mut output, &JoinEvent::Code { code, link, expires_in_secs }).await?;
    if request.system_nearby {
        say(&mut output, &tv::announce(&handle.peer_id, &at)).await?;
    }
    let mut look_again = tokio::time::interval(Duration::from_secs(5));
    let mut end = Instant::now() + ttl;
    let (events, mut said) = mpsc::unbounded_channel();
    let (answer, mut answers) = mpsc::unbounded_channel();
    let found = search.until_found();
    let nearby = tv::serve(&handle, &clean, (&request.name, &request.platform), &events, &mut answers);
    let (mut found, mut nearby) = (std::pin::pin!(found), std::pin::pin!(nearby));
    let mut lines = input.lines();
    // A phone and this device are at it: the code's end waits for them, which takes minutes at most.
    let mut talking = false;
    loop {
        tokio::select! {
            biased;
            Some(event) = said.recv() => {
                talking = matches!(event, JoinEvent::Compare { .. } | JoinEvent::Offered { .. });
                say(&mut output, &event).await?;
            }
            () = &mut nearby => {
                say(&mut output, &JoinEvent::Taken {}).await?;
                return Ok(0);
            }
            (server, r) = &mut found, if !talking => {
                say(&mut output, &JoinEvent::Joined {
                    server_id: server.to_string(),
                    ok: r.ok,
                    reason: r.reason,
                    error: r.error,
                    code: r.code,
                    server_name: r.server_name,
                    addrs: r.addrs,
                    relay_ready: r.relay_ready,
                }).await?;
                return Ok(0);
            }
            line = lines.next_line() => match line? {
                // The app's closing the input gives up.
                None => return Ok(0),
                Some(line) => if let Ok(JoinCommand::Answer { ok }) = serde_json::from_str(&line) {
                    let _ = answer.send(ok);
                },
            },
            _ = look_again.tick(), if request.system_nearby => {
                let now = tv::at_home(handle.status.read(|s| s.listen.clone()), opts.local);
                if now != at {
                    at = now;
                    say(&mut output, &tv::announce(&handle.peer_id, &at)).await?;
                }
            }
            () = sleep_until(end) => {
                if !talking {
                    say(&mut output, &error("expired")).await?;
                    return Ok(1);
                }
                end = Instant::now() + Duration::from_secs(5);
            }
        }
    }
}

fn unix() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// Where this device is on its network, for the QR code. It has only just begun to listen.
async fn own_addrs(handle: &Handle, local: bool) -> Vec<Multiaddr> {
    let mut addrs = Vec::new();
    for _ in 0..20 {
        let now = tv::at_home(handle.status.read(|s| s.listen.clone()), local);
        // They come one by one: done when no more did.
        if !now.is_empty() && now.len() == addrs.len() {
            break;
        }
        addrs = now;
        sleep(Duration::from_millis(50)).await;
    }
    addrs
}
