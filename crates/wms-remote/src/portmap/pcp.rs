// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The Port Control Protocol (RFC 6887) to one gateway. PCP follows NAT-PMP on the same port, and
//! adds two things this server uses: mappings of UDP as well as TCP in one design, and IPv6, where
//! a "mapping" opens the router's firewall for one address and port and translates nothing.

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr, SocketAddr},
    sync::{Mutex, PoisonError},
    time::Duration,
};

use super::{LEASE_SECONDS, PortmapError, Proto, ask_udp};

/// Speaks PCP to one gateway.
#[derive(Debug)]
pub struct Pcp {
    addr: SocketAddr,
    timeout: Duration,
    // A mapping is renewed and removed with the nonce that made it.
    nonces: Mutex<HashMap<String, [u8; 12]>>,
}

struct Answer {
    lease: Duration,
    port: u16,
    external: IpAddr,
}

fn result_text(code: u8) -> &'static str {
    match code {
        2 => "not allowed by the router's settings",
        7 => "the router can't reach its own network",
        8 => "the router has no room for more",
        11 => "that outside port can't be given",
        12 => "too many mappings for this device",
        _ => "see RFC 6887",
    }
}

impl Pcp {
    /// A client for the gateway at `addr` (port 5351), waiting `timeout` for the first answer.
    pub fn new(addr: SocketAddr, timeout: Duration) -> Pcp {
        Pcp { addr, timeout, nonces: Mutex::new(HashMap::new()) }
    }

    fn nonce(&self, key: &str) -> [u8; 12] {
        let mut map = self.nonces.lock().unwrap_or_else(PoisonError::into_inner);
        *map.entry(key.to_string()).or_insert_with(|| {
            let mut n = [0u8; 12];
            let _ = getrandom::fill(&mut n);
            n
        })
    }

    /// Sends one MAP request and reads its answer, leaving from `from` when given: PCP opens the
    /// firewall for the address a request came from. A lease of 0 removes.
    async fn map_from(
        &self,
        from: Option<IpAddr>,
        proto: Proto,
        internal: u16,
        external: u16,
        lease: u32,
    ) -> Result<Answer, PortmapError> {
        // The nonce depends on which address the request leaves from, which a connected socket only
        // tells once it exists; the key uses the wanted one, or "any".
        let key =
            format!("{}/{}/{}", proto.number(), internal, from.map_or_else(|| "any".to_string(), |a| a.to_string()));
        let nonce = self.nonce(&key);
        let build = |local: IpAddr| {
            let mut req = [0u8; 60];
            req[0] = 2; // version
            req[1] = 1; // MAP
            req[4..8].copy_from_slice(&lease.to_be_bytes());
            req[8..24].copy_from_slice(&to_v6(local).octets());
            req[24..36].copy_from_slice(&nonce);
            req[36] = proto.number();
            req[40..42].copy_from_slice(&internal.to_be_bytes());
            req[42..44].copy_from_slice(&external.to_be_bytes());
            // The suggested outside address: "any", in the family being asked about.
            if !local.is_ipv6() || crate::net::clean(local).is_ipv4() {
                req[54] = 0xff;
                req[55] = 0xff;
            }
            req
        };
        // The local address a connected socket will use is the one that leaves toward the gateway.
        let local = match from {
            Some(a) => a,
            None => local_toward(self.addr).await?,
        };
        let req = build(local);
        let (a, _) = ask_udp(from, self.addr, &req, self.timeout, |b| {
            if !b.is_empty() && b[0] == 0 && b.len() >= 4 {
                // A NAT-PMP router saying it doesn't know version 2.
                return Some(Err(PortmapError {
                    not_pcp: true,
                    ..PortmapError::new("the router speaks NAT-PMP, not PCP")
                }));
            }
            if b.len() < 60 || b[0] != 2 || b[1] != 0x81 || b[24..36] != nonce {
                return None; // not the answer to this question
            }
            let code = b[3];
            if code != 0 {
                if code == 1 {
                    return Some(Err(PortmapError {
                        not_pcp: true,
                        ..PortmapError::new("the router speaks NAT-PMP, not PCP")
                    }));
                }
                return Some(Err(PortmapError::new(format!(
                    "the router refused (PCP result {code}: {})",
                    result_text(code)
                ))));
            }
            let mut ext = [0u8; 16];
            ext.copy_from_slice(&b[44..60]);
            Some(Ok(Answer {
                lease: Duration::from_secs(u64::from(u32::from_be_bytes([b[4], b[5], b[6], b[7]]))),
                port: u16::from_be_bytes([b[42], b[43]]),
                external: crate::net::clean(IpAddr::V6(Ipv6Addr::from(ext))),
            }))
        })
        .await?;
        Ok(a)
    }

    /// The router's outside address, learned from a mapping of a throwaway port with lease 0
    /// (nothing is opened), as PCP has no question that only asks for it.
    pub async fn external_ip(&self) -> Result<IpAddr, PortmapError> {
        self.map_from(None, Proto::Udp, 9, 0, 0).await.map(|a| a.external)
    }

    /// Forwards a port.
    pub async fn map(&self, proto: Proto, external: u16, internal: u16) -> Result<(u16, Duration), PortmapError> {
        let a = self.map_from(None, proto, internal, external, LEASE_SECONDS).await?;
        Ok((a.port, a.lease))
    }

    /// Removes a mapping.
    pub async fn unmap(&self, proto: Proto, internal: u16) -> Result<(), PortmapError> {
        self.map_from(None, proto, internal, 0, 0).await.map(|_| ())
    }

    /// Opens the router's IPv6 firewall for one of this machine's addresses.
    pub async fn open(&self, proto: Proto, addr: Ipv6Addr, port: u16) -> Result<(String, Duration), PortmapError> {
        let a = self.map_from(Some(IpAddr::V6(addr)), proto, port, port, LEASE_SECONDS).await?;
        if a.port != port {
            // A firewall that "opens" another port has opened nothing anyone will try.
            let _ = self.map_from(Some(IpAddr::V6(addr)), proto, port, 0, 0).await;
            return Err(PortmapError::new("the router offered a different port"));
        }
        Ok(("pcp".to_string(), a.lease))
    }

    /// Closes an opening made by [`Pcp::open`].
    pub async fn shut(&self, proto: Proto, addr: Ipv6Addr, port: u16) -> Result<(), PortmapError> {
        self.map_from(Some(IpAddr::V6(addr)), proto, port, 0, 0).await.map(|_| ())
    }
}

fn to_v6(a: IpAddr) -> Ipv6Addr {
    match a {
        IpAddr::V4(v) => v.to_ipv6_mapped(),
        IpAddr::V6(v) => v,
    }
}

/// The address of this machine that packets to `to` leave from.
async fn local_toward(to: SocketAddr) -> Result<IpAddr, PortmapError> {
    let bind: SocketAddr = if to.is_ipv4() {
        "0.0.0.0:0".parse().map_err(|_| PortmapError::new("bad address"))?
    } else {
        "[::]:0".parse().map_err(|_| PortmapError::new("bad address"))?
    };
    let s = tokio::net::UdpSocket::bind(bind).await?;
    s.connect(to).await?;
    Ok(s.local_addr()?.ip())
}
