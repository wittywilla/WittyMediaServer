// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! NAT-PMP (RFC 6886) to one gateway.

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::Duration,
};

use super::{LEASE_SECONDS, PortmapError, Proto, ask_udp};

/// Speaks NAT-PMP to one gateway.
#[derive(Debug)]
pub struct NatPmp {
    addr: SocketAddr,
    timeout: Duration,
}

impl NatPmp {
    /// A client for the gateway at `addr` (port 5351), waiting `timeout` for the first answer.
    pub fn new(addr: SocketAddr, timeout: Duration) -> NatPmp {
        NatPmp { addr, timeout }
    }

    async fn ask(&self, req: &[u8], size: usize) -> Result<Vec<u8>, PortmapError> {
        let op = req[1];
        let (b, _) = ask_udp(None, self.addr, req, self.timeout, |b| {
            // Not the answer to this question: keep waiting.
            if b.len() < size || b[0] != 0 || b[1] != op.wrapping_add(128) {
                return None;
            }
            let code = u16::from_be_bytes([b[2], b[3]]);
            Some(if code != 0 {
                Err(PortmapError::new(format!("the router refused (NAT-PMP result {code})")))
            } else {
                Ok(b.to_vec())
            })
        })
        .await?;
        Ok(b)
    }

    /// The router's outside address.
    pub async fn external_ip(&self) -> Result<IpAddr, PortmapError> {
        let b = self.ask(&[0, 0], 12).await?;
        Ok(IpAddr::V4(Ipv4Addr::new(b[8], b[9], b[10], b[11])))
    }

    fn request(proto: Proto, external: u16, internal: u16, lease: u32) -> [u8; 12] {
        let mut req = [0u8; 12];
        req[1] = if proto == Proto::Udp { 1 } else { 2 };
        req[4..6].copy_from_slice(&internal.to_be_bytes());
        req[6..8].copy_from_slice(&external.to_be_bytes());
        req[8..12].copy_from_slice(&lease.to_be_bytes());
        req
    }

    /// Forwards a port; returns the outside port and the lease.
    pub async fn map(&self, proto: Proto, external: u16, internal: u16) -> Result<(u16, Duration), PortmapError> {
        let b = self.ask(&Self::request(proto, external, internal, LEASE_SECONDS), 16).await?;
        Ok((
            u16::from_be_bytes([b[10], b[11]]),
            Duration::from_secs(u64::from(u32::from_be_bytes([b[12], b[13], b[14], b[15]]))),
        ))
    }

    /// Removes a mapping: lease 0 and outside port 0 (RFC 6886, 3.4).
    pub async fn unmap(&self, proto: Proto, internal: u16) -> Result<(), PortmapError> {
        self.ask(&Self::request(proto, 0, internal, 0), 16).await.map(|_| ())
    }
}
