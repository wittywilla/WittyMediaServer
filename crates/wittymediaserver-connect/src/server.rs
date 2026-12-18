// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Server mode: the helper the server starts. The first line on its standard input is the per-start secret; after that
//! each line is a command, and each line it writes is an event (see `wms_p2p::control`).

use std::{collections::HashSet, io, sync::Arc, time::Duration};

use futures::StreamExt;
use libp2p::{Multiaddr, StreamProtocol, identity::Keypair, multiaddr::Protocol};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt},
    sync::mpsc,
    task::{AbortHandle, JoinSet},
    time::sleep,
};
use wms_p2p::{
    Seed,
    control::{
        Addrs, Command, Connected, Counters, Event, HelperSettings, OwnRelayState, PROTOCOL, Ready, RelayState,
        State,
    },
};

use crate::{
    node::{Handle, Node, NodeConfig},
    registrar::{keep_registered, parse_relay_addr},
    selftest,
    shared::{Ctx, Shared, now},
    streams::{serve_enrol, serve_http, serve_join},
    wire::{PROTO_ENROL, PROTO_HTTP, PROTO_JOIN, join_key, relay_key},
};

/// How the server-mode helper is made. The defaults are for the real thing.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The helper's version, told in `ready`.
    pub version: String,
    /// Where to listen instead of every network card on the port. For tests.
    pub listen: Option<Vec<Multiaddr>>,
    /// For tests, which must never reach the internet: no public address book, and this computer's addresses count.
    pub local: bool,
}

#[derive(Clone, Copy)]
enum Kind {
    Http,
    Enrol,
    Join,
}

struct Running {
    node: Node,
    sig: String,
    tasks: Vec<AbortHandle>,
}

impl Drop for Running {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

struct Server {
    shared: Arc<Shared>,
    opts: Options,
    running: Option<Running>,
}

/// What makes the node have to be made again when it changes. Everything else is taken in while it runs.
fn signature(s: &HelperSettings) -> String {
    let own: Vec<(&str, &str)> = s.own_relays.iter().map(|r| (r.addr.as_str(), r.key.as_str())).collect();
    serde_json::to_string(&(&s.key, s.port, s.layers, &s.static_relays, own)).unwrap_or_default()
}

fn listen_addrs(port: u16) -> Vec<Multiaddr> {
    [
        format!("/ip4/0.0.0.0/udp/{port}/quic-v1"),
        format!("/ip6/::/udp/{port}/quic-v1"),
        format!("/ip4/0.0.0.0/tcp/{port}"),
        format!("/ip6/::/tcp/{port}"),
    ]
    .iter()
    .filter_map(|a| a.parse().ok())
    .collect()
}

impl Server {
    fn apply(&mut self, s: HelperSettings) {
        let sig = signature(&s);
        if self.running.as_ref().is_some_and(|r| r.sig != sig) {
            self.running = None;
        }
        self.shared.apply(&s);
        if self.running.is_none() {
            match self.start(&s, sig) {
                Ok(running) => self.running = Some(running),
                Err(words) => self.shared.fail(&words, true),
            }
        }
        if let Some(running) = &self.running {
            sync_joins(&self.shared, &running.node.handle(), false);
        }
    }

    fn start(&self, s: &HelperSettings, sig: String) -> Result<Running, String> {
        let seed = Seed::parse(&s.key).map_err(|_| "The connection key can't be read.".to_owned())?;
        if seed.id() != s.id {
            return Err("The connection key isn't the one the server's ID is made from.".into());
        }
        let keypair = Keypair::ed25519_from_bytes(*seed.bytes()).map_err(|e| e.to_string())?;
        let mut static_relays = Vec::new();
        let mut community = HashSet::new();
        for text in &s.static_relays {
            if let Ok((addr, id)) = parse_relay_addr(text) {
                static_relays.push(addr);
                community.insert(id);
            }
        }
        let listen = self.opts.listen.clone().unwrap_or_else(|| listen_addrs(s.port));
        let node = Node::start(NodeConfig {
            keypair,
            listen,
            layers: s.layers,
            static_relays,
            local: self.opts.local,
        })?;
        let handle = node.handle();
        let port = if s.port != 0 {
            s.port
        } else {
            handle.status.read(|st| st.listen.iter().find_map(port_of)).unwrap_or(0)
        };
        self.shared.live(|l| {
            l.own = s
                .own_relays
                .iter()
                .map(|r| OwnRelayState { addr: r.addr.clone(), state: "wait".into(), error: String::new() })
                .collect();
            l.community = community;
            l.port = port;
            l.started = now();
            l.provided.clear();
            l.offers.clear();
            l.local = self.opts.local;
        });
        let ctx = Ctx { shared: self.shared.clone(), handle: handle.clone() };
        let mut tasks = Vec::new();
        for (proto, kind) in [(PROTO_HTTP, Kind::Http), (PROTO_ENROL, Kind::Enrol), (PROTO_JOIN, Kind::Join)] {
            let incoming = handle
                .control
                .clone()
                .accept(StreamProtocol::new(proto))
                .map_err(|_| "A second connection node started in this program.".to_owned())?;
            let task = tokio::spawn(accept_loop(ctx.clone(), incoming, kind));
            tasks.push(task.abort_handle());
        }
        for (index, relay) in s.own_relays.iter().enumerate() {
            let task = tokio::spawn(keep_registered(
                self.shared.clone(),
                handle.clone(),
                index,
                relay.addr.clone(),
                relay.key.clone(),
            ));
            tasks.push(task.abort_handle());
        }
        let task = tokio::spawn(report(ctx.clone()));
        tasks.push(task.abort_handle());
        if s.layers.relay && s.layers.dht {
            let task = tokio::spawn(find_relays(ctx));
            tasks.push(task.abort_handle());
        }
        self.shared.say(Event::Ready(Ready {
            id: s.id.clone(),
            protocol: PROTOCOL,
            version: self.opts.version.clone(),
        }));
        Ok(Running { node, sig, tasks })
    }
}

fn port_of(a: &Multiaddr) -> Option<u16> {
    a.iter().find_map(|p| match p {
        Protocol::Tcp(port) | Protocol::Udp(port) if port != 0 => Some(port),
        _ => None,
    })
}

async fn accept_loop(ctx: Ctx, mut incoming: libp2p_stream::IncomingStreams, kind: Kind) {
    let mut set = JoinSet::new();
    while let Some((peer, stream)) = incoming.next().await {
        while set.try_join_next().is_some() {}
        let ctx = ctx.clone();
        match kind {
            Kind::Http => set.spawn(serve_http(ctx, peer, stream)),
            Kind::Enrol => set.spawn(serve_enrol(ctx, peer, stream)),
            Kind::Join => set.spawn(serve_join(ctx, peer, stream)),
        };
    }
}

/// Tells the address book about the codes that wait, and stops telling it about the ones that don't. `again` tells it
/// about all of them again: this server's addresses changed, and a record holds the addresses it was made with.
pub fn sync_joins(shared: &Shared, handle: &Handle, again: bool) {
    if !shared.live(|l| l.layers.dht) {
        return;
    }
    let at = now();
    let (want, had) = shared.live(|l| {
        let want: HashSet<String> = l.joins.iter().filter(|j| j.expires_at > at).map(|j| j.find.clone()).collect();
        let had = std::mem::replace(&mut l.provided, want.clone());
        (want, had)
    });
    for find in &want {
        if (again || !had.contains(find))
            && let Some(bytes) = wms_p2p::codes::unhex(find)
        {
            handle.provide(join_key(&bytes));
        }
    }
    for find in had.difference(&want) {
        if let Some(bytes) = wms_p2p::codes::unhex(find) {
            handle.unprovide(join_key(&bytes));
        }
    }
}

/// How the node is doing, as the server reads it.
fn build_state(ctx: &Ctx) -> State {
    let shared = &ctx.shared;
    let status = &ctx.handle.status;
    let (port, started, own, community, offers) =
        shared.live(|l| (l.port, l.started, l.own.clone(), l.community.clone(), l.offers.clone()));
    status.read(|s| {
        let direct: Vec<String> = s
            .external
            .iter()
            .filter(|a| crate::node::relay_of(a).is_none() && crate::node::spoken(a))
            .map(ToString::to_string)
            .collect();
        let reachability = if !direct.is_empty() {
            "public"
        } else if !s.reserved.is_empty() || !s.conns.is_empty() {
            "private"
        } else {
            "unknown"
        };
        let mut devices = Vec::new();
        let mut seen = HashSet::new();
        for (peer, _) in s.conns.values() {
            if !seen.insert(*peer) || !shared.listed(peer) {
                continue;
            }
            if let Some((path, relay)) = crate::node::path_in(s, peer) {
                devices.push(Connected {
                    id: peer.to_string(),
                    path: path.into(),
                    limited: relay.is_some_and(|r| !community.contains(&r)),
                });
            }
        }
        devices.sort_by(|a, b| a.id.cmp(&b.id));
        let mut relays: Vec<RelayState> = s
            .reserved
            .iter()
            .map(|r| RelayState {
                id: r.to_string(),
                community: community.contains(r),
                allows: offers.get(r).map(|o| o.words()).unwrap_or_default(),
            })
            .collect();
        relays.sort_by(|a, b| a.id.cmp(&b.id));
        State {
            reachability: reachability.into(),
            nat_udp: "unknown".into(),
            nat_tcp: "unknown".into(),
            port,
            started,
            dht_peers: s.dht_peers,
            reachable: direct,
            unreachable: Vec::new(),
            relays,
            own_relays: own,
            mapping: s.mapping.clone(),
            devices,
        }
    })
}

fn addr_strings(handle: &Handle) -> Vec<String> {
    handle.status.addrs().iter().map(ToString::to_string).collect()
}

/// Tells the server how things are, soon after they change and never in a hurry: the first time at once.
async fn report(ctx: Ctx) {
    let mut last: Option<(State, Vec<String>, Counters)> = None;
    loop {
        let state = build_state(&ctx);
        let addrs = addr_strings(&ctx.handle);
        let counters = ctx.shared.counters();
        let before = last.as_ref();
        if before.is_none_or(|(s, _, _)| *s != state) {
            ctx.shared.say(Event::State(Box::new(state.clone())));
        }
        if before.is_none_or(|(_, a, _)| *a != addrs) {
            ctx.shared.say(Event::Addrs(Addrs { addrs: addrs.clone() }));
            sync_joins(&ctx.shared, &ctx.handle, true);
        }
        if before.is_none_or(|(_, _, c)| *c != counters) {
            ctx.shared.say(Event::Counters(counters));
        }
        last = Some((state, addrs, counters));
        tokio::select! {
            () = ctx.handle.status.changed.notified() => {}
            () = ctx.shared.dirty.notified() => {}
        }
        sleep(Duration::from_secs(2)).await;
    }
}

/// Looks for relays that carry whole connections, on the public address book, while fewer than two hold a place.
async fn find_relays(ctx: Ctx) {
    sleep(Duration::from_secs(20)).await;
    loop {
        let mut held = ctx.handle.status.read(|s| s.reserved.len());
        if held < 2 {
            let found = ctx.handle.providers(relay_key(), Duration::from_secs(45)).await;
            for peer in found {
                if peer == ctx.handle.peer_id || ctx.handle.status.read(|s| s.reserved.contains(&peer)) {
                    continue;
                }
                let addr = Multiaddr::empty().with(Protocol::P2p(peer));
                if ctx.handle.reserve(addr, peer, Duration::from_secs(30)).await.is_ok() {
                    ctx.shared.live(|l| l.community.insert(peer));
                    held += 1;
                    if held >= 2 {
                        break;
                    }
                }
            }
        }
        sleep(Duration::from_secs(300)).await;
    }
}

/// Runs server mode over these streams until `quit` or the end of the input.
pub async fn run<R, W>(mut input: R, output: W, opts: Options) -> io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let mut secret = String::new();
    if input.read_line(&mut secret).await? == 0 {
        return Ok(());
    }
    let secret = secret.trim().to_owned();
    let (out, mut events) = mpsc::unbounded_channel::<Event>();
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
    let shared = Shared::new(out, secret);
    let mut server = Server { shared: shared.clone(), opts, running: None };
    let mut line = String::new();
    loop {
        line.clear();
        if input.read_line(&mut line).await? == 0 {
            break;
        }
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        let command: Command = match serde_json::from_str(text) {
            Ok(c) => c,
            Err(_) => {
                shared.fail("The helper didn't understand a line the server sent.", false);
                continue;
            }
        };
        match command {
            Command::Settings(s) => server.apply(*s),
            Command::Enrol(answer) => shared.answered(answer),
            Command::NetworkChanged => {
                if let Some(r) = &server.running {
                    r.node.handle().network_changed();
                }
            }
            Command::Addrs => {
                if let Some(r) = &server.running {
                    shared.say(Event::Addrs(Addrs { addrs: addr_strings(&r.node.handle()) }));
                }
            }
            Command::Test(ask) => {
                let ctx = server.running.as_ref().map(|r| Ctx { shared: shared.clone(), handle: r.node.handle() });
                let shared = shared.clone();
                tokio::spawn(async move {
                    let tested = selftest::connection_test(ctx, ask.reference).await;
                    shared.say(Event::Tested(tested));
                });
            }
            Command::RelayCheck(ask) => {
                let (shared, local) = (shared.clone(), server.opts.local);
                tokio::spawn(async move {
                    let checked = selftest::relay_check(&ask.addr, ask.reference, local).await;
                    shared.say(Event::RelayChecked(checked));
                });
            }
            Command::Quit => break,
        }
    }
    drop(server);
    drop(shared);
    // The tasks that still hold the sender are being stopped: what is already said gets out, and nothing waits for them.
    let _ = tokio::time::timeout(Duration::from_secs(2), writer).await;
    Ok(())
}
