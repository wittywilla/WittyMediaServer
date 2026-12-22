// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which addresses a service whose address the owner typed may be at.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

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
