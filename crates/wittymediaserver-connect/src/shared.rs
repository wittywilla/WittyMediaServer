// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server's side of the helper keeps between its tasks: the list of devices, the waiting codes, the limits and
//! their counters, and the way to tell the server something.

use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use libp2p::PeerId;
use tokio::sync::{mpsc, oneshot, watch};
use wms_p2p::{
    Layers, TryLimit,
    control::{Attempt, Counters, EnrolAnswer, EnrolEvent, Event, HelperSettings, Join, Limits, OwnRelayState},
};

use crate::{node::Handle, wire::Offer};

/// Unix seconds now.
pub fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// The three counts of tries at an invite or a code: in all, for each key, and for each address.
pub struct Windows {
    all: TryLimit,
    key: TryLimit,
    address: TryLimit,
}

impl Windows {
    /// Windows for these limits.
    pub fn new(limits: &Limits) -> Windows {
        let minute = Duration::from_secs(60);
        Windows {
            all: TryLimit::new(limits.enrol_tries_all as usize, minute, 1),
            key: TryLimit::new(limits.enrol_tries_per_key as usize, minute, 512),
            address: TryLimit::new(limits.enrol_tries_per_address as usize, minute, 512),
        }
    }

    /// Counts one try and says whether it may go on. The narrowest limit is asked first, and a try it refuses goes no
    /// further: whoever is over their own share can't use up the share of every other key, or everyone's together. Making
    /// new keys costs nothing, so the address is what holds a stranger.
    pub fn allow(&self, key: &str, address: &str) -> bool {
        self.allow_from(address) && self.allow_key(key)
    }

    /// The first half of [`Windows::allow`], for when the key isn't known yet.
    pub fn allow_from(&self, address: &str) -> bool {
        address.is_empty() || self.address.allow(&try_key(address))
    }

    /// The second half.
    pub fn allow_key(&self, key: &str) -> bool {
        self.key.allow(key) && self.all.allow("all")
    }
}

/// What a try is counted under for an address: an IPv6 address by its /64, as one home is given a whole /64 to pick from.
pub fn try_key(address: &str) -> String {
    match address.parse::<IpAddr>() {
        Ok(IpAddr::V6(v6)) => {
            let mut segments = v6.segments();
            for s in &mut segments[4..] {
                *s = 0;
            }
            std::net::Ipv6Addr::from(segments).to_string()
        }
        Ok(ip) => ip.to_string(),
        Err(_) => address.to_owned(),
    }
}

/// What can change while the helper runs.
pub struct Live {
    /// The server's name.
    pub name: String,
    /// The server's ID.
    pub server_id: String,
    /// The port of the server's own listener.
    pub http_port: u16,
    /// Only listed devices may open streams.
    pub devices_only: bool,
    /// The most to send through relays altogether, in kilobits a second. 0 is no limit.
    pub relay_kbps: u32,
    /// Who may.
    pub devices: HashSet<String>,
    /// The codes waiting.
    pub joins: Vec<Join>,
    /// The enrol keys of the open invites.
    pub enrol_ids: Vec<String>,
    /// The rules.
    pub limits: Limits,
    /// The tries so far.
    pub windows: Arc<Windows>,
    /// Keys let in for a moment, for the connection test.
    pub temp: HashMap<PeerId, Instant>,
    /// Browsers the router was opened for.
    pub meetings: crate::streams::Meetings,
    /// Streams open now, for each device.
    pub streams: HashMap<PeerId, u32>,
    /// How each device was last connected.
    pub paths: HashMap<PeerId, &'static str>,
    /// What each relay said it allows.
    pub offers: HashMap<PeerId, Offer>,
    /// How registering with each of the owner's relays is going.
    pub own: Vec<OwnRelayState>,
    /// Relays that carry whole connections: the owner's own and the ones chosen.
    pub whole: HashSet<PeerId>,
    /// The port the node listens on.
    pub port: u16,
    /// When the node started.
    pub started: i64,
    /// The codes the address book has been told about.
    pub provided: HashSet<String>,
    /// Which routes are on.
    pub layers: Layers,
    /// A node made for tests: nothing of the public internet.
    pub local: bool,
    /// How the router's IPv6 firewall openings stand.
    pub pinholes: crate::pinholes::PinholeReport,
}

/// Shared by every task.
pub struct Shared {
    out: mpsc::UnboundedSender<Event>,
    /// The per-start secret the server knows the helper by.
    pub secret: String,
    live: Mutex<Live>,
    counters: Mutex<Counters>,
    /// Keeps what goes through relays to the limit.
    pub relay_pace: crate::forward::Pace,
    /// Counts up when the devices or the waiting codes change, for the registrations to hear.
    pub changed: watch::Sender<u64>,
    /// Poked when a count changed, so that the server hears of it soon.
    pub dirty: tokio::sync::Notify,
    pending: Mutex<HashMap<u64, oneshot::Sender<EnrolAnswer>>>,
    next_ref: AtomicU64,
    /// Each of the owner's relays' registrations: passes begun, the last one ended and how it went.
    passes: Mutex<Vec<Passes>>,
    /// Counts up when a registration ends, for whoever waits on [`Shared::register_now`].
    pub passed: watch::Sender<u64>,
    /// Counts up when someone waits on [`Shared::register_now`]: the registrations go at once, without settling.
    pub asked: watch::Sender<u64>,
}

/// How registering with one of the owner's relays has gone.
#[derive(Debug, Clone, Copy, Default)]
struct Passes {
    begun: u64,
    ended: u64,
    ok: bool,
}

impl Shared {
    /// A fresh shared state, telling the server through `out`.
    pub fn new(out: mpsc::UnboundedSender<Event>, secret: String) -> Arc<Shared> {
        let limits = Limits::STANDARD;
        Arc::new(Shared {
            out,
            secret,
            live: Mutex::new(Live {
                name: String::new(),
                server_id: String::new(),
                http_port: 0,
                devices_only: true,
                relay_kbps: 0,
                devices: HashSet::new(),
                joins: Vec::new(),
                enrol_ids: Vec::new(),
                limits,
                windows: Arc::new(Windows::new(&limits)),
                meetings: Default::default(),
                temp: HashMap::new(),
                streams: HashMap::new(),
                paths: HashMap::new(),
                offers: HashMap::new(),
                own: Vec::new(),
                whole: HashSet::new(),
                port: 0,
                started: now(),
                provided: HashSet::new(),
                layers: Layers::default(),
                local: false,
                pinholes: crate::pinholes::PinholeReport::default(),
            }),
            counters: Mutex::new(Counters::default()),
            relay_pace: crate::forward::Pace::default(),
            changed: watch::channel(0).0,
            dirty: tokio::sync::Notify::new(),
            pending: Mutex::new(HashMap::new()),
            next_ref: AtomicU64::new(1),
            passes: Mutex::new(Vec::new()),
            passed: watch::channel(0).0,
            asked: watch::channel(0).0,
        })
    }

    /// Reads or changes the live state.
    pub fn live<T>(&self, f: impl FnOnce(&mut Live) -> T) -> T {
        f(&mut self.live.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Counts something.
    pub fn count(&self, f: impl FnOnce(&mut Counters)) {
        f(&mut self.counters.lock().unwrap_or_else(PoisonError::into_inner));
        self.dirty.notify_one();
    }

    /// What was counted so far.
    pub fn counters(&self) -> Counters {
        *self.counters.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tells the server something.
    pub fn say(&self, event: Event) {
        let _ = self.out.send(event);
    }

    /// Tells the server something went wrong.
    pub fn fail(&self, message: &str, fatal: bool) {
        self.say(Event::Error(wms_p2p::control::Failure { message: message.to_owned(), fatal }));
    }

    /// Lets the registrations know the list changed.
    pub fn poke(&self) {
        self.changed.send_modify(|n| *n += 1);
    }

    /// Whether this device is on the list.
    pub fn listed(&self, peer: &PeerId) -> bool {
        self.live(|l| l.devices.contains(&peer.to_string()))
    }

    /// Whether this device may open HTTP streams: it is listed, or the list is off, or it was let in for a moment.
    pub fn may_connect(&self, peer: &PeerId) -> bool {
        self.live(|l| {
            let now = Instant::now();
            l.temp.retain(|_, until| *until > now);
            !l.devices_only || l.devices.contains(&peer.to_string()) || l.temp.contains_key(peer)
        })
    }

    /// Lets one key open streams for a little while: the connection test dials in as a device nobody enrolled.
    pub fn allow_briefly(&self, peer: PeerId, how_long: Duration) {
        self.live(|l| {
            if l.temp.len() < 8 {
                l.temp.insert(peer, Instant::now() + how_long);
            }
        });
    }

    /// Notes a device's connection path. The first one of a listed device is told to the server, and a change is counted.
    pub fn note_path(&self, peer: &PeerId, path: &'static str, listed: bool) {
        let was = self.live(|l| {
            if l.paths.len() > 4096 {
                l.paths.clear();
            }
            l.paths.insert(*peer, path)
        });
        match was {
            None if listed => self.attempt(Attempt {
                device: peer.to_string(),
                kind: "connect".into(),
                ok: true,
                path: path.into(),
                ..Attempt::default()
            }),
            Some(before) if before != path => self.count(|c| c.path_changes += 1),
            _ => {}
        }
    }

    /// Tells the server about a try at connecting.
    pub fn attempt(&self, mut attempt: Attempt) {
        attempt.at = now();
        attempt.count = 1;
        self.say(Event::Attempt(attempt));
    }

    /// Asks the server what to say to a device that showed an invite or a code, and waits for its answer.
    pub async fn ask_server(&self, mut event: EnrolEvent, wait: Duration) -> Option<EnrolAnswer> {
        let reference = self.next_ref.fetch_add(1, Ordering::Relaxed);
        event.reference = reference;
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap_or_else(PoisonError::into_inner).insert(reference, tx);
        self.say(Event::Enrol(event));
        let answer = tokio::time::timeout(wait, rx).await.ok().and_then(Result::ok);
        self.pending.lock().unwrap_or_else(PoisonError::into_inner).remove(&reference);
        answer
    }

    /// The server's answer to an `enrol` event.
    pub fn answered(&self, answer: EnrolAnswer) {
        let waiting = self.pending.lock().unwrap_or_else(PoisonError::into_inner).remove(&answer.reference);
        if let Some(tx) = waiting {
            let _ = tx.send(answer);
        }
    }

    /// Takes in the settings that can change without the node being made again.
    /// Returns the devices that may no longer connect: what they have open is to be closed.
    pub fn apply(&self, s: &HelperSettings) -> Vec<PeerId> {
        let (gone, new_invite) = self.live(|l| {
            let was: Vec<PeerId> =
                l.devices.iter().filter_map(|id| id.parse().ok()).chain(l.streams.keys().copied()).collect();
            let new_invite = s.enrol_ids.iter().any(|id| !l.enrol_ids.contains(id));
            l.name.clone_from(&s.name);
            l.server_id.clone_from(&s.id);
            l.http_port = s.http_port;
            l.devices_only = s.devices_only;
            l.relay_kbps = s.relay_kbps;
            l.layers = s.layers;
            l.devices = s.devices.iter().cloned().collect();
            l.joins.clone_from(&s.joins);
            l.enrol_ids.clone_from(&s.enrol_ids);
            if l.limits != s.limits {
                l.limits = s.limits;
                l.windows = Arc::new(Windows::new(&s.limits));
            }
            let now = Instant::now();
            let may = |peer: &PeerId| {
                !l.devices_only
                    || l.devices.contains(&peer.to_string())
                    || l.temp.get(peer).is_some_and(|until| *until > now)
            };
            (was.into_iter().filter(|peer| !may(peer)).collect(), new_invite)
        });
        if new_invite {
            // It may be opened the moment it is made: the relays hear of it without settling first.
            self.asked.send_modify(|n| *n += 1);
        }
        self.poke();
        gone
    }

    /// Starts the count of registrations afresh, for this many of the owner's relays.
    pub fn reset_passes(&self, relays: usize) {
        *self.passes.lock().unwrap_or_else(PoisonError::into_inner) = vec![Passes::default(); relays];
    }

    /// A registration with relay `index` begins. Returns its number.
    pub fn pass_begins(&self, index: usize) -> u64 {
        let mut passes = self.passes.lock().unwrap_or_else(PoisonError::into_inner);
        passes.get_mut(index).map_or(0, |p| {
            p.begun += 1;
            p.begun
        })
    }

    /// Registration number `pass` with relay `index` ended, and took or didn't.
    pub fn pass_ends(&self, index: usize, pass: u64, ok: bool) {
        if let Some(p) = self.passes.lock().unwrap_or_else(PoisonError::into_inner).get_mut(index) {
            p.ended = p.ended.max(pass);
            p.ok = ok;
        }
        self.passed.send_modify(|n| *n += 1);
    }

    /// Tells the owner's relays the list of devices as it is now, and waits until they have heard it, or `wait` is up.
    /// Says whether every one waited for took it: yes when there are none. A relay that doesn't hold this server's
    /// registration now isn't waited for while another one does: the device comes in through the one that works.
    /// This is what an invite's answer says as `relayReady`.
    pub async fn register_now(&self, wait: Duration) -> bool {
        let working: Vec<bool> = self.live(|l| l.own.iter().map(|o| o.state == "ok").collect());
        if working.is_empty() {
            return true;
        }
        let any = working.contains(&true);
        let need: Vec<bool> = working.iter().map(|w| *w || !any).collect();
        let after: Vec<u64> =
            self.passes.lock().unwrap_or_else(PoisonError::into_inner).iter().map(|p| p.begun).collect();
        let mut passed = self.passed.subscribe();
        self.asked.send_modify(|n| *n += 1);
        let settled = async {
            loop {
                let answer = {
                    let passes = self.passes.lock().unwrap_or_else(PoisonError::into_inner);
                    let mut ok = true;
                    let mut done = true;
                    for (i, needed) in need.iter().enumerate() {
                        let Some(p) = passes.get(i) else { continue };
                        if !needed {
                            continue;
                        }
                        if p.ended > after.get(i).copied().unwrap_or(0) {
                            ok &= p.ok;
                        } else {
                            done = false;
                        }
                    }
                    done.then_some(ok)
                };
                if let Some(ok) = answer {
                    return ok;
                }
                if passed.changed().await.is_err() {
                    return false;
                }
            }
        };
        tokio::time::timeout(wait, settled).await.unwrap_or(false)
    }

    /// What a registration lists: the devices, and the keys of open invitations and waiting codes.
    pub fn registration_list(&self) -> (Vec<String>, Vec<String>) {
        let at = now();
        self.live(|l| {
            let waiting = l.joins.iter().filter(|j| j.expires_at > at).map(|j| j.enrol_id.clone());
            let mut invites: Vec<String> = waiting.chain(l.enrol_ids.iter().cloned()).collect();
            invites.sort();
            invites.dedup();
            // The relay takes so many in all. Devices come first, but some room is always left for a new one.
            let room = l.limits.relay_devices as usize;
            let mut devices: Vec<String> = l.devices.iter().cloned().collect();
            devices.sort();
            devices.truncate(room.saturating_sub(invites.len().min(room / 4)));
            invites.truncate(room - devices.len());
            (devices, invites)
        })
    }
}

/// What a task that answers streams needs.
#[derive(Clone)]
pub struct Ctx {
    /// The shared state.
    pub shared: Arc<Shared>,
    /// The node.
    pub handle: Handle,
}

/// Counts a device's open streams, and gives its place back when it is dropped.
pub struct StreamGuard {
    shared: Arc<Shared>,
    peer: PeerId,
}

impl StreamGuard {
    /// Takes a place for this device, unless it holds as many as it may.
    pub fn take(shared: &Arc<Shared>, peer: PeerId) -> Option<StreamGuard> {
        let taken = shared.live(|l| {
            let max = l.limits.streams_per_device;
            let open = l.streams.entry(peer).or_insert(0);
            if *open >= max {
                false
            } else {
                *open += 1;
                true
            }
        });
        taken.then(|| StreamGuard { shared: shared.clone(), peer })
    }
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        self.shared.live(|l| {
            if let Some(open) = l.streams.get_mut(&self.peer) {
                *open = open.saturating_sub(1);
                if *open == 0 {
                    l.streams.remove(&self.peer);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ipv6_address_is_counted_by_its_network() {
        assert_eq!(try_key("2001:db8:1:2:aaaa:bbbb:cccc:dddd"), try_key("2001:db8:1:2::9"));
        assert_ne!(try_key("2001:db8:1:3::1"), try_key("2001:db8:1:2::1"));
        assert_eq!(try_key("203.0.113.9"), "203.0.113.9");
    }

    #[test]
    fn tries_are_held_to_the_limits() {
        let limits =
            Limits { enrol_tries_per_key: 2, enrol_tries_per_address: 4, enrol_tries_all: 100, ..Limits::STANDARD };
        let w = Windows::new(&limits);
        assert!(w.allow("a", "203.0.113.1") && w.allow("a", "203.0.113.1"));
        // A try the key refuses still counts against its address: the address is what holds a stranger.
        assert!(!w.allow("a", "203.0.113.1"), "a third from one key");
        assert!(w.allow("b", "203.0.113.1"), "another key from the same address, the address's fourth");
        assert!(!w.allow("c", "203.0.113.1"), "the address's fifth");
        assert!(w.allow("d", "203.0.113.2"));
    }

    #[test]
    fn a_device_holds_only_so_many_streams() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let shared = Shared::new(tx, "s".into());
        let peer = PeerId::random();
        let mut held = Vec::new();
        for _ in 0..48 {
            held.push(StreamGuard::take(&shared, peer).expect("room"));
        }
        assert!(StreamGuard::take(&shared, peer).is_none(), "the 49th");
        drop(held.pop());
        assert!(StreamGuard::take(&shared, peer).is_some(), "a place came free");
        assert!(StreamGuard::take(&shared, PeerId::random()).is_some(), "another device has its own");
    }

    #[test]
    fn who_may_connect() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let shared = Shared::new(tx, "s".into());
        let (listed, stranger) = (PeerId::random(), PeerId::random());
        shared.live(|l| l.devices.insert(listed.to_string()));
        assert!(shared.may_connect(&listed) && !shared.may_connect(&stranger));
        shared.allow_briefly(stranger, Duration::from_secs(60));
        assert!(shared.may_connect(&stranger));
        shared.live(|l| l.devices_only = false);
        assert!(shared.may_connect(&PeerId::random()));
    }
}
