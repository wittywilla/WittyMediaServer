// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who introduces a device to a server that nobody can reach straight away. Many computers of the public network hold
//! places for others and carry a few words, enough for the two ends to open a way through both routers. They never
//! carry a film: that takes a relay with a code.
//!
//! None is asked while other computers reach this server, or one of the owner's relays holds a place for it.

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use libp2p::{Multiaddr, PeerId};
use tokio::time::sleep;

use crate::{
    client::with_peer,
    node::{ip_of, public_ip, relay_of},
    shared::Ctx,
};

/// How many places are held at once: one may go without a word.
const WANTED: usize = 2;
/// How long one that gave no place is left alone.
const LEFT_ALONE: Duration = Duration::from_secs(3600);

/// When it looks. Tests don't wait as long.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// After the start: the network is found first, and the owner's relays are asked.
    pub first: Duration,
    /// Between two looks while there are too few.
    pub again: Duration,
}

impl Pace {
    /// The pace for a node, `local` being one made for tests.
    pub fn of(local: bool) -> Pace {
        if local {
            Pace { first: Duration::from_secs(1), again: Duration::from_secs(1) }
        } else {
            Pace { first: Duration::from_secs(10), again: Duration::from_secs(30) }
        }
    }
}

/// Puts the ways to this server in the order a device should try them: straight to it, then through relays that carry
/// whole connections, then through any other relay, which only introduces the two.
pub fn best_first(addrs: &mut [Multiaddr], whole: impl Fn(&PeerId) -> bool) {
    addrs.sort_by_key(|a| match relay_of(a) {
        None => 0,
        Some(relay) if whole(&relay) => 1,
        Some(_) => 2,
    });
}

/// Keeps places for as long as they are needed.
pub async fn keep(ctx: Ctx, pace: Pace) {
    let mut held: HashSet<PeerId> = HashSet::new();
    let mut left_alone: HashMap<PeerId, Instant> = HashMap::new();
    let mut own_relays = ctx.shared.passed.subscribe();
    sleep(pace.first).await;
    loop {
        own_relays.mark_unchanged();
        let enough = look(&ctx, &mut held, &mut left_alone).await;
        // With enough of them nothing has to be done until one is lost, or a relay of the owner's changes.
        let wait = if enough { Duration::from_secs(1800) } else { pace.again };
        tokio::select! {
            () = sleep(wait) => {}
            () = ctx.handle.status.lost.notified() => {}
            changed = own_relays.changed() => {
                if changed.is_err() {
                    return;
                }
            }
        }
    }
}

async fn look(ctx: &Ctx, held: &mut HashSet<PeerId>, left_alone: &mut HashMap<PeerId, Instant>) -> bool {
    let handle = &ctx.handle;
    let own = ctx.shared.live(|l| l.own.iter().any(|r| r.state == "ok"));
    if own || handle.status.read(|s| s.reachability()) == "public" {
        for relay in held.drain() {
            handle.release(relay);
        }
        return true;
    }
    held.retain(|relay| handle.status.read(|s| s.reserved.contains(relay)));
    left_alone.retain(|_, at| at.elapsed() < LEFT_ALONE);
    let local = ctx.shared.live(|l| l.local);
    // Whoever is connected and holds places, at an address of its own.
    let there: Vec<(PeerId, Multiaddr)> = handle.status.read(|s| {
        s.conns
            .values()
            .filter(|(peer, at)| {
                s.hops.contains(peer)
                    && !s.reserved.contains(peer)
                    && relay_of(at).is_none()
                    && (local || ip_of(at).is_some_and(public_ip))
            })
            .cloned()
            .collect()
    });
    for (relay, at) in there {
        if held.len() >= WANTED {
            break;
        }
        if left_alone.contains_key(&relay) || held.contains(&relay) {
            continue;
        }
        if handle.reserve(with_peer(&at, relay), relay, Duration::from_secs(20)).await.is_ok() {
            held.insert(relay);
            ctx.shared.dirty.notify_one();
        } else {
            left_alone.insert(relay, Instant::now());
        }
    }
    held.len() >= WANTED
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relay_that_carries_everything_is_tried_before_one_that_only_introduces() {
        let id =
            |byte: u8| libp2p::identity::Keypair::ed25519_from_bytes([byte; 32]).expect("key").public().to_peer_id();
        let through = |relay: PeerId| -> Multiaddr {
            format!("/ip4/192.0.2.1/tcp/4001/p2p/{relay}/p2p-circuit").parse().expect("an address")
        };
        let straight: Multiaddr = "/ip4/192.0.2.9/tcp/4001".parse().expect("an address");
        let (public, whole) = (id(1), id(2));
        let mut addrs = vec![through(public), through(whole), straight.clone()];
        best_first(&mut addrs, |r| *r == whole);
        assert_eq!(addrs, [straight, through(whole), through(public)]);
    }
}
