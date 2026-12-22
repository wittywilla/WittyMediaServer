// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The reverse proxies whose forwarded address the server believes.

use std::net::IpAddr;

use crate::Error;

/// One address or network, such as `10.0.0.5` or `172.16.0.0/12`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrustedProxy {
    address: IpAddr,
    prefix: u8,
}

impl TrustedProxy {
    /// Reads one entry. A network has a length after a slash; an address alone is just itself.
    pub fn parse(text: &str) -> Option<TrustedProxy> {
        let (address, prefix) = match text.split_once('/') {
            Some((a, p)) => (a.trim().parse::<IpAddr>().ok()?, Some(p.trim().parse::<u8>().ok()?)),
            None => (text.trim().parse::<IpAddr>().ok()?, None),
        };
        let longest = if address.is_ipv4() { 32 } else { 128 };
        let prefix = prefix.unwrap_or(longest);
        (prefix <= longest).then_some(TrustedProxy { address, prefix })
    }

    /// Reads a list separated by commas. Empty is none; one that isn't an address or network is refused, by name.
    pub fn parse_list(text: &str) -> Result<Vec<TrustedProxy>, Error> {
        text.split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| {
                TrustedProxy::parse(t).ok_or_else(|| Error::Invalid {
                    name: "trusted-proxies",
                    message: format!("`{t}` isn't an address or a network, such as 10.0.0.5 or 172.16.0.0/12."),
                })
            })
            .collect()
    }

    /// Whether `ip` is this address or in this network.
    pub fn contains(&self, ip: IpAddr) -> bool {
        // An IPv4 address that arrived over an IPv6 socket is still that IPv4 address.
        let ip = match ip {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
            v4 => v4,
        };
        match (self.address, ip) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => {
                same_bits(u32::from(net).into(), u32::from(ip).into(), self.prefix, 32)
            }
            (IpAddr::V6(net), IpAddr::V6(ip)) => same_bits(net.into(), ip.into(), self.prefix, 128),
            _ => false,
        }
    }
}

impl std::fmt::Display for TrustedProxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.address, self.prefix)
    }
}

/// Whether the first `prefix` bits of two `width`-bit numbers are the same.
fn same_bits(a: u128, b: u128, prefix: u8, width: u32) -> bool {
    let keep = u32::from(prefix);
    if keep == 0 {
        return true;
    }
    let shift = width - keep;
    (a >> shift) == (b >> shift)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().expect("address")
    }

    #[test]
    fn addresses_and_networks_match() {
        let list = TrustedProxy::parse_list("10.0.0.5, 172.16.0.0/12 ,fd00::/8, ::1").expect("list");
        let trusted = |a: &str| list.iter().any(|p| p.contains(ip(a)));
        assert!(trusted("10.0.0.5") && !trusted("10.0.0.6"));
        assert!(trusted("172.31.255.255") && !trusted("172.32.0.1"));
        assert!(trusted("fd12::1") && !trusted("fe80::1"));
        assert!(trusted("::1") && trusted("::ffff:10.0.0.5"));
    }

    #[test]
    fn empty_is_none_and_nonsense_is_named() {
        assert!(TrustedProxy::parse_list("").expect("none").is_empty());
        assert!(TrustedProxy::parse_list(" , ").expect("none").is_empty());
        for bad in ["nginx", "10.0.0.0/33", "::/129", "10.0.0.1/x"] {
            let error = TrustedProxy::parse_list(bad).expect_err("refused").to_string();
            assert!(error.contains("trusted-proxies") && error.contains(bad), "{error}");
        }
    }

    #[test]
    fn a_zero_length_network_is_everything() {
        let all = TrustedProxy::parse("0.0.0.0/0").expect("network");
        assert!(all.contains(ip("8.8.8.8")) && !all.contains(ip("::1")));
    }
}
