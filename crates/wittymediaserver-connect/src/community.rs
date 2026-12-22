// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Community relays: other owners' servers that lend their connection to servers nobody can reach otherwise. They are
//! found on the public address book, asked what they allow before one is used, and asked again every hour.
//!
//! They are the last way in. While one of the owner's own WittyRelays holds a place for this server, none is looked for
//! and the ones found before are let go.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use futures::AsyncWriteExt;
use libp2p::{Multiaddr, PeerId, StreamProtocol};
use tokio::time::{sleep, timeout};

use crate::{
    client::with_peer,
    frame::{SMALL, read_message},
    node::{Handle, relay_of},
    shared::Ctx,
    wire::{Offer, PROTO_RELAY_INFO, relay_key},
};

/// How many places are held on community relays at once.
const WANTED: usize = 2;

/// How long what a relay said is believed, and how long one that was no use is left alone.
const KEEP: Duration = Duration::from_secs(3600);

/// The least a connection has to be given to carry a film made small.
const LEAST_KBPS: i64 = 1000;

/// When it looks. Tests don't wait as long.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// After the start: the network is found first, and the owner's relays are asked.
    pub first: Duration,
    /// Between two looks.
    pub every: Duration,
}

impl Pace {
    /// The pace for a node, `local` being one made for tests.
    pub fn of(local: bool) -> Pace {
        if local {
            Pace { first: Duration::from_secs(1), every: Duration::from_secs(1) }
        } else {
            Pace { first: Duration::from_secs(20), every: Duration::from_secs(300) }
        }
    }
}

/// Whether what a relay allows is enough to send films through, and that it has room.
pub fn of_use(offer: &Offer) -> bool {
    offer.access == "open"
        && (offer.kbps == 0 || offer.kbps >= LEAST_KBPS)
        && (offer.total_kbps == 0 || offer.total_kbps >= LEAST_KBPS)
        && offer.health.as_ref().is_none_or(|h| h.state != "full")
}

/// Asks a relay what it allows. One that doesn't answer isn't a relay that lends.
pub async fn ask_offer(handle: &Handle, relay: PeerId) -> Option<Offer> {
    let mut control = handle.control.clone();
    let asked = async {
        let mut stream = control.open_stream(relay, StreamProtocol::new(PROTO_RELAY_INFO)).await.ok()?;
        let offer = read_message::<_, Offer>(&mut stream, SMALL).await.ok();
        let _ = stream.close().await;
        offer
    };
    timeout(Duration::from_secs(15), asked).await.ok().flatten().map(Offer::cleaned)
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

/// Finds community relays and keeps places on them for as long as they are needed.
pub async fn keep(ctx: Ctx, pace: Pace) {
    let mut held: HashMap<PeerId, Instant> = HashMap::new();
    let mut passed_over: HashMap<PeerId, Instant> = HashMap::new();
    let mut own_relays = ctx.shared.passed.subscribe();
    sleep(pace.first).await;
    loop {
        own_relays.mark_unchanged();
        look(&ctx, &mut held, &mut passed_over).await;
        tokio::select! {
            () = sleep(pace.every) => {}
            // One of the owner's relays answered: the others may not be needed any more, or are now.
            changed = own_relays.changed() => {
                if changed.is_err() {
                    return;
                }
            }
        }
    }
}

async fn look(ctx: &Ctx, held: &mut HashMap<PeerId, Instant>, passed_over: &mut HashMap<PeerId, Instant>) {
    let (handle, shared) = (&ctx.handle, &ctx.shared);
    if shared.live(|l| l.own.iter().any(|r| r.state == "ok")) {
        for (relay, _) in held.drain() {
            let_go(ctx, relay);
        }
        return;
    }
    passed_over.retain(|_, at| at.elapsed() < KEEP);
    // The ones held: still there, and still worth having?
    let known: Vec<(PeerId, Instant)> = held.iter().map(|(r, at)| (*r, *at)).collect();
    for (relay, asked) in known {
        if !handle.status.read(|s| s.reserved.contains(&relay)) {
            held.remove(&relay);
            let_go(ctx, relay);
        } else if asked.elapsed() >= KEEP {
            match ask_offer(handle, relay).await {
                Some(offer) if of_use(&offer) => {
                    shared.live(|l| l.offers.insert(relay, offer));
                    held.insert(relay, Instant::now());
                }
                _ => {
                    held.remove(&relay);
                    passed_over.insert(relay, Instant::now());
                    let_go(ctx, relay);
                }
            }
        }
    }
    // Whatever the owner chose counts too: a place is a place.
    if handle.status.read(|s| s.reserved.len()) >= WANTED {
        return;
    }
    for relay in handle.providers(relay_key(), Duration::from_secs(45)).await {
        let taken = handle.status.read(|s| s.reserved.contains(&relay));
        if relay == handle.peer_id || taken || passed_over.contains_key(&relay) {
            continue;
        }
        if try_one(ctx, relay).await {
            held.insert(relay, Instant::now());
            if handle.status.read(|s| s.reserved.len()) >= WANTED {
                return;
            }
        } else if passed_over.len() < 256 {
            passed_over.insert(relay, Instant::now());
        }
    }
}

/// Connects to a relay, asks what it allows and takes a place on it. Says whether it holds one.
async fn try_one(ctx: &Ctx, relay: PeerId) -> bool {
    let handle = &ctx.handle;
    if handle.dial_peer(relay, Duration::from_secs(30)).await.is_err() {
        return false;
    }
    let Some(offer) = ask_offer(handle, relay).await.filter(of_use) else { return false };
    // A place is asked for at an address, not only of an ID: the one it was just reached at. A relay reached through
    // another relay is no way in.
    let at = handle.status.addrs_of(&relay).into_iter().find(|a| relay_of(a).is_none());
    let Some(addr) = at else { return false };
    ctx.shared.live(|l| {
        l.community.insert(relay);
        l.offers.insert(relay, offer);
    });
    if handle.reserve(with_peer(&addr, relay), relay, Duration::from_secs(30)).await.is_ok() {
        ctx.shared.dirty.notify_one();
        return true;
    }
    let_go(ctx, relay);
    false
}

fn let_go(ctx: &Ctx, relay: PeerId) {
    ctx.handle.release(relay);
    ctx.shared.live(|l| {
        l.community.remove(&relay);
        l.offers.remove(&relay);
    });
    ctx.shared.dirty.notify_one();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Health;

    #[test]
    fn a_relay_that_offers_little_or_has_no_room_is_not_used() {
        let open = Offer { access: "open".into(), ..Offer::default() };
        assert!(of_use(&open), "no limits at all");
        assert!(of_use(&Offer { kbps: 4000, total_kbps: 8000, ..open.clone() }));
        assert!(!of_use(&Offer { kbps: 300, ..open.clone() }));
        assert!(!of_use(&Offer { kbps: 4000, total_kbps: 500, ..open.clone() }));
        assert!(!of_use(&Offer { access: "key".into(), ..open.clone() }));
        let doing = |state: &str| Some(Health { state: state.into(), load: 90 });
        assert!(of_use(&Offer { health: doing("busy"), ..open.clone() }));
        assert!(!of_use(&Offer { health: doing("full"), ..open }));
    }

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
