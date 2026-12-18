// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The libp2p node, in one task: it owns the swarm, answers what the rest of the program asks of it through a handle,
//! and writes what it learns (addresses, connections, relays) into a [`Status`] that anyone may read.
//!
//! The server's side and the app's side are the same node. What differs is only what is asked of it.

use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use futures::StreamExt;
use libp2p::{
    Multiaddr, PeerId, SwarmBuilder, dcutr, identify,
    identity::Keypair,
    kad::{self, store::MemoryStore},
    multiaddr::Protocol,
    noise, ping, relay,
    swarm::{NetworkBehaviour, Swarm, SwarmEvent, behaviour::toggle::Toggle},
    tcp, upnp, yamux,
};
use tokio::{
    sync::{Notify, mpsc, oneshot},
    task::JoinHandle,
};
use wms_p2p::{Layers, control::Mapping};

use crate::wire::{PROTO_HTTP, USER_AGENT};

/// The well-known computers of the public address book, to start from. Their names are looked up when they are used.
const BOOTSTRAP: [(&str, &str); 4] = [
    ("QmNnooDu7bfjPFoTZYxMNLWUQJyrVwtbZg5gBMjTezGAJN", "/dnsaddr/bootstrap.libp2p.io"),
    ("QmQCU2EcMqAqQPR2i9bChDtGNJchTbq5TbXJJ16u19uLTa", "/dnsaddr/bootstrap.libp2p.io"),
    ("QmbLHAnMoJPWSCR5Zhtx6BHJX9MiJWBurgXqKybFjnnc2m", "/dnsaddr/bootstrap.libp2p.io"),
    ("QmcZf59bWwK5XFi76CZX8cbJ4BhTzzA3gU1ZjYZcYW3dwt", "/dnsaddr/bootstrap.libp2p.io"),
];

/// How many relays are asked for a place at once, for the public ones.
const RELAY_PLACES: usize = 2;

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
}

/// What the rest of the program asks of the node.
enum Cmd {
    Dial(Multiaddr, PeerId, oneshot::Sender<Result<(), String>>),
    DialPeer(PeerId, oneshot::Sender<Result<(), String>>),
    Reserve(Multiaddr, PeerId, oneshot::Sender<Result<(), String>>),
    Provide(Vec<u8>),
    Unprovide(Vec<u8>),
    Providers(Vec<u8>, oneshot::Sender<Vec<PeerId>>),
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
        let mut swarm = SwarmBuilder::with_existing_identity(config.keypair)
            .with_tokio()
            .with_tcp(tcp::Config::default(), noise::Config::new, yamux::Config::default)
            .map_err(|e| e.to_string())?
            .with_quic()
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
            })
            .map_err(|e| e.to_string())?
            .with_swarm_config(|c| c.with_idle_connection_timeout(Duration::from_secs(120)))
            .build();
        let status = Arc::new(Status::default());
        for addr in &config.listen {
            if swarm.listen_on(addr.clone()).is_err() {
                status.write(|s| s.listen_failed += 1);
            }
        }
        if let Some(k) = swarm.behaviour_mut().kad.as_mut()
            && !config.local
        {
            for (id, addr) in BOOTSTRAP {
                if let (Ok(peer), Ok(addr)) = (id.parse::<PeerId>(), addr.parse::<Multiaddr>()) {
                    let _ = k.add_address(&peer, addr);
                }
            }
            let _ = k.bootstrap();
        }
        let (cmd, rx) = mpsc::unbounded_channel();
        let handle = Handle { cmd, control, peer_id, status: status.clone() };
        let task = tokio::spawn(run(swarm, rx, status, config.static_relays, config.layers, config.local));
        Ok(Node { handle, task })
    }

    /// A handle to ask the node things with.
    pub fn handle(&self) -> Handle {
        self.handle.clone()
    }
}

struct Loop {
    status: Arc<Status>,
    layers: Layers,
    local: bool,
    dialing: HashMap<PeerId, Vec<oneshot::Sender<Result<(), String>>>>,
    reserving: HashMap<libp2p::core::transport::ListenerId, (PeerId, oneshot::Sender<Result<(), String>>)>,
    circuits: HashMap<libp2p::core::transport::ListenerId, PeerId>,
    asking: HashMap<kad::QueryId, (Vec<PeerId>, oneshot::Sender<Vec<PeerId>>)>,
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
) {
    let mut me = Loop {
        status,
        layers,
        local,
        dialing: HashMap::new(),
        reserving: HashMap::new(),
        circuits: HashMap::new(),
        asking: HashMap::new(),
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
                match swarm.dial(libp2p::swarm::dial_opts::DialOpts::peer_id(peer).build()) {
                    Ok(()) => me.dialing.entry(peer).or_default().push(reply),
                    Err(e) => {
                        let _ = reply.send(Err(e.to_string()));
                    }
                }
            }
        }
        Cmd::Reserve(addr, relay, reply) => reserve_on(swarm, me, addr, relay, Some(reply)),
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
            let addr = endpoint.get_remote_address().clone();
            me.status.write(|s| {
                s.conns.insert(connection_id, (peer_id, addr));
            });
            for reply in me.dialing.remove(&peer_id).unwrap_or_default() {
                let _ = reply.send(Ok(()));
            }
            me.snapshot(swarm);
        }
        SwarmEvent::ConnectionClosed { connection_id, .. } => {
            me.status.write(|s| {
                s.conns.remove(&connection_id);
            });
        }
        SwarmEvent::OutgoingConnectionError { peer_id: Some(peer), error, .. } => {
            for reply in me.dialing.remove(&peer).unwrap_or_default() {
                let _ = reply.send(Err(error.to_string()));
            }
        }
        SwarmEvent::NewListenAddr { .. } | SwarmEvent::ExpiredListenAddr { .. } => me.snapshot(swarm),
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
        SwarmEvent::ListenerError { listener_id, .. } => {
            if !me.circuits.contains_key(&listener_id) {
                me.status.write(|s| s.listen_failed += 1);
            }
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
        BehaviourEvent::Kad(kad::Event::OutboundQueryProgressed { id, result, step, .. }) => {
            if let kad::QueryResult::GetProviders(found) = result {
                if let Some((list, _)) = me.asking.get_mut(&id) {
                    if let Ok(kad::GetProvidersOk::FoundProviders { providers, .. }) = found {
                        list.extend(providers);
                    }
                }
                if step.last {
                    if let Some((list, reply)) = me.asking.remove(&id) {
                        let _ = reply.send(list);
                    }
                }
            }
        }
        BehaviourEvent::Kad(kad::Event::RoutingUpdated { .. }) => me.snapshot(swarm),
        BehaviourEvent::Identify(identify::Event::Received { peer_id, info, .. }) => {
            if info.protocols.iter().any(|p| p.as_ref() == crate::wire::PROTO_REGISTER) {
                me.status.write(|s| {
                    if s.registrars.len() < 256 {
                        s.registrars.insert(peer_id);
                    }
                });
            }
        }
        _ => {}
    }
}

/// The protocol name a stream of HTTP is opened with.
pub fn http_protocol() -> libp2p::StreamProtocol {
    libp2p::StreamProtocol::new(PROTO_HTTP)
}
