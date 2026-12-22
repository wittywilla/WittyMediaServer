// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which addresses a stream may reach: the internet, or anywhere at home but a cloud host's own.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// A network: an address and how many of its leading bits count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefix {
    addr: IpAddr,
    bits: u8,
}

impl Prefix {
    /// The network of `addr` with its first `bits` bits, or `None` when `bits` is wider than the address.
    pub fn new(addr: IpAddr, bits: u8) -> Option<Prefix> {
        let wide = if addr.is_ipv4() { 32 } else { 128 };
        (bits <= wide).then_some(Prefix { addr, bits })
    }

    /// Whether `ip` is inside the network. An IPv4 address is never inside an IPv6 network.
    pub fn contains(&self, ip: IpAddr) -> bool {
        match (self.addr, ip) {
            (IpAddr::V4(n), IpAddr::V4(a)) => leading_equal(&n.octets(), &a.octets(), self.bits),
            (IpAddr::V6(n), IpAddr::V6(a)) => leading_equal(&n.octets(), &a.octets(), self.bits),
            _ => false,
        }
    }
}

fn leading_equal(a: &[u8], b: &[u8], bits: u8) -> bool {
    let whole = usize::from(bits / 8);
    let rest = bits % 8;
    if a[..whole] != b[..whole] {
        return false;
    }
    rest == 0 || {
        let mask = 0xffu8 << (8 - rest);
        a[whole] & mask == b[whole] & mask
    }
}

/// An IPv4-mapped IPv6 address written as the IPv4 address it is.
pub fn unmap(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        IpAddr::V4(_) => ip,
    }
}

fn prefix(s: &str) -> Prefix {
    // The list below is fixed and each entry is written right; a bad one shows in the first test.
    let (a, b) = s.split_once('/').unwrap_or((s, "0"));
    Prefix { addr: a.parse().unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED)), bits: b.parse().unwrap_or(0) }
}

/// The address ranges that are not the public internet. Some lead back to private networks: NAT64 and
/// 6to4 addresses embed an IPv4 one.
const NOT_INTERNET: &[&str] = &[
    "0.0.0.0/8",
    "10.0.0.0/8",
    "100.64.0.0/10",
    "127.0.0.0/8",
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.0.0.0/24",
    "192.0.2.0/24",
    "192.88.99.0/24",
    "192.168.0.0/16",
    "198.18.0.0/15",
    "198.51.100.0/24",
    "203.0.113.0/24",
    "224.0.0.0/4",
    "240.0.0.0/4",
    "::/96",
    "::ffff:0:0:0/96",
    "100::/64",
    "2001::/32",
    "2001:db8::/32",
    "64:ff9b:1::/48",
    "fc00::/7",
    "fe80::/10",
    "fec0::/10",
    "ff00::/8",
];

/// Whether an address is on the public internet.
pub fn internet_addr(ip: IpAddr) -> bool {
    let ip = unmap(ip);
    if let IpAddr::V6(v6) = ip {
        let o = v6.octets();
        // NAT64 (64:ff9b::/96) and 6to4 (2002::/16) carry an IPv4 address.
        if o[..12] == [0, 0x64, 0xff, 0x9b, 0, 0, 0, 0, 0, 0, 0, 0] {
            return internet_addr(IpAddr::V4(Ipv4Addr::new(o[12], o[13], o[14], o[15])));
        }
        if o[0] == 0x20 && o[1] == 0x02 {
            return internet_addr(IpAddr::V4(Ipv4Addr::new(o[2], o[3], o[4], o[5])));
        }
    }
    !NOT_INTERNET.iter().any(|p| prefix(p).contains(ip))
}

/// Whether an address is link-local (unicast or multicast) or unspecified: what a cloud host answers
/// questions about itself on, and what means nothing as a place to connect to.
pub fn link_local_or_unspecified(ip: IpAddr) -> bool {
    match unmap(ip) {
        IpAddr::V4(a) => {
            a.is_unspecified()
                || a.is_link_local()
                || (a.octets()[0] == 224 && a.octets()[1] == 0 && a.octets()[2] == 0)
        }
        IpAddr::V6(a) => {
            let o = a.octets();
            a.is_unspecified() || (o[0] == 0xfe && o[1] & 0xc0 == 0x80) || (o[0] == 0xff && o[1] & 0x0f == 0x02)
        }
    }
}

/// This machine's own networks: each card's network, or only its own address when the network is
/// wider than a neighbourhood. Those already refused by the fixed list need no place here.
pub fn nets_of_cards(cards: &[(IpAddr, u8)]) -> Vec<Prefix> {
    let mut out = Vec::new();
    for &(ip, bits) in cards {
        if !internet_addr(ip) {
            continue;
        }
        let ip = unmap(ip);
        let narrowest = if ip.is_ipv6() { 48 } else { 24 };
        let full = if ip.is_ipv6() { 128 } else { 32 };
        let bits = if bits < narrowest { full } else { bits };
        if let Some(p) = Prefix::new(ip, bits) {
            out.push(p);
        }
    }
    out
}

/// Where this machine's own networks come from. A host on the internet learns the server's global
/// addresses from a connection, and could then send the server to the router beside it, or to itself.
pub trait MachineNets: Send + Sync {
    /// The networks this machine is on.
    fn networks(&self) -> Vec<Prefix>;
}

/// The cards of this machine, looked up at most once a minute.
#[derive(Debug, Default)]
pub struct SystemNets {
    cache: Mutex<Option<(Instant, Vec<Prefix>)>>,
}

impl MachineNets for SystemNets {
    fn networks(&self) -> Vec<Prefix> {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, nets)) = cache.as_ref()
            && at.elapsed() < Duration::from_secs(60)
        {
            return nets.clone();
        }
        // None means nothing extra is refused, and the fixed list still holds.
        let cards: Vec<(IpAddr, u8)> = if_addrs::get_if_addrs()
            .unwrap_or_default()
            .iter()
            .map(|i| match &i.addr {
                if_addrs::IfAddr::V4(a) => (IpAddr::V4(a.ip), mask_bits(&a.netmask.octets())),
                if_addrs::IfAddr::V6(a) => (IpAddr::V6(a.ip), mask_bits(&a.netmask.octets())),
            })
            .collect();
        let nets = nets_of_cards(&cards);
        *cache = Some((Instant::now(), nets.clone()));
        nets
    }
}

fn mask_bits(mask: &[u8]) -> u8 {
    // The mask is a run of ones; count them (a mask with holes counts up to the first).
    let mut n = 0u8;
    for b in mask {
        let ones = b.leading_ones() as u8;
        n += ones;
        if ones < 8 {
            break;
        }
    }
    n
}

/// Whether an address belongs to one of this machine's networks.
pub fn on_this_network(ip: IpAddr, nets: &dyn MachineNets) -> bool {
    let ip = unmap(ip);
    nets.networks().iter().any(|p| p.contains(ip))
}

/// Which side of the network edge a stream lives on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// A stream from the internet reaches the internet only.
    Internet,
    /// A stream at home reaches anywhere but the link-local addresses.
    Home,
}

impl Reach {
    /// Whether a stream with this reach may connect to `ip`.
    pub fn allows(self, ip: IpAddr, nets: &dyn MachineNets) -> bool {
        match self {
            Reach::Internet => internet_addr(ip) && !on_this_network(ip, nets),
            Reach::Home => !link_local_or_unspecified(ip),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    struct Fixed(Vec<Prefix>);
    impl MachineNets for Fixed {
        fn networks(&self) -> Vec<Prefix> {
            self.0.clone()
        }
    }

    fn pfx(s: &str) -> Prefix {
        let (a, b) = s.split_once('/').unwrap();
        Prefix::new(ip(a), b.parse().unwrap()).unwrap()
    }

    #[test]
    fn internet_addr_tells_the_internet_from_the_rest() {
        for (addr, want) in [
            ("8.8.8.8", true),
            ("1.1.1.1", true),
            ("2606:4700:4700::1111", true),
            ("127.0.0.1", false),
            ("10.0.0.1", false),
            ("172.16.0.1", false),
            ("192.168.1.1", false),
            ("169.254.169.254", false),
            ("100.64.0.1", false),
            ("0.0.0.0", false),
            ("0.1.2.3", false),
            ("192.0.0.1", false),
            ("198.18.0.1", false),
            ("224.0.0.1", false),
            ("240.0.0.1", false),
            ("255.255.255.255", false),
            ("::1", false),
            ("::", false),
            ("::ffff:127.0.0.1", false),
            ("::ffff:10.0.0.1", false),
            ("fe80::1", false),
            ("fc00::1", false),
            ("fd12::1", false),
            ("ff02::1", false),
            ("64:ff9b::7f00:1", false),
            ("64:ff9b::a00:1", false),
            ("2002:7f00:1::", false),
            ("2002:a00:1::", false),
            ("2001::1", false),
            ("2001:db8::1", false),
            ("fec0::1", false),
        ] {
            assert_eq!(internet_addr(ip(addr)), want, "{addr}");
        }
    }

    #[test]
    fn internet_addr_old_forms() {
        for s in ["::127.0.0.1", "::ffff:0:7f00:1", "::192.168.1.1", "::ffff:0:c0a8:101", "::8.8.8.8"] {
            assert!(!internet_addr(ip(s)), "{s} counts as the internet");
        }
        assert!(internet_addr(ip("2606:4700:4700::1111")), "a real address was refused");
    }

    #[test]
    fn internet_reach_refuses_this_machines_networks() {
        let nets = Fixed(vec![pfx("2a02:1234:5678:1::/64"), pfx("203.0.113.50/32"), pfx("198.51.100.0/24")]);
        for (addr, want) in [
            ("2a02:1234:5678:1::1", false),
            ("2a02:1234:5678:1:ffff::9", false),
            ("2a02:1234:5678:2::1", true),
            ("2606:4700:4700::1111", true),
            ("8.8.8.8", true),
            ("::ffff:8.8.4.4", true),
        ] {
            assert_eq!(Reach::Internet.allows(ip(addr), &nets), want, "{addr}");
        }
    }

    #[test]
    fn machine_nets_from_cards() {
        let got = nets_of_cards(&[
            (ip("2a02:1234:5678:1::5"), 64),
            (ip("192.168.1.5"), 24),
            (ip("45.33.32.156"), 24),
            (ip("8.8.8.8"), 8),       // a network too wide to be a neighbourhood
            (ip("2606:4700::1"), 16), // the same
            (ip("127.0.0.1"), 8),
        ]);
        let has = |s: &str| got.iter().any(|p| p.contains(ip(s)));
        for (s, want) in [
            ("2a02:1234:5678:1::99", true),
            ("45.33.32.99", true),
            ("8.8.8.8", true),
            ("8.8.4.4", false),
            ("2606:4700::1", true),
            ("2606:4700::2", false),
        ] {
            assert_eq!(has(s), want, "{s} in {got:?}");
        }
    }

    #[test]
    fn home_reach_refuses_only_link_local_and_unspecified() {
        let nets = Fixed(Vec::new());
        for (addr, want) in [
            ("127.0.0.1", true),
            ("192.168.1.1", true),
            ("10.0.0.1", true),
            ("::1", true),
            ("169.254.169.254", false),
            ("fe80::1", false),
            ("0.0.0.0", false),
            ("::", false),
            ("224.0.0.1", false),
            ("ff02::1", false),
            ("::ffff:169.254.169.254", false),
            ("8.8.8.8", true),
        ] {
            assert_eq!(Reach::Home.allows(ip(addr), &nets), want, "{addr}");
        }
    }

    #[test]
    fn prefixes_match_whole_and_partial_bytes() {
        let p = pfx("100.64.0.0/10");
        assert!(p.contains(ip("100.127.255.255")));
        assert!(!p.contains(ip("100.128.0.0")));
        assert!(!p.contains(ip("::1")));
        assert!(Prefix::new(ip("10.0.0.0"), 33).is_none());
    }
}
