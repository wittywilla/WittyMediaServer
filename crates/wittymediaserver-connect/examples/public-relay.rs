// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! An ordinary public relay, as found on the public network, for the pairing lab (`scripts/pairing-lab`): libp2p's
//! circuit relay with its usual limits (two minutes and a little data a connection), open to anyone, knowing nothing of
//! WittyMediaServer. It isn't the owner's WittyRelay, which admits listed devices and carries whole connections.
//!
//!   public-relay /ip4/80.0.9.9/udp/4001/quic-v1 /ip4/80.0.9.9/tcp/4001
//!
//! It prints its addresses, one a line, each ending in `/p2p/` and its ID, and runs until it is stopped.

// libp2p's NetworkBehaviour derive writes calls after ones that never return.
#![allow(unreachable_code)]

use std::error::Error;

use futures::StreamExt;
use libp2p::{
    Multiaddr, SwarmBuilder, identify, identity::Keypair, multiaddr::Protocol, noise, ping, relay,
    swarm::NetworkBehaviour, tcp, yamux,
};
use libp2p_autonat::v2::server as autonat;

#[derive(NetworkBehaviour)]
struct Behaviour {
    identify: identify::Behaviour,
    ping: ping::Behaviour,
    relay: relay::Behaviour,
    /// Nodes on the public network answer "can you reach me?", which is how a server learns it is behind a router.
    autonat: autonat::Behaviour,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let addrs = std::env::args().skip(1).map(|a| a.parse()).collect::<Result<Vec<Multiaddr>, _>>()?;
    if addrs.is_empty() {
        return Err("name the addresses to listen on".into());
    }
    let key = Keypair::generate_ed25519();
    let id = key.public().to_peer_id();
    let mut swarm = SwarmBuilder::with_existing_identity(key)
        .with_tokio()
        .with_tcp(tcp::Config::default(), noise::Config::new, yamux::Config::default)?
        .with_other_transport(|key| wittyrelay::quic::transport(key, None))?
        .with_behaviour(|key| Behaviour {
            identify: identify::Behaviour::new(identify::Config::new("/ipfs/id/1.0.0".into(), key.public())),
            ping: ping::Behaviour::default(),
            relay: relay::Behaviour::new(id, relay::Config::default()),
            autonat: autonat::Behaviour::default(),
        })?
        .build();
    for addr in addrs {
        swarm.listen_on(addr.clone())?;
        // Told to those who ask for a place on it.
        swarm.add_external_address(addr.clone());
        println!("relay address {}", addr.with(Protocol::P2p(id)));
    }
    loop {
        swarm.select_next_some().await;
    }
}
