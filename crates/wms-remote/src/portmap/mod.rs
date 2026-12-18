// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Asks the home router to forward a port to this machine, with PCP (RFC 6887), NAT-PMP
//! (RFC 6886) or UPnP IGD, and to open its IPv6 firewall. It is off until the owner turns it on,
//! talks only to the router on the local network, and removes what it set up when it is turned off
//! or the server stops.
//!
//! The protocols are our own small code over UDP and plain HTTP: no library, nothing but the
//! router is ever contacted, and everything is a single question and answer that can be tested
//! against a fake router on 127.0.0.1.

mod holder;
mod natpmp;
mod pcp;
mod upnp;

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::Duration,
};

use serde::Serialize;
use tokio::net::UdpSocket;

pub use holder::{Core, Holder, HolderStatus, MappingStatus, Options, PinholeStatus, Want, parse_route6, retry_after};
pub use natpmp::NatPmp;
pub use pcp::Pcp;
pub use upnp::{Upnp, ssdp_location};

/// How long a mapping is asked for: the router forgets it after this unless it is renewed.
pub const LEASE_SECONDS: u32 = 3600;

/// What the router sees the mapping as.
pub const DESCRIPTION: &str = "WittyMediaServer";

/// What a mapping carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Proto {
    /// TCP.
    Tcp,
    /// UDP.
    Udp,
}

impl Proto {
    /// The protocol number IP uses.
    pub fn number(self) -> u8 {
        match self {
            Proto::Tcp => 6,
            Proto::Udp => 17,
        }
    }

    /// `TCP` or `UDP`.
    pub fn upper(self) -> &'static str {
        match self {
            Proto::Tcp => "TCP",
            Proto::Udp => "UDP",
        }
    }
}

/// The router said no, or could not be reached. The message says what to do.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
#[error("{msg}")]
pub struct PortmapError {
    msg: String,
    /// UPnP's own error number, when the router sent one.
    pub upnp_code: Option<u32>,
    /// The router speaks NAT-PMP, not PCP, so ask again in NAT-PMP.
    pub not_pcp: bool,
}

impl PortmapError {
    pub(crate) fn new(msg: impl Into<String>) -> PortmapError {
        PortmapError { msg: msg.into(), upnp_code: None, not_pcp: false }
    }

    /// The words for "nothing answered".
    pub fn default_no_router() -> PortmapError {
        PortmapError::no_router()
    }

    pub(crate) fn no_router() -> PortmapError {
        PortmapError::new(
            "no router answered. It may not offer automatic port forwarding, or has it turned off; you can set up the forward by hand",
        )
    }
}

impl From<std::io::Error> for PortmapError {
    fn from(e: std::io::Error) -> Self {
        PortmapError::new(e.to_string())
    }
}

/// One router, spoken to in one of the three ways.
#[derive(Debug)]
pub enum Router {
    /// PCP.
    Pcp(Pcp),
    /// NAT-PMP.
    NatPmp(NatPmp),
    /// UPnP IGD.
    Upnp(Upnp),
}

impl Router {
    /// `PCP`, `NAT-PMP` or `UPnP`.
    pub fn protocol(&self) -> &'static str {
        match self {
            Router::Pcp(_) => "PCP",
            Router::NatPmp(_) => "NAT-PMP",
            Router::Upnp(_) => "UPnP",
        }
    }

    /// The router's own outside address.
    pub async fn external_ip(&self) -> Result<IpAddr, PortmapError> {
        match self {
            Router::Pcp(p) => p.external_ip().await,
            Router::NatPmp(p) => p.external_ip().await,
            Router::Upnp(p) => p.external_ip().await,
        }
    }

    /// Forwards `external` to `internal` for a while. Returns the outside port the router really
    /// gave and how long it lasts (zero: until removed).
    pub async fn map(&self, proto: Proto, external: u16, internal: u16) -> Result<(u16, Duration), PortmapError> {
        match self {
            Router::Pcp(p) => p.map(proto, external, internal).await,
            Router::NatPmp(p) => p.map(proto, external, internal).await,
            Router::Upnp(p) => p.map(proto, external, internal).await,
        }
    }

    /// Removes a mapping.
    pub async fn unmap(&self, proto: Proto, external: u16, internal: u16) -> Result<(), PortmapError> {
        match self {
            Router::Pcp(p) => p.unmap(proto, internal).await,
            Router::NatPmp(p) => p.unmap(proto, internal).await,
            Router::Upnp(p) => p.unmap(proto, external).await,
        }
    }

    /// The router can open its IPv6 firewall.
    pub fn can_pinhole(&self) -> bool {
        match self {
            Router::Pcp(_) => true,
            Router::NatPmp(_) => false,
            Router::Upnp(u) => u.has_firewall(),
        }
    }

    /// Opens the router's IPv6 firewall for `addr:port` from anywhere. Returns the opening's id.
    pub async fn open(
        &self,
        proto: Proto,
        addr: std::net::Ipv6Addr,
        port: u16,
    ) -> Result<(String, Duration), PortmapError> {
        match self {
            Router::Pcp(p) => p.open(proto, addr, port).await,
            Router::Upnp(u) => u.open(proto, addr, port).await,
            Router::NatPmp(_) => Err(PortmapError::new("the router has no IPv6 firewall control")),
        }
    }

    /// Closes an opening made by [`Router::open`].
    pub async fn shut(&self, proto: Proto, addr: std::net::Ipv6Addr, port: u16, id: &str) -> Result<(), PortmapError> {
        match self {
            Router::Pcp(p) => p.shut(proto, addr, port).await,
            Router::Upnp(u) => u.shut(id).await,
            Router::NatPmp(_) => Ok(()),
        }
    }
}

/// What a look at the router found. It changes nothing on the router.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Probe {
    /// A router answered.
    pub found: bool,
    /// How it was spoken to.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub protocol: String,
    /// Its outside address.
    #[serde(rename = "externalIp", skip_serializing_if = "String::is_empty")]
    pub external_ip: String,
    /// The router's own outside address is not on the public internet, because the internet
    /// provider shares addresses between customers or there is a second router in front. Port
    /// forwarding then can't work.
    pub shared: bool,
    /// What went wrong.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// When, in seconds since 1970.
    pub at: i64,
}

/// An address that can't be reached from the internet.
pub fn shared_addr(a: IpAddr) -> bool {
    let a = crate::net::clean(a);
    a.is_unspecified()
        || a.is_loopback()
        || crate::net::is_private(a)
        || crate::net::is_link_local(a)
        || crate::net::Net::new(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 0)), 10).is_some_and(|n| n.contains(a))
}

/// Finds out what the router supports, for the "check my router" button. Nothing on the router changes.
pub async fn look() -> Probe {
    look_with(|| Box::pin(discover_any())).await
}

/// Looks at a router already found, as [`look`] does. For tests.
pub async fn look_for_test(r: Router) -> Probe {
    look_with(move || Box::pin(async move { Ok(r) })).await
}

pub(crate) async fn look_with<F>(find: F) -> Probe
where
    F: FnOnce() -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Router, PortmapError>> + Send>>,
{
    let mut p = Probe { at: crate::certs::now_unix(), ..Probe::default() };
    let r = match find().await {
        Ok(r) => r,
        Err(e) => {
            p.error = e.to_string();
            return p;
        }
    };
    p.found = true;
    p.protocol = r.protocol().to_string();
    match r.external_ip().await {
        Ok(ip) => {
            p.external_ip = ip.to_string();
            p.shared = shared_addr(ip);
        }
        Err(e) => p.error = e.to_string(),
    }
    p
}

/// Finds the router: PCP first, NAT-PMP where the router says it only knows that, then UPnP.
pub async fn discover_any() -> Result<Router, PortmapError> {
    for gw in gateway_guesses() {
        let addr = SocketAddr::new(IpAddr::V4(gw), 5351);
        let p = Pcp::new(addr, Duration::from_millis(300));
        if p.external_ip().await.is_ok() {
            return Ok(Router::Pcp(p));
        }
        let n = NatPmp::new(addr, Duration::from_millis(300));
        if n.external_ip().await.is_ok() {
            return Ok(Router::NatPmp(n));
        }
    }
    upnp::discover().await.map(Router::Upnp)
}

/// Where the router probably is: the address the system says on Linux, and the first and last
/// address of each private network this machine is on. Guessing wrong only means one unanswered
/// question.
pub fn gateway_guesses() -> Vec<Ipv4Addr> {
    let mut out: Vec<Ipv4Addr> = Vec::new();
    let mut add = |a: Ipv4Addr| {
        if !out.contains(&a) {
            out.push(a);
        }
    };
    #[cfg(target_os = "linux")]
    if let Ok(t) = std::fs::read_to_string("/proc/net/route") {
        parse_route_table(&t).into_iter().for_each(&mut add);
    }
    for ip in crate::ifaces::private_ipv4s() {
        let b = ip.octets();
        add(Ipv4Addr::new(b[0], b[1], b[2], 1));
        add(Ipv4Addr::new(b[0], b[1], b[2], 254));
    }
    out
}

/// Reads the default routes of Linux's `/proc/net/route`, whose addresses are hex in little-endian order.
pub fn parse_route_table(text: &str) -> Vec<Ipv4Addr> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 3 || f[1] != "00000000" || f[2].len() != 8 {
                return None;
            }
            let v = u32::from_str_radix(f[2], 16).ok()?;
            let a = Ipv4Addr::from(v.swap_bytes());
            a.is_private().then_some(a)
        })
        .collect()
}

/// One question to a router over UDP, asked up to twice with a longer wait the second time. The
/// socket is connected, so only the router's address can answer. `accept` picks out the answer to
/// this question from whatever arrives.
pub(crate) async fn ask_udp<T>(
    from: Option<IpAddr>,
    to: SocketAddr,
    request: &[u8],
    timeout: Duration,
    mut accept: impl FnMut(&[u8]) -> Option<Result<T, PortmapError>>,
) -> Result<(T, IpAddr), PortmapError> {
    let bind = match (from, to) {
        (Some(ip), _) => SocketAddr::new(ip, 0),
        (None, SocketAddr::V4(_)) => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
        (None, SocketAddr::V6(_)) => SocketAddr::new(IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED), 0),
    };
    let sock = UdpSocket::bind(bind).await?;
    sock.connect(to).await?;
    let local = sock.local_addr()?.ip();
    let mut buf = vec![0u8; 1100];
    for attempt in 0..2u32 {
        sock.send(request).await?;
        let deadline = tokio::time::Instant::now() + (timeout * (1 << attempt));
        loop {
            match tokio::time::timeout_at(deadline, sock.recv(&mut buf)).await {
                Err(_) => break, // no answer in time: ask again
                Ok(Err(_)) => break,
                Ok(Ok(n)) => {
                    if let Some(r) = accept(&buf[..n]) {
                        return r.map(|v| (v, local));
                    }
                }
            }
        }
    }
    Err(PortmapError::new("no answer"))
}
