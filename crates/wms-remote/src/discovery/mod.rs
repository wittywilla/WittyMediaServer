// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Lets apps find this server on the home network, by mDNS/DNS-SD (what Apple's and Android's own
//! browsers use) and, as an extra for clients with raw sockets, by a small UDP question. It tells
//! the network a name, a random ID, a version, and where to connect: never accounts, paths or the
//! computer's name. Being found opens nothing: connecting still takes a security code or a password.
//!
//! The mDNS responder is our own, about three hundred lines, rather than a library: a library
//! brings threads and timers of its own, and this one is idle until a packet arrives. The only
//! timers are the two announcements when it starts, and a look at the network cards once a minute
//! (a laptop changes networks, a DHCP lease changes address).

pub mod dns;

use std::{
    future::Future,
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::{
    net::UdpSocket,
    sync::{Notify, watch},
    task::JoinHandle,
    time::Instant,
};

use crate::net::{Net, is_private};
use dns::{MDNS_PORT, announcement, answer};

/// The DNS-SD service apps browse for.
pub const SERVICE_TYPE: &str = "_wittymedia._tcp";
/// Where the UDP question goes, whatever port the server's web address uses (a client can't know that yet).
pub const UDP_PORT: u16 = 9797;
/// The whole of the UDP question.
pub const UDP_QUESTION: &str = "WMS-DISCOVER/1";
/// At most this many UDP answers per ten seconds: the answer is bigger than the question, so it
/// shouldn't be useful for flooding anyone.
pub const UDP_LIMIT: u32 = 40;
/// The window the UDP answer limit counts in.
pub const UDP_WINDOW: Duration = Duration::from_secs(10);

/// How often the network cards are looked at again.
const LOOK_EVERY: Duration = Duration::from_secs(60);

const MDNS_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);

/// Everything announced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    /// The server's random ID.
    pub id: String,
    /// The server's name.
    pub name: String,
    /// The server's version.
    pub version: String,
    /// The API version.
    pub api: u32,
    /// Where to connect.
    pub port: u16,
    /// The port answers with TLS.
    pub tls: bool,
}

pub(crate) fn short_id(id: &str, n: usize) -> &str {
    id.get(..n).unwrap_or(id)
}

/// Shortens a string without cutting a character in half.
pub(crate) fn trim_bytes(s: &str, n: usize) -> &str {
    if s.len() <= n {
        return s;
    }
    let mut n = n;
    while n > 0 && !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

/// Whether a listen address can be reached from other devices, and the one address it is limited
/// to, if any.
pub fn reachable(listen: &str) -> (bool, Option<IpAddr>) {
    let host = listen.rsplit_once(':').map_or(listen, |(h, _)| h).trim_start_matches('[').trim_end_matches(']');
    if host.is_empty() || host == "0.0.0.0" || host == "::" {
        return (true, None);
    }
    match host.parse::<IpAddr>() {
        Err(_) => (!host.eq_ignore_ascii_case("localhost"), None),
        Ok(ip) if ip.is_loopback() => (false, None),
        Ok(ip) => (true, Some(ip)),
    }
}

// ------------------------------------------------------------- the UDP question

#[derive(Serialize, Deserialize)]
struct UdpAnswer {
    service: String,
    id: String,
    name: String,
    version: String,
    api: u32,
    port: u16,
    tls: bool,
}

/// The answer to the UDP question, `None` for anything else or from anywhere but home.
pub fn udp_reply(question: &[u8], from: IpAddr, info: &Info) -> Option<Vec<u8>> {
    if question != UDP_QUESTION.as_bytes() {
        return None;
    }
    if !(is_private(from) || from.is_loopback() || crate::net::is_link_local(from)) {
        return None; // not from the home network
    }
    serde_json::to_vec(&UdpAnswer {
        service: "wittymediaserver".into(),
        id: info.id.clone(),
        name: info.name.clone(),
        version: info.version.clone(),
        api: info.api,
        port: info.port,
        tls: info.tls,
    })
    .ok()
}

/// Answers the UDP question on `sock` until the task is stopped, at most [`UDP_LIMIT`] times per window.
async fn serve_udp(sock: UdpSocket, info: Info) {
    let mut buf = [0u8; 64];
    let mut window = Instant::now();
    let mut count = 0u32;
    while let Ok((n, src)) = sock.recv_from(&mut buf).await {
        let Some(r) = udp_reply(&buf[..n], src.ip(), &info) else { continue };
        if window.elapsed() > UDP_WINDOW {
            window = Instant::now();
            count = 0;
        }
        count += 1;
        if count > UDP_LIMIT {
            continue;
        }
        let _ = sock.send_to(&r, src).await;
    }
}

/// Asks a server on this computer where it answers, with the UDP question to 127.0.0.1: the port
/// it answers on and whether it uses TLS, or `None` when none answers in time (or apps finding it
/// is turned off). The tray app finds a background service this way, whatever port that was moved to.
pub async fn ask_local(timeout: Duration) -> Option<(u16, bool)> {
    ask(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), UDP_PORT), timeout).await
}

/// Like [`ask_local`] for any address.
pub async fn ask(addr: SocketAddr, timeout: Duration) -> Option<(u16, bool)> {
    let sock = UdpSocket::bind("127.0.0.1:0").await.ok()?;
    sock.connect(addr).await.ok()?;
    sock.send(UDP_QUESTION.as_bytes()).await.ok()?;
    let mut buf = vec![0u8; 2048];
    let n = tokio::time::timeout(timeout, sock.recv(&mut buf)).await.ok()?.ok()?;
    let a: UdpAnswer = serde_json::from_slice(&buf[..n]).ok()?;
    (a.service == "wittymediaserver" && a.port >= 1).then_some((a.port, a.tls))
}

// ------------------------------------------------------------- the networks

/// One network to announce on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalNet {
    /// The card's name.
    pub name: String,
    /// Its private IPv4 networks.
    pub nets: Vec<Net>,
    /// Its private IPv4 addresses.
    pub addrs: Vec<Ipv4Addr>,
}

impl LocalNet {
    fn key(&self) -> String {
        format!("{} {:?};", self.name, self.addrs)
    }

    fn on_this_network(&self, ip: IpAddr) -> bool {
        self.nets.iter().any(|n| n.contains(ip))
    }
}

/// The networks to announce on: up, able to multicast, with a private address. Not this machine's
/// loopback, and not VPN tunnels, where nobody expects a server to announce itself.
pub fn local_nets(bind: Option<Ipv4Addr>) -> Vec<LocalNet> {
    let mut out: Vec<LocalNet> = Vec::new();
    for i in crate::ifaces::interfaces() {
        let IpAddr::V4(ip) = i.addr.addr() else { continue };
        if !i.multicast || i.point_to_point || !ip.is_private() || bind.is_some_and(|b| b != ip) {
            continue;
        }
        match out.iter_mut().find(|n| n.name == i.name) {
            Some(n) => {
                n.nets.push(i.addr.masked());
                n.addrs.push(ip);
            }
            None => out.push(LocalNet { name: i.name.clone(), nets: vec![i.addr.masked()], addrs: vec![ip] }),
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn nets_key(nets: &[LocalNet]) -> String {
    nets.iter().map(LocalNet::key).collect()
}

// ------------------------------------------------------------- one network's socket

/// Answers mDNS on one network.
#[derive(Debug)]
pub struct MdnsConn {
    net: LocalNet,
    sock: UdpSocket,
    /// Where multicast goes: the mDNS group, or a test's own socket.
    group: SocketAddr,
}

/// Why a socket stopped serving.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    /// It was told to stop.
    Stopped,
    /// It heard nothing at all in time (see [`DEAF_AFTER`]).
    Deaf,
    /// The socket failed.
    Failed,
}

/// How long a network's socket may hear nothing at all, not even its own announcement, before it's
/// opened again. Only on macOS, where a socket opened while the system asks whether the server may
/// use the local network stays blocked after Allow. Elsewhere a quiet network is just quiet: zero is off.
pub const DEAF_AFTER: Duration = if cfg!(target_os = "macos") { Duration::from_secs(5) } else { Duration::ZERO };

/// How long to wait before opening a deaf network's socket again: soon at first, for someone who
/// has just allowed access, then once a minute.
pub fn reopen_wait(tries: u32) -> Duration {
    if tries >= 4 { Duration::from_secs(60) } else { Duration::from_secs(5) * (1 << tries) }
}

impl MdnsConn {
    /// Opens the mDNS port on one network and joins the group there.
    pub fn open(net: &LocalNet) -> io::Result<MdnsConn> {
        let local = *net.addrs.first().ok_or_else(|| io::Error::other("no address"))?;
        let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        s.set_reuse_address(true)?;
        #[cfg(all(unix, not(target_os = "solaris"), not(target_os = "illumos")))]
        s.set_reuse_port(true)?;
        s.bind(&SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), MDNS_PORT).into())?;
        s.join_multicast_v4(&MDNS_GROUP, &local)?;
        // RFC 6762: multicast records go out with a hop limit of 255, to this network and no further.
        let _ = s.set_multicast_ttl_v4(255);
        let _ = s.set_multicast_if_v4(&local);
        // So this machine's own mDNS responder, and apps and simulators beside it, hear the server.
        // Our own packets come back too, but they are answers, and answer() ignores those.
        let _ = s.set_multicast_loop_v4(true);
        s.set_nonblocking(true)?;
        Ok(MdnsConn {
            net: net.clone(),
            sock: UdpSocket::from_std(s.into())?,
            group: SocketAddr::new(IpAddr::V4(MDNS_GROUP), MDNS_PORT),
        })
    }

    /// A socket on `sock` that sends to `group` instead of the real group. For tests.
    pub fn with_socket(net: LocalNet, sock: UdpSocket, group: SocketAddr) -> MdnsConn {
        MdnsConn { net, sock, group }
    }

    /// The address this socket is bound to.
    pub fn local_addr(&self) -> SocketAddr {
        self.sock.local_addr().unwrap_or_else(|_| SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0))
    }

    async fn send(&self, b: &[u8], to: Option<SocketAddr>) -> io::Result<()> {
        self.sock.send_to(b, to.unwrap_or(self.group)).await.map(|_| ())
    }

    /// Says goodbye: the same records with a lifetime of zero.
    pub async fn goodbye(&self, info: &Info) {
        let _ = self.send(&announcement(info, &self.net.addrs, true), None).await;
    }

    /// Answers on this socket until `stop` changes or the socket fails. Says it is here twice, a
    /// moment apart, as RFC 6762 asks. With `deaf` set, a socket that hears nothing in that time,
    /// not even its own announcement, gives up. `again` says it was opened again for that.
    pub async fn serve(&self, info: &Info, mut stop: watch::Receiver<bool>, deaf: Duration, again: bool) -> Ended {
        let mut next: Option<Instant> = Some(Instant::now());
        let mut sent = 0;
        let mut heard = deaf.is_zero();
        let deaf_at = Instant::now() + deaf;
        let mut buf = vec![0u8; 9000];
        loop {
            let tick = async {
                match next {
                    Some(t) => tokio::time::sleep_until(t).await,
                    None => std::future::pending().await,
                }
            };
            let deaf_wait =
                async { if heard { std::future::pending().await } else { tokio::time::sleep_until(deaf_at).await } };
            tokio::select! {
                _ = stop.changed() => return Ended::Stopped,
                () = tick => {
                    let _ = self.send(&announcement(info, &self.net.addrs, false), None).await;
                    sent += 1;
                    next = (sent < 2).then(|| Instant::now() + Duration::from_secs(1));
                }
                () = deaf_wait => return Ended::Deaf,
                r = self.sock.recv_from(&mut buf) => {
                    let (n, src) = match r {
                        Ok(x) => x,
                        Err(e) => {
                            // It can't be found on this network until the next look.
                            tracing::warn!(target: "remote", interface = %self.net.name, err = %e, "stopped answering discovery on a network");
                            return Ended::Failed;
                        }
                    };
                    if !heard {
                        heard = true;
                        if again {
                            tracing::info!(target: "remote", interface = %self.net.name, "hearing the local network again");
                        }
                    }
                    if !self.net.on_this_network(src.ip()) {
                        continue;
                    }
                    if let Some((resp, unicast)) = answer(&buf[..n], src.port(), info, &self.net.addrs) {
                        let _ = self.send(&resp, unicast.then_some(src)).await;
                    }
                }
            }
        }
    }
}

/// Opens a network's socket again.
pub type Open = Arc<dyn Fn(&LocalNet) -> io::Result<MdnsConn> + Send + Sync>;
type Wait = Arc<dyn Fn(Duration) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// Holds one network's socket, which [`keep`] may replace.
pub struct NetSlot {
    net: LocalNet,
    conn: Mutex<Arc<MdnsConn>>,
}

impl NetSlot {
    /// A slot holding `conn`.
    pub fn new(conn: MdnsConn) -> NetSlot {
        NetSlot { net: conn.net.clone(), conn: Mutex::new(Arc::new(conn)) }
    }

    /// The socket now in the slot.
    pub fn conn(&self) -> Arc<MdnsConn> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn set(&self, c: MdnsConn) {
        *self.conn.lock().unwrap_or_else(PoisonError::into_inner) = Arc::new(c);
    }
}

/// Answers on one network until `stop`, opening its socket again, less and less often, while it
/// hears nothing (see [`DEAF_AFTER`]).
pub async fn keep(slot: Arc<NetSlot>, info: Info, stop: watch::Receiver<bool>, deaf: Duration, open: Open, wait: Wait) {
    let mut tries = 0u32;
    loop {
        let again = tries > 0;
        let conn = slot.conn();
        if conn.serve(&info, stop.clone(), deaf, again).await != Ended::Deaf || *stop.borrow() {
            return;
        }
        if tries == 0 {
            tracing::warn!(target: "remote", interface = %slot.net.name, "can't hear the local network, so apps there can't find this server; if macOS asked, allow WittyMediaServer in System Settings, Privacy & Security, Local Network");
        }
        loop {
            let w = reopen_wait(tries);
            tries += 1;
            tracing::debug!(target: "remote", interface = %slot.net.name, ?w, "opening discovery on a network again");
            let mut s = stop.clone();
            tokio::select! {
                _ = s.changed() => return,
                () = wait(w) => {}
            }
            match open(&slot.net) {
                Ok(c) => {
                    slot.set(c);
                    break;
                }
                Err(e) => {
                    tracing::debug!(target: "remote", interface = %slot.net.name, err = %e, "could not listen for discovery on a network")
                }
            }
        }
    }
}

// ------------------------------------------------------------- the service

/// What the service reads each time it looks.
pub struct Config {
    /// What to announce.
    pub info: Arc<dyn Fn() -> Info + Send + Sync>,
    /// Whether announcing is on (the `lanDiscovery` setting).
    pub enabled: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Limits it to one address, when the server listens on only that.
    pub bind: Option<Ipv4Addr>,
    /// The UDP question's port ([`UDP_PORT`]; 0 picks any, tests only).
    pub udp_port: u16,
    /// Whether to use mDNS at all (tests turn it off).
    pub mdns: bool,
    /// Networks and sockets of a test's own, in place of the computer's. `None` outside tests.
    pub network: Option<Network>,
}

/// Where a test says the networks are, and how their sockets are opened, so that it never touches a real one.
#[derive(Clone)]
pub struct Network {
    /// The networks to announce on.
    pub nets: Arc<dyn Fn() -> Vec<LocalNet> + Send + Sync>,
    /// Opens one of them.
    pub open: Open,
}

struct Round {
    info: Info,
    key: String,
    stop: watch::Sender<bool>,
    tasks: Vec<JoinHandle<()>>,
    conns: Vec<Arc<NetSlot>>,
}

/// Announces the server while it is enabled.
pub struct Service {
    cfg: Config,
    refresh: Notify,
    udp_addr: Mutex<Option<SocketAddr>>,
}

/// A running service.
pub struct Running {
    service: Arc<Service>,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl Running {
    /// Looks at the settings again: after the owner turned it off or on, or renamed the server.
    pub fn refresh(&self) {
        self.service.refresh.notify_one();
    }

    /// A handle that does what [`Running::refresh`] does, for a task that lives on its own.
    pub fn refresher(&self) -> impl Fn() + Send + Sync + 'static {
        let service = self.service.clone();
        move || service.refresh.notify_one()
    }

    /// Where the UDP question is answered, when it is.
    pub fn udp_addr(&self) -> Option<SocketAddr> {
        *self.service.udp_addr.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Says goodbye and stops.
    pub async fn stop(self) {
        let _ = self.stop.send(true);
        let _ = self.task.await;
    }
}

impl Service {
    /// Starts the service. It sleeps until a packet arrives, a setting changes, or the next look at the networks.
    pub fn spawn(cfg: Config) -> Running {
        let service = Arc::new(Service { cfg, refresh: Notify::new(), udp_addr: Mutex::new(None) });
        let (stop, rx) = watch::channel(false);
        let task = tokio::spawn(service.clone().run(rx));
        Running { service, stop, task }
    }

    fn udp_bind(&self) -> SocketAddr {
        SocketAddr::new(
            IpAddr::V4(self.cfg.bind.unwrap_or(if self.cfg.udp_port == 0 {
                Ipv4Addr::LOCALHOST
            } else {
                Ipv4Addr::UNSPECIFIED
            })),
            self.cfg.udp_port,
        )
    }

    async fn run(self: Arc<Self>, mut stop: watch::Receiver<bool>) {
        let mut cur: Option<Round> = None;
        loop {
            let on = (self.cfg.enabled)();
            let info = (self.cfg.info)();
            let nets = match &self.cfg.network {
                Some(n) => (n.nets)(),
                None if self.cfg.mdns => local_nets(self.cfg.bind),
                None => Vec::new(),
            };
            let key = nets_key(&nets);
            if !on {
                if let Some(r) = cur.take() {
                    self.end(r, true).await;
                }
            } else if cur.as_ref().is_none_or(|c| c.info != info || c.key != key) {
                if let Some(r) = cur.take() {
                    self.end(r, true).await;
                }
                cur = Some(self.start(info, nets, key).await);
            }
            tokio::select! {
                _ = stop.changed() => break,
                () = self.refresh.notified() => {}
                () = tokio::time::sleep(LOOK_EVERY) => {}
            }
        }
        if let Some(r) = cur.take() {
            self.end(r, true).await;
        }
    }

    async fn start(&self, info: Info, nets: Vec<LocalNet>, key: String) -> Round {
        let (stop, rx) = watch::channel(false);
        let mut tasks = Vec::new();
        let mut conns = Vec::new();
        let open: Open = match &self.cfg.network {
            Some(n) => n.open.clone(),
            None => Arc::new(MdnsConn::open),
        };
        for n in &nets {
            match open(n) {
                Ok(c) => {
                    let slot = Arc::new(NetSlot::new(c));
                    conns.push(slot.clone());
                    let open = open.clone();
                    let wait: Wait = Arc::new(|d| Box::pin(tokio::time::sleep(d)));
                    tasks.push(tokio::spawn(keep(slot, info.clone(), rx.clone(), DEAF_AFTER, open, wait)));
                }
                Err(e) => {
                    tracing::debug!(target: "remote", interface = %n.name, err = %e, "could not listen for discovery on a network")
                }
            }
        }
        match UdpSocket::bind(self.udp_bind()).await {
            Ok(sock) => {
                *self.udp_addr.lock().unwrap_or_else(PoisonError::into_inner) = sock.local_addr().ok();
                tasks.push(tokio::spawn(serve_udp(sock, info.clone())));
            }
            // Something else has the port.
            Err(e) => tracing::debug!(target: "remote", err = %e, "discovery by UDP is off"),
        }
        if !conns.is_empty() {
            tracing::info!(target: "remote", service = SERVICE_TYPE, interfaces = conns.len(), "announcing on the local network");
        } else if !nets.is_empty() {
            tracing::warn!(target: "remote", "could not announce on the local network; apps can still connect by address");
        }
        Round { info, key, stop, tasks, conns }
    }

    async fn end(&self, r: Round, goodbye: bool) {
        if goodbye {
            for c in &r.conns {
                c.conn().goodbye(&r.info).await;
            }
        }
        let _ = r.stop.send(true);
        for t in r.tasks {
            t.abort();
            let _ = t.await;
        }
        *self.udp_addr.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

#[allow(dead_code)]
fn _private(a: IpAddr) -> bool {
    is_private(a)
}
