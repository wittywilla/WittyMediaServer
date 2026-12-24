// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The service: what the server decides about private connections, over the database and the helper.
//!
//! It is idle while the owner has peer to peer off: no helper runs, no secret exists, nothing is listened on. Turning it
//! on starts the helper, gives it a fresh secret on its standard input and its settings as the first command, and from
//! then on every change to the list of devices, the open invites or the waiting codes is told to it again.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, OnceLock, PoisonError, RwLock,
        atomic::{AtomicI64, AtomicU16, AtomicU64, Ordering},
    },
    time::Duration,
};

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use wms_db::Db;
use wms_db::rusqlite::params;

use crate::{
    Error, codes,
    control::{
        Ask, Attempt, Command, Counters, EnrolAnswer, EnrolEvent, Event, HelperSettings, Join, Limits, State, TestStep,
        Tested,
    },
    describe::{self, Check, Verdict},
    helper::{Helper, Run},
    history::History,
    identity::{self, Seed},
    invites::{self, Invite},
    now,
    settings::{self, Layers, OwnRelay, Settings},
    store::{self, Device},
    tries::TryLimit,
};

pub use store::{DEVICES_ALL, DEVICES_EACH};

/// How many HTTP streams one device may hold open.
pub const STREAMS_PER_DEVICE: u32 = Limits::STANDARD.streams_per_device;

/// How often a device's last connection is written down at most, in seconds.
const SEEN_EVERY: i64 = 60;

/// What the server does with a request that says it came through the helper for this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admit {
    /// The device is on the list.
    Listed,
    /// It isn't, and the owner lets any device reach the sign-in page.
    Open,
    /// It isn't on the list, and only listed devices may connect.
    NotListed,
    /// Peer to peer isn't running, so nobody comes this way.
    Off,
}

/// The server's counts, merged with what the helper reported.
pub type Counts = Counters;

/// A device on the list, with how it is connected now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceView {
    /// The device.
    pub device: Device,
    /// It belongs to whoever asked.
    pub mine: bool,
    /// Requests get through now.
    pub connected: bool,
    /// How: `local`, `direct` or `relayed`.
    pub path: String,
    /// The same, always said: `local`, `direct`, `relayed`, `trying` or `offline`.
    pub way: &'static str,
    /// It has never made a request, so it is waiting.
    pub pending: bool,
    /// Why not, when there is something to say.
    pub why: String,
}

/// What a person can see of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    /// The server's connection ID.
    pub server_id: String,
    /// Where it was last reachable.
    pub addrs: Vec<String>,
    /// The choices in force.
    pub settings: Settings,
}

/// How things are, for the page that is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// The helper runs.
    pub running: bool,
    /// The server's connection ID, while it runs.
    pub server_id: String,
    /// Where the server was last reachable.
    pub addrs: Vec<String>,
    /// What the helper reported.
    pub state: State,
    /// What the node has done.
    pub counters: Counts,
    /// What went wrong last, when something did.
    pub error: String,
    /// One line for each thing a device away from home needs.
    pub checks: Vec<Check>,
    /// The answer in one line, while it runs.
    pub verdict: Option<Verdict>,
}

/// A code that was typed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer {
    /// How long it waits for its device, in seconds.
    pub expires_in_secs: i64,
}

/// One of the owner's WittyRelays, and how it is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayView {
    /// The relay, read from its code.
    pub relay: OwnRelay,
    /// `ok`, `fail`, `wait`, or `off` while private connections are.
    pub state: String,
    /// Why it doesn't work.
    pub error: String,
    /// What it allows, in words.
    pub allows: String,
}

/// Changes to the settings. What's `None` stays.
#[derive(Debug, Clone, Default)]
pub struct SettingsChange {
    /// See [`Settings::enabled`].
    pub enabled: Option<bool>,
    /// See [`Settings::port`]. 0 keeps the one chosen.
    pub port: Option<u16>,
    /// See [`Settings::layers`].
    pub layers: Option<Layers>,
    /// See [`Settings::devices_only`].
    pub devices_only: Option<bool>,
    /// See [`Settings::relay_kbps`].
    pub relay_kbps: Option<u32>,
    /// See [`Settings::relay_on`].
    pub relay_on: Option<bool>,
    /// See [`Settings::static_relays`].
    pub static_relays: Option<Vec<String>>,
    /// See [`Settings::share_kbps`].
    pub share_kbps: Option<u32>,
    /// See [`Settings::share_max_height`].
    pub share_max_height: Option<u32>,
    /// The owner read what turning it on, or letting any device in, risks.
    pub accept: bool,
}

/// What a change came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    /// The settings now.
    pub settings: Settings,
    /// Why the helper couldn't be brought in line with them, when it couldn't.
    pub error: Option<String>,
}

/// What exists only while the helper runs.
#[derive(Default)]
struct Runtime {
    run: Option<Box<dyn Run>>,
    /// Proves a request came from the helper. Made at each start, kept only here.
    secret: Option<String>,
    /// The choices the helper was last told.
    settings: Option<Settings>,
    server_id: String,
    addrs: Vec<String>,
    state: State,
    counters: Counters,
    error: String,
    ready: bool,
    /// When this run started, in Unix seconds.
    started_at: i64,
    /// The tests that wait for the helper's answer, by their `ref`. Dropped with the run, which
    /// ends their waits.
    waiting: HashMap<u64, tokio::sync::oneshot::Sender<Tested>>,
}

/// How long after its last try a device that isn't through counts as still trying.
const TRYING: i64 = 60;

/// Why a device goes through a relay, for the person.
fn relayed_why(cap_kbps: u32) -> String {
    let mut words =
        "Its network and this one don't allow a straight connection, so it goes through a relay.".to_owned();
    if cap_kbps > 0 {
        words.push_str(&format!(" This server sends at most {} Mbit/s that way.", f64::from(cap_kbps) / 1000.0));
    }
    words
}

/// How long the connection test may take.
const TEST_WAIT: Duration = Duration::from_secs(90);
/// How long a relay that was just added has to give this server a place.
const RELAY_WAIT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 25 });

struct Cached {
    device: Device,
    /// When the last connection was written to the database.
    saved: i64,
}

struct Inner {
    db: Db,
    helper: Arc<dyn Helper>,
    /// One change of the helper at a time.
    gate: tokio::sync::Mutex<()>,
    run: Mutex<Runtime>,
    devices: RwLock<HashMap<String, Cached>>,
    /// When the server's key was made, or 0 while it has none.
    key_made: AtomicI64,
    history: Mutex<History>,
    name: Mutex<String>,
    /// The port the machine's setting forces, or 0.
    port_override: AtomicU16,
    /// The port the server's own HTTP listener is on, which the helper forwards to.
    http_port: AtomicU16,
    pair_tries: TryLimit,
    enrol_all: TryLimit,
    enrol_peer: TryLimit,
    enrol_addr: TryLimit,
    /// The `ref` of the next test.
    refs: AtomicU64,
    enrols: AtomicU64,
    enrols_refused: AtomicU64,
    refused_not_listed: AtomicU64,
    /// Makes the code that signs in a device an invite put on the list.
    sign_in: OnceLock<SignInCode>,
}

/// Makes a code that signs one device in as an account, for whoever invited it: the account, who made the invite, and the
/// connection ID of the device, the only one the code works for.
/// `None` when it can't, which leaves the device on the list to sign in by itself.
pub type SignInCode = Arc<dyn Fn(i64, i64, &str) -> Option<String> + Send + Sync>;

/// Private connections, over the server's database and its helper. Cloning it is cheap.
#[derive(Clone)]
pub struct Service {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Service {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Service").field("running", &self.running()).finish_non_exhaustive()
    }
}

fn stopped() -> Error {
    Error::Helper("The connection helper stopped before it answered.".into())
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Service {
    /// The service over an open database. Brings the area's tables up to date and reads the device list. Nothing is
    /// started: [`Service::resume`] does that, when the owner has it on.
    pub async fn start(db: Db, helper: Arc<dyn Helper>) -> Result<Service, Error> {
        db.area(crate::area()).await?;
        let listed = db.read(store::devices).await?;
        let key_made = db.read(store::key_made).await?;
        let minute = Duration::from_secs(60);
        let inner = Inner {
            db,
            helper,
            gate: tokio::sync::Mutex::new(()),
            run: Mutex::new(Runtime::default()),
            devices: RwLock::new(
                listed.into_iter().map(|d| (d.id.clone(), Cached { saved: d.last_seen, device: d })).collect(),
            ),
            key_made: AtomicI64::new(key_made),
            history: Mutex::new(History::default()),
            name: Mutex::new(String::new()),
            port_override: AtomicU16::new(0),
            http_port: AtomicU16::new(0),
            // Each invite or code is a way in that waits fifteen minutes, so an account only makes so many.
            pair_tries: TryLimit::new(10, Duration::from_secs(600), 4096),
            enrol_all: TryLimit::new(Limits::STANDARD.enrol_tries_all as usize, minute, 1),
            enrol_peer: TryLimit::new(Limits::STANDARD.enrol_tries_per_key as usize, minute, 512),
            enrol_addr: TryLimit::new(Limits::STANDARD.enrol_tries_per_address as usize, minute, 512),
            refs: AtomicU64::new(0),
            enrols: AtomicU64::new(0),
            enrols_refused: AtomicU64::new(0),
            refused_not_listed: AtomicU64::new(0),
            sign_in: OnceLock::new(),
        };
        Ok(Service { inner: Arc::new(inner) })
    }

    /// Where the codes come from that sign in the devices invites put on the list. Set once, as the server starts.
    pub fn signs_in_with(&self, codes: SignInCode) {
        let _ = self.inner.sign_in.set(codes);
    }

    /// A port set on the machine (the one a container publishes) wins over the one chosen here, and isn't saved.
    pub fn set_port_override(&self, port: u16) {
        self.inner.port_override.store(port, Ordering::Relaxed);
    }

    /// The port the server's own HTTP listener is on: where the helper forwards each device's stream.
    pub fn set_http_port(&self, port: u16) {
        self.inner.http_port.store(port, Ordering::Relaxed);
    }

    /// Starts the helper if the saved settings ask for it. Does nothing, and costs nothing, while it's off.
    pub async fn resume(&self, server_name: &str) {
        if let Err(error) = self.apply(server_name).await {
            tracing::warn!(target: "p2p", %error, "peer-to-peer connections could not start");
        }
    }

    /// Stops the helper, as the server stops.
    pub fn shutdown(&self) {
        self.stop_now();
    }

    /// Whether the helper runs.
    pub fn running(&self) -> bool {
        lock(&self.inner.run).run.is_some()
    }

    // ---------------------------------------------------------------- the helper

    fn stop_now(&self) {
        let mut rt = lock(&self.inner.run);
        if let Some(mut run) = rt.run.take() {
            run.stop();
        }
        *rt = Runtime::default();
    }

    /// Stops the helper and starts it again. Whoever is connected from away connects again by themselves.
    pub async fn restart(&self, server_name: &str) -> Result<(), Error> {
        let _one_at_a_time = self.inner.gate.lock().await;
        *lock(&self.inner.name) = server_name.to_owned();
        self.stop_now();
        self.apply_now().await
    }

    pub(crate) fn db(&self) -> &Db {
        &self.inner.db
    }

    /// Whether the helper runs, and what it last said of itself.
    pub(crate) fn reported(&self) -> (bool, State) {
        let rt = lock(&self.inner.run);
        (rt.run.is_some(), rt.state.clone())
    }

    pub(crate) fn addrs(&self) -> Vec<String> {
        lock(&self.inner.run).addrs.clone()
    }

    /// Makes the helper match the saved settings: started and told, or stopped.
    pub async fn apply(&self, server_name: &str) -> Result<(), Error> {
        let _one_at_a_time = self.inner.gate.lock().await;
        *lock(&self.inner.name) = server_name.to_owned();
        self.apply_now().await
    }

    /// Tells a running helper what changed: the devices, the invites, the codes. Does nothing while it's off.
    pub(crate) async fn refresh(&self) {
        if !self.running() {
            return;
        }
        let _one_at_a_time = self.inner.gate.lock().await;
        if let Err(error) = self.apply_now().await {
            tracing::warn!(target: "p2p", %error, "the connection helper couldn't be told what changed");
        }
    }

    async fn apply_now(&self) -> Result<(), Error> {
        let mut settings = self.settings().await?;
        if !settings.enabled {
            self.stop_now();
            return Ok(());
        }
        let seed = self.seed().await?;
        let forced = self.inner.port_override.load(Ordering::Relaxed);
        if settings.port == 0 {
            settings.port = self.choose_port()?;
            let saved = settings.clone();
            self.inner.db.write(move |tx| saved.write(tx)).await?;
        }
        let name = lock(&self.inner.name).clone();
        let command = self.command(&settings, &seed, &name, if forced > 0 { forced } else { settings.port }).await?;
        let mut rt = lock(&self.inner.run);
        if rt.run.is_none() {
            let secret = invites::token(32).map_err(|e| Error::Crypto(e.to_string()))?;
            match self.inner.helper.start(&secret) {
                Ok(run) => {
                    *rt = Runtime { run: Some(run), secret: Some(secret), started_at: now(), ..Runtime::default() };
                }
                Err(error) => {
                    rt.error = error.to_string();
                    return Err(error);
                }
            }
        }
        rt.server_id = seed.id();
        rt.settings = Some(settings);
        let sent = match rt.run.as_mut() {
            Some(run) => run.send(&command),
            None => Ok(()),
        };
        if let Err(error) = sent {
            rt.error = error.to_string();
            drop(rt);
            self.stop_now();
            return Err(error);
        }
        Ok(())
    }

    /// A port that is free for both UDP and TCP, for the first time peer to peer is turned on.
    fn choose_port(&self) -> Result<u16, Error> {
        for _ in 0..40 {
            let mut b = [0_u8; 2];
            getrandom::fill(&mut b).map_err(|e| Error::Crypto(e.to_string()))?;
            let port = 20_000 + u16::from_be_bytes(b) % 40_000;
            if self.inner.helper.port_free(port) {
                return Ok(port);
            }
        }
        Err(Error::Helper("No free port was found.".into()))
    }

    async fn command(&self, settings: &Settings, seed: &Seed, name: &str, port: u16) -> Result<Command, Error> {
        let at = now();
        let chosen = settings.clone();
        let (enrol_ids, joins, relay) = self
            .inner
            .db
            .read(move |c| {
                Ok::<_, Error>((
                    store::invite_enrol_ids(c, at)?,
                    store::joins_live(c, at)?,
                    crate::relay::told(c, &chosen)?,
                ))
            })
            .await?;
        let mut devices: Vec<String> =
            self.inner.devices.read().unwrap_or_else(PoisonError::into_inner).keys().cloned().collect();
        devices.sort();
        let joins = joins
            .into_iter()
            .map(|j| Join {
                enrol_id: codes::unhex(&j.find).map(|f| identity::join_enrol_id(&f)).unwrap_or_default(),
                find: j.find,
                proof: j.proof,
                expires_at: j.expires_at,
            })
            .collect();
        Ok(Command::Settings(Box::new(HelperSettings {
            key: seed.text(),
            id: seed.id(),
            name: name.to_owned(),
            port,
            http_port: self.inner.http_port.load(Ordering::Relaxed),
            layers: settings.layers,
            devices_only: settings.devices_only,
            relay_kbps: settings.relay_kbps,
            relay,
            static_relays: settings.static_relays.clone(),
            own_relays: settings.own_relays.clone(),
            devices,
            enrol_ids,
            joins,
            limits: Limits::STANDARD,
        })))
    }

    /// Sends the helper a command, when one runs.
    fn tell(&self, command: &Command) {
        let mut rt = lock(&self.inner.run);
        if let Some(run) = rt.run.as_mut()
            && let Err(error) = run.send(command)
        {
            tracing::warn!(target: "p2p", %error, "the connection helper couldn't be told");
        }
    }

    /// Puts a waiter in and asks the helper for a test with the same `ref`. Errors when peer to peer is off, or when a
    /// test is already going.
    fn ask_test(&self, waiter: tokio::sync::oneshot::Sender<Tested>) -> Result<u64, Error> {
        let reference = self.inner.refs.fetch_add(1, Ordering::Relaxed) + 1;
        let mut rt = lock(&self.inner.run);
        if rt.run.is_none() {
            return Err(Error::Off);
        }
        if !rt.waiting.is_empty() {
            return Err(Error::Busy {
                words: "A connection test is already running. Wait for it to finish.".into(),
                wait: Duration::from_secs(10),
            });
        }
        rt.waiting.insert(reference, waiter);
        let sent = match rt.run.as_mut() {
            Some(run) => run.send(&Command::Test(Ask { reference })),
            None => Err(Error::Off),
        };
        if let Err(error) = sent {
            rt.waiting.remove(&reference);
            return Err(error);
        }
        Ok(reference)
    }

    fn forget(&self, reference: u64) {
        lock(&self.inner.run).waiting.remove(&reference);
    }

    /// Runs the connection test: the helper makes a second node and connects to this server the way a device away
    /// from home would. Only one at a time. Gives the steps, in order.
    pub async fn connection_test(&self) -> Result<Vec<TestStep>, Error> {
        self.connection_test_within(TEST_WAIT).await
    }

    async fn connection_test_within(&self, within: Duration) -> Result<Vec<TestStep>, Error> {
        let (sender, answer) = tokio::sync::oneshot::channel();
        let reference = self.ask_test(sender)?;
        match tokio::time::timeout(within, answer).await {
            Ok(Ok(tested)) => Ok(tested.steps),
            Ok(Err(_)) => Err(stopped()),
            Err(_) => {
                self.forget(reference);
                Err(Error::Helper("The connection test didn't finish in time. Try it again in a moment.".into()))
            }
        }
    }

    /// The computer changed network: the helper looks again for routes.
    pub fn network_changed(&self) {
        self.tell(&Command::NetworkChanged);
    }

    /// Asks the helper to report its addresses now.
    pub fn ask_addrs(&self) {
        self.tell(&Command::Addrs);
    }

    // ---------------------------------------------------------------- what the helper says

    /// What the helper wrote. Anything that comes when it isn't running is a stale line from a run that has ended.
    pub async fn event(&self, event: Event) {
        if !self.running() {
            return;
        }
        match event {
            Event::Ready(ready) => {
                let mut rt = lock(&self.inner.run);
                if ready.id != rt.server_id {
                    rt.error = "The connection helper runs with another key than the server's.".into();
                    tracing::error!(target: "p2p", "the connection helper reported an ID that isn't the server's");
                } else {
                    rt.ready = true;
                    rt.error.clear();
                }
            }
            Event::State(state) => lock(&self.inner.run).state = *state,
            Event::Addrs(a) => lock(&self.inner.run).addrs = a.addrs,
            Event::Counters(c) => lock(&self.inner.run).counters = c,
            // The answer to the owner's connection test goes to whoever waits for it. One nobody waits for any
            // more (it timed out) is dropped.
            Event::Tested(t) => {
                let waiter = lock(&self.inner.run).waiting.remove(&t.reference);
                if let Some(waiter) = waiter {
                    let _ = waiter.send(t);
                }
            }
            Event::RelayJoined(j) => self.relay_joined(j.code, j.server).await,
            Event::Attempt(a) => lock(&self.inner.history).note(a, now()),
            Event::Error(failure) => {
                tracing::warn!(target: "p2p", fatal = failure.fatal, message = %failure.message, "the connection helper reported a problem");
                lock(&self.inner.run).error = failure.message;
            }
            Event::Enrol(e) => {
                let answer = self.enrol(e).await;
                // The new list first: the helper tells the owner's relays about the device before it answers it
                // (`relayReady`), and it reads its input in order.
                if answer.ok {
                    self.refresh().await;
                    self.tell(&Command::Enrol(answer));
                } else {
                    self.tell(&Command::Enrol(answer));
                    self.refresh().await;
                }
            }
        }
    }

    fn note(&self, attempt: Attempt) {
        lock(&self.inner.history).note(attempt, now());
    }

    /// Answers a device that showed an invite or a code: the one thing a device that isn't on the list may do.
    async fn enrol(&self, e: EnrolEvent) -> EnrolAnswer {
        let (name, server_id, addrs) = {
            let rt = lock(&self.inner.run);
            (lock(&self.inner.name).clone(), rt.server_id.clone(), rt.addrs.clone())
        };
        let device_name = store::clean_name(&e.name, 60);
        let refuse = |reason: &str, words: &str, device: &str| {
            self.inner.enrols_refused.fetch_add(1, Ordering::Relaxed);
            tracing::info!(target: "p2p", device = identity::short(device), why = reason, from = %e.from, "a peer-to-peer invite was refused");
            self.note(Attempt {
                device: device.to_owned(),
                name: device_name.clone(),
                kind: e.kind.clone(),
                step: "sign-in".into(),
                code: reason.to_owned(),
                reason: words.to_owned(),
                ..Attempt::default()
            });
            EnrolAnswer {
                reference: e.reference,
                ok: false,
                reason: reason.to_owned(),
                error: words.to_owned(),
                code: String::new(),
                server_name: String::new(),
                addrs: Vec::new(),
            }
        };
        let Ok(shown_by) = identity::check_id(&e.id) else {
            return refuse("wrong", "That isn't a device's connection ID.", &e.id);
        };
        let allowed = (e.from.is_empty() || self.inner.enrol_addr.allow(&e.from))
            && self.inner.enrol_peer.allow(&shown_by)
            && self.inner.enrol_all.allow("all");
        if !allowed {
            self.inner.enrols_refused.fetch_add(1, Ordering::Relaxed);
            return EnrolAnswer {
                reference: e.reference,
                ok: false,
                reason: "too-many-tries".into(),
                error: "Too many tries from this device. Wait a minute and try again.".into(),
                code: String::new(),
                server_name: String::new(),
                addrs: Vec::new(),
            };
        }
        let at = now();
        // Which invite does it stand for, and which key is its own?
        let (hash, enrol_key, join) = match e.kind.as_str() {
            "invite" if invites::SECRET_LEN.contains(&e.secret.len()) => {
                (invites::secret_hash(&e.secret), identity::enrol_id(&e.secret), None)
            }
            "code" => {
                let find = e.find.clone();
                let looked = self.inner.db.read(move |c| store::join_get(c, &find, at)).await;
                let Ok(Some(waiting)) = looked else {
                    return refuse("wrong", "No such code is waiting on this server.", &shown_by);
                };
                if !e.proved {
                    // A guess at the code. A few wrong ones and it gives up.
                    let find = waiting.find.clone();
                    let _ = self
                        .inner
                        .db
                        .write(move |tx| {
                            tx.execute("UPDATE p2p_joins SET wrong = wrong + 1 WHERE find = ?1", [&find])?;
                            tx.execute(
                                "DELETE FROM p2p_joins WHERE find = ?1 AND wrong >= ?2",
                                params![find, codes::MAX_WRONG],
                            )?;
                            Ok::<_, Error>(())
                        })
                        .await;
                    return refuse("wrong", "That code isn't right.", &shown_by);
                }
                let key = codes::unhex(&waiting.find).map(|f| identity::join_enrol_id(&f)).unwrap_or_default();
                (waiting.invite, key, Some(waiting.find))
            }
            _ => return refuse("wrong", "That invite isn't right. Ask for a new one.", &shown_by),
        };
        let Ok(listed) = identity::listed_key(&e.device, &e.device_sig, &shown_by, &server_id, Some(&enrol_key)) else {
            return refuse("wrong", "That invite was shown on behalf of a device it couldn't speak for.", &shown_by);
        };
        if listed == server_id {
            return refuse("refused", "That is this server's own ID.", &listed);
        }
        let (platform, cleaned) = (e.platform.clone(), device_name.clone());
        let device = listed.clone();
        let outcome = self
            .inner
            .db
            .write(move |tx| {
                let Some(invite) = store::invite_get(tx, &hash)? else {
                    return Ok::<_, Error>(Outcome::No("wrong", "That invite isn't right. Ask for a new one."));
                };
                let again =
                    !invite.used_by.is_empty() && invite.used_by == device && invite.reshows < invites::MAX_RESHOWS;
                if at > invite.expires_at {
                    return Ok(Outcome::No(
                        "expired",
                        "That invite has expired. Invites last fifteen minutes: ask for a new one.",
                    ));
                }
                if !invite.used_by.is_empty() && !again {
                    return Ok(Outcome::No("used", "That invite has already been used. Ask for a new one."));
                }
                if !still_for_them(tx, invite.made_by, invite.account_id)? {
                    return Ok(Outcome::No(
                        "expired",
                        "That invite is no longer good for that profile. Ask for a new one.",
                    ));
                }
                // Everything that could still refuse the device is asked before the invite is used.
                let listed = match store::add_device(tx, invite.account_id, &device, &cleaned, &platform, "invite", at)?
                {
                    Ok(listed) => listed,
                    Err(refusal) => return Ok(Outcome::Refused(refusal.error().to_string())),
                };
                if again {
                    tx.execute("UPDATE p2p_invites SET reshows = reshows + 1 WHERE hash = ?1", [&invite.hash])?;
                } else {
                    tx.execute("UPDATE p2p_invites SET used_by = ?1 WHERE hash = ?2", params![device, invite.hash])?;
                }
                if let Some(find) = &join {
                    tx.execute("DELETE FROM p2p_joins WHERE find = ?1", [find])?;
                }
                Ok(Outcome::Yes(Box::new(listed), again, (invite.account_id, invite.made_by)))
            })
            .await;
        match outcome {
            Ok(Outcome::Yes(device, again, (account, by))) => {
                let code = self.inner.sign_in.get().and_then(|make| make(account, by, &device.id)).unwrap_or_default();
                self.inner
                    .devices
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(device.id.clone(), Cached { saved: device.last_seen, device: (*device).clone() });
                self.inner.enrols.fetch_add(1, Ordering::Relaxed);
                self.note(Attempt {
                    device: device.id.clone(),
                    name: device.name.clone(),
                    kind: e.kind.clone(),
                    ok: true,
                    ..Attempt::default()
                });
                if again {
                    tracing::info!(target: "p2p", device = identity::short(&device.id), "a device showed the invite that put it on the list again");
                } else {
                    tracing::info!(
                        target: "p2p",
                        audit = true,
                        device = identity::short(&device.id),
                        name = %device.name,
                        platform = %device.platform,
                        through_relay = device.id != shown_by,
                        from = %e.from,
                        "a device was added to the peer-to-peer list by invite"
                    );
                }
                EnrolAnswer {
                    reference: e.reference,
                    ok: true,
                    reason: String::new(),
                    error: String::new(),
                    code,
                    server_name: name,
                    addrs,
                }
            }
            Ok(Outcome::No(reason, words)) => refuse(reason, words, &listed),
            Ok(Outcome::Refused(words)) => refuse("refused", &words, &listed),
            Err(error) => {
                tracing::warn!(target: "p2p", %error, "an invite couldn't be used");
                refuse("refused", "The server couldn't use that invite just now. Try again.", &listed)
            }
        }
    }

    // ---------------------------------------------------------------- requests that came through the helper

    /// Whether `presented` is this run's secret. Compared in constant time; false while nothing runs.
    pub fn verify_secret(&self, presented: &[u8]) -> bool {
        let rt = lock(&self.inner.run);
        match &rt.secret {
            // Their digests are compared, so even their lengths give nothing away.
            Some(secret) => bool::from(Sha256::digest(secret.as_bytes()).ct_eq(&Sha256::digest(presented))),
            None => false,
        }
    }

    /// What to do with a request that came through the helper for the device with this key. A device the list refuses is
    /// counted and remembered.
    pub fn admit(&self, key: &str) -> Admit {
        let devices_only = {
            let rt = lock(&self.inner.run);
            match (&rt.run, &rt.settings) {
                (Some(_), Some(settings)) => settings.devices_only,
                _ => return Admit::Off,
            }
        };
        if self.inner.devices.read().unwrap_or_else(PoisonError::into_inner).contains_key(key) {
            return Admit::Listed;
        }
        if !devices_only {
            return Admit::Open;
        }
        self.inner.refused_not_listed.fetch_add(1, Ordering::Relaxed);
        self.note(Attempt {
            device: key.to_owned(),
            kind: "connect".into(),
            step: "allowed".into(),
            code: "not-listed".into(),
            reason: "This device isn't on the server's list. It needs an invite or a code first.".into(),
            ..Attempt::default()
        });
        Admit::NotListed
    }

    /// Notes that a listed device connected just now, and how. The database hears of it at most once a minute.
    pub fn seen(&self, key: &str, path: &str) {
        let at = now();
        let write = {
            let mut devices = self.inner.devices.write().unwrap_or_else(PoisonError::into_inner);
            let Some(cached) = devices.get_mut(key) else { return };
            cached.device.last_seen = at;
            cached.device.last_path = path.to_owned();
            let due = at - cached.saved >= SEEN_EVERY;
            if due {
                cached.saved = at;
            }
            due
        };
        if write && let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let (db, id, path) = (self.inner.db.clone(), key.to_owned(), path.to_owned());
            runtime.spawn(async move {
                let written = db
                    .write(move |tx| {
                        tx.execute(
                            "UPDATE p2p_devices SET last_seen = ?1, last_path = ?2 WHERE id = ?3",
                            params![at, path, id],
                        )?;
                        Ok::<_, Error>(())
                    })
                    .await;
                if let Err(error) = written {
                    tracing::warn!(target: "p2p", %error, "could not note when a device last connected");
                }
            });
        }
    }

    // ---------------------------------------------------------------- settings

    /// The owner's choices.
    pub async fn settings(&self) -> Result<Settings, Error> {
        self.inner.db.read(Settings::read).await
    }

    /// The port in use: the one the machine sets, or the one chosen.
    pub fn effective_port(&self, settings: &Settings) -> u16 {
        match self.inner.port_override.load(Ordering::Relaxed) {
            0 => settings.port,
            forced => forced,
        }
    }

    /// Changes any of the settings; the rest stay. Turning the feature on takes `accept`: the page lists who will be
    /// contacted, and this is the owner saying they read it.
    pub async fn change_settings(&self, change: SettingsChange, server_name: &str) -> Result<Changed, Error> {
        let previous = self.settings().await?;
        let mut now = previous.clone();
        if let Some(v) = change.enabled {
            now.enabled = v;
        }
        // 0 keeps the port that was chosen: chosen once, and kept.
        if let Some(v) = change.port.filter(|p| *p != 0) {
            now.port = v;
        }
        if let Some(v) = change.layers {
            now.layers = v;
        }
        if let Some(v) = change.devices_only {
            now.devices_only = v;
        }
        if let Some(v) = change.relay_kbps {
            now.relay_kbps = v;
        }
        if let Some(v) = change.relay_on {
            now.relay_on = v;
        }
        if let Some(v) = change.static_relays {
            now.static_relays = v;
        }
        if let Some(v) = change.share_kbps {
            now.share_kbps = v;
        }
        if let Some(v) = change.share_max_height {
            now.share_max_height = v;
        }
        now.check()?;
        if now.enabled && !previous.enabled && !change.accept {
            return Err(Error::NeedsAccept("Turning this on contacts computers outside your home; accept that first."));
        }
        if !now.devices_only && previous.devices_only && !change.accept {
            return Err(Error::NeedsAccept(
                "Letting any device reach the sign-in page needs you to accept what that risks first.",
            ));
        }
        let saved = now.clone();
        self.inner.db.write(move |tx| saved.write(tx)).await?;
        let error = self.apply(server_name).await.err().map(|e| e.to_string());
        Ok(Changed { settings: self.settings().await.unwrap_or(now), error })
    }

    /// The owner's WittyRelays and how each is doing.
    pub async fn relays(&self) -> Result<Vec<RelayView>, Error> {
        let settings = self.settings().await?;
        let rt = lock(&self.inner.run);
        let running = rt.run.is_some() && settings.layers.relay;
        let view = |relay: OwnRelay| {
            let own = rt.state.own_relays.iter().find(|r| r.id == relay.id);
            let state = match own {
                _ if !running => "off",
                Some(own) if !own.state.is_empty() => &own.state,
                _ => "wait",
            };
            RelayView {
                state: state.to_owned(),
                error: own.filter(|_| running).map(|r| r.error.clone()).unwrap_or_default(),
                allows: rt.state.relays.iter().find(|r| r.id == relay.id).map(|r| r.allows.clone()).unwrap_or_default(),
                relay,
            }
        };
        Ok(settings.own().into_iter().map(view).collect())
    }

    /// Adds a WittyRelay by its code, or takes the new code of one that is there already, and waits until it has given
    /// this server a place or said why not. Private connections are turned on with it: a relay is for nothing else.
    pub async fn add_relay(&self, code: &str, accept: bool, server_name: &str) -> Result<RelayView, Error> {
        let relay = settings::own_relay(code)?;
        let mut now = self.settings().await?;
        if !now.enabled && !accept {
            return Err(Error::NeedsAccept("Turning this on contacts computers outside your home; accept that first."));
        }
        now.own_relays.retain(|c| settings::own_relay(c).is_ok_and(|r| r.id != relay.id));
        now.own_relays.push(code.to_owned());
        now.enabled = true;
        now.layers.relay = true;
        self.save(now, server_name).await?;
        let until = tokio::time::Instant::now() + RELAY_WAIT;
        loop {
            let view = self.relays().await?.into_iter().find(|r| r.relay.id == relay.id).ok_or(Error::NotFound)?;
            if view.state != "wait" || tokio::time::Instant::now() >= until {
                return Ok(view);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Stops using one of the owner's WittyRelays, by its ID.
    pub async fn remove_relay(&self, id: &str, server_name: &str) -> Result<(), Error> {
        let mut now = self.settings().await?;
        let before = now.own_relays.len();
        now.own_relays.retain(|c| settings::own_relay(c).is_ok_and(|r| r.id != id));
        if now.own_relays.len() == before {
            return Err(Error::NotFound);
        }
        self.save(now, server_name).await
    }

    /// Keeps the settings and tells the helper. What stops it from being told is an error here.
    async fn save(&self, mut settings: Settings, server_name: &str) -> Result<(), Error> {
        settings.check()?;
        self.inner.db.write(move |tx| settings.write(tx)).await?;
        self.apply(server_name).await
    }

    // ---------------------------------------------------------------- the key

    async fn seed(&self) -> Result<Seed, Error> {
        let kept = self.inner.db.read(store::seed).await?;
        if let Some(seed) = kept.and_then(|text| Seed::parse(&text).ok()) {
            return Ok(seed);
        }
        let made = Seed::generate().map_err(|e| Error::Crypto(e.to_string()))?;
        let text = made.text();
        // Two at once make one: the first stays.
        self.inner
            .db
            .write(move |tx| {
                tx.execute(
                    "INSERT OR IGNORE INTO p2p_identity (id, seed, made_at) VALUES (1, ?1, ?2)",
                    params![text, now()],
                )?;
                Ok::<_, Error>(())
            })
            .await?;
        self.inner.key_made.store(self.inner.db.read(store::key_made).await?, Ordering::Relaxed);
        let kept = self.inner.db.read(store::seed).await?;
        kept.and_then(|text| Seed::parse(&text).ok()).ok_or_else(|| Error::Kept("the connection key".into()))
    }

    /// The server's connection ID, once it has a key (the first time peer to peer starts).
    pub async fn server_id(&self) -> Result<Option<String>, Error> {
        let kept = self.inner.db.read(store::seed).await?;
        Ok(kept.and_then(|text| Seed::parse(&text).ok()).map(|s| s.id()))
    }

    /// Gives the server a new key, and so a new ID. Every open invite and code names the old one and ends. Devices have
    /// to learn the new ID before they can connect from away again. Says why the helper didn't come up again, if so.
    pub async fn rotate(&self, server_name: &str) -> Result<Option<String>, Error> {
        let _one_at_a_time = self.inner.gate.lock().await;
        *lock(&self.inner.name) = server_name.to_owned();
        let made = Seed::generate().map_err(|e| Error::Crypto(e.to_string()))?;
        let text = made.text();
        self.stop_now();
        self.inner
            .db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO p2p_identity (id, seed, made_at) VALUES (1, ?1, ?2) \
                     ON CONFLICT (id) DO UPDATE SET seed = excluded.seed, made_at = excluded.made_at",
                    params![text, now()],
                )?;
                tx.execute("DELETE FROM p2p_invites", [])?;
                Ok::<_, Error>(())
            })
            .await?;
        self.inner.key_made.store(self.inner.db.read(store::key_made).await?, Ordering::Relaxed);
        Ok(self.apply_now().await.err().map(|e| e.to_string()))
    }

    // ---------------------------------------------------------------- what is known

    /// What an app needs, while the helper runs: `None` while it's off.
    pub fn info(&self) -> Option<Info> {
        let rt = lock(&self.inner.run);
        rt.run.as_ref()?;
        Some(Info { server_id: rt.server_id.clone(), addrs: rt.addrs.clone(), settings: rt.settings.clone()? })
    }

    /// The last 8 characters of the server's ID, shown beside an invite so that a device's and the server's can be
    /// compared by eye. Empty while it's off.
    pub fn id_ending(&self) -> String {
        identity::short(&lock(&self.inner.run).server_id).to_owned()
    }

    /// How things are, with the check and its verdict.
    pub async fn status(&self) -> Result<Status, Error> {
        let settings = self.settings().await?;
        let devices = self.inner.devices.read().unwrap_or_else(PoisonError::into_inner).len();
        let rt = lock(&self.inner.run);
        let running = rt.run.is_some();
        let at = now();
        // Until the helper says when it started, it started when it was asked to.
        let state =
            State { started: if rt.state.started == 0 { rt.started_at } else { rt.state.started }, ..rt.state.clone() };
        let checks = describe::checks(&settings, running, &state, devices, at);
        let verdict = running.then(|| describe::verdict(&settings, &state, at));
        let counters = Counters {
            enrols: self.inner.enrols.load(Ordering::Relaxed),
            enrols_refused: self.inner.enrols_refused.load(Ordering::Relaxed),
            refused_not_listed: self.inner.refused_not_listed.load(Ordering::Relaxed),
            ..rt.counters
        };
        Ok(Status {
            running,
            server_id: rt.server_id.clone(),
            addrs: rt.addrs.clone(),
            state,
            counters,
            error: rt.error.clone(),
            checks,
            verdict,
        })
    }

    /// Each device's tries, newest first: one device's when `device` isn't empty.
    pub fn attempts(&self, device: &str) -> Vec<Attempt> {
        lock(&self.inner.history).list(device)
    }

    // ---------------------------------------------------------------- devices

    /// The devices on the list: the account's own, or everyone's.
    pub fn devices(&self, account: i64, all: bool) -> Vec<DeviceView> {
        // Read first: nothing else is locked while the history is.
        let failed: HashMap<String, String> = {
            let history = lock(&self.inner.history);
            history
                .list("")
                .into_iter()
                .rev()
                .filter(|a| now() - a.at < TRYING)
                .map(|a| (a.device, if a.ok { String::new() } else { a.reason }))
                .collect()
        };
        let rt = lock(&self.inner.run);
        // What the server itself sends at most through a relay.
        let cap = rt.settings.as_ref().map_or(0, |s| s.relay_kbps);
        // The best way each device is connected now: direct, then relayed by a relay that carries requests, then
        // "public" (an ordinary node's relay, which carries an invite and nothing more).
        let rank = |path: &str| match path {
            "public" => 1,
            "relayed" => 2,
            "direct" | "local" => 3,
            _ => 0,
        };
        let mut live: HashMap<&str, &str> = HashMap::new();
        for c in &rt.state.devices {
            let path = if c.limited { "public" } else { c.path.as_str() };
            if rank(path) > live.get(c.id.as_str()).map_or(0, |p| rank(p)) {
                live.insert(&c.id, path);
            }
        }
        let list = self.inner.devices.read().unwrap_or_else(PoisonError::into_inner);
        let mut out: Vec<DeviceView> = list
            .values()
            .filter(|c| all || c.device.account_id == account)
            .map(|c| {
                let path = live.get(c.device.id.as_str()).copied().unwrap_or("");
                let mut view = DeviceView {
                    device: c.device.clone(),
                    mine: c.device.account_id == account,
                    connected: !path.is_empty() && path != "public",
                    path: path.to_owned(),
                    way: "offline",
                    pending: false,
                    why: String::new(),
                };
                // Showing an invite is not connecting: until the device's first request gets through, it is waiting.
                if c.device.last_seen == 0 {
                    view.pending = true;
                    view.connected = false;
                }
                if path.is_empty() && self.left_behind(&c.device) {
                    view.pending = true;
                    view.why = "This server has a new connection ID since this device last connected, as after restoring \
                                a backup made without a password. Invite the device again."
                        .into();
                }
                if path == "public" {
                    view.path.clear();
                    view.why = "It can reach this server only through a public relay, which carries an invite but nothing more. \
                                Publish this server's private connection port (and forward it on your router), or use your own WittyRelay."
                        .into();
                }
                view.way = match view.path.as_str() {
                    "local" if view.connected => "local",
                    "direct" if view.connected => "direct",
                    "relayed" if view.connected => "relayed",
                    _ if failed.contains_key(&c.device.id) => "trying",
                    _ => "offline",
                };
                if view.why.is_empty() {
                    view.why = match view.way {
                        "relayed" => relayed_why(cap),
                        "trying" => failed.get(&c.device.id).cloned().unwrap_or_default(),
                        _ => String::new(),
                    };
                }
                view
            })
            .collect();
        out.sort_by(|a, b| b.device.created_at.cmp(&a.device.created_at).then_with(|| a.device.id.cmp(&b.device.id)));
        out
    }

    /// Whether a device knows this server only by a key it had before, so that it can't find it from away. That happens
    /// when the key is changed, and after a restore of a backup made without a password, which can't hold the key.
    /// Connecting once, having learnt the new ID at home or from an invite, puts it right.
    fn left_behind(&self, d: &Device) -> bool {
        let made = self.inner.key_made.load(Ordering::Relaxed);
        d.created_at < made && d.last_seen < made && (d.last_seen > 0 || d.how == "invite")
    }

    /// When the server's key was made, and how many devices still wait to be invited again since then, if any do.
    pub fn to_invite_again(&self) -> Option<(i64, usize)> {
        let list = self.inner.devices.read().unwrap_or_else(PoisonError::into_inner);
        let waiting = list.values().filter(|c| self.left_behind(&c.device)).count();
        (waiting > 0).then(|| (self.inner.key_made.load(Ordering::Relaxed), waiting))
    }

    /// One device on the list.
    pub fn device(&self, id: &str) -> Option<Device> {
        self.inner.devices.read().unwrap_or_else(PoisonError::into_inner).get(id).map(|c| c.device.clone())
    }

    /// Puts a device on the list for an account: an app does this once, while it can reach the server some other way.
    pub async fn add_device(&self, account: i64, id: &str, name: &str, platform: &str) -> Result<Device, Error> {
        let id = identity::check_id(id).map_err(|_| Error::invalid("/id", "That isn't a device's connection ID."))?;
        if lock(&self.inner.run).server_id == id {
            return Err(Error::invalid("/id", "That is this server's own ID."));
        }
        let (name, platform, key) = (name.to_owned(), platform.to_owned(), id.clone());
        let at = now();
        let added = self
            .inner
            .db
            .write(move |tx| store::add_device(tx, account, &key, &name, &platform, "signed-in", at))
            .await?;
        let device = added.map_err(store::Refusal::error)?;
        self.inner
            .devices
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(id)
            .and_modify(|c| {
                c.device =
                    Device { last_seen: c.device.last_seen, last_path: c.device.last_path.clone(), ..device.clone() }
            })
            .or_insert(Cached { saved: device.last_seen, device: device.clone() });
        self.refresh().await;
        Ok(device)
    }

    /// Takes a device off the list and has its connections closed: its own account's, or anyone's for `admin`.
    pub async fn remove_device(&self, id: &str, by: i64, admin: bool) -> Result<Device, Error> {
        let Some(device) = self.device(id) else { return Err(Error::NotFound) };
        // Someone else's looks the same as none.
        if device.account_id != by && !admin {
            return Err(Error::NotFound);
        }
        let key = id.to_owned();
        self.inner
            .db
            .write(move |tx| {
                // The invite that let it in goes too, or it could show it again.
                tx.execute("DELETE FROM p2p_invites WHERE used_by = ?1", [&key])?;
                tx.execute("DELETE FROM p2p_devices WHERE id = ?1", [&key])?;
                Ok::<_, Error>(())
            })
            .await?;
        self.inner.devices.write().unwrap_or_else(PoisonError::into_inner).remove(id);
        lock(&self.inner.history).forget(id);
        self.refresh().await;
        Ok(device)
    }

    /// Accounts were deleted, and their devices went with them: reads the list again.
    pub async fn accounts_changed(&self) {
        let Ok(listed) = self.inner.db.read(store::devices).await else { return };
        let gone = {
            let mut devices = self.inner.devices.write().unwrap_or_else(PoisonError::into_inner);
            let before = devices.len();
            devices.retain(|id, _| listed.iter().any(|d| d.id == *id));
            before != devices.len()
        };
        // Their invites and codes went too.
        if gone || self.running() {
            self.refresh().await;
        }
    }

    // ---------------------------------------------------------------- invites and codes

    /// Counts a try at making an invite or typing in a code. Each is a way in that waits fifteen minutes, so one account
    /// makes only so many in a while.
    pub fn pair_allowed(&self, account: i64) -> Result<(), Error> {
        if self.inner.pair_tries.allow(&account.to_string()) {
            return Ok(());
        }
        Err(Error::Busy {
            words: "Too many invites and codes in a short time. Wait a few minutes and try again.".into(),
            wait: Duration::from_secs(600),
        })
    }

    /// Fails with the owner's words while the helper isn't running.
    pub fn require_running(&self) -> Result<(), Error> {
        if self.running() { Ok(()) } else { Err(Error::Off) }
    }

    /// Whether a code can be taken: the helper runs, and the address book is on, since a device that knows only a code
    /// finds the server there.
    pub fn can_take_codes(&self) -> Result<(), Error> {
        self.require_running()?;
        let dht = lock(&self.inner.run).settings.as_ref().is_some_and(|s| s.layers.dht);
        if dht {
            return Ok(());
        }
        Err(Error::Conflict(
            "A device away from home finds this server by its code through the address book, which is turned off here. \
             An administrator can turn it on in Settings, Remote Access; or use an invite link instead."
                .into(),
        ))
    }

    /// Makes an invite for a device to sign in as `account`, for `by` who made it with `session`. It ends when that
    /// sign-in does.
    pub async fn make_invite(&self, by: i64, session: i64, account: i64) -> Result<Invite, Error> {
        self.require_running()?;
        let invite = self.new_invite(by, session, account, None).await?;
        self.refresh().await;
        Ok(invite)
    }

    async fn new_invite(
        &self,
        by: i64,
        session: i64,
        account: i64,
        join: Option<codes::Keys>,
    ) -> Result<Invite, Error> {
        let secret = invites::new_secret().map_err(|e| Error::Crypto(e.to_string()))?;
        let at = now();
        let row = store::InviteRow {
            hash: invites::secret_hash(&secret),
            made_by: by,
            session_id: session,
            account_id: account,
            enrol_id: identity::enrol_id(&secret),
            expires_at: at + invites::TTL,
            used_by: String::new(),
            reshows: 0,
        };
        let invite = Invite { secret, enrol_id: row.enrol_id.clone(), expires_at: row.expires_at, account_id: account };
        let waiting = join.map(|k| store::JoinRow {
            find: k.find,
            proof: k.proof,
            invite: row.hash.clone(),
            expires_at: row.expires_at,
            wrong: 0,
        });
        self.inner
            .db
            .write(move |tx| {
                store::invites_purge(tx, at)?;
                let busy = |words: &str| Error::Busy { words: words.into(), wait: Duration::from_secs(60) };
                if store::invites_open(tx, at)? >= invites::MAX_OPEN {
                    return Err(busy("Too many invites are waiting to be used. Try again in a few minutes."));
                }
                if waiting.is_some() && store::joins_live(tx, at)?.len() >= codes::MAX_WAITING {
                    return Err(busy("Too many devices are waiting to join. Try again in a few minutes."));
                }
                store::invite_insert(tx, &row)?;
                if let Some(waiting) = &waiting {
                    store::join_insert(tx, waiting)?;
                }
                Ok(())
            })
            .await?;
        Ok(invite)
    }

    /// Takes a code typed in by someone signed in: the server makes itself findable by whoever shows it, and puts that
    /// device on the list once, as it does for an invite. What the code is worth is what an invite is worth. The code is
    /// never kept, only the two keys made from it.
    pub async fn offer_code(&self, by: i64, session: i64, account: i64, typed: &str) -> Result<Offer, Error> {
        let clean = codes::clean(typed).ok_or_else(|| Error::invalid("/code", codes::NOT_A_CODE))?;
        self.can_take_codes()?;
        // Argon2id costs 32 MiB and some tens of milliseconds, so it doesn't run on the executor.
        let keys = tokio::task::spawn_blocking(move || codes::keys(&clean))
            .await
            .map_err(|_| Error::Crypto("the code couldn't be worked on".into()))?
            .ok_or_else(|| Error::Crypto("the code couldn't be worked on".into()))?;
        self.new_invite(by, session, account, Some(keys)).await?;
        self.refresh().await;
        Ok(Offer { expires_in_secs: codes::TTL })
    }
}

/// What using an invite came to.
enum Outcome {
    /// The device, whether it showed the invite before, and the account it is for with who made it.
    Yes(Box<Device>, bool, (i64, i64)),
    No(&'static str, &'static str),
    Refused(String),
}

/// Whether whoever made an invite may still sign a device in as the profile it is for: an adult, or an administrator,
/// for themselves or for a kids' or guest profile.
fn still_for_them(c: &wms_db::rusqlite::Connection, by: i64, account: i64) -> Result<bool, Error> {
    use wms_db::rusqlite::OptionalExtension;
    let roles: Option<(String, String)> = c
        .query_row(
            "SELECT m.role, t.role FROM accounts m, accounts t WHERE m.id = ?1 AND t.id = ?2",
            params![by, account],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(match roles {
        Some((maker, target)) => {
            matches!(maker.as_str(), "admin" | "adult")
                && (by == account || matches!(target.as_str(), "kids" | "guest"))
        }
        None => false,
    })
}

#[cfg(test)]
mod tests;
