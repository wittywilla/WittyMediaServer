// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The libp2p node, in one task: it owns the swarm, answers what the rest of the program asks of it through a handle,
//! and writes what it learns (addresses, connections, relays) into a [`Status`] that anyone may read.
//!
//! The server's side and the app's side are the same node. What differs is only what is asked of it.

// libp2p's NetworkBehaviour derive writes calls after ones that never return.
#![allow(unreachable_code)]

use std::{
    collections::{HashMap, HashSet, VecDeque},
    net::IpAddr,
    num::{NonZeroU8, NonZeroU32},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use futures::StreamExt;
use libp2p::{
    Multiaddr, PeerId, SwarmBuilder, Transport,
    core::{ConnectedPoint, muxing::StreamMuxerBox, upgrade::Version},
    dcutr, identify,
    identity::Keypair,
    kad::{self, store::MemoryStore},
    multiaddr::Protocol,
    noise, ping, relay,
    swarm::{
        ConnectionId, DialError, NetworkBehaviour, Swarm, SwarmEvent,
        behaviour::toggle::Toggle,
        dial_opts::{DialOpts, PeerCondition},
    },
    tcp, upnp, yamux,
};
use libp2p_autonat::v2 as autonat;
use tokio::{
    sync::{Notify, mpsc, oneshot, watch},
    task::{JoinHandle, JoinSet},
};
use wms_p2p::{Layers, control::Mapping};

use crate::lend::{self, Lent};
use crate::wire::{Offer, PROTO_RELAY, USER_AGENT};

/// A connection that says nothing for this long is dead, whatever its transport still thinks: a router that forgot it,
/// or an address that changed. The film waits for the new one, so it is found out soon.
const PING_EVERY: Duration = Duration::from_secs(6);
const PING_WAIT: Duration = Duration::from_secs(8);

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
    /// Where each WittyRelay says it can be reached, on every network it has.
    pub relay_addrs: HashMap<PeerId, Vec<Multiaddr>>,
    /// This node's own ID.
    pub me: Option<PeerId>,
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
    /// Wakes everyone waiting when a place on a relay is lost.
    pub lost: Notify,
    /// Poked when this computer's own addresses change: it is on another network.
    pub moved: Notify,
    /// Counts the networks left behind: what was under way on one is over.
    pub left: watch::Sender<u64>,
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
            // A relay is dialled here at one address; a device on a network of the other family needs the others.
            let Some(me) = s.me else { return out };
            for relay in &s.reserved {
                for at in s.relay_addrs.get(relay).into_iter().flatten() {
                    let via = at.clone().with(Protocol::P2p(*relay)).with(Protocol::P2pCircuit).with(Protocol::P2p(me));
                    if !out.contains(&via) {
                        out.push(via);
                    }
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

/// An address uses a transport these nodes have: QUIC, TCP, or TCP that is TLS from its first byte; and is a real one.
pub fn spoken(a: &Multiaddr) -> bool {
    let mut quic_or_tcp = false;
    for p in a.iter() {
        match p {
            Protocol::Ws(_) | Protocol::Wss(_) | Protocol::WebTransport | Protocol::Quic => return false,
            Protocol::QuicV1 | Protocol::Tcp(_) => quic_or_tcp = true,
            Protocol::Ip4(ip) if ip.is_unspecified() || ip.is_link_local() => return false,
            Protocol::Ip6(ip) if ip.is_unspecified() || ip.is_unicast_link_local() => return false,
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
    Dial(Vec<Multiaddr>, PeerId, oneshot::Sender<Result<(), String>>),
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
        self.dial_any(vec![addr], peer, wait).await
    }

    /// The same at several addresses at once: the first that answers is kept, so one that leads nowhere costs nothing.
    pub async fn dial_any(&self, addrs: Vec<Multiaddr>, peer: PeerId, wait: Duration) -> Result<(), String> {
        let (tx, rx) = oneshot::channel();
        self.cmd.send(Cmd::Dial(addrs, peer, tx)).map_err(|_| "the node has stopped".to_owned())?;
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
        // Relays also answer as TLS on port 443, for networks that let nothing else out.
        let tls = wittyrelay::tls::transport(&config.keypair)?;
        // TCP and QUIC, as libp2p puts them together itself, but for the pace of what is lent.
        let secure = noise::Config::new(&config.keypair).map_err(|e| e.to_string())?;
        let tcp = tcp::tokio::Transport::new(tcp::Config::default())
            .upgrade(Version::V1Lazy)
            .authenticate(secure)
            .multiplex(yamux::Config::default())
            .map(|(peer, connection), _| (peer, StreamMuxerBox::new(connection)));
        let quic = wittyrelay::quic::transport(&config.keypair);
        let pace = lent.clone();
        let known = quic.or_transport(tcp).map(|either, _| either.into_inner());
        let transport = known.or_transport(tls).map(move |either, _| {
            let (peer, connection) = either.into_inner();
            match &pace {
                Some(lent) => (peer, lend::paced(peer, connection, lent.clone())),
                None => (peer, connection),
            }
        });
        let transport = transport.boxed();
        // A computer without name settings still reaches everything given as a number.
        let names = hickory_resolver::system_conf::read_system_conf().unwrap_or_else(|_| {
            let none = hickory_resolver::config::ResolverConfig::from_parts(None, Vec::new(), Vec::new());
            (none, hickory_resolver::config::ResolverOpts::default())
        });
        let mut swarm = SwarmBuilder::with_existing_identity(config.keypair)
            .with_tokio()
            .with_other_transport(|_| transport)
            .unwrap_or_else(|never| match never {})
            .with_dns_config(names.0, names.1)
            .with_relay_client(noise::Config::new, yamux::Config::default)
            .map_err(|e| e.to_string())?
            .with_behaviour(|_, relay| Behaviour {
                identify,
                ping: ping::Behaviour::new(ping::Config::new().with_interval(PING_EVERY).with_timeout(PING_WAIT)),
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
            .with_swarm_config(|c| {
                // Every address known is tried at once: a few that lead nowhere don't hold up the one that does.
                c.with_idle_connection_timeout(Duration::from_secs(120))
                    .with_dial_concurrency_factor(NonZeroU8::new(32).unwrap_or(NonZeroU8::MIN))
            })
            .build();
        let status = Arc::new(Status::default());
        status.write(|s| s.me = Some(peer_id));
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
        let device = !config.server;
        let task =
            tokio::spawn(run(swarm, rx, status, config.static_relays, config.layers, config.local, lent, device));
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
    dialing: HashMap<ConnectionId, (PeerId, oneshot::Sender<Result<(), String>>)>,
    reserving: HashMap<libp2p::core::transport::ListenerId, (PeerId, oneshot::Sender<Result<(), String>>)>,
    circuits: HashMap<libp2p::core::transport::ListenerId, PeerId>,
    asking: HashMap<kad::QueryId, (Vec<PeerId>, oneshot::Sender<Vec<PeerId>>)>,
    finding: HashMap<kad::QueryId, (PeerId, oneshot::Sender<Vec<Multiaddr>>)>,
    outbound: HashSet<ConnectionId>,
    externals: VecDeque<Multiaddr>,
    /// A device's node, which takes a change of its addresses as a change of network.
    device: bool,
    later: JoinSet<Later>,
    /// When each open connection was made.
    made: HashMap<ConnectionId, Instant>,
    static_relays: Vec<Multiaddr>,
}

/// What is done a little after what led to it.
enum Later {
    /// A straight connection to this peer is up: its relayed ones are closed.
    Unrelay(PeerId),
    /// The network changed at this moment and has settled.
    Moved(Instant),
    /// A place on a relay was lost: it is asked for again.
    Reserve(Multiaddr, PeerId),
}

/// How long requests under way on a relayed connection have before it is closed for the straight one.
const UNRELAY_AFTER: Duration = Duration::from_secs(2);
const MOVE_SETTLES: Duration = Duration::from_millis(500);
const RESERVE_AGAIN: Duration = Duration::from_secs(3);

impl Loop {
    fn after(&mut self, wait: Duration, what: Later) {
        self.later.spawn(async move {
            tokio::time::sleep(wait).await;
            what
        });
    }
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

#[expect(clippy::too_many_arguments, reason = "one caller, handing over what the loop keeps")]
async fn run(
    mut swarm: Swarm<Behaviour>,
    mut rx: mpsc::UnboundedReceiver<Cmd>,
    status: Arc<Status>,
    static_relays: Vec<Multiaddr>,
    layers: Layers,
    local: bool,
    lent: Option<Arc<Lent>>,
    device: bool,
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
        externals: VecDeque::new(),
        device,
        later: JoinSet::new(),
        made: HashMap::new(),
        static_relays: static_relays.clone(),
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
            Some(Ok(due)) = me.later.join_next() => later(&mut swarm, &mut me, due),
        }
    }
}

fn later(swarm: &mut Swarm<Behaviour>, me: &mut Loop, due: Later) {
    match due {
        Later::Unrelay(peer) => {
            let relayed: Vec<ConnectionId> = me.status.read(|s| {
                let straight = s.conns.values().any(|(p, a)| *p == peer && relay_of(a).is_none());
                s.conns
                    .iter()
                    .filter(|(_, (p, a))| straight && *p == peer && relay_of(a).is_some())
                    .map(|(id, _)| *id)
                    .collect()
            });
            for id in relayed {
                swarm.close_connection(id);
            }
        }
        Later::Moved(at) => leave(swarm, me, at),
        Later::Reserve(addr, relay) => reserve_on(swarm, me, addr, relay, None),
    }
}

/// The device is on another network. What was open before then left from an address that is gone, and would only find
/// that out in time; what was made since stays.
fn leave(swarm: &mut Swarm<Behaviour>, me: &mut Loop, at: Instant) {
    let old: Vec<ConnectionId> = me.made.iter().filter(|(_, made)| **made < at).map(|(id, _)| *id).collect();
    for id in old {
        me.made.remove(&id);
        swarm.close_connection(id);
    }
    me.status.left.send_modify(|times| *times += 1);
    me.status.moved.notify_one();
}

/// An address of this computer that leads somewhere else than to itself or to the wire it is on.
fn outward(addr: &Multiaddr) -> bool {
    relay_of(addr).is_none()
        && ip_of(addr).is_some_and(|ip| match ip {
            IpAddr::V4(a) => !a.is_loopback() && !a.is_link_local(),
            IpAddr::V6(a) => !a.is_loopback() && !a.is_unicast_link_local(),
        })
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
        Err(_) => {
            if let Some(reply) = reply {
                let _ = reply.send(Err("it can't be asked at that address".to_owned()));
            }
        }
    }
}

/// What a relay's refusal is called. A relay says the same of a device that isn't on the server's list and of a server
/// it doesn't know now, so that nobody learns from it which servers there are.
pub const TURNED_AWAY: &str = "the relay didn't let this device through";

/// Whether a relay refused the way to the server. The library wraps its answer several times over, some of them
/// without a way in, so it is looked for in what the whole error is made of.
fn turned_away(error: &impl std::fmt::Debug) -> bool {
    format!("{error:?}").contains("Connect(PermissionDenied)")
}

/// Why a connection didn't come up, for a person: never what the network library says about it.
fn plainly(error: &DialError) -> String {
    match error {
        DialError::WrongPeerId { .. } => "something else answers there now",
        DialError::NoAddresses => "no address is known for it yet",
        DialError::Denied { .. } => "it has as many connections as it may",
        DialError::LocalPeerId { .. } => "that is this device itself",
        DialError::Aborted | DialError::DialPeerConditionFalse(_) => "the try was broken off",
        DialError::Transport(tried) if tried.iter().any(|(at, e)| relay_of(at).is_some() && turned_away(e)) => {
            TURNED_AWAY
        }
        DialError::Transport(_) => "nothing answered there",
    }
    .to_owned()
}

fn dial(
    swarm: &mut Swarm<Behaviour>,
    me: &mut Loop,
    opts: DialOpts,
    peer: PeerId,
    reply: oneshot::Sender<Result<(), String>>,
) {
    if swarm.is_connected(&peer) {
        let _ = reply.send(Ok(()));
        return;
    }
    let id = opts.connection_id();
    match swarm.dial(opts) {
        Ok(()) => {
            me.dialing.insert(id, (peer, reply));
        }
        Err(e) => {
            let _ = reply.send(Err(plainly(&e)));
        }
    }
}

fn command(swarm: &mut Swarm<Behaviour>, me: &mut Loop, cmd: Cmd) {
    match cmd {
        // Each dial stands for itself: one that leads nowhere doesn't answer for another under way.
        Cmd::Dial(addrs, peer, reply) => {
            let opts = DialOpts::peer_id(peer).condition(PeerCondition::Always).addresses(addrs).build();
            dial(swarm, me, opts, peer, reply);
        }
        Cmd::DialPeer(peer, reply) => {
            let opts = DialOpts::peer_id(peer).condition(PeerCondition::Always).build();
            dial(swarm, me, opts, peer, reply);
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
            if me.device {
                leave(swarm, me, Instant::now());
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
            let both = me.status.read(|s| {
                let relayed = relay_of(&addr).is_some();
                s.conns.values().any(|(p, a)| *p == peer_id && relay_of(a).is_some() != relayed)
            });
            me.made.insert(connection_id, Instant::now());
            // Only the device opens streams, and libp2p picks any of its connections for one: it is the end that lets
            // the relayed one go.
            if me.device && both {
                me.after(UNRELAY_AFTER, Later::Unrelay(peer_id));
            }
            me.status.write(|s| {
                s.conns.insert(connection_id, (peer_id, addr.clone()));
                learn(s, peer_id, &addr);
            });
            let done: Vec<ConnectionId> =
                me.dialing.iter().filter(|(_, (p, _))| *p == peer_id).map(|(id, _)| *id).collect();
            for (_, reply) in done.iter().filter_map(|id| me.dialing.remove(id)) {
                let _ = reply.send(Ok(()));
            }
            me.snapshot(swarm);
        }
        SwarmEvent::ConnectionClosed { connection_id, peer_id, num_established, .. } => {
            if let (0, Some(lent)) = (num_established, &me.lent) {
                lent.gone(&peer_id);
            }
            me.outbound.remove(&connection_id);
            me.made.remove(&connection_id);
            me.status.write(|s| {
                s.conns.remove(&connection_id);
            });
        }
        SwarmEvent::OutgoingConnectionError { connection_id, peer_id: Some(peer), error } => {
            if let DialError::Transport(tried) = &error {
                me.status.write(|s| {
                    for (addr, _) in tried {
                        learn(s, peer, addr);
                    }
                });
            }
            if let Some((_, reply)) = me.dialing.remove(&connection_id) {
                let _ = reply.send(Err(plainly(&error)));
            }
        }
        SwarmEvent::NewListenAddr { address, .. } => {
            // A place on a relay is an address others can use, announced as this node's own; so is, in a test,
            // every address on this computer.
            if relay_of(&address).is_some() || (me.local && spoken(&address)) {
                swarm.add_external_address(address.clone());
            }
            if me.device && outward(&address) {
                me.status.moved.notify_one();
            }
            me.snapshot(swarm);
        }
        SwarmEvent::ExpiredListenAddr { address, .. } => {
            if me.device && outward(&address) {
                me.after(MOVE_SETTLES, Later::Moved(Instant::now()));
            }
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
                && !me.externals.contains(&address);
            if usable && (me.layers.dht || me.layers.relay || me.layers.port_map || me.local) {
                // The newest are kept: after a change of address the old ones are no longer this computer's.
                if me.externals.len() >= 8
                    && let Some(old) = me.externals.pop_front()
                {
                    swarm.remove_external_address(&old);
                }
                me.externals.push_back(address.clone());
                swarm.add_external_address(address);
            }
        }
        SwarmEvent::ListenerClosed { listener_id, reason, .. } => {
            if let Some((_, reply)) = me.reserving.remove(&listener_id) {
                let _ = reply.send(Err(match reason {
                    Err(_) => "it refused, or the connection to it broke off".to_owned(),
                    Ok(()) => "the relay closed the place".to_owned(),
                }));
                me.circuits.remove(&listener_id);
            } else if let Some(relay) = me.circuits.remove(&listener_id) {
                me.status.write(|s| {
                    s.reserved.remove(&relay);
                });
                me.status.lost.notify_waiters();
                if let Some(addr) = me.static_relays.iter().find(|a| last_peer(a) == Some(relay)).cloned() {
                    me.after(RESERVE_AGAIN, Later::Reserve(addr, relay));
                }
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
        // A connection that answers nothing is dead, whatever its transport still thinks.
        BehaviourEvent::Ping(ping::Event { connection, result: Err(e), .. })
            if !matches!(e, ping::Failure::Unsupported) =>
        {
            swarm.close_connection(connection);
        }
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
                    let mut at: Vec<Multiaddr> = info
                        .listen_addrs
                        .iter()
                        .filter(|a| spoken(a) && relay_of(a).is_none() && last_peer(a).is_none())
                        .filter(|a| ip_of(a).is_none_or(|ip| me.local || public_ip(ip)))
                        .cloned()
                        .collect();
                    // QUIC before TCP, and each family early: a link holds only the first few.
                    at.sort_by_key(|a| {
                        (a.iter().any(|p| matches!(p, Protocol::Tcp(_))), matches!(ip_of(a), Some(IpAddr::V6(_))))
                    });
                    at.truncate(8);
                    s.relay_addrs.insert(peer_id, at);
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
