// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Registering with the owner's WittyRelays: each tells this server's place and list of devices, now and every few
//! minutes, and soon after the list changes. A relay that is slow or gone holds up none of the others.

use std::time::Duration;

use libp2p::{Multiaddr, PeerId, StreamProtocol, multiaddr::Protocol};
use tokio::time::{Instant, sleep, sleep_until};

use crate::{
    frame::{REGISTER, SMALL, read_message, write_message},
    node::Handle,
    shared::Shared,
    wire::{Offer, PROTO_REGISTER, RegisterRequest, RegisterResponse},
};

/// How often a registration is renewed; the relay forgets one after its own time to live.
pub const RENEW: Duration = Duration::from_secs(300);
/// How soon a registration the relay didn't take is tried again, when it doesn't say.
pub const RETRY: Duration = Duration::from_secs(65);
/// How soon a relay that couldn't be reached is tried again the first time; each try after waits twice as long.
pub const UNREACHABLE_FIRST: Duration = Duration::from_secs(2);
/// The longest between tries of a relay that can't be reached, so it is used again soon after it comes back.
pub const UNREACHABLE_MOST: Duration = Duration::from_secs(30);
/// How long a change to the list waits for more before the relays are told.
pub const SETTLE: Duration = Duration::from_millis(1500);

/// Reads a relay's address as the owner pastes it: a multiaddress ending in `/p2p/` and the relay's ID, or the same
/// with `wittyrelay://` before it. Returns the address and the relay's ID.
pub fn parse_relay_addr(text: &str) -> Result<(Multiaddr, PeerId), &'static str> {
    let text = text.trim();
    let text = text.strip_prefix("wittyrelay://").unwrap_or(text);
    if text.len() > 300 {
        return Err("that is too long to be a relay's address");
    }
    let addr: Multiaddr = text.parse().map_err(
        |_| "that isn't a relay's address: it looks like /dns4/relay.example.com/udp/4001/quic-v1/p2p/12D3KooW...",
    )?;
    let mut id = None;
    let mut rest = Multiaddr::empty();
    for p in addr.iter() {
        match p {
            Protocol::P2p(peer) => id = Some(peer),
            other => rest.push(other),
        }
    }
    let (Some(id), true) = (id, rest.iter().next().is_some()) else {
        return Err("that address doesn't end in /p2p/ and the relay's ID");
    };
    if wms_p2p::identity::check_id(&id.to_string()).is_err() {
        return Err("that address doesn't end in a relay's ID");
    }
    Ok((addr, id))
}

/// A WittyRelay of the owner's, as its code says it.
pub struct OwnRelay {
    /// Its ID.
    pub id: PeerId,
    /// Every way to reach it, QUIC first.
    pub at: Vec<Multiaddr>,
    /// What lets this server in. Secret.
    pub key: String,
}

/// Reads a relay code. Why it can't be read is said in words for the person.
pub fn read_code(text: &str) -> Result<OwnRelay, String> {
    let code = wittyrelay::code::RelayCode::read(text).map_err(|e| e.to_string())?;
    let damaged = || wittyrelay::code::Bad::Damaged.to_string();
    let id = code.id().parse().map_err(|_| damaged())?;
    let at: Vec<Multiaddr> = code.addrs().iter().filter_map(|a| a.parse().ok()).collect();
    if at.is_empty() {
        return Err(damaged());
    }
    Ok(OwnRelay { id, at, key: code.access() })
}

/// How a pass went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pass {
    /// The relay took the list and gave a place.
    pub ok: bool,
    /// `""`, or why not: `key`, `off`, `bad`, `full`, `busy`, `unreachable`, `place` or `setting`.
    pub reason: String,
    /// What a busy relay asked for.
    pub retry_after: Duration,
}

/// The pause before a lost place is asked for again. Short: devices are waiting for it.
const LOST: Duration = Duration::from_millis(200);

/// How long to wait after a pass for the next one.
pub fn next_wait(pass: &Pass, unreachable_before: Option<Duration>) -> Duration {
    match pass.reason.as_str() {
        "" => RENEW,
        "busy" => {
            if pass.retry_after.is_zero() {
                RETRY
            } else {
                pass.retry_after.clamp(Duration::from_secs(5), Duration::from_secs(600))
            }
        }
        "unreachable" => unreachable_before.map_or(UNREACHABLE_FIRST, |d| (d * 2).min(UNREACHABLE_MOST)),
        "full" | "place" => RETRY,
        _ => RENEW,
    }
}

/// What only someone changing something helps: asking again sooner uses up the relay's patience.
fn stuck(reason: &str) -> bool {
    matches!(reason, "key" | "off" | "bad" | "setting")
}

/// Registers with one relay once.
async fn register_once(shared: &Shared, handle: &Handle, index: usize, own: &mut OwnRelay) -> Pass {
    let relay = own.id;
    let set = |state: &str, error: &str| {
        shared.live(|l| {
            if let Some(own) = l.own.get_mut(index) {
                own.state = state.into();
                own.error = error.into();
            }
        });
        handle.status.changed.notify_one();
    };
    let pass = |reason: &str| Pass { ok: reason.is_empty(), reason: reason.into(), retry_after: Duration::ZERO };
    let mut dialled = crate::client::dial_relay(handle, relay, &own.at, Duration::from_secs(12)).await;
    if dialled.is_err() {
        // A friend's server at home gets another address now and then: the public address book knows the new one.
        let mut found = handle.find_peer(relay, Duration::from_secs(20)).await;
        found.retain(|a| crate::node::relay_of(a).is_none() && !own.at.contains(a));
        if !found.is_empty() && crate::client::dial_relay(handle, relay, &found, Duration::from_secs(12)).await.is_ok()
        {
            found.append(&mut own.at);
            found.truncate(12);
            own.at = found;
            dialled = Ok(());
        }
    }
    if let Err(e) = dialled {
        shared.count(|c| {
            c.registrations += 1;
            c.registrations_failed += 1;
        });
        set("fail", &format!("The relay couldn't be reached: {e}."));
        return pass("unreachable");
    }
    let name = shared.live(|l| l.name.clone());
    let (devices, invites) = shared.registration_list();
    let request = RegisterRequest { v: 1, key: own.key.clone(), name, devices, invites };
    let mut control = handle.control.clone();
    let talk = async {
        let mut stream = control
            .open_stream(relay, StreamProtocol::new(PROTO_REGISTER))
            .await
            .map_err(|_| "that is a relay, but not a WittyRelay (it doesn't take registrations)".to_owned())?;
        write_message(&mut stream, &request, REGISTER).await.map_err(|e| e.to_string())?;
        read_message::<_, RegisterResponse>(&mut stream, SMALL).await.map_err(|_| "the relay didn't answer".to_owned())
    };
    shared.count(|c| c.registrations += 1);
    let response = match tokio::time::timeout(Duration::from_secs(20), talk).await {
        Ok(Ok(r)) => r,
        Ok(Err(words)) => {
            shared.count(|c| c.registrations_failed += 1);
            set("fail", &words);
            return pass("unreachable");
        }
        Err(_) => {
            shared.count(|c| c.registrations_failed += 1);
            set("fail", "the relay didn't answer");
            return pass("unreachable");
        }
    };
    if !response.ok {
        shared.count(|c| c.registrations_failed += 1);
        let why = if response.reason.is_empty() || response.reason == "unreachable" {
            "bad".to_owned()
        } else {
            response.reason.clone()
        };
        let words =
            if response.error.is_empty() { format!("The relay said no ({why}).") } else { response.error.clone() };
        set("fail", &words);
        return Pass { ok: false, reason: why, retry_after: Duration::from_secs(response.retry_after_sec) };
    }
    let offer: Offer = response.offer.cleaned();
    shared.live(|l| {
        l.whole.insert(relay);
        l.offers.insert(relay, offer);
    });
    // A place on it, asked for here rather than left to the search for relays, which only starts once other computers
    // have said this one can't be reached: with few of them about, that may never happen.
    match handle.reserve(own.at[0].clone(), relay, Duration::from_secs(30)).await {
        Ok(()) => {
            set("ok", "");
            pass("")
        }
        Err(e) => {
            shared.count(|c| c.registrations_failed += 1);
            set("fail", &format!("Registered, but the relay gave no place: {e}."));
            pass("place")
        }
    }
}

/// Keeps one relay registered, until the task is stopped.
pub async fn keep_registered(shared: std::sync::Arc<Shared>, handle: Handle, index: usize, code: String) {
    let mut own = match read_code(&code) {
        Ok(found) => found,
        Err(words) => {
            shared.live(|l| {
                if let Some(own) = l.own.get_mut(index) {
                    own.state = "fail".into();
                    own.error = words;
                }
            });
            handle.status.changed.notify_one();
            // Nobody waits for a relay that can't be read.
            shared.pass_ends(index, u64::MAX, false);
            return;
        }
    };
    let relay = own.id;
    let mut changes = shared.changed.subscribe();
    let mut asked = shared.asked.subscribe();
    let mut unreachable_before: Option<Duration> = None;
    loop {
        asked.mark_unchanged();
        let number = shared.pass_begins(index);
        let pass = register_once(&shared, &handle, index, &mut own).await;
        shared.pass_ends(index, number, pass.ok);
        let wait = next_wait(&pass, unreachable_before);
        unreachable_before = (pass.reason == "unreachable").then_some(wait);
        let last_reason = pass.reason.clone();
        let due = Instant::now() + wait;
        // Someone asked while that pass was going: the list they want heard may have come after it.
        if asked.has_changed().unwrap_or(false) && !stuck(&last_reason) {
            continue;
        }
        loop {
            let lost = handle.status.lost.notified();
            tokio::pin!(lost);
            lost.as_mut().enable();
            // The relay stopped, or this computer slept or changed network: the place is asked for again at once.
            if pass.ok && !handle.status.read(|s| s.reserved.contains(&relay)) {
                sleep(LOST).await;
                break;
            }
            tokio::select! {
                () = sleep_until(due) => break,
                () = &mut lost => continue,
                // Someone waits for the relays to hear the list: no settling.
                changed = asked.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    if stuck(&last_reason) {
                        continue;
                    }
                    break;
                }
                changed = changes.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    // A new list changes nothing for a relay that can't take this server until something changes on
                    // one side or the other, or one that said when to come back.
                    if stuck(&last_reason) || last_reason == "busy" {
                        continue;
                    }
                    tokio::select! {
                        () = sleep(SETTLE) => {}
                        _ = asked.changed() => {}
                    }
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id() -> String {
        libp2p::identity::Keypair::ed25519_from_bytes([7; 32]).expect("key").public().to_peer_id().to_string()
    }

    #[test]
    fn a_relay_address_is_read_as_pasted() {
        let text = format!("/dns4/relay.example.com/udp/4001/quic-v1/p2p/{}", id());
        assert!(parse_relay_addr(&text).is_ok());
        assert!(parse_relay_addr(&format!("  wittyrelay://{text} ")).is_ok());
        assert!(parse_relay_addr("/dns4/relay.example.com/udp/4001/quic-v1").is_err(), "no ID");
        assert!(parse_relay_addr(&format!("/p2p/{}", id())).is_err(), "no place to dial");
        assert!(parse_relay_addr("not an address").is_err());
        assert!(parse_relay_addr(&"a".repeat(400)).is_err());
    }

    #[test]
    fn the_next_try_waits_as_the_relay_asks() {
        let pass = |reason: &str, after: u64| Pass {
            ok: reason.is_empty(),
            reason: reason.into(),
            retry_after: Duration::from_secs(after),
        };
        assert_eq!(next_wait(&pass("", 0), None), RENEW);
        assert_eq!(next_wait(&pass("busy", 0), None), RETRY);
        assert_eq!(next_wait(&pass("busy", 1), None), Duration::from_secs(5));
        assert_eq!(next_wait(&pass("busy", 99_999), None), Duration::from_secs(600));
        assert_eq!(next_wait(&pass("unreachable", 0), None), UNREACHABLE_FIRST);
        assert_eq!(next_wait(&pass("unreachable", 0), Some(Duration::from_secs(8))), Duration::from_secs(16));
        assert_eq!(next_wait(&pass("unreachable", 0), Some(Duration::from_secs(20))), UNREACHABLE_MOST);
        assert_eq!(next_wait(&pass("full", 0), None), RETRY);
        assert_eq!(next_wait(&pass("key", 0), None), RENEW);
    }
}
