// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who a request comes from: home, a VPN, the internet or this computer, and whether the
//! headers a proxy added can be believed.

use std::{
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    str::FromStr,
    sync::Arc,
};

use http::HeaderMap;

use crate::{ifaces, p2p::P2pConn};

/// Where a client is, from least to most trusted. The first one is the safe default, so
/// anything unknown fails closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Where {
    /// Anywhere else.
    #[default]
    Internet,
    /// A private overlay network (Tailscale, NetBird, or a network the owner named).
    Vpn,
    /// The home network.
    Home,
    /// This computer.
    Machine,
}

impl Where {
    /// The word for it: `machine`, `home`, `vpn` or `internet`.
    pub fn as_str(self) -> &'static str {
        match self {
            Where::Machine => "machine",
            Where::Home => "home",
            Where::Vpn => "vpn",
            Where::Internet => "internet",
        }
    }

    /// The client is on this computer or the home network.
    pub fn at_home(self) -> bool {
        self >= Where::Home
    }
}

impl fmt::Display for Where {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An address and how many of its leading bits count: a network, or one address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Net {
    addr: IpAddr,
    bits: u8,
}

impl Net {
    /// A network of `bits` leading bits, or `None` when that is more than the address has.
    pub fn new(addr: IpAddr, bits: u8) -> Option<Net> {
        let max = if addr.is_ipv4() { 32 } else { 128 };
        (bits <= max).then_some(Net { addr, bits })
    }

    /// Exactly one address.
    pub fn single(addr: IpAddr) -> Net {
        let bits = if addr.is_ipv4() { 32 } else { 128 };
        Net { addr, bits }
    }

    /// The first address written down.
    pub fn addr(&self) -> IpAddr {
        self.addr
    }

    /// How many leading bits count.
    pub fn bits(&self) -> u8 {
        self.bits
    }

    /// The same network with the host part cleared.
    pub fn masked(&self) -> Net {
        let addr = match self.addr {
            IpAddr::V4(a) => IpAddr::V4(Ipv4Addr::from(u32::from(a) & mask32(self.bits))),
            IpAddr::V6(a) => IpAddr::V6(Ipv6Addr::from(u128::from(a) & mask128(self.bits))),
        };
        Net { addr, bits: self.bits }
    }

    /// Whether `a` is inside this network. An address of the other family is never inside.
    pub fn contains(&self, a: IpAddr) -> bool {
        match (self.addr, a) {
            (IpAddr::V4(n), IpAddr::V4(a)) => u32::from(n) & mask32(self.bits) == u32::from(a) & mask32(self.bits),
            (IpAddr::V6(n), IpAddr::V6(a)) => u128::from(n) & mask128(self.bits) == u128::from(a) & mask128(self.bits),
            _ => false,
        }
    }
}

fn mask32(bits: u8) -> u32 {
    u32::MAX.checked_shl(32 - u32::from(bits)).unwrap_or(0)
}

fn mask128(bits: u8) -> u128 {
    u128::MAX.checked_shl(128 - u32::from(bits)).unwrap_or(0)
}

impl fmt::Display for Net {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.addr, self.bits)
    }
}

/// An address or network could not be read.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("\"{0}\" is not an address or network")]
pub struct NotANet(pub String);

impl FromStr for Net {
    type Err = NotANet;

    fn from_str(s: &str) -> Result<Net, NotANet> {
        let bad = || NotANet(s.to_string());
        match s.split_once('/') {
            Some((a, b)) => {
                let addr: IpAddr = strip_zone(a).parse().map_err(|_| bad())?;
                let bits: u8 = b.parse().map_err(|_| bad())?;
                Net::new(addr, bits).ok_or_else(bad)
            }
            None => strip_zone(s).parse().map(|a| Net::single(clean(a))).map_err(|_| bad()),
        }
    }
}

fn strip_zone(s: &str) -> &str {
    s.split_once('%').map_or(s, |(a, _)| a)
}

/// An address with IPv4-in-IPv6 written as plain IPv4.
pub fn clean(a: IpAddr) -> IpAddr {
    a.to_canonical()
}

fn within(list: &[Net], a: IpAddr) -> bool {
    list.iter().any(|n| n.contains(a))
}

const CGNAT: Net = Net { addr: IpAddr::V4(Ipv4Addr::new(100, 64, 0, 0)), bits: 10 };
// Tailscale's IPv6 range, fd7a:115c:a1e0::/48.
const TAILSCALE: Net = Net { addr: IpAddr::V6(Ipv6Addr::new(0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 0)), bits: 48 };

/// A private address: 10/8, 172.16/12, 192.168/16 and fc00::/7.
pub fn is_private(a: IpAddr) -> bool {
    match clean(a) {
        IpAddr::V4(a) => a.is_private(),
        IpAddr::V6(a) => a.segments()[0] & 0xfe00 == 0xfc00,
    }
}

/// A link-local address: 169.254/16 and fe80::/10.
pub fn is_link_local(a: IpAddr) -> bool {
    match clean(a) {
        IpAddr::V4(a) => a.is_link_local(),
        IpAddr::V6(a) => a.segments()[0] & 0xffc0 == 0xfe80,
    }
}

/// An address the internet can route to: not loopback, unspecified, multicast or link-local.
pub fn is_global_unicast(a: IpAddr) -> bool {
    let a = clean(a);
    match a {
        IpAddr::V4(v) => {
            !(v.is_unspecified() || v.is_loopback() || v.is_multicast() || v.is_link_local() || v.is_broadcast())
        }
        IpAddr::V6(v) => !(v.is_unspecified() || v.is_loopback() || v.is_multicast() || is_link_local(a)),
    }
}

/// The owner's choices about networks. The default trusts no proxy and knows only the
/// built-in ranges.
#[derive(Clone, Default)]
pub struct Policy {
    /// Reverse proxies whose forwarded headers are believed.
    pub trusted: Vec<Net>,
    /// Extra networks that count as the home network.
    pub home: Vec<Net>,
    /// Networks that count as away, even if private (a VPN of your own).
    pub away: Vec<Net>,
    /// This machine's own IPv6 home subnets. `None` looks at the network cards.
    pub local_v6: Option<Arc<dyn Fn() -> Vec<Net> + Send + Sync>>,
}

impl fmt::Debug for Policy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Policy")
            .field("trusted", &self.trusted)
            .field("home", &self.home)
            .field("away", &self.away)
            .finish_non_exhaustive()
    }
}

/// Who sent a request, after deciding how much of what it says can be believed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Client {
    /// The client's address as far as it can be known.
    pub ip: Option<IpAddr>,
    /// Who opened the connection to this server.
    pub peer: Option<IpAddr>,
    /// Where that is.
    pub place: Where,
    /// A trusted proxy passed this request on and named the client.
    pub proxied: bool,
    /// The request carries forwarded headers but did not come from a trusted proxy. They are
    /// ignored and it counts as the internet, which is the safe direction for everything that
    /// uses this.
    pub unverified: bool,
    /// The connection from the browser is encrypted: direct TLS, or a trusted proxy says so.
    pub secure: bool,
    /// The address the browser used, from a trusted proxy only.
    pub forwarded_host: String,
    /// The request came over a peer-to-peer connection; then `place` is always the internet.
    pub p2p: bool,
    /// The other end's key, as its ID, for a peer-to-peer request.
    pub p2p_device: String,
    /// The peer-to-peer connection goes through a relay.
    pub p2p_relayed: bool,
    /// The relay's ID on a relayed connection, when it is known.
    pub p2p_relay: String,
    /// The connection underneath is direct across a private network. Only a hint for how much
    /// the link carries; `place` stays the internet.
    pub p2p_local: bool,
}

impl Client {
    /// Nothing stands between this server and the client.
    pub fn direct(&self) -> bool {
        !self.proxied && !self.unverified
    }
}

/// What the connection layer knows about one request.
#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    /// The address that opened the connection, if known.
    pub peer: Option<SocketAddr>,
    /// The request's headers.
    pub headers: &'a HeaderMap,
    /// The connection from the peer is encrypted (TLS ended in this server).
    pub tls: bool,
    /// Set when the request arrived by peer-to-peer.
    pub p2p: Option<&'a P2pConn>,
}

/// The connection layer puts this in each request's extensions.
#[derive(Debug, Clone, Copy)]
pub struct ConnMeta {
    /// The address that opened the connection.
    pub peer: SocketAddr,
    /// TLS ended in this server.
    pub tls: bool,
}

impl<'a> Input<'a> {
    /// Reads the connection's marks from a request's parts.
    pub fn from_parts(parts: &'a http::request::Parts) -> Input<'a> {
        let meta = parts.extensions.get::<ConnMeta>();
        Input {
            peer: meta.map(|m| m.peer),
            headers: &parts.headers,
            tls: meta.is_some_and(|m| m.tls),
            p2p: parts.extensions.get::<P2pConn>(),
        }
    }
}

// Headers a browser never sends itself: something standing between a visitor and this server put
// them there. Some say who the visitor is (X-Real-IP alone is a common recipe), the others only
// how the proxy was reached. A proxy set up to send any of them and no X-Forwarded-For passed
// every visitor on as a request from its own address: this machine, or one at home. So with one
// present and no X-Forwarded-For the visitor can't be told and isn't trusted, from a proxy the
// owner named too. The way back in is the one Settings gives for any proxy: name it under trusted
// proxies, and have it send X-Forwarded-For.
const PROXY_SIGNS: &[&str] = &[
    "x-real-ip",
    "x-original-forwarded-for",
    "x-client-ip",
    "cf-connecting-ip",
    "true-client-ip",
    "fly-client-ip",
    "x-forwarded-proto",
    "x-forwarded-host",
    "x-forwarded-port",
    "x-forwarded-server",
    "x-forwarded-ssl",
    "x-forwarded-scheme",
    "x-forwarded-prefix",
    "front-end-https",
    "via",
];

fn proxy_sign(h: &HeaderMap) -> bool {
    PROXY_SIGNS.iter().any(|n| h.contains_key(*n))
}

/// A header's values joined by commas, as a proxy chain would have written them.
fn joined(h: &HeaderMap, name: &str) -> Option<String> {
    let mut all = h.get_all(name).iter().peekable();
    all.peek()?;
    Some(all.map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned()).collect::<Vec<_>>().join(","))
}

/// The last comma-separated entry of a header, lower case: what the proxy nearest to us wrote.
fn last_value(s: &str) -> String {
    s.rsplit(',').next().unwrap_or("").trim().to_ascii_lowercase()
}

/// One entry of X-Forwarded-For. Some proxies add a port or brackets.
fn forwarded_addr(s: &str) -> Option<IpAddr> {
    let s = s.trim();
    let bare = s.trim_matches(|c| c == '[' || c == ']');
    if let Ok(a) = strip_zone(bare).parse::<IpAddr>() {
        return Some(a);
    }
    s.parse::<SocketAddr>().ok().map(|a| a.ip())
}

/// The connection is encrypted, or a header claims a proxy in front of this server encrypts it.
/// The header is only good enough for choices that can harm nobody but whoever forged it, such as
/// marking a cookie Secure.
pub fn secure_hint(headers: &HeaderMap, tls: bool) -> bool {
    tls || headers
        .get("x-forwarded-proto")
        .is_some_and(|v| last_value(&String::from_utf8_lossy(v.as_bytes())) == "https")
}

impl Policy {
    fn trusts(&self, a: Option<IpAddr>) -> bool {
        a.is_some_and(|a| within(&self.trusted, clean(a)))
    }

    /// Says where an address is. The owner's lists win over the built-in ranges, and "away" wins
    /// over everything: a private VPN address must not count as the home network if the owner
    /// says it doesn't.
    pub fn classify(&self, a: Option<IpAddr>) -> Where {
        let Some(a) = a else { return Where::Internet };
        let a = clean(a);
        if within(&self.away, a) {
            return Where::Vpn;
        }
        if within(&self.home, a) {
            return Where::Home;
        }
        if a.is_loopback() {
            return Where::Machine;
        }
        if CGNAT.contains(a) || TAILSCALE.contains(a) {
            return Where::Vpn;
        }
        if is_private(a) || is_link_local(a) {
            return Where::Home;
        }
        if a.is_ipv6() {
            let local = match &self.local_v6 {
                Some(f) => f(),
                None => ifaces::home_subnets(),
            };
            if within(&local, a) {
                return Where::Home;
            }
        }
        Where::Internet
    }

    /// Works out who sent a request. Forwarded headers are read only when the connection itself
    /// comes from a trusted proxy, and then from the right (the entry that proxy added) until the
    /// first address that is not a trusted proxy: everything further left was written by the
    /// client and may be made up.
    ///
    /// RFC 7239's `Forwarded` header is never read: proxies that only maintain `X-Forwarded-For`
    /// pass a client's made-up `Forwarded` through untouched.
    pub fn resolve(&self, input: &Input<'_>) -> Client {
        // First, and before any address is looked at: a peer-to-peer connection is away from home
        // whatever its addresses or headers say, and whatever the owner's lists of home networks hold.
        if let Some(p) = input.p2p {
            return p.client_for(self);
        }
        let peer = input.peer.map(|p| clean(p.ip()));
        let mut c = Client { ip: peer, peer, secure: input.tls, ..Client::default() };
        let h = input.headers;
        let xff = joined(h, "x-forwarded-for");
        let forwarded = xff.is_some() || h.contains_key("forwarded") || proxy_sign(h);
        let unverified = |mut c: Client| {
            c.unverified = true;
            c.place = Where::Internet;
            c
        };
        if !self.trusts(peer) {
            if forwarded {
                return unverified(c);
            }
            c.place = self.classify(peer);
            return c;
        }
        let Some(xff) = xff else {
            if forwarded {
                // A trusted proxy that only speaks Forwarded: which client it means can't be told, so
                // it must not look like the proxy itself (which may well be this machine).
                return unverified(c);
            }
            c.place = self.classify(peer);
            return c;
        };
        c.proxied = true;
        let mut client = peer;
        let list: Vec<&str> = xff.split(',').collect();
        for entry in list.iter().rev() {
            let Some(a) = forwarded_addr(entry) else {
                // Nothing left of a broken entry can be believed, including that this request is the
                // proxy's own, which may well be this machine.
                c.ip = client;
                return unverified(c);
            };
            let a = clean(a);
            client = Some(a);
            if !self.trusts(client) {
                break;
            }
        }
        c.ip = client;
        c.place = self.classify(client);
        c.secure = c.secure
            || h.get("x-forwarded-proto")
                .is_some_and(|v| last_value(&String::from_utf8_lossy(v.as_bytes())) == "https");
        c.forwarded_host =
            h.get("x-forwarded-host").map(|v| last_value(&String::from_utf8_lossy(v.as_bytes()))).unwrap_or_default();
        c
    }
}

/// A list of networks could not be used.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum NetsError {
    /// More than 64 entries.
    #[error("too many networks: at most 64")]
    TooMany,
    /// An entry is not an address or network.
    #[error("\"{0}\" is not an address or network")]
    Bad(String),
    /// An entry trusts too much of the internet.
    #[error("\"{0}\" covers too much of the internet")]
    TooWide(String),
}

/// Reads a list of addresses and networks (separated by commas, spaces, semicolons or new
/// lines). A network wider than /8 (IPv4) or /32 (IPv6) is refused: trusting that much of the
/// internet is never what anyone means.
pub fn parse_nets(text: &str) -> Result<Vec<Net>, NetsError> {
    let fields: Vec<&str> = text.split([',', ' ', '\n', '\r', '\t', ';']).filter(|f| !f.is_empty()).collect();
    if fields.len() > 64 {
        return Err(NetsError::TooMany);
    }
    let mut out = Vec::new();
    for f in fields {
        let mut net: Net = f.parse().map_err(|_| NetsError::Bad(f.to_string()))?;
        // ::ffff:a.b.c.d/N is the IPv4 network a.b.c.d/(N-96).
        if let IpAddr::V6(v6) = net.addr
            && let Some(v4) = v6.to_ipv4_mapped()
        {
            net = Net { addr: IpAddr::V4(v4), bits: net.bits.saturating_sub(96) };
        }
        let too_wide = match net.addr {
            IpAddr::V4(_) => net.bits < 8,
            IpAddr::V6(_) => net.bits < 32,
        };
        if too_wide {
            return Err(NetsError::TooWide(f.to_string()));
        }
        out.push(net.masked());
    }
    Ok(out)
}

/// The unit a limit applies to: one IPv4 address, or one IPv6 /64 (a single home or server is
/// usually given a whole /64, so counting single IPv6 addresses would limit nobody).
pub fn limit_key(a: Option<IpAddr>) -> String {
    match a.map(clean) {
        None => "?".to_string(),
        Some(a @ IpAddr::V6(_)) => Net::new(a, 64).map_or_else(|| a.to_string(), |n| n.masked().to_string()),
        Some(a) => a.to_string(),
    }
}

/// A host name only a local network can resolve: a computer's own name, or one under a suffix
/// nobody can register. A name anyone can register can point anywhere.
pub fn local_name(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    if !host.contains('.') {
        return true; // "localhost" or a computer's own name
    }
    [".localhost", ".local", ".localdomain", ".lan", ".home", ".home.arpa", ".fritz.box", ".internal", ".intranet"]
        .iter()
        .any(|s| host.ends_with(s))
}
