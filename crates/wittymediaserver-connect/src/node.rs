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
    num::NonZeroU8,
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
    mdns,
    multiaddr::Protocol,
    noise, ping, relay,
    swarm::{
        ConnectionId, DialError, NetworkBehaviour, Swarm, SwarmEvent,
        behaviour::toggle::Toggle,
        dial_opts::{DialOpts, PeerCondition},
    },
    tcp, yamux,
};
use tokio::{
    sync::{Notify, mpsc, oneshot, watch},
    task::{JoinHandle, JoinSet},
};
use wittyrelay::circuit;
use wms_p2p::{Layers, control::Mapping};

use crate::wire::USER_AGENT;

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
    /// The relay this node is for whoever its desk lets in. It offers itself while [`Handle::be_relay`] says so.
    pub relay: Option<circuit::Behaviour>,
    /// Shows this node to others on the same network, and finds those that do the same (mDNS). Only while a TV shows a
    /// code, or somebody sets one up.
    pub nearby: bool,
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
            relay: None,
            nearby: false,
            server: false,
        }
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
    /// Peers that hold places for others, as many computers of the public network do.
    pub hops: HashSet<PeerId>,
    /// Peers that call back whoever asks them to (AutoNAT).
    pub callers: HashSet<PeerId>,
    /// Addresses another computer reached this one at when asked to (AutoNAT, `crate::reach`).
    pub reachable: Vec<Multiaddr>,
    /// Addresses another computer was asked to reach this one at, and couldn't.
    pub unreachable: Vec<Multiaddr>,
    /// The port other computers saw this one's outgoing QUIC connections come from, by who saw it.
    pub seen_udp: HashMap<PeerId, u16>,
    /// The same for TCP.
    pub seen_tcp: HashMap<PeerId, u16>,
    /// The addresses each of them saw this computer at, the newest last.
    pub seen_from: Vec<(PeerId, IpAddr)>,
    /// Where each peer was looked for lately: the addresses dialled, whether they answered or not.
    pub learnt: HashMap<PeerId, Vec<Multiaddr>>,
    /// Where each WittyRelay says it can be reached, on every network it has.
    pub relay_addrs: HashMap<PeerId, Vec<Multiaddr>>,
    /// Who shows itself on this network, and where.
    pub nearby: HashMap<PeerId, Vec<Multiaddr>>,
    /// This node's own ID.
    pub me: Option<PeerId>,
    /// Peers whose streams go through a relay on purpose, because the straight way is slower ([`Handle::by_relay`]).
    pub by_relay: HashSet<PeerId>,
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

    /// Devices on this network that somebody else found.
    pub fn nearby_too(&self, found: Vec<(PeerId, Multiaddr)>) {
        self.write(|s| {
            for (peer, addr) in found {
                if s.nearby.len() < 256 || s.nearby.contains_key(&peer) {
                    let addrs = s.nearby.entry(peer).or_default();
                    if addrs.len() < 16 && !addrs.contains(&addr) {
                        addrs.push(addr);
                    }
                }
            }
        });
    }

    pub(crate) fn write(&self, f: impl FnOnce(&mut StatusInner)) {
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

    /// The same for browsers: `hash` is that of this node's own certificate, `relays` those of the relays that have one.
    /// A straight one comes first.
    pub fn web_addrs(&self, hash: &str, relays: &HashMap<PeerId, String>) -> Vec<Multiaddr> {
        let addrs = self.addrs().into_iter();
        let mut out: Vec<Multiaddr> = Vec::new();
        for addr in addrs {
            let hash = match relay_of(&addr) {
                None => hash,
                Some(relay) => relays.get(&relay).map_or("", String::as_str),
            };
            if let Some(web) = wittyrelay::web::address_for_browsers(&addr, hash)
                && !out.contains(&web)
            {
                out.push(web);
            }
        }
        out.sort_by_key(|a| relay_of(a).is_some());
        out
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
            "relayed" if s.by_relay.contains(peer) => 4,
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
    lend: Toggle<circuit::Behaviour>,
    autonat_server: Toggle<wittyrelay::dialback::Behaviour>,
    mdns: Toggle<mdns::tokio::Behaviour>,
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
    FillTable,
    /// The connections to a peer that aren't its best may go.
    Lesser(PeerId),
    Disconnect(PeerId),
    HangUp(Vec<ConnectionId>),
    BeRelay(bool),
    Mapped(Vec<Multiaddr>, Mapping),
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
    /// Opens this computer's router for a browser.
    pub opener: wittyrelay::web::Opener,
    /// The hash of the certificate browsers know this node by. Empty for a node they can't come in at.
    pub web_hash: Arc<str>,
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

    /// Sends what is asked of `peer` from now on through a relay, when there is a connection through one, or takes the
    /// best again.
    pub fn by_relay(&self, peer: PeerId, on: bool) {
        self.control.prefer_relay(peer, on);
        self.status.write(|s| {
            if on {
                s.by_relay.insert(peer);
            } else {
                s.by_relay.remove(&peer);
            }
        });
        if !on {
            let _ = self.cmd.send(Cmd::Lesser(peer));
        }
    }

    /// Says at which outside addresses the router lets others in now, and how that went.
    pub fn mapped(&self, addrs: Vec<Multiaddr>, mapping: Mapping) {
        let _ = self.cmd.send(Cmd::Mapped(addrs, mapping));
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

    /// Asks the address book's first nodes who else there is. What is open stays open.
    pub fn fill_table(&self) {
        let _ = self.cmd.send(Cmd::FillTable);
    }

    /// The computer changed network: look again for routes.
    pub fn network_changed(&self) {
        let _ = self.cmd.send(Cmd::NetworkChanged);
    }

    /// Whether this node offers the relay it was made with.
    pub fn be_relay(&self, yes: bool) {
        let _ = self.cmd.send(Cmd::BeRelay(yes));
    }

    /// Closes those of these connections that others made.
    pub(crate) fn hang_up(&self, connections: Vec<ConnectionId>) {
        let _ = self.cmd.send(Cmd::HangUp(connections));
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
            if !config.server {
                // A device asks the address book only when it needs it.
                cfg.set_periodic_bootstrap_interval(None);
            }
            let mut k = kad::Behaviour::with_config(peer_id, MemoryStore::new(peer_id), cfg);
            k.set_mode(Some(kad::Mode::Client));
            k
        });
        let autonat_server = config.server.then(wittyrelay::dialback::Behaviour::default);
        // A system that forbids it still has the QR code, which says where the TV is.
        let mdns = config.nearby.then(|| {
            let cfg = mdns::Config { query_interval: Duration::from_secs(20), ..mdns::Config::default() };
            mdns::tokio::Behaviour::new(cfg, peer_id).ok()
        });
        // Relays also answer as TLS on port 443, for networks that let nothing else out.
        let tls = wittyrelay::tls::transport(&config.keypair)?;
        // TCP and QUIC, as libp2p puts them together itself.
        let secure = noise::Config::new(&config.keypair).map_err(|e| e.to_string())?;
        let tcp = tcp::tokio::Transport::new(tcp::Config::default())
            .upgrade(Version::V1Lazy)
            .authenticate(secure)
            .multiplex(yamux::Config::default())
            .map(|(peer, connection), _| (peer, StreamMuxerBox::new(connection)));
        // Browsers come in at the QUIC ports of a server.
        let (web, share, opener) = wittyrelay::web::transport(&config.keypair)?;
        let quic = wittyrelay::quic::transport(&config.keypair, config.server.then_some(share));
        let known = quic.or_transport(tcp).map(|either, _| either.into_inner());
        let known = known.or_transport(web).map(|either, _| either.into_inner());
        let transport = known.or_transport(tls).map(|either, _| either.into_inner()).boxed();
        // A computer without name settings still reaches everything given as a number.
        let names = hickory_resolver::system_conf::read_system_conf().unwrap_or_else(|_| {
            let none = hickory_resolver::config::ResolverConfig::from_parts(None, Vec::new(), Vec::new());
            (none, hickory_resolver::config::ResolverOpts::default())
        });
        let web_hash = if config.server { wittyrelay::web::certhash(&config.keypair)? } else { String::new() };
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
                lend: config.relay.into(),
                autonat_server: autonat_server.into(),
                mdns: mdns.flatten().into(),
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
        let mut book = (!config.server).then(Vec::new);
        if let Some(k) = swarm.behaviour_mut().kad.as_mut() {
            let mut starts: Vec<(PeerId, Multiaddr)> =
                config.bootstrap.iter().filter_map(|a| Some((last_peer(a)?, a.clone()))).collect();
            if starts.is_empty() && !config.local {
                starts =
                    BOOTSTRAP.iter().filter_map(|(id, addr)| Some((id.parse().ok()?, addr.parse().ok()?))).collect();
            }
            if config.server {
                for (peer, addr) in &starts {
                    let _ = k.add_address(peer, addr.clone());
                }
                if !starts.is_empty() {
                    let _ = k.bootstrap();
                }
            } else {
                book = Some(starts);
            }
        }
        let (cmd, rx) = mpsc::unbounded_channel();
        let handle = Handle { cmd, control, peer_id, status: status.clone(), opener, web_hash: web_hash.into() };
        let task = tokio::spawn(run(swarm, rx, status, config.static_relays, config.layers, config.local, book));
        Ok(Node { handle, task })
    }

    /// A handle to ask the node things with.
    pub fn handle(&self) -> Handle {
        self.handle.clone()
    }
}

struct Loop {
    /// Connections on their way in, whose peer isn't known yet.
    arriving: HashSet<ConnectionId>,
    /// Peers that were to be disconnected, with what was on its way in then.
    unwanted: HashMap<PeerId, HashSet<ConnectionId>>,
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
    /// When this device lost the address of a network, until it is dealt with.
    gone: Option<Instant>,
    /// When it last left a network behind.
    left: Option<Instant>,
    /// When it last got an address.
    came: Option<Instant>,
    static_relays: Vec<Multiaddr>,
    /// Where the router lets others in.
    mapped: Vec<Multiaddr>,
    /// Where a device's address book starts from, until it is first needed: nobody there is contacted before.
    book: Vec<(PeerId, Multiaddr)>,
}

/// What is done a little after what led to it.
enum Later {
    /// A better connection to this peer is up: the others are closed.
    Lesser(PeerId),
    /// The network changed at this moment and has settled.
    Moved(Instant),
    /// A place on a relay was lost: it is asked for again.
    Reserve(Multiaddr, PeerId),
}

/// How long requests under way have on a connection that isn't the best any more. New ones take the best at once. The
/// time is for a piece of a film and a page's pictures; what goes on for longer, the app asks for again.
const LESSER_AFTER: Duration = Duration::from_secs(20);
const MOVE_SETTLES: Duration = Duration::from_millis(500);
const ROUTE_COMES: Duration = Duration::from_millis(50);
/// Several things tell of one change of network: addresses go and come, and the system says so, often later. Within these
/// times they are one change, and what was begun at the first goes on.
const SAME_ADDRESSES: Duration = Duration::from_millis(250);
const SAME_MOVE: Duration = Duration::from_secs(1);
const RESERVE_AGAIN: Duration = Duration::from_secs(3);

impl Loop {
    /// A connection that was on its way in is there, or failed. Says whether its peer was to be disconnected meanwhile.
    fn arrived(&mut self, id: ConnectionId, peer: Option<PeerId>) -> bool {
        self.arriving.remove(&id);
        let unwanted = peer.and_then(|p| self.unwanted.get(&p)).is_some_and(|ids| ids.contains(&id));
        self.unwanted.retain(|_, ids| {
            ids.remove(&id);
            !ids.is_empty()
        });
        unwanted
    }

    fn after(&mut self, wait: Duration, what: Later) {
        self.later.spawn(async move {
            tokio::time::sleep(wait).await;
            what
        });
    }
}

impl Loop {
    /// The public address book, opened now if it wasn't yet.
    fn address_book<'a>(&mut self, swarm: &'a mut Swarm<Behaviour>) -> Option<&'a mut kad::Behaviour<MemoryStore>> {
        let k = swarm.behaviour_mut().kad.as_mut()?;
        for (peer, addr) in self.book.drain(..) {
            let _ = k.add_address(&peer, addr);
        }
        Some(k)
    }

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
    // A device's own; a server's node has none.
    book: Option<Vec<(PeerId, Multiaddr)>>,
) {
    let mut me = Loop {
        arriving: HashSet::new(),
        unwanted: HashMap::new(),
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
        device: book.is_some(),
        later: JoinSet::new(),
        made: HashMap::new(),
        gone: None,
        left: None,
        came: None,
        static_relays: static_relays.clone(),
        mapped: Vec::new(),
        book: book.unwrap_or_default(),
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

/// How good a connection is. Streams take the best by themselves (`wittyrelay-stream`).
fn quality(addr: &Multiaddr) -> u8 {
    match relay_of(addr) {
        Some(_) => 0,
        None if addr.iter().any(|p| matches!(p, Protocol::Udp(_))) => 2,
        None => 1,
    }
}

fn later(swarm: &mut Swarm<Behaviour>, me: &mut Loop, due: Later) {
    match due {
        Later::Lesser(peer) => {
            let lesser: Vec<ConnectionId> = me.status.read(|s| {
                // A relay's connections carry others: they stay. Which of its connections a device needs, it knows itself.
                if !me.device || s.by_relay.contains(&peer) || s.conns.values().any(|(_, a)| relay_of(a) == Some(peer))
                {
                    return Vec::new();
                }
                let of = || s.conns.iter().filter(|(_, (p, _))| *p == peer);
                let best = of().map(|(_, (_, a))| quality(a)).max();
                of().filter(|(_, (_, a))| Some(quality(a)) < best).map(|(id, _)| *id).collect()
            });
            for id in lesser {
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
    if me.left.is_some_and(|before| at < before + SAME_ADDRESSES) {
        return;
    }
    (me.left, me.gone) = (Some(Instant::now()), None);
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
        Cmd::Providers(key, reply) => match me.address_book(swarm) {
            Some(k) => {
                let id = k.get_providers(kad::RecordKey::new(&key));
                me.asking.insert(id, (Vec::new(), reply));
            }
            None => {
                let _ = reply.send(Vec::new());
            }
        },
        Cmd::FindPeer(peer, reply) => match me.address_book(swarm) {
            Some(k) => {
                let id = k.get_closest_peers(peer);
                me.finding.insert(id, (peer, reply));
            }
            None => {
                let _ = reply.send(Vec::new());
            }
        },
        Cmd::Lesser(peer) => me.after(LESSER_AFTER, Later::Lesser(peer)),
        Cmd::FillTable => {
            if let Some(k) = me.address_book(swarm) {
                let _ = k.bootstrap();
            }
        }
        Cmd::NetworkChanged => {
            if let Some(k) = swarm.behaviour_mut().kad.as_mut() {
                let _ = k.bootstrap();
            }
            // Said of a network whose address was seen to come, this is no news. Some systems show no addresses: there every
            // word counts, for the first may come while there is no network at all.
            let recent = |at: Option<Instant>| at.is_some_and(|at| at.elapsed() < SAME_MOVE);
            if me.device && !(recent(me.left) && recent(me.came)) {
                leave(swarm, me, Instant::now());
            }
            me.snapshot(swarm);
        }
        Cmd::Disconnect(peer) => {
            let _ = swarm.disconnect_peer_id(peer);
            // One that is on its way in isn't known by its peer yet. It is closed when it arrives.
            if !me.arriving.is_empty() {
                me.unwanted.insert(peer, me.arriving.clone());
            }
        }
        Cmd::HangUp(connections) => {
            for id in connections.into_iter().filter(|id| !me.outbound.contains(id)) {
                swarm.close_connection(id);
            }
        }
        Cmd::Mapped(addrs, mapping) => {
            for gone in me.mapped.iter().filter(|a| !addrs.contains(a)) {
                swarm.remove_external_address(gone);
            }
            for new in &addrs {
                swarm.add_external_address(new.clone());
            }
            me.mapped = addrs;
            me.status.write(|s| s.mapping = mapping);
            me.snapshot(swarm);
        }
        Cmd::BeRelay(yes) => {
            if let Some(relay) = swarm.behaviour_mut().lend.as_mut() {
                relay.set_status(Some(if yes { circuit::Status::Enable } else { circuit::Status::Disable }));
            }
        }
    }
}

fn happened(swarm: &mut Swarm<Behaviour>, me: &mut Loop, event: SwarmEvent<BehaviourEvent>) {
    match event {
        SwarmEvent::IncomingConnection { connection_id, .. } => {
            me.arriving.insert(connection_id);
        }
        SwarmEvent::IncomingConnectionError { connection_id, .. } => {
            me.arrived(connection_id, None);
        }
        SwarmEvent::ConnectionEstablished { peer_id, connection_id, endpoint, .. } => {
            if me.arrived(connection_id, Some(peer_id)) {
                swarm.close_connection(connection_id);
            }
            // A device that came in through a relay names no relay in its own address: the place it arrived at does.
            let addr = match &endpoint {
                ConnectedPoint::Listener { local_addr, .. } if relay_of(local_addr).is_some() => local_addr.clone(),
                _ => endpoint.get_remote_address().clone(),
            };
            if endpoint.is_dialer() && me.outbound.len() < 4096 {
                me.outbound.insert(connection_id);
            }
            let both = me.status.read(|s| {
                let this = quality(&addr);
                s.conns.values().any(|(p, a)| *p == peer_id && quality(a) != this)
            });
            me.made.insert(connection_id, Instant::now());
            // Only the device opens streams: it is the end that lets a lesser connection go.
            if me.device && both {
                me.after(LESSER_AFTER, Later::Lesser(peer_id));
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
        SwarmEvent::ConnectionClosed { connection_id, .. } => {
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
                me.came = Some(Instant::now());
                match me.gone.take() {
                    // One network went and the next is there. Its address comes a moment before the way out of it.
                    Some(at) => me.after(ROUTE_COMES, Later::Moved(at)),
                    None => me.status.moved.notify_one(),
                }
            }
            me.snapshot(swarm);
        }
        SwarmEvent::ExpiredListenAddr { address, .. } => {
            if me.device && outward(&address) {
                let now = Instant::now();
                me.gone = Some(now);
                me.after(MOVE_SETTLES, Later::Moved(now));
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
        BehaviourEvent::Mdns(mdns::Event::Discovered(found)) => me.status.write(|s| {
            for (peer, addr) in found {
                // A network full of strangers' names fills nothing.
                if s.nearby.len() < 256 || s.nearby.contains_key(&peer) {
                    let addrs = s.nearby.entry(peer).or_default();
                    if addrs.len() < 16 && !addrs.contains(&addr) {
                        addrs.push(addr);
                    }
                }
            }
        }),
        BehaviourEvent::Mdns(mdns::Event::Expired(gone)) => me.status.write(|s| {
            for (peer, addr) in gone {
                if let Some(addrs) = s.nearby.get_mut(&peer) {
                    addrs.retain(|a| *a != addr);
                }
            }
            s.nearby.retain(|_, addrs| !addrs.is_empty());
        }),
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
            let hop = info.protocols.contains(&relay::HOP_PROTOCOL_NAME);
            let caller = info.protocols.iter().any(|p| p.as_ref() == crate::reach::ASK);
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
                if caller && s.callers.len() < 256 {
                    s.callers.insert(peer_id);
                }
                if hop && s.hops.len() < 256 {
                    s.hops.insert(peer_id);
                }
                if let Some(ip) = seen.and_then(|_| ip_of(&info.observed_addr)) {
                    s.seen_from.retain(|one| *one != (peer_id, ip));
                    if s.seen_from.len() >= 64 {
                        s.seen_from.remove(0);
                    }
                    s.seen_from.push((peer_id, ip));
                }
                if let Some((udp, port)) = seen {
                    let map = if udp { &mut s.seen_udp } else { &mut s.seen_tcp };
                    if map.len() < 32 || map.contains_key(&peer_id) {
                        map.insert(peer_id, port);
                    }
                }
            });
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
