// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Server mode: the helper the server starts. The first line on its standard input is the per-start secret; after that
//! each line is a command, and each line it writes is an event (see `wms_p2p::control`).

use std::{collections::HashSet, io, sync::Arc, time::Duration};

use libp2p::{Multiaddr, StreamProtocol, identity::Keypair, multiaddr::Protocol};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt},
    sync::mpsc,
    task::{AbortHandle, JoinSet},
    time::sleep,
};
use wittyrelay::{desk::Desk, flow::Flow};
use wms_p2p::{
    Seed,
    control::{
        Addrs, Command, Connected, Counters, Event, HelperSettings, OwnRelayState, PROTOCOL, PublicUse, Ready,
        RelayState, State,
    },
};

use crate::{
    builtin, introducers,
    node::{Handle, Node, NodeConfig},
    pinholes::{PinholeReport, Pinholes},
    portmap::PortMap,
    registrar::{PUBLIC_AT_ONCE, keep_public, keep_registered, parse_relay_addr, read_code},
    selftest,
    shared::{Ctx, Shared, now},
    streams::{serve_enrol, serve_http, serve_join, serve_meet, serve_where},
    wire::{
        PROTO_ENROL, PROTO_HTTP, PROTO_JOIN, PROTO_MEET, PROTO_REGISTER, PROTO_RELAY_INFO, PROTO_WEB, PROTO_WHERE,
        join_key,
    },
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
    /// Where the address book starts from, for tests: see [`NodeConfig::bootstrap`].
    pub bootstrap: Vec<Multiaddr>,
}

#[derive(Clone, Copy)]
enum Kind {
    Http,
    /// The same for a browser.
    Web,
    Meet,
    Enrol,
    Join,
    Where,
}

struct Running {
    node: Node,
    sig: String,
    tasks: Vec<AbortHandle>,
    pinholes: Option<Pinholes>,
    portmap: Option<PortMap>,
    /// The codes of the owner's relays, and the tasks that keep this server registered with them.
    own: (Vec<String>, Vec<String>),
    own_tasks: Vec<AbortHandle>,
    /// The relay this server is for others.
    desk: Arc<Desk>,
}

impl Drop for Running {
    fn drop(&mut self) {
        for task in self.tasks.iter().chain(&self.own_tasks) {
            task.abort();
        }
        // The router is closed again, behind: nothing waits for it.
        let (pinholes, portmap) = (self.pinholes.take(), self.portmap.take());
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                tokio::join!(
                    async {
                        if let Some(p) = &pinholes {
                            p.close().await
                        }
                    },
                    async {
                        if let Some(p) = &portmap {
                            p.close().await
                        }
                    },
                );
            });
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
    serde_json::to_string(&(&s.key, s.port, s.layers, &s.static_relays)).unwrap_or_default()
}

fn listen_addrs(port: u16) -> Vec<Multiaddr> {
    [
        format!("/ip4/0.0.0.0/udp/{port}/quic-v1"),
        format!("/ip6/::/udp/{port}/quic-v1"),
        format!("/ip4/0.0.0.0/udp/{port}/webrtc-direct"),
        format!("/ip6/::/udp/{port}/webrtc-direct"),
        format!("/ip4/0.0.0.0/tcp/{port}"),
        format!("/ip6/::/tcp/{port}"),
    ]
    .iter()
    .filter_map(|a| a.parse().ok())
    .collect()
}

impl Running {
    /// Registers with these relays from now on, and with the nearest of those for everybody, and no others. Nothing else is disturbed: a film being watched goes on.
    fn keep_own(&mut self, shared: &Arc<Shared>, codes: &[String], public: &[String]) {
        if self.own.0 == codes && self.own.1 == public {
            return;
        }
        for task in self.own_tasks.drain(..) {
            task.abort();
        }
        let handle = self.node.handle();
        let now: Vec<libp2p::PeerId> = codes.iter().filter_map(|c| read_code(c).ok()).map(|r| r.id).collect();
        let had: Vec<libp2p::PeerId> = shared.live(|l| l.own.iter().filter_map(|r| r.id.parse().ok()).collect());
        for gone in had.into_iter().filter(|id| !now.contains(id)) {
            handle.release(gone);
            shared.live(|l| {
                l.whole.remove(&gone);
                l.offers.remove(&gone);
            });
        }
        shared.live(|l| {
            l.own = codes
                .iter()
                .map(|code| OwnRelayState {
                    id: read_code(code).map(|r| r.id.to_string()).unwrap_or_default(),
                    state: "wait".into(),
                    ..OwnRelayState::default()
                })
                .collect();
            let chosen = Some(PublicUse { chosen: true, ..PublicUse::default() });
            let place = OwnRelayState { state: "wait".into(), public: chosen, ..OwnRelayState::default() };
            l.own.extend(std::iter::repeat_n(place, public.len().min(PUBLIC_AT_ONCE)));
        });
        shared.reset_passes(codes.len() + public.len().min(PUBLIC_AT_ONCE));
        for (index, code) in codes.iter().enumerate() {
            let task = tokio::spawn(keep_registered(shared.clone(), handle.clone(), index, code.clone(), false));
            self.own_tasks.push(task.abort_handle());
        }
        if !public.is_empty() {
            let task = tokio::spawn(keep_public(shared.clone(), handle.clone(), codes.len(), public.to_vec()));
            self.own_tasks.push(task.abort_handle());
        }
        self.own = (codes.to_vec(), public.to_vec());
        handle.status.changed.notify_one();
    }
}

impl Server {
    fn apply(&mut self, s: HelperSettings) {
        let sig = signature(&s);
        if self.running.as_ref().is_some_and(|r| r.sig != sig) {
            self.running = None;
        }
        let gone = self.shared.apply(&s);
        if self.running.is_none() {
            match self.start(&s, sig) {
                Ok(running) => self.running = Some(running),
                Err(words) => self.shared.fail(&words, true),
            }
        }
        if let Some(running) = &mut self.running {
            for device in gone {
                running.node.handle().disconnect(device);
            }
            builtin::apply(&running.desk, &running.node.handle(), &s);
            // Those the owner added themself aren't chosen a second time.
            let public: Vec<String> = s.public_relays.iter().filter(|c| !s.own_relays.contains(c)).cloned().collect();
            running.keep_own(&self.shared, &s.own_relays, &public);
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
        let mut whole = HashSet::new();
        for text in &s.static_relays {
            if let Ok((addr, id)) = parse_relay_addr(text) {
                static_relays.push(addr);
                whole.insert(id);
            }
        }
        let listen = self.opts.listen.clone().unwrap_or_else(|| listen_addrs(s.port));
        let id = keypair.public().to_peer_id();
        let web = wittyrelay::web::certhash(&keypair)?;
        let (desk, circuits) = builtin::open(&self.shared, id, &s.name, web, s.relay.as_ref())?;
        let node = Node::start(NodeConfig {
            listen,
            static_relays,
            local: self.opts.local,
            bootstrap: self.opts.bootstrap.clone(),
            relay: Some(circuits),
            server: true,
            ..NodeConfig::new(keypair, s.layers)
        })?;
        let handle = node.handle();
        let port =
            if s.port != 0 { s.port } else { handle.status.read(|st| st.listen.iter().find_map(port_of)).unwrap_or(0) };
        self.shared.live(|l| {
            l.own = Vec::new();
            l.whole = whole;
            l.port = port;
            l.started = now();
            l.provided.clear();
            l.offers.clear();
            l.local = self.opts.local;
            l.pinholes = PinholeReport::default();
        });
        self.shared.reset_passes(0);
        let ctx = Ctx { shared: self.shared.clone(), handle: handle.clone() };
        let mut tasks = Vec::new();
        for (proto, kind) in [
            (PROTO_HTTP, Kind::Http),
            (PROTO_WEB, Kind::Web),
            (PROTO_MEET, Kind::Meet),
            (PROTO_ENROL, Kind::Enrol),
            (PROTO_JOIN, Kind::Join),
            (PROTO_WHERE, Kind::Where),
        ] {
            let incoming = handle
                .control
                .clone()
                .accept(StreamProtocol::new(proto))
                .map_err(|_| "A second connection node started in this program.".to_owned())?;
            let task = tokio::spawn(accept_loop(ctx.clone(), incoming, kind));
            tasks.push(task.abort_handle());
        }
        for (proto, register) in [(PROTO_REGISTER, true), (PROTO_RELAY_INFO, false)] {
            let incoming = handle
                .control
                .clone()
                .accept(StreamProtocol::new(proto))
                .map_err(|_| "A second connection node started in this program.".to_owned())?;
            let task = tokio::spawn(builtin::serve(desk.clone(), handle.clone(), incoming, register));
            tasks.push(task.abort_handle());
        }
        tasks.push(tokio::spawn(desk.clone().keep()).abort_handle());
        let (parting, node_of) = (desk.clone(), handle.clone());
        let part = async move {
            loop {
                parting.parted().await.into_iter().for_each(|server| node_of.disconnect(server));
            }
        };
        tasks.push(tokio::spawn(part).abort_handle());
        // The router's IPv6 firewall, opened for the port on each of this computer's IPv6 addresses.
        let pinholes = (s.layers.ipv6 && port != 0 && !self.opts.local).then(|| {
            let pinholes = Pinholes::new();
            let (opener, shared) = (pinholes.clone(), self.shared.clone());
            let task = tokio::spawn(async move {
                opener
                    .keep_open(port, move |report| {
                        shared.live(|l| l.pinholes = report);
                        shared.dirty.notify_one();
                    })
                    .await;
            });
            tasks.push(task.abort_handle());
            pinholes
        });
        let portmap = (s.layers.port_map && port != 0 && !self.opts.local).then(|| {
            let portmap = PortMap::default();
            let (opener, node_of) = (portmap.clone(), handle.clone());
            tasks.push(tokio::spawn(async move { opener.keep_open(&node_of, port).await }).abort_handle());
            portmap
        });
        let called = handle
            .control
            .clone()
            .accept(StreamProtocol::new(crate::reach::CALL))
            .map_err(|_| "A second connection node started in this program.".to_owned())?;
        tasks.push(tokio::spawn(crate::reach::keep(handle.clone(), called)).abort_handle());
        let task = tokio::spawn(report(ctx.clone(), desk.clone()));
        tasks.push(task.abort_handle());
        if s.layers.relay && s.layers.dht {
            let task = tokio::spawn(introducers::keep(ctx, introducers::Pace::of(self.opts.local)));
            tasks.push(task.abort_handle());
        }
        self.shared.say(Event::Ready(Ready {
            id: s.id.clone(),
            protocol: PROTOCOL,
            version: self.opts.version.clone(),
        }));
        Ok(Running { node, sig, tasks, pinholes, portmap, own: Default::default(), own_tasks: Vec::new(), desk })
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
    while let Some((peer, stream, relayed)) = incoming.next_with_way().await {
        while set.try_join_next().is_some() {}
        let ctx = ctx.clone();
        match kind {
            Kind::Http => set.spawn(serve_http(ctx, peer, stream, false, relayed)),
            Kind::Web => set.spawn(serve_http(ctx, peer, Flow::new(stream), true, relayed)),
            Kind::Meet => set.spawn(serve_meet(ctx, peer, stream)),
            Kind::Enrol => set.spawn(serve_enrol(ctx, peer, stream)),
            Kind::Join => set.spawn(serve_join(ctx, peer, stream)),
            Kind::Where => set.spawn(serve_where(ctx, peer, stream)),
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
fn build_state(ctx: &Ctx, desk: &Desk) -> State {
    let shared = &ctx.shared;
    let status = &ctx.handle.status;
    let (port, started, own, whole, offers, pinholes) =
        shared.live(|l| (l.port, l.started, l.own.clone(), l.whole.clone(), l.offers.clone(), l.pinholes.clone()));
    let local = shared.live(|l| l.local);
    status.read(|s| {
        let direct: Vec<String> = s
            .external
            .iter()
            .filter(|a| crate::node::relay_of(a).is_none() && crate::node::spoken(a))
            .map(ToString::to_string)
            .collect();
        // Only what another computer proved when asked (AutoNAT) is said. An address others saw this one's own connections
        // come from is no proof: a router that lets nobody in shows one too.
        let reachability = match s.reachability() {
            "unknown" if local && !direct.is_empty() => "public",
            "unknown" if direct.is_empty() && !s.reserved.is_empty() => "private",
            known => known,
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
                    limited: relay.is_some_and(|r| !whole.contains(&r)),
                });
            }
        }
        devices.sort_by(|a, b| a.id.cmp(&b.id));
        let mut relays: Vec<RelayState> = s
            .reserved
            .iter()
            .map(|r| RelayState {
                id: r.to_string(),
                whole: whole.contains(r),
                allows: offers.get(r).map(|o| o.words()).unwrap_or_default(),
            })
            .collect();
        relays.sort_by(|a, b| a.id.cmp(&b.id));
        let mut reachable: Vec<String> = s.reachable.iter().map(ToString::to_string).collect();
        for a in direct.into_iter().filter(|_| local) {
            if !reachable.contains(&a) {
                reachable.push(a);
            }
        }
        let mut mapping = s.mapping.clone();
        mapping.pinholes = pinholes.open;
        if mapping.error.is_empty() && !pinholes.error.is_empty() {
            mapping.error = pinholes.error;
        }
        State {
            reachability: reachability.into(),
            nat_udp: s.nat(true).into(),
            nat_tcp: s.nat(false).into(),
            port,
            started,
            dht_peers: s.dht_peers,
            reachable,
            unreachable: s.unreachable.iter().map(ToString::to_string).collect(),
            relays,
            own_relays: own,
            mapping,
            devices,
            relay: builtin::state(desk),
        }
    })
}

fn addrs_of(shared: &Shared, handle: &Handle) -> Addrs {
    let text = |list: Vec<Multiaddr>| list.iter().map(ToString::to_string).collect();
    Addrs { addrs: text(handle.status.addrs()), web: text(web_addrs(shared, handle)) }
}

/// Where a browser finds this server.
pub fn web_addrs(shared: &Shared, handle: &Handle) -> Vec<Multiaddr> {
    let relays = shared.live(|l| l.offers.iter().map(|(id, o)| (*id, o.web.clone())).collect());
    handle.status.web_addrs(&handle.web_hash, &relays)
}

/// Tells the server how things are, soon after they change and never in a hurry: the first time at once.
async fn report(ctx: Ctx, desk: Arc<Desk>) {
    let mut last: Option<(State, Addrs, Counters)> = None;
    loop {
        let state = build_state(&ctx, &desk);
        let addrs = addrs_of(&ctx.shared, &ctx.handle);
        let counters = ctx.shared.counters();
        let before = last.as_ref();
        if before.is_none_or(|(s, _, _)| *s != state) {
            ctx.shared.say(Event::State(Box::new(state.clone())));
        }
        if before.is_none_or(|(_, a, _)| *a != addrs) {
            ctx.shared.say(Event::Addrs(addrs.clone()));
            sync_joins(&ctx.shared, &ctx.handle, true);
        }
        if before.is_none_or(|(_, _, c)| *c != counters) {
            ctx.shared.say(Event::Counters(counters));
        }
        last = Some((state, addrs, counters));
        tokio::select! {
            () = ctx.handle.status.changed.notified() => {}
            () = ctx.shared.dirty.notified() => {}
            // What passes through is counted for the page, while something does.
            () = sleep(Duration::from_secs(5)), if desk.used().circuits > 0 => {}
        }
        sleep(Duration::from_secs(2)).await;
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
                    shared.say(Event::Addrs(addrs_of(&shared, &r.node.handle())));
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
            Command::Quit => break,
        }
    }
    drop(server);
    drop(shared);
    // The tasks that still hold the sender are being stopped: what is already said gets out, and nothing waits for them.
    let _ = tokio::time::timeout(Duration::from_secs(2), writer).await;
    Ok(())
}
