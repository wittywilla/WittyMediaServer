// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Peer-to-peer connections: what the rest of the server needs to know about one, and the small
//! interface a transport has to offer. There is no transport here yet; the next pass adds one
//! behind this trait.
//!
//! A request that arrives over a peer-to-peer connection comes out of this very process, and the
//! connection underneath may have been made from the home network, from this computer, or through
//! a relay. None of that says where the person is. So where such a request comes from is never
//! read off an address: the connection is marked when it is accepted, and the mark decides. It
//! always decides "the internet".

use std::{future::Future, io, net::IpAddr, pin::Pin};

use tokio::io::{AsyncRead, AsyncWrite};

use crate::net::{Client, Where, clean};

/// What is known about a peer-to-peer connection. Put it in a request's extensions when the
/// connection is accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P2pConn {
    /// The address the connection is counted under: the other end's public address when it is
    /// direct, otherwise one made up for it. Never an address of this computer or the home network.
    pub addr: Option<IpAddr>,
    /// The other end's key, as its ID.
    pub device: String,
    /// The connection goes through a relay.
    pub relayed: bool,
    /// The relay's ID on a relayed connection, when it is known.
    pub relay: String,
    /// The device is on the server's list.
    pub known: bool,
    /// The connection underneath is a direct one across a private network. A hint for how much the
    /// link carries (a stream's starting quality); it changes nothing about where the request counts as from.
    pub local: bool,
}

/// Stands in when a marked connection has no usable address: an address reserved for
/// documentation, which is nobody's and nobody's home.
pub const FALLBACK_ADDR: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 1));

impl P2pConn {
    /// The client for a marked connection. Forwarded headers are not read at all: nothing in front
    /// of a peer-to-peer connection is a proxy of the owner's. It counts as encrypted, which it is,
    /// to the server's own key.
    pub fn client(&self) -> Client {
        self.client_for(&crate::net::Policy::default())
    }

    /// Like [`P2pConn::client`], also refusing an address the owner's lists say is home or a VPN.
    pub fn client_for(&self, policy: &crate::net::Policy) -> Client {
        let a = match self.addr.map(clean) {
            Some(a)
                if policy.classify(Some(a)) == Where::Internet
                    && crate::net::Policy::default().classify(Some(a)) == Where::Internet =>
            {
                a
            }
            _ => FALLBACK_ADDR,
        };
        Client {
            ip: Some(a),
            peer: Some(a),
            place: Where::Internet,
            secure: true,
            p2p: true,
            p2p_device: self.device.clone(),
            p2p_relayed: self.relayed,
            p2p_relay: self.relay.clone(),
            p2p_local: self.local && !self.relayed,
            ..Client::default()
        }
    }
}

/// The other end's key, as the text that names it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PeerKey(pub String);

/// One byte stream to or from a peer.
pub trait P2pStream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> P2pStream for T {}

/// A boxed future, so a transport can be chosen at run time.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What a transport can do: dial a key, accept a stream. Plain HTTP and HTTPS never depend on it.
pub trait P2pTransport: Send + Sync {
    /// Opens a stream to the device with this key.
    fn dial<'a>(&'a self, key: &'a PeerKey) -> BoxFuture<'a, io::Result<Box<dyn P2pStream>>>;

    /// Waits for the next stream a device opens to this server, with what is known about it.
    fn accept(&self) -> BoxFuture<'_, io::Result<(P2pConn, Box<dyn P2pStream>)>>;
}
