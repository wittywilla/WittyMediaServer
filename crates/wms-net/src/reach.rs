// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which addresses a service whose address the owner typed may be at.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Whether an address is one on the public internet.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => public_v4(a),
        IpAddr::V6(a) => public_v6(a),
    }
}

fn public_v4(a: Ipv4Addr) -> bool {
    let o = a.octets();
    !(a.is_loopback()
        || a.is_private()
        || a.is_link_local()
        || a.is_unspecified()
        || a.is_broadcast()
        || a.is_multicast()
        || a.is_documentation()
        || o[0] == 0
        || (o[0] == 100 && (64..128).contains(&o[1])) // carrier-grade NAT
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // protocol assignments
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) // benchmarking
        || o[0] >= 240)
}

fn public_v6(a: Ipv6Addr) -> bool {
    if let Some(v4) = a.to_ipv4_mapped() {
        return public_v4(v4);
    }
    let s = a.segments();
    !(a.is_loopback()
        || a.is_unspecified()
        || a.is_multicast()
        || (s[0] & 0xfe00) == 0xfc00 // unique local
        || (s[0] & 0xffc0) == 0xfe80 // link-local
        || (s[0] & 0xffc0) == 0xfec0 // site-local, as unique local once was
        || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
        || s[..6] == [0; 6] // an IPv4 address in its old form
        || s[0] == 0x2002 || (s[0] == 0x2001 && s[1] == 0) // 6to4 and Teredo carry an IPv4 address
        || (s[0] == 0x64 && s[1] == 0xff9b)) // NAT64 can reach IPv4 private space
}

/// Private and loopback addresses are fine, since such a service usually runs at home (LIB2-123). Link-local ones
/// (where cloud metadata lives), multicast and unspecified ones are not, nor an IPv6 address that wraps a link-local
/// IPv4 one (NAT64 and 6to4).
pub fn is_owner_reachable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !(v4.is_link_local() || v4.is_multicast() || v4.is_unspecified()),
        IpAddr::V6(v6) => {
            !(v6.is_multicast() || v6.is_unspecified() || v6.is_unicast_link_local() || wraps_link_local(v6))
        }
    }
}

/// An IPv6 address that carries a link-local IPv4 one: 64:ff9b::/96 (NAT64) or 2002::/16 (6to4), and the v4-mapped
/// form.
pub fn wraps_link_local(v6: Ipv6Addr) -> bool {
    let b = v6.octets();
    let v4 = |o: [u8; 4]| Ipv4Addr::from(o).is_link_local();
    if let Some(m) = v6.to_ipv4_mapped() {
        return m.is_link_local() || m.is_multicast() || m.is_unspecified();
    }
    if b[0] == 0x00 && b[1] == 0x64 && b[2] == 0xff && b[3] == 0x9b {
        return v4([b[12], b[13], b[14], b[15]]);
    }
    if b[0] == 0x20 && b[1] == 0x02 {
        return v4([b[2], b[3], b[4], b[5]]);
    }
    false
}
