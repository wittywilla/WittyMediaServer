// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The libp2p node, in one task: it owns the swarm, answers what the rest of the program asks of it through a handle,
//! and writes what it learns (addresses, connections, relays) into a [`Status`] that anyone may read.
//!
//! The server's side and the app's side are the same node. What differs is only what is asked of it.

// libp2p's NetworkBehaviour derive writes calls after ones that never return.
#![allow(unreachable_code)]

use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    num::NonZeroU32,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use futures::StreamExt;
use libp2p::{
    Multiaddr, PeerId, SwarmBuilder, Transport,
    core::{ConnectedPoint, muxing::StreamMuxerBox, upgrade::Version},
    dcutr, identify,
    identity::Keypair,
    kad::{self, store::MemoryStore},
    multiaddr::Protocol,
    noise, ping, quic, relay,
    swarm::{
        ConnectionId, DialError, NetworkBehaviour, Swarm, SwarmEvent,
        behaviour::toggle::Toggle,
        dial_opts::{DialOpts, PeerCondition},
    },
    tcp, upnp, yamux,
};
use libp2p_autonat::v2 as autonat;
use tokio::{
    sync::{Notify, mpsc, oneshot},
    task::JoinHandle,
};
use wms_p2p::{Layers, control::Mapping};

use crate::lend::{self, Lent};
use crate::wire::{Offer, PROTO_RELAY, USER_AGENT};

/// The well-known computers of the public address book, to start from. Their names are looked up when they are used.
const BOOTSTRAP: [(&str, &str); 4] = [
    ("QmNnooDu7bfjPFoTZYxMNLWUQJyrVwtbZg5gBMjTezGAJN", "/dnsaddr/bootstrap.libp2p.io"),
    ("QmQCU2EcMqAqQPR2i9bChDtGNJchTbq5TbXJJ16u19uLTa", "/dnsaddr/bootstrap.libp2p.io"),
    ("QmbLHAnMoJPWSCR5Zhtx6BHJX9MiJWBurgXqKybFjnnc2m", "/dnsaddr/bootstrap.libp2p.io"),
    ("QmcZf59bWwK5XFi76CZX8cbJ4BhTzzA3gU1ZjYZcYW3dwt", "/dnsaddr/bootstrap.libp2p.io"),
];

/// What a node is made from.
pub struct NodeConfig {
    /// The key it runs with.
    pub keypair: Keypair,
    /// Where it listens. Empty: nowhere (a node that only dials).
    pub listen: Vec<Multiaddr>,
    /// Which routes it may use.
    pub layers: Layers,
    /// Relays to hold a place on whatever else is found, each ending in `/p2p/` and the relay's ID.
    pub static_relays: Vec<Multiaddr>,
    /// For tests, which must never reach the internet: no public address book, and addresses of this computer count.
    pub local: bool,
    /// Where the address book starts from, each ending in `/p2p/` and an ID. Empty: the public starting points (none
    /// for a `local` node).
    pub bootstrap: Vec<Multiaddr>,
    /// Lend this node to others as a relay, with these limits. Only while other computers can reach it does it say so.
    pub relay_service: Option<RelayLimits>,
    /// A server's node: it finds out whether other computers can reach it (AutoNAT), and answers others who ask the
    /// same.
    pub server: bool,
}

impl NodeConfig {
    /// A node with this key and these routes, listening nowhere, with nothing else.
    pub fn new(keypair: Keypair, layers: Layers) -> NodeConfig {
        NodeConfig {
            keypair,
            listen: Vec::new(),
            layers,
            static_relays: Vec::new(),
            local: false,
            bootstrap: Vec::new(),
            relay_service: None,
            server: false,
        }
    }
}

/// What this server lends others as a relay, as the Go server lent it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelayLimits {
    /// How long one connection through it may last, in minutes; a new one may start at once.
    pub minutes: u64,
    /// How much one connection may carry, in MiB.
    pub data_mib: u64,
    /// How many servers may hold a place on it at once.
    pub servers: usize,
    /// How many connections each of them may have through it.
    pub circuits: usize,
    /// What everyone together is given, in kilobits a second (0: no limit). Told to those who use it, and kept to.
    pub total_kbps: u32,
    /// What one connection is given, in kilobits a second (0: no limit). Told to those who use it, and kept to.
    pub kbps: u32,
    /// The picture height streams through it should keep to (0: any). Told to those who use it.
    pub max_height: u32,
}

impl RelayLimits {
    /// Two hours and 2 GiB a connection, for at most 16 servers with 4 connections each: a home connection lending
    /// a little. `share_kbps` and `max_height` are the owner's choices.
    pub fn lending(share_kbps: u32, max_height: u32) -> RelayLimits {
        RelayLimits {
            minutes: 120,
            data_mib: 2048,
            servers: 16,
            circuits: 4,
            total_kbps: share_kbps,
            kbps: share_kbps,
            max_height,
        }
    }

    /// What this relay tells others it allows.
    pub fn offer(&self) -> Offer {
        let int = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
        Offer {
            v: 1,
            software: "WittyMediaServer".into(),
            note: "Another WittyMediaServer owner's home connection.".into(),
            access: "open".into(),
            kbps: i64::from(self.kbps),
            total_kbps: i64::from(self.total_kbps),
            max_height: i64::from(self.max_height),
            data_mib: int(self.data_mib),
            minutes: int(self.minutes),
            servers: i64::try_from(self.servers).unwrap_or(i64::MAX),
            circuits: i64::try_from(self.circuits).unwrap_or(i64::MAX),
            ..Offer::default()
        }
        .cleaned()
    }

    fn config(&self) -> relay::Config {
        let c = relay::Config {
            max_reservations: self.servers,
            max_reservations_per_peer: 1,
            max_circuits_per_peer: self.circuits,
            max_circuits: self.servers.saturating_mul(self.circuits),
            max_circuit_duration: Duration::from_secs(self.minutes.saturating_mul(60)),
            max_circuit_bytes: self.data_mib.saturating_mul(1 << 20),
            ..relay::Config::default()
        };
        // Go held a place for at most two servers behind one address. libp2p counts places asked for instead: two at
        // once, and one more every half hour, which is what two servers renewing their places need.
        c.reservation_rate_per_ip(NonZeroU32::MIN.saturating_add(1), Duration::from_secs(1800))
    }
}

/// Everything the node knows that others may want to read. Cheap to read; it changes only when the network does.
#[derive(Debug, Default)]
pub struct StatusInner {
    /// Addresses it listens on, relay circuits included.
    pub listen: Vec<Multiaddr>,
    /// Addresses others reached it at, or that a router mapped.
    pub external: Vec<Multiaddr>,
    /// Open connections: the peer and the address at the far end.
    pub conns: HashMap<libp2p::swarm::ConnectionId, (PeerId, Multiaddr)>,
    /// The relays that hold a place for it.
    pub reserved: HashSet<PeerId>,
    /// How many computers of the address book are known.
    pub dht_peers: u32,
    /// What the router did.
    pub mapping: Mapping,
    /// How many of the addresses it was told to listen on could not be.
    pub listen_failed: u32,
    /// Peers that said they take registrations (they are WittyRelays).
    pub registrars: HashSet<PeerId>,
    /// Peers that said they are community relays: servers lending their connection, which carry whole films.
    pub lenders: HashSet<PeerId>,
    /// Addresses another computer reached this one at when asked to (AutoNAT).
    pub reachable: Vec<Multiaddr>,
    /// Addresses another computer was asked to reach this one at, and couldn't.
    pub unreachable: Vec<Multiaddr>,
    /// The port other computers saw this one's outgoing QUIC connections come from, by who saw it.
    pub seen_udp: HashMap<PeerId, u16>,
    /// The same for TCP.
    pub seen_tcp: HashMap<PeerId, u16>,
    /// Where each peer was looked for lately: the addresses dialled, whether they answered or not.
    pub learnt: HashMap<PeerId, Vec<Multiaddr>>,
    /// This node tells others it is a relay they may use (it lends, and other computers can reach it).
    pub lending: bool,
}

impl StatusInner {
    /// What kind of router this computer is behind, for one transport: `open` when every computer that saw an outgoing
    /// connection saw the same port (a hole can be punched), `strict` when they saw different ones (only a relay
    /// reaches it), `unknown` until two have said.
    pub fn nat(&self, udp: bool) -> &'static str {
        let seen = if udp { &self.seen_udp } else { &self.seen_tcp };
        let mut ports = seen.values();
        let Some(first) = ports.next() else { return "unknown" };
        if seen.len() < 2 {
            "unknown"
        } else if ports.all(|p| p == first) {
            "open"
        } else {
            "strict"
        }
    }

    /// Whether other computers can reach this one: `public` once one did when asked, `private` when they were asked
    /// and none could, `unknown` before.
    pub fn reachability(&self) -> &'static str {
        if !self.reachable.is_empty() {
            "public"
        } else if !self.unreachable.is_empty() {
            "private"
        } else {
            "unknown"
        }
    }
}

/// Shared with whoever wants to know. `changed` is poked whenever something in it did.
#[derive(Debug, Default)]
pub struct Status {
    inner: Mutex<StatusInner>,
    /// Poked when the status changes.
    pub changed: Notify,
}

impl Status {
    /// Reads the status.
    pub fn read<T>(&self, f: impl FnOnce(&StatusInner) -> T) -> T {
        f(&self.inner.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn write(&self, f: impl FnOnce(&mut StatusInner)) {
        f(&mut self.inner.lock().unwrap_or_else(PoisonError::into_inner));
        self.changed.notify_one();
    }

    /// The addresses an app can use: those of a transport this software speaks, never an unspecified one.
    pub fn addrs(&self) -> Vec<Multiaddr> {
        self.read(|s| {
            let mut out: Vec<Multiaddr> = Vec::new();
            for a in s.external.iter().chain(s.listen.iter()) {
                if spoken(a) && !out.contains(a) {
                    out.push(a.clone());
                }
            }
            out
        })
    }

    /// How a peer is connected right now: `local`, `direct` or `relayed`, and through which relay. The best of its
    /// connections wins. `None` when it isn't connected.
    pub fn path_of(&self, peer: &PeerId) -> Option<(&'static str, Option<PeerId>)> {
        self.read(|s| path_in(s, peer))
    }

    /// The addresses a peer was last looked for at, from the address book or from its connections.
    pub fn addrs_of(&self, peer: &PeerId) -> Vec<Multiaddr> {
        self.read(|s| {
            let mut out: Vec<Multiaddr> = s.conns.values().filter(|(p, _)| p == peer).map(|(_, a)| a.clone()).collect();
            for a in s.learnt.get(peer).into_iter().flatten() {
                if !out.contains(a) {
                    out.push(a.clone());
                }
            }
            out
        })
    }

    /// The address a peer reached us from, for counting its tries: the IP at the far end (a relay's, when it came
    /// through one, as the device's own isn't known).
    pub fn address_of(&self, peer: &PeerId) -> String {
        self.read(|s| {
            s.conns
                .values()
                .filter(|(p, _)| p == peer)
                .find_map(|(_, a)| ip_of(a))
                .map(|ip| ip.to_string())
                .unwrap_or_default()
        })
    }
}

/// See [`Status::path_of`], for code that already holds the status.
pub fn path_in(s: &StatusInner, peer: &PeerId) -> Option<(&'static str, Option<PeerId>)> {
    let mut best: Option<(&'static str, Option<PeerId>)> = None;
    for (p, addr) in s.conns.values() {
        if p != peer {
            continue;
        }
        let here = match relay_of(addr) {
            Some(relay) => ("relayed", Some(relay)),
            None if ip_of(addr).is_some_and(|ip| !public_ip(ip)) => ("local", None),
            None => ("direct", None),
        };
        let rank = |p: &str| match p {
            "local" => 3,
            "direct" => 2,
            _ => 1,
        };
        if best.as_ref().is_none_or(|b| rank(here.0) > rank(b.0)) {
            best = Some(here);
        }
    }
    best
}

/// An address uses a transport these nodes have: QUIC or plain TCP, and is a real one.
pub fn spoken(a: &Multiaddr) -> bool {
    let mut quic_or_tcp = false;
    for p in a.iter() {
        match p {
            Protocol::Ws(_) | Protocol::Wss(_) | Protocol::Tls | Protocol::WebTransport | Protocol::Quic => {
                return false;
            }
            Protocol::QuicV1 | Protocol::Tcp(_) => quic_or_tcp = true,
            Protocol::Ip4(ip) if ip.is_unspecified() => return false,
            Protocol::Ip6(ip) if ip.is_unspecified() => return false,
            _ => {}
        }
    }
    quic_or_tcp
}

/// The IP address a multiaddress starts with.
pub fn ip_of(a: &Multiaddr) -> Option<IpAddr> {
    match a.iter().next()? {
        Protocol::Ip4(ip) => Some(IpAddr::V4(ip)),
        Protocol::Ip6(ip) => Some(ip.to_ipv4_mapped().map_or(IpAddr::V6(ip), IpAddr::V4)),
        _ => None,
    }
}

/// An address the internet routes to.
pub fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            !(a.is_private()
                || a.is_loopback()
                || a.is_link_local()
                || a.is_unspecified()
                || a.is_broadcast()
                || a.is_multicast()
                || (o[0] == 100 && (o[1] & 0xc0) == 64)
                || (o[0] == 192 && o[1] == 0 && o[2] == 2)
                || (o[0] == 198 && o[1] == 51 && o[2] == 100)
                || (o[0] == 203 && o[1] == 0 && o[2] == 113))
        }
        IpAddr::V6(a) => {
            let s = a.segments();
            !(a.is_loopback()
                || a.is_unspecified()
                || a.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                || (s[0] == 0x2001 && s[1] == 0x0db8))
        }
    }
}

/// The relay in a relayed address (the last `/p2p/` before `/p2p-circuit`), if it is one.
pub fn relay_of(a: &Multiaddr) -> Option<PeerId> {
    let mut last = None;
    for p in a.iter() {
        match p {
            Protocol::P2p(id) => last = Some(id),
            Protocol::P2pCircuit => return last,
            _ => {}
        }
    }
    None
}

#[derive(NetworkBehaviour)]
struct Behaviour {
    identify: identify::Behaviour,
    ping: ping::Behaviour,
    stream: libp2p_stream::Behaviour,
    relay: relay::client::Behaviour,
    dcutr: Toggle<dcutr::Behaviour>,
    kad: Toggle<kad::Behaviour<MemoryStore>>,
    upnp: Toggle<upnp::tokio::Behaviour>,
    lend: Toggle<relay::Behaviour>,
    autonat: Toggle<autonat::client::Behaviour>,
    autonat_server: Toggle<autonat::server::Behaviour>,
}

/// What the rest of the program asks of the node.
enum Cmd {
    Dial(Multiaddr, PeerId, oneshot::Sender<Result<(), String>>),
    DialPeer(PeerId, oneshot::Sender<Result<(), String>>),
    Reserve(Multiaddr, PeerId, oneshot::Sender<Result<(), String>>),
    Release(PeerId),
    Provide(Vec<u8>),
    Unprovide(Vec<u8>),
    Providers(Vec<u8>, oneshot::Sender<Vec<PeerId>>),
    FindPeer(PeerId, oneshot::Sender<Vec<Multiaddr>>),
    NetworkChanged,
    Disconnect(PeerId),
}

/// A way to ask the node things. Cheap to clone.
#[derive(Clone)]
pub struct Handle {
    cmd: mpsc::UnboundedSender<Cmd>,
    /// Opens and accepts streams.
    pub control: libp2p_stream::Control,
    /// The node's own ID.
    pub peer_id: PeerId,
    /// What it knows.
    pub status: Arc<Status>,
}

impl Handle {
    /// Connects to a peer at an address (ending in `/p2p/` and its ID) and says when it is connected.
    pub async fn dial(&self, addr: Multiaddr, peer: PeerId, wait: Duration) -> Result<(), String> {
        let (tx, rx) = oneshot::channel();
        self.cmd.send(Cmd::Dial(addr, peer, tx)).map_err(|_| "the node has stopped".to_owned())?;
        match tokio::time::timeout(wait, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("the node has stopped".into()),
            Err(_) => Err("nothing answered in time".into()),
        }
    }

    /// Connects to a peer at whatever addresses the node has learnt for it (from the address book), and says when it is.
    pub async fn dial_peer(&self, peer: PeerId, wait: Duration) -> Result<(), String> {
        let (tx, rx) = oneshot::channel();
        self.cmd.send(Cmd::DialPeer(peer, tx)).map_err(|_| "the node has stopped".to_owned())?;
        match tokio::time::timeout(wait, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("the node has stopped".into()),
            Err(_) => Err("nothing answered in time".into()),
        }
    }

    /// Asks a relay (already connected, or at `addr`) for a place, and says when it has given one.
    pub async fn reserve(&self, addr: Multiaddr, relay: PeerId, wait: Duration) -> Result<(), String> {
        let (tx, rx) = oneshot::channel();
        self.cmd.send(Cmd::Reserve(addr, relay, tx)).map_err(|_| "the node has stopped".to_owned())?;
        match tokio::time::timeout(wait, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("the node has stopped".into()),
            Err(_) => Err("the relay gave no place in time".into()),
        }
    }

    /// Lets a place on a relay go. Connections through it that are open stay open.
    pub fn release(&self, relay: PeerId) {
        let _ = self.cmd.send(Cmd::Release(relay));
    }

    /// Tells the public address book this node can be found under `key`.
    pub fn provide(&self, key: Vec<u8>) {
        let _ = self.cmd.send(Cmd::Provide(key));
    }

    /// Stops telling it.
    pub fn unprovide(&self, key: Vec<u8>) {
        let _ = self.cmd.send(Cmd::Unprovide(key));
    }

    /// Who the public address book says can be found under `key`.
    pub async fn providers(&self, key: Vec<u8>, wait: Duration) -> Vec<PeerId> {
        let (tx, rx) = oneshot::channel();
        if self.cmd.send(Cmd::Providers(key, tx)).is_err() {
            return Vec::new();
        }
        tokio::time::timeout(wait, rx).await.ok().and_then(Result::ok).unwrap_or_default()
    }

    /// Asks the public address book where a peer is, and says the addresses it gave. Empty when it doesn't know.
    pub async fn find_peer(&self, peer: PeerId, wait: Duration) -> Vec<Multiaddr> {
        let (tx, rx) = oneshot::channel();
        if self.cmd.send(Cmd::FindPeer(peer, tx)).is_err() {
            return Vec::new();
        }
        tokio::time::timeout(wait, rx).await.ok().and_then(Result::ok).unwrap_or_default()
    }

    /// The computer changed network: look again for routes.
    pub fn network_changed(&self) {
        let _ = self.cmd.send(Cmd::NetworkChanged);
    }

    /// Closes every connection to a device, as removing it does.
    pub fn disconnect(&self, peer: PeerId) {
        let _ = self.cmd.send(Cmd::Disconnect(peer));
    }
}

/// A running node. Dropping it stops it.
pub struct Node {
    handle: Handle,
    task: JoinHandle<()>,
}

impl Drop for Node {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Node {
    /// Makes the node and starts listening. Finding the rest of the network goes on behind.
    pub fn start(config: NodeConfig) -> Result<Node, String> {
        let peer_id = config.keypair.public().to_peer_id();
        let streams = libp2p_stream::Behaviour::new();
        let control = streams.new_control();
        let layers = config.layers;
        let identify = identify::Behaviour::new(
            identify::Config::new("/wittymedia/1.0.0".into(), config.keypair.public())
                .with_agent_version(USER_AGENT.into()),
        );
        let dcutr = (layers.relay && layers.hole_punch).then(|| dcutr::Behaviour::new(peer_id));
        let kad = layers.dht.then(|| {
            let mut cfg = kad::Config::new(if config.local {
                libp2p::StreamProtocol::new("/wittytest/kad/1.0.0")
            } else {
                kad::PROTOCOL_NAME
            });
            cfg.set_query_timeout(Duration::from_secs(45));
            let mut k = kad::Behaviour::with_config(peer_id, MemoryStore::new(peer_id), cfg);
            k.set_mode(Some(kad::Mode::Client));
            k
        });
        let upnp = layers.port_map.then(upnp::tokio::Behaviour::default);
        let lent = config.relay_service.map(|limits| Lent::new(limits.kbps, limits.total_kbps));
        let lend = config.relay_service.map(|limits| relay::Behaviour::new(peer_id, limits.config()));
        let autonat = config.server.then(|| {
            autonat::client::Behaviour::new(
                rand::make_rng::<rand::rngs::StdRng>(),
                // Once a minute is plenty: an address is only asked about again when it is new, and the node is quiet
                // while nothing changes.
                autonat::client::Config::default().with_probe_interval(Duration::from_secs(60)),
            )
        });
        let autonat_server = config.server.then(autonat::server::Behaviour::default);
        // TCP and QUIC, as libp2p puts them together itself, but for the pace of what is lent.
        let secure = noise::Config::new(&config.keypair).map_err(|e| e.to_string())?;
        let tcp = tcp::tokio::Transport::new(tcp::Config::default())
            .upgrade(Version::V1Lazy)
            .authenticate(secure)
            .multiplex(yamux::Config::default())
            .map(|(peer, connection), _| (peer, StreamMuxerBox::new(connection)));
        let quic = quic::tokio::Transport::new(quic::Config::new(&config.keypair))
            .map(|(peer, connection), _| (peer, StreamMuxerBox::new(connection)));
        let pace = lent.clone();
        let transport = quic.or_transport(tcp).map(move |either, _| {
            let (peer, connection) = either.into_inner();
            match &pace {
                Some(lent) => (peer, lend::paced(peer, connection, lent.clone())),
                None => (peer, connection),
            }
        });
        let transport = transport.boxed();
        let mut swarm = SwarmBuilder::with_existing_identity(config.keypair)
            .with_tokio()
            .with_other_transport(|_| transport)
            .unwrap_or_else(|never| match never {})
            .with_dns()
            .map_err(|e| e.to_string())?
            .with_relay_client(noise::Config::new, yamux::Config::default)
            .map_err(|e| e.to_string())?
            .with_behaviour(|_, relay| Behaviour {
                identify,
                ping: ping::Behaviour::default(),
                stream: streams,
                relay,
                dcutr: dcutr.into(),
                kad: kad.into(),
                upnp: upnp.into(),
                lend: lend.into(),
                autonat: autonat.into(),
                autonat_server: autonat_server.into(),
            })
            .unwrap_or_else(|never| match never {})
            .with_swarm_config(|c| c.with_idle_connection_timeout(Duration::from_secs(120)))
            .build();
        let status = Arc::new(Status::default());
        for addr in &config.listen {
            if swarm.listen_on(addr.clone()).is_err() {
                status.write(|s| s.listen_failed += 1);
            }
        }
        if let Some(k) = swarm.behaviour_mut().kad.as_mut() {
            let mut starts: Vec<(PeerId, Multiaddr)> =
                config.bootstrap.iter().filter_map(|a| Some((last_peer(a)?, a.clone()))).collect();
            if starts.is_empty() && !config.local {
                starts =
                    BOOTSTRAP.iter().filter_map(|(id, addr)| Some((id.parse().ok()?, addr.parse().ok()?))).collect();
            }
            for (peer, addr) in &starts {
                let _ = k.add_address(peer, addr.clone());
            }
            if !starts.is_empty() {
                let _ = k.bootstrap();
            }
        }
        let (cmd, rx) = mpsc::unbounded_channel();
        let handle = Handle { cmd, control, peer_id, status: status.clone() };
        let task = tokio::spawn(run(swarm, rx, status, config.static_relays, config.layers, config.local, lent));
        Ok(Node { handle, task })
    }

    /// A handle to ask the node things with.
    pub fn handle(&self) -> Handle {
        self.handle.clone()
    }
}

struct Loop {
    /// The connections through this node, when it lends itself.
    lent: Option<Arc<Lent>>,
    status: Arc<Status>,
    layers: Layers,
    local: bool,
    dialing: HashMap<PeerId, Vec<oneshot::Sender<Result<(), String>>>>,
    reserving: HashMap<libp2p::core::transport::ListenerId, (PeerId, oneshot::Sender<Result<(), String>>)>,
    circuits: HashMap<libp2p::core::transport::ListenerId, PeerId>,
    asking: HashMap<kad::QueryId, (Vec<PeerId>, oneshot::Sender<Vec<PeerId>>)>,
    finding: HashMap<kad::QueryId, (PeerId, oneshot::Sender<Vec<Multiaddr>>)>,
    outbound: HashSet<ConnectionId>,
    externals: usize,
}

impl Loop {
    fn snapshot(&self, swarm: &mut Swarm<Behaviour>) {
        let listen: Vec<Multiaddr> = swarm.listeners().cloned().collect();
        let external: Vec<Multiaddr> = swarm.external_addresses().cloned().collect();
        let peers: usize =
            swarm.behaviour_mut().kad.as_mut().map_or(0, |k| k.kbuckets().map(|b| b.num_entries()).sum());
        self.status.write(|s| {
            s.listen = listen;
            s.external = external;
            s.dht_peers = peers as u32;
        });
    }
}

async fn run(
    mut swarm: Swarm<Behaviour>,
    mut rx: mpsc::UnboundedReceiver<Cmd>,
    status: Arc<Status>,
    static_relays: Vec<Multiaddr>,
    layers: Layers,
    local: bool,
    lent: Option<Arc<Lent>>,
) {
    let mut me = Loop {
        lent,
        status,
        layers,
        local,
        dialing: HashMap::new(),
        reserving: HashMap::new(),
        circuits: HashMap::new(),
        asking: HashMap::new(),
        finding: HashMap::new(),
        outbound: HashSet::new(),
        externals: 0,
    };
    if layers.relay {
        for addr in static_relays {
            if let Some(relay) = last_peer(&addr) {
                reserve_on(&mut swarm, &mut me, addr, relay, None);
            }
        }
    }
    loop {
        tokio::select! {
            cmd = rx.recv() => match cmd {
                None => return,
                Some(cmd) => command(&mut swarm, &mut me, cmd),
            },
            event = swarm.select_next_some() => happened(&mut swarm, &mut me, event),
        }
    }
}

/// The ID the address ends in, if it has one.
pub fn last_peer(addr: &Multiaddr) -> Option<PeerId> {
    addr.iter().filter_map(|p| if let Protocol::P2p(id) = p { Some(id) } else { None }).last()
}

fn reserve_on(
    swarm: &mut Swarm<Behaviour>,
    me: &mut Loop,
    addr: Multiaddr,
    relay: PeerId,
    reply: Option<oneshot::Sender<Result<(), String>>>,
) {
    if me.circuits.values().any(|r| *r == relay) {
        // A place is held or being asked for: what is asked again is only the answer.
        if let Some(reply) = reply {
            let _ = reply.send(if me.status.read(|s| s.reserved.contains(&relay)) {
                Ok(())
            } else {
                Err("the relay hasn't given a place yet".into())
            });
        }
        return;
    }
    match swarm.listen_on(addr.with(Protocol::P2pCircuit)) {
        Ok(id) => {
            me.circuits.insert(id, relay);
            if let Some(reply) = reply {
                me.reserving.insert(id, (relay, reply));
            }
        }
        Err(e) => {
            if let Some(reply) = reply {
                let _ = reply.send(Err(e.to_string()));
            }
        }
    }
}

fn command(swarm: &mut Swarm<Behaviour>, me: &mut Loop, cmd: Cmd) {
    match cmd {
        Cmd::Dial(addr, peer, reply) => {
            if swarm.is_connected(&peer) {
                let _ = reply.send(Ok(()));
            } else {
                match swarm.dial(addr) {
                    Ok(()) => me.dialing.entry(peer).or_default().push(reply),
                    Err(e) => {
                        let _ = reply.send(Err(e.to_string()));
                    }
                }
            }
        }
        Cmd::DialPeer(peer, reply) => {
            if swarm.is_connected(&peer) {
                let _ = reply.send(Ok(()));
            } else {
                match swarm.dial(DialOpts::peer_id(peer).build()) {
                    // One already under way (the address book's own, say) is waited for.
                    Ok(()) | Err(DialError::DialPeerConditionFalse(_)) => {
                        me.dialing.entry(peer).or_default().push(reply)
                    }
                    Err(e) => {
                        let _ = reply.send(Err(e.to_string()));
                    }
                }
            }
        }
        Cmd::Reserve(addr, relay, reply) => reserve_on(swarm, me, addr, relay, Some(reply)),
        Cmd::Release(relay) => {
            let places: Vec<_> = me.circuits.iter().filter(|(_, r)| **r == relay).map(|(id, _)| *id).collect();
            for id in places {
                // What it held is forgotten when the listener says it has closed.
                swarm.remove_listener(id);
            }
        }
        Cmd::Provide(key) => {
            if let Some(k) = swarm.behaviour_mut().kad.as_mut() {
                let _ = k.start_providing(kad::RecordKey::new(&key));
            }
        }
        Cmd::Unprovide(key) => {
            if let Some(k) = swarm.behaviour_mut().kad.as_mut() {
                k.stop_providing(&kad::RecordKey::new(&key));
            }
        }
        Cmd::Providers(key, reply) => match swarm.behaviour_mut().kad.as_mut() {
            Some(k) => {
                let id = k.get_providers(kad::RecordKey::new(&key));
                me.asking.insert(id, (Vec::new(), reply));
            }
            None => {
                let _ = reply.send(Vec::new());
            }
        },
        Cmd::FindPeer(peer, reply) => match swarm.behaviour_mut().kad.as_mut() {
            Some(k) => {
                let id = k.get_closest_peers(peer);
                me.finding.insert(id, (peer, reply));
            }
            None => {
                let _ = reply.send(Vec::new());
            }
        },
        Cmd::NetworkChanged => {
            if let Some(k) = swarm.behaviour_mut().kad.as_mut() {
                let _ = k.bootstrap();
            }
            me.snapshot(swarm);
        }
        Cmd::Disconnect(peer) => {
            let _ = swarm.disconnect_peer_id(peer);
        }
    }
}

fn happened(swarm: &mut Swarm<Behaviour>, me: &mut Loop, event: SwarmEvent<BehaviourEvent>) {
    match event {
        SwarmEvent::ConnectionEstablished { peer_id, connection_id, endpoint, .. } => {
            // A device that came in through a relay names no relay in its own address: the place it arrived at does.
            let addr = match &endpoint {
                ConnectedPoint::Listener { local_addr, .. } if relay_of(local_addr).is_some() => local_addr.clone(),
                _ => endpoint.get_remote_address().clone(),
            };
            if endpoint.is_dialer() && me.outbound.len() < 4096 {
                me.outbound.insert(connection_id);
            }
            me.status.write(|s| {
                s.conns.insert(connection_id, (peer_id, addr.clone()));
                learn(s, peer_id, &addr);
            });
            for reply in me.dialing.remove(&peer_id).unwrap_or_default() {
                let _ = reply.send(Ok(()));
            }
            me.snapshot(swarm);
        }
        SwarmEvent::ConnectionClosed { connection_id, peer_id, num_established, .. } => {
            if let (0, Some(lent)) = (num_established, &me.lent) {
                lent.gone(&peer_id);
            }
            me.outbound.remove(&connection_id);
            me.status.write(|s| {
                s.conns.remove(&connection_id);
            });
        }
        SwarmEvent::OutgoingConnectionError { peer_id: Some(peer), error, .. } => {
            if let DialError::Transport(tried) = &error {
                me.status.write(|s| {
                    for (addr, _) in tried {
                        learn(s, peer, addr);
                    }
                });
            }
            for reply in me.dialing.remove(&peer).unwrap_or_default() {
                let _ = reply.send(Err(error.to_string()));
            }
        }
        SwarmEvent::NewListenAddr { address, .. } => {
            // A place on a relay is an address others can use, announced as this node's own; so is, in a test,
            // every address on this computer.
            if relay_of(&address).is_some() || (me.local && spoken(&address)) {
                swarm.add_external_address(address);
            }
            me.snapshot(swarm);
        }
        SwarmEvent::ExpiredListenAddr { address, .. } => {
            if relay_of(&address).is_some() || me.local {
                swarm.remove_external_address(&address);
            }
            me.snapshot(swarm);
        }
        SwarmEvent::ExternalAddrConfirmed { .. } | SwarmEvent::ExternalAddrExpired { .. } => me.snapshot(swarm),
        SwarmEvent::NewExternalAddrCandidate { address } => {
            // Without a check from outside, an address another computer saw us at is taken as ours when it is one the
            // internet routes to (or, for tests, any), and only a few are kept.
            let usable = relay_of(&address).is_none()
                && (me.local || ip_of(&address).is_some_and(public_ip))
                && me.externals < 8;
            if usable && (me.layers.dht || me.layers.relay || me.layers.port_map || me.local) {
                me.externals += 1;
                swarm.add_external_address(address);
            }
        }
        SwarmEvent::ListenerClosed { listener_id, reason, .. } => {
            if let Some((_, reply)) = me.reserving.remove(&listener_id) {
                let _ = reply.send(Err(match reason {
                    Err(e) => e.to_string(),
                    Ok(()) => "the relay closed the place".to_owned(),
                }));
                me.circuits.remove(&listener_id);
            } else if let Some(relay) = me.circuits.remove(&listener_id) {
                me.status.write(|s| {
                    s.reserved.remove(&relay);
                });
            } else {
                me.status.write(|s| s.listen_failed += 1);
            }
            me.snapshot(swarm);
        }
        SwarmEvent::ListenerError { listener_id, .. } if !me.circuits.contains_key(&listener_id) => {
            me.status.write(|s| s.listen_failed += 1);
        }
        SwarmEvent::Behaviour(event) => behaviour_event(swarm, me, event),
        _ => {}
    }
}

fn behaviour_event(swarm: &mut Swarm<Behaviour>, me: &mut Loop, event: BehaviourEvent) {
    match event {
        BehaviourEvent::Relay(relay::client::Event::ReservationReqAccepted { relay_peer_id, .. }) => {
            me.status.write(|s| {
                s.reserved.insert(relay_peer_id);
            });
            let ids: Vec<_> =
                me.reserving.iter().filter(|(_, (r, _))| *r == relay_peer_id).map(|(id, _)| *id).collect();
            for id in ids {
                if let Some((_, reply)) = me.reserving.remove(&id) {
                    let _ = reply.send(Ok(()));
                }
            }
            me.snapshot(swarm);
        }
        BehaviourEvent::Upnp(event) => {
            let on = |on: bool, error: &str| Mapping {
                on,
                shared: error.contains("shared"),
                protocol: "UPnP".into(),
                error: error.into(),
                pinholes: 0,
            };
            let mapping = match event {
                upnp::Event::NewExternalAddr { .. } => on(true, ""),
                upnp::Event::ExpiredExternalAddr { .. } => on(false, "The router stopped forwarding the port."),
                upnp::Event::GatewayNotFound => on(false, "The router didn't answer to UPnP."),
                upnp::Event::NonRoutableGateway => {
                    on(false, "The router's outside address is shared, so the port can't be reached from outside.")
                }
            };
            me.status.write(|s| s.mapping = mapping);
        }
        BehaviourEvent::Kad(kad::Event::OutboundQueryProgressed {
            id,
            result: kad::QueryResult::GetProviders(found),
            step,
            ..
        }) => {
            if let (Some((list, _)), Ok(kad::GetProvidersOk::FoundProviders { providers, .. })) =
                (me.asking.get_mut(&id), found)
            {
                // Dialled now, while the question is open: the address book knows their addresses only until it ends.
                for peer in &providers {
                    if *peer != *swarm.local_peer_id() && !swarm.is_connected(peer) {
                        let _ = swarm
                            .dial(DialOpts::peer_id(*peer).condition(PeerCondition::DisconnectedAndNotDialing).build());
                    }
                }
                list.extend(providers);
            }
            if step.last
                && let Some((list, reply)) = me.asking.remove(&id)
            {
                let _ = reply.send(list);
            }
        }
        BehaviourEvent::Kad(kad::Event::OutboundQueryProgressed {
            id,
            result: kad::QueryResult::GetClosestPeers(found),
            step,
            ..
        }) => {
            let peers = match found {
                Ok(ok) => ok.peers,
                Err(kad::GetClosestPeersError::Timeout { peers, .. }) => peers,
            };
            if let Some((target, _)) = me.finding.get(&id) {
                let mut addrs: Vec<Multiaddr> =
                    peers.into_iter().filter(|p| p.peer_id == *target).flat_map(|p| p.addrs).collect();
                // A peer in client mode (as servers and devices are) never answers the address book's questions, so
                // it isn't among the answers; but the question reached it on the addresses the others gave.
                if addrs.is_empty() && step.last && swarm.is_connected(target) {
                    addrs = me.status.addrs_of(target);
                }
                if (!addrs.is_empty() || step.last)
                    && let Some((target, reply)) = me.finding.remove(&id)
                {
                    me.status.write(|s| {
                        for a in &addrs {
                            learn(s, target, a);
                        }
                    });
                    let _ = reply.send(addrs);
                }
            }
        }
        BehaviourEvent::Kad(kad::Event::RoutingUpdated { .. }) => me.snapshot(swarm),
        BehaviourEvent::Identify(identify::Event::Received { peer_id, connection_id, info, .. }) => {
            let registrar = info.protocols.iter().any(|p| p.as_ref() == crate::wire::PROTO_REGISTER);
            let lender = info.protocols.iter().any(|p| p.as_ref() == PROTO_RELAY);
            // How the router treats outgoing connections: the port another computer saw one come from.
            let seen = me.outbound.contains(&connection_id).then(|| seen_port(&info.observed_addr, me.local)).flatten();
            me.status.write(|s| {
                if registrar && s.registrars.len() < 256 {
                    s.registrars.insert(peer_id);
                }
                if lender && s.lenders.len() < 256 {
                    s.lenders.insert(peer_id);
                }
                if let Some((udp, port)) = seen {
                    let map = if udp { &mut s.seen_udp } else { &mut s.seen_tcp };
                    if map.len() < 32 || map.contains_key(&peer_id) {
                        map.insert(peer_id, port);
                    }
                }
            });
        }
        BehaviourEvent::Autonat(autonat::client::Event { tested_addr, result, .. }) => {
            let ok = result.is_ok();
            me.status.write(|s| {
                let (into, out_of) =
                    if ok { (&mut s.reachable, &mut s.unreachable) } else { (&mut s.unreachable, &mut s.reachable) };
                out_of.retain(|a| *a != tested_addr);
                if !into.contains(&tested_addr) {
                    into.push(tested_addr);
                    into.truncate(16);
                }
            });
        }
        BehaviourEvent::Lend(relay::Event::StatusChanged { status }) => {
            me.status.write(|s| s.lending = status == relay::Status::Enable);
        }
        BehaviourEvent::Lend(relay::Event::CircuitReqAccepted { src_peer_id, dst_peer_id }) => {
            if let Some(lent) = &me.lent {
                lent.opened([src_peer_id, dst_peer_id]);
            }
        }
        BehaviourEvent::Lend(relay::Event::CircuitClosed { src_peer_id, dst_peer_id, .. }) => {
            if let Some(lent) = &me.lent {
                lent.closed([src_peer_id, dst_peer_id]);
            }
        }
        _ => {}
    }
}

/// Remembers where a peer was looked for, a few addresses at most.
fn learn(s: &mut StatusInner, peer: PeerId, addr: &Multiaddr) {
    if s.learnt.len() >= 256 && !s.learnt.contains_key(&peer) {
        s.learnt.clear();
    }
    let list = s.learnt.entry(peer).or_default();
    if !list.contains(addr) {
        list.insert(0, addr.clone());
        list.truncate(8);
    }
}

/// The transport and port of an address another computer saw an outgoing connection come from: QUIC (`true`) or TCP.
/// Only addresses the internet routes to count, except in a test.
fn seen_port(observed: &Multiaddr, local: bool) -> Option<(bool, u16)> {
    if !local && !ip_of(observed).is_some_and(public_ip) {
        return None;
    }
    let mut port = None;
    let mut udp = false;
    for p in observed.iter() {
        match p {
            Protocol::Udp(n) => {
                port = Some(n);
                udp = true;
            }
            Protocol::Tcp(n) => port = Some(n),
            Protocol::P2pCircuit => return None,
            _ => {}
        }
    }
    port.map(|p| (udp, p))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How a peer is reached is read off the far end's address, and the best of its connections is the one told.
    #[test]
    fn the_best_connection_says_how_a_peer_is_reached() {
        let (peer, relay) = (PeerId::random(), PeerId::random());
        let mut now = StatusInner::default();
        assert_eq!(path_in(&now, &peer), None);
        let relayed = format!("/ip4/9.9.9.11/tcp/4001/p2p/{relay}/p2p-circuit");
        let steps = [
            (relayed.as_str(), "relayed", Some(relay)),
            ("/ip4/9.9.9.9/udp/4001/quic-v1", "direct", None),
            ("/ip4/192.168.1.20/tcp/4001", "local", None),
            ("/ip4/9.9.9.10/tcp/4001", "local", None),
        ];
        for (n, (addr, path, through)) in steps.into_iter().enumerate() {
            let id = libp2p::swarm::ConnectionId::new_unchecked(n);
            now.conns.insert(id, (peer, addr.parse().expect("an address")));
            assert_eq!(path_in(&now, &peer), Some((path, through)), "{addr}");
        }
        assert_eq!(path_in(&now, &relay), None, "a relay carrying a peer isn't connected itself");
    }
}
