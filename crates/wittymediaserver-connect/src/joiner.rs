// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `join`: a device with no keyboard and no camera shows a short code and waits for someone signed in to type it into
//! the server. Both turn the code into two keys, find each other on the public address book by the first, and prove to
//! each other that they know the second without sending it.

use std::{io, time::Duration};

use libp2p::{PeerId, identity::Keypair};
use serde::Serialize;
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt},
    time::{Instant, sleep},
};
use wms_p2p::{Layers, Seed, codes};

use crate::{
    client::{Joined, join_with},
    node::{Handle, Node, NodeConfig},
    wire::{EnrolResponse, join_key},
};

/// What `join` writes, a line at a time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum JoinEvent {
    /// The code to show. Good for `expires_in_secs`.
    Code {
        /// As it is typed: `K7QM-2XHD`.
        code: String,
        /// How long it waits.
        #[serde(rename = "expiresInSecs")]
        expires_in_secs: i64,
    },
    /// A server took the code, and answered.
    Joined {
        /// Which server.
        #[serde(rename = "serverId")]
        server_id: String,
        /// It put the device on the list.
        ok: bool,
        /// Why not, for apps.
        reason: String,
        /// Why not, in words.
        error: String,
        /// The server's name.
        #[serde(rename = "serverName")]
        server_name: String,
        /// Where it can be found.
        addrs: Vec<String>,
    },
    /// Nothing came of it.
    Error {
        /// What, in words.
        message: String,
    },
}

async fn say<W: AsyncWrite + Unpin>(out: &mut W, event: &JoinEvent) -> io::Result<()> {
    let mut line = serde_json::to_string(event).map_err(io::Error::other)?;
    line.push('\n');
    out.write_all(line.as_bytes()).await?;
    out.flush().await
}

/// Looks for the server that waits for this code, once: who the address book says is under it, tried one by one.
/// A node that announced itself under the code's key and couldn't prove it knows the code is not asked twice.
async fn look(
    handle: &Handle,
    keys: &codes::Keys,
    name: &str,
    platform: &str,
    liars: &mut Vec<PeerId>,
) -> Option<(PeerId, EnrolResponse)> {
    let find = codes::unhex(&keys.find)?;
    for found in handle.providers(join_key(&find), Duration::from_secs(30)).await {
        if found == handle.peer_id || liars.contains(&found) {
            continue;
        }
        if handle.dial_peer(found, Duration::from_secs(25)).await.is_err() {
            continue;
        }
        match join_with(handle, found, keys, name, platform, None).await {
            Joined::Done(response) => return Some((found, response)),
            Joined::NotIt => liars.push(found),
            Joined::Later => {}
        }
    }
    None
}

/// Runs `join`: the device's key is the first line of the input. Ends when a server answered, when the code's time is
/// up, or when the input closes.
pub async fn run<R, W>(mut input: R, mut output: W, name: String, platform: String, local: bool) -> io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut first = String::new();
    input.read_line(&mut first).await?;
    let error = |message: &str| JoinEvent::Error { message: message.to_owned() };
    let Ok(seed) = Seed::parse(&first) else {
        return say(&mut output, &error("The device key can't be read.")).await;
    };
    let Ok(code) = codes::generate() else {
        return say(&mut output, &error("The system gave no random numbers.")).await;
    };
    let Some(keys) = codes::clean(&code).and_then(|c| codes::keys(&c)) else {
        return say(&mut output, &error("The code couldn't be made.")).await;
    };
    let Ok(keypair) = Keypair::ed25519_from_bytes(*seed.bytes()) else {
        return say(&mut output, &error("The device key can't be used.")).await;
    };
    // The address book is how the server is found; relays and hole punching are how one behind a router is reached.
    let layers = Layers { dht: true, port_map: false, ipv6: false, ..Layers::default() };
    let listen = ["/ip4/0.0.0.0/udp/0/quic-v1", "/ip4/0.0.0.0/tcp/0"].iter().filter_map(|a| a.parse().ok()).collect();
    let node = match Node::start(NodeConfig { keypair, listen, layers, static_relays: Vec::new(), local }) {
        Ok(node) => node,
        Err(e) => return say(&mut output, &error(&e)).await,
    };
    say(&mut output, &JoinEvent::Code { code, expires_in_secs: codes::TTL }).await?;
    let handle = node.handle();
    let end = Instant::now() + Duration::from_secs(codes::TTL as u64);
    let mut liars = Vec::new();
    let mut every = Duration::from_secs(4);
    let mut closed = String::new();
    loop {
        tokio::select! {
            found = look(&handle, &keys, &name, &platform, &mut liars) => {
                if let Some((server, r)) = found {
                    return say(&mut output, &JoinEvent::Joined {
                        server_id: server.to_string(),
                        ok: r.ok,
                        reason: r.reason,
                        error: r.error,
                        server_name: r.server_name,
                        addrs: r.addrs,
                    }).await;
                }
            }
            read = input.read_line(&mut closed) => {
                // Anything the app writes is ignored; its closing the input is a stop.
                if read? == 0 {
                    return Ok(());
                }
                closed.clear();
                continue;
            }
        }
        if Instant::now() >= end {
            return say(&mut output, &error("No server took the code in time.")).await;
        }
        sleep(every).await;
        every = (every + Duration::from_secs(1)).min(Duration::from_secs(10));
    }
}
