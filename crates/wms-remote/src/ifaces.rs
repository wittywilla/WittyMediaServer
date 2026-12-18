// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! This machine's own networks: which cards have which addresses, which of them are VPNs, and
//! which IPv6 subnets are really the home network.

use std::{
    net::IpAddr,
    sync::Mutex,
    time::{Duration, Instant},
};

use serde::Serialize;

use crate::net::{self, Net};

/// One address of one of this machine's network cards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Iface {
    /// The card's name.
    pub name: String,
    /// The address, with its network's size.
    pub addr: Net,
    /// The card is up and can send multicast.
    pub multicast: bool,
    /// The card is a point-to-point link, such as a tunnel.
    pub point_to_point: bool,
}

impl Iface {
    /// A plain card with `name` and `addr` (for tests and guesses).
    pub fn new(name: &str, addr: &str) -> Option<Iface> {
        Some(Iface { name: name.to_string(), addr: addr.parse().ok()?, multicast: true, point_to_point: false })
    }
}

/// Lists the addresses of the network cards that are up, apart from the loopback card.
pub fn interfaces() -> Vec<Iface> {
    let Ok(list) = if_addrs::get_if_addrs() else { return Vec::new() };
    list.into_iter()
        .filter(|i| !i.is_loopback() && i.is_oper_up())
        .filter_map(|i| {
            let (ip, bits) = match &i.addr {
                if_addrs::IfAddr::V4(a) => (IpAddr::V4(a.ip), a.prefixlen),
                if_addrs::IfAddr::V6(a) => (IpAddr::V6(a.ip), a.prefixlen),
            };
            let ip = net::clean(ip);
            let bits = if ip.is_ipv4() { bits.min(32) } else { bits };
            Some(Iface { addr: Net::new(ip, bits)?, point_to_point: i.is_p2p(), multicast: true, name: i.name })
        })
        .collect()
}

/// An address of this machine on a private overlay network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VpnAddr {
    /// Tailscale, NetBird or VPN.
    pub kind: String,
    /// The address.
    pub ip: String,
}

fn overlay(a: IpAddr) -> bool {
    net::Net::new(IpAddr::from([100, 64, 0, 0]), 10).is_some_and(|n| n.contains(a))
        || "fd7a:115c:a1e0::/48".parse::<Net>().is_ok_and(|n| n.contains(a))
}

/// Finds overlay networks from what the network cards look like. No program is run and nothing
/// is sent. An address in 100.64.0.0/10 on a card with no telling name could also be a modem
/// handing out a carrier's address, so only cards recognised by name count.
pub fn find_vpns(list: &[Iface]) -> Vec<VpnAddr> {
    let mut out = Vec::new();
    for i in list {
        let a = i.addr.addr();
        let name = i.name.to_ascii_lowercase();
        let kind = if name.contains("tailscale") {
            "Tailscale"
        } else if name.contains("netbird") || (name.starts_with("wt") && name.len() <= 4) {
            "NetBird"
        } else if name.starts_with("utun") && overlay(a) {
            "VPN" // on macOS every overlay is called utunN
        } else {
            continue;
        };
        if !(overlay(a) || net::is_private(a)) || !a.is_ipv4() {
            continue;
        }
        out.push(VpnAddr { kind: kind.to_string(), ip: a.to_string() });
    }
    out
}

/// Finds the IPv6 networks that are really the home network: a /64 on a card that also has a
/// private IPv4 address. Devices at home with global IPv6 addresses then still count as at home,
/// while a rented server (public IPv4, possibly sharing its /64 with strangers) is left out.
pub fn home_subnets_of(list: &[Iface]) -> Vec<Net> {
    let private: Vec<&str> = list
        .iter()
        .filter(|i| i.addr.addr().is_ipv4() && net::is_private(i.addr.addr()))
        .map(|i| i.name.as_str())
        .collect();
    list.iter()
        .filter(|i| {
            let a = i.addr.addr();
            private.contains(&i.name.as_str())
                && a.is_ipv6()
                && net::is_global_unicast(a)
                && !net::is_private(a)
                && i.addr.bits() == 64
        })
        .map(|i| i.addr.masked())
        .collect()
}

static HOME_SUBNETS: Mutex<Option<(Instant, Vec<Net>)>> = Mutex::new(None);

/// [`home_subnets_of`] for this machine, looked up at most once a minute, and only ever when a
/// client has a global IPv6 address.
pub fn home_subnets() -> Vec<Net> {
    let mut slot = HOME_SUBNETS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((at, nets)) = slot.as_ref()
        && at.elapsed() < Duration::from_secs(60)
    {
        return nets.clone();
    }
    let nets = home_subnets_of(&interfaces());
    *slot = Some((Instant::now(), nets.clone()));
    nets
}

/// This machine's private IPv4 addresses (the networks a home router can be on; VPN cards, with
/// their 100.64.0.0/10 addresses, are not).
pub fn private_ipv4s() -> Vec<std::net::Ipv4Addr> {
    interfaces()
        .into_iter()
        .filter_map(|i| match i.addr.addr() {
            IpAddr::V4(a) if a.is_private() => Some(a),
            _ => None,
        })
        .collect()
}

/// This machine's IPv6 addresses the internet can route to: at most four, since a machine with
/// privacy addresses has many and each takes a place in the router's table.
pub fn global_ipv6s() -> Vec<std::net::Ipv6Addr> {
    interfaces()
        .into_iter()
        .filter_map(|i| match i.addr.addr() {
            IpAddr::V6(a) if net::is_global_unicast(i.addr.addr()) && !net::is_private(i.addr.addr()) => Some(a),
            _ => None,
        })
        .take(4)
        .collect()
}
