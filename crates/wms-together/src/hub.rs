// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who is here, and which commands are waiting: the remote-control hub.
//!
//! A client that can be controlled announces itself as a device, opens a channel for commands, and reports what it is
//! playing. A controller sends a command and waits for the device to answer. Nothing here knows about HTTP, accounts'
//! rights or the library: the HTTP layer decides who may control what, and hands over only what is allowed.
//!
//! Presence is kept without a polling loop. Every call that takes the hub's lock first forgets what has expired, and
//! [`Hub::run`] sleeps until the next device is due to expire (not at all while there are no devices) so that
//! controllers watching are told when one goes quiet.

use std::{
    collections::{BTreeSet, HashMap},
    future::Future,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use serde::Serialize;
use thiserror::Error;
use tokio::sync::{Notify, mpsc, oneshot, watch};

use crate::{
    protocol::{Capabilities, Command, DeviceState, KINDS, MAX_NAME_LEN, MIN_VERSION, VERSION, clip},
    rate::{Bucket, Buckets},
    time::Clock,
};

/// What bounds the hub, so that a small computer with a house full of devices, or one misbehaving app, costs a known
/// amount of memory.
#[derive(Debug, Clone)]
pub struct Limits {
    /// Devices, every account's together.
    pub max_devices: usize,
    /// Devices one account may have.
    pub max_devices_per_user: usize,
    /// Controllers watching, every account's together.
    pub max_subscribers: usize,
    /// Controllers one account may have watching.
    pub max_subscribers_per_user: usize,
    /// Commands waiting to be written to one device. One more fails as "busy".
    pub queue_len: usize,
    /// A device's reports closer together than this are refused, apart from a short burst.
    pub state_every: Duration,
    /// How many reports may come at once.
    pub state_burst: u32,
    /// The same for one account's commands.
    pub command_every: Duration,
    /// How many commands may come at once.
    pub command_burst: u32,
    /// How long a device that announced itself may take to open its channel, and how long after its channel dropped it
    /// may come back as the same device.
    pub announce_grace: Duration,
    /// A device whose channel is open but which has reported nothing for this long is taken to be gone.
    pub idle_after: Duration,
    /// What a device is told to keep to: it should say something at least this often.
    pub heartbeat_every: Duration,
    /// How long a command waits for the device to answer.
    pub ack_timeout: Duration,
}

impl Default for Limits {
    /// Limits that suit a home: a handful of people, a few devices each.
    fn default() -> Limits {
        Limits {
            max_devices: 128,
            max_devices_per_user: 16,
            max_subscribers: 64,
            max_subscribers_per_user: 8,
            queue_len: 16,
            state_every: Duration::from_millis(500),
            state_burst: 6,
            command_every: Duration::from_millis(200),
            command_burst: 20,
            announce_grace: Duration::from_secs(30),
            idle_after: Duration::from_secs(75),
            heartbeat_every: Duration::from_secs(30),
            ack_timeout: Duration::from_secs(8),
        }
    }
}

/// Why a command didn't happen. `code` is for programs, `message` for people.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{message}")]
pub struct CommandError {
    /// The short reason.
    pub code: CommandCode,
    /// What to tell the person.
    pub message: String,
}

/// The reasons a [`CommandError`] carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CommandCode {
    /// The device isn't here (any more).
    Offline,
    /// Too many commands are already waiting for it.
    Busy,
    /// It didn't answer in time.
    Timeout,
    /// It never said it could do this.
    Unsupported,
    /// It answered, and said no.
    Refused,
}

impl CommandCode {
    /// The word a client reads.
    pub fn as_str(self) -> &'static str {
        match self {
            CommandCode::Offline => "offline",
            CommandCode::Busy => "busy",
            CommandCode::Timeout => "timeout",
            CommandCode::Unsupported => "unsupported",
            CommandCode::Refused => "refused",
        }
    }
}

fn failed(code: CommandCode, message: &str) -> CommandError {
    CommandError { code, message: message.to_owned() }
}

/// What can go wrong with the hub, other than a command failing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum HubError {
    /// There is no such device.
    #[error("no such device")]
    NoDevice,
    /// The device is another sign-in's.
    #[error("that device belongs to another sign-in")]
    NotYours,
    /// Too many devices are announced.
    #[error("too many devices are announced already")]
    TooMany,
    /// Too many controllers are watching.
    #[error("too many controllers are watching already")]
    TooManySubs,
    /// The app is too old.
    #[error("this app speaks an older Remote Protocol than the server accepts: update the app")]
    Version,
    /// Messages came too fast.
    #[error("too many messages: slow down")]
    Rate,
    /// No such command is waiting.
    #[error("no such command is waiting")]
    NoCommand,
}

/// A client saying it can be controlled.
#[derive(Debug, Clone, Default)]
pub struct Announce {
    /// The account.
    pub user_id: i64,
    /// Its name, for the device to show.
    pub user_name: String,
    /// The sign-in it belongs to.
    pub session_id: String,
    /// The id it had before, to come back as the same device. Empty for a new one.
    pub device_id: String,
    /// The protocol version it speaks; 0 for the server's.
    pub v: u32,
    /// What to call it.
    pub name: String,
    /// What kind of device it is.
    pub kind: String,
    /// What it says it can do.
    pub caps: Capabilities,
}

/// One controllable client, as anyone allowed to control it sees it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    /// Its id.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// What kind of device it is.
    pub kind: String,
    /// The account it belongs to.
    pub user_id: i64,
    /// That account's name.
    pub user_name: String,
    /// The protocol version spoken to it.
    pub v: u32,
    /// What it agreed to.
    #[serde(rename = "capabilities")]
    pub caps: Capabilities,
    /// Its channel is open, so a command can reach it.
    pub online: bool,
    /// What it last reported.
    pub state: DeviceState,
    /// When it reported, in server milliseconds. A controller works out where a playing device is now from the two.
    pub state_at: i64,
    /// The sign-in that announced it. Never sent anywhere.
    #[serde(skip)]
    pub session_id: String,
}

struct ConnRec {
    id: u64,
    tx: mpsc::Sender<Command>,
    ended: watch::Sender<Option<String>>,
}

impl ConnRec {
    fn end(&self, why: &str) {
        self.ended.send_if_modified(|v| {
            if v.is_some() {
                return false;
            }
            *v = Some(why.to_owned());
            true
        });
    }
}

/// A device's open channel: read commands from it and write them to the client, until it ends.
pub struct Conn {
    id: u64,
    rx: mpsc::Receiver<Command>,
    ended: watch::Receiver<Option<String>>,
}

impl Conn {
    /// The channel's id, which [`Hub::detach`] wants.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The next command, or `None` when the channel has ended and nothing is left.
    pub async fn recv(&mut self) -> Option<Command> {
        self.rx.recv().await
    }

    /// Waits until the channel should end (the device was removed, announced itself again elsewhere, or went quiet) and
    /// says why.
    pub async fn ended(&mut self) -> String {
        loop {
            if let Some(why) = self.ended.borrow_and_update().clone() {
                return why;
            }
            if self.ended.changed().await.is_err() {
                return "closed".into();
            }
        }
    }

    /// Why it ended, if it has: for the client's last message.
    pub fn why(&self) -> Option<String> {
        self.ended.borrow().clone()
    }
}

struct Pending {
    device: String,
    tx: oneshot::Sender<Result<(), CommandError>>,
}

struct DeviceRec {
    dev: Device,
    conn: Option<ConnRec>,
    /// Announced, attached or reported.
    seen: i64,
    reports: Bucket,
    announce: Bucket,
}

struct SubRec {
    user: i64,
    dirty: BTreeSet<String>,
    wake: Arc<Notify>,
}

type DropHook = Box<dyn Fn(&Device, &str) + Send + Sync>;

struct State {
    devices: HashMap<String, DeviceRec>,
    by_user: HashMap<i64, usize>,
    subs: HashMap<u64, SubRec>,
    subs_by_user: HashMap<i64, usize>,
    pending: HashMap<String, Pending>,
    callers: Buckets,
    next: u64,
    on_drop: Option<DropHook>,
    new_id: Box<dyn FnMut() -> String + Send>,
}

struct Shared {
    clock: Arc<dyn Clock>,
    limits: Limits,
    state: Mutex<State>,
    wake: Notify,
}

/// A controller watching devices come, go and change. It is told only that something changed and which devices; it then
/// reads what they are now. A slow controller therefore misses the steps in between, never the latest, and never makes
/// anyone wait.
pub struct Sub {
    id: u64,
    shared: Arc<Shared>,
    wake: Arc<Notify>,
}

impl Sub {
    /// Waits until [`Sub::take`] has something.
    pub async fn changed(&self) {
        self.wake.notified().await;
    }

    /// The ids of the devices that changed since the last take, in order.
    pub fn take(&self) -> Vec<String> {
        let mut st = self.shared.lock();
        match st.subs.get_mut(&self.id) {
            Some(s) => std::mem::take(&mut s.dirty).into_iter().collect(),
            None => Vec::new(),
        }
    }

    /// Stops watching. Doing it twice is doing it once.
    pub fn close(&self) {
        let mut st = self.shared.lock();
        if let Some(s) = st.subs.remove(&self.id)
            && let Some(n) = st.subs_by_user.get_mut(&s.user)
        {
            *n -= 1;
            if *n == 0 {
                st.subs_by_user.remove(&s.user);
            }
        }
    }
}

impl Drop for Sub {
    fn drop(&mut self) {
        self.close();
    }
}

/// How much the hub is holding, for tests and the statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    /// Devices announced.
    pub devices: usize,
    /// Controllers watching.
    pub subs: usize,
    /// Commands waiting for an answer.
    pub pending: usize,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn random_id() -> String {
    let mut b = [0u8; 12];
    // The system's random source failing is not something to go on from; an id from the clock is still unique here.
    if getrandom::fill(&mut b).is_err() {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        b[..12].copy_from_slice(&t.to_le_bytes()[..12]);
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl State {
    fn touched(&mut self, id: &str) {
        for s in self.subs.values_mut() {
            s.dirty.insert(id.to_owned());
            s.wake.notify_one();
        }
    }

    fn fail_pending(&mut self, id: &str, e: &CommandError) {
        let ids: Vec<String> = self.pending.iter().filter(|(_, p)| p.device == id).map(|(k, _)| k.clone()).collect();
        for cid in ids {
            if let Some(p) = self.pending.remove(&cid) {
                let _ = p.tx.send(Err(e.clone()));
            }
        }
    }

    fn drop_device(&mut self, id: &str, why: &str) {
        let Some(rec) = self.devices.remove(id) else { return };
        if let Some(c) = &rec.conn {
            c.end(why);
        }
        self.fail_pending(id, &failed(CommandCode::Offline, "That device has gone."));
        if let Some(hook) = &self.on_drop {
            hook(&rec.dev, why);
        }
        if let Some(n) = self.by_user.get_mut(&rec.dev.user_id) {
            *n -= 1;
            if *n == 0 {
                self.by_user.remove(&rec.dev.user_id);
            }
        }
        self.touched(id);
    }

    /// Forgets devices that never opened their channel, didn't come back, or went quiet.
    fn sweep(&mut self, now: i64, l: &Limits) {
        let grace = l.announce_grace.as_millis() as i64;
        let idle = l.idle_after.as_millis() as i64;
        let mut gone: Vec<(String, &str)> = self
            .devices
            .iter()
            .filter_map(|(id, d)| match &d.conn {
                None if now - d.seen > grace => Some((id.clone(), "expired")),
                Some(_) if now - d.seen > idle => Some((id.clone(), "idle")),
                _ => None,
            })
            .collect();
        gone.sort();
        for (id, why) in gone {
            self.drop_device(&id, why);
        }
    }

    fn own(&mut self, id: &str, user: i64, session: &str) -> Result<&mut DeviceRec, HubError> {
        let d = self.devices.get_mut(id).ok_or(HubError::NoDevice)?;
        if d.dev.user_id != user || d.dev.session_id != session {
            return Err(HubError::NotYours);
        }
        Ok(d)
    }
}

/// Who is here. Cheap to clone: every clone is the same hub.
#[derive(Clone)]
pub struct Hub {
    shared: Arc<Shared>,
}

impl Hub {
    /// Makes a hub with the limits and the clock given.
    pub fn new(limits: Limits, clock: Arc<dyn Clock>) -> Hub {
        Hub {
            shared: Arc::new(Shared {
                clock,
                limits,
                wake: Notify::new(),
                state: Mutex::new(State {
                    devices: HashMap::new(),
                    by_user: HashMap::new(),
                    subs: HashMap::new(),
                    subs_by_user: HashMap::new(),
                    pending: HashMap::new(),
                    callers: Buckets::default(),
                    next: 0,
                    on_drop: None,
                    new_id: Box::new(random_id),
                }),
            }),
        }
    }

    /// The limits in force.
    pub fn limits(&self) -> &Limits {
        &self.shared.limits
    }

    /// Sets what is told of each device the hub forgets and why: `expired` (it never opened its channel), `idle` (it
    /// went quiet), `removed` or `signed-out`. It is called with the hub's lock held, so it must not call the hub.
    pub fn on_drop(&self, hook: impl Fn(&Device, &str) + Send + Sync + 'static) {
        self.shared.lock().on_drop = Some(Box::new(hook));
    }

    fn now(&self) -> i64 {
        self.shared.clock.now_ms()
    }

    /// Forgets what has expired. Everything else does this first; it is here for whoever has a clock ticking anyway.
    pub fn sweep(&self) {
        let now = self.now();
        self.shared.lock().sweep(now, &self.shared.limits);
    }

    /// When the next device is due to expire, in server milliseconds. `None` when there are no devices.
    pub fn next_deadline(&self) -> Option<i64> {
        let l = &self.shared.limits;
        let st = self.shared.lock();
        st.devices
            .values()
            .map(|d| {
                let after = if d.conn.is_some() { l.idle_after } else { l.announce_grace };
                d.seen + after.as_millis() as i64 + 1
            })
            .min()
    }

    /// Keeps presence honest until the task is dropped: sleeps until the next device is due to expire, forgets it, and
    /// sleeps again. With no devices it waits for one, using nothing.
    pub async fn run(self) {
        loop {
            self.sweep();
            match self.next_deadline() {
                None => self.shared.wake.notified().await,
                Some(at) => {
                    let wait = Duration::from_millis((at - self.now()).max(1) as u64);
                    tokio::select! {
                        () = tokio::time::sleep(wait) => {}
                        () = self.shared.wake.notified() => {}
                    }
                }
            }
        }
    }

    /// Registers a device, or brings one back under the id it had. The device then has the announce grace to open its
    /// channel.
    pub fn announce(&self, mut a: Announce) -> Result<Device, HubError> {
        if a.v == 0 {
            a.v = VERSION;
        }
        if a.v < MIN_VERSION {
            return Err(HubError::Version);
        }
        a.v = a.v.min(VERSION); // a newer client speaks our version to us
        if !KINDS.contains(&a.kind.as_str()) {
            a.kind = "other".into();
        }
        a.name = clip(&a.name, MAX_NAME_LEN);
        if a.name.is_empty() {
            a.name = format!("A {} device", a.kind);
        }
        let now = self.now();
        let mut st = self.shared.lock();
        st.sweep(now, &self.shared.limits);
        let known = st
            .devices
            .get(&a.device_id)
            .is_some_and(|d| d.dev.user_id == a.user_id && d.dev.session_id == a.session_id);
        let l = &self.shared.limits;
        let id = if known {
            // Somebody else's id is not matched: that is a new device, not theirs.
            let d = st.devices.get_mut(&a.device_id).ok_or(HubError::NoDevice)?;
            if !d.announce.take(now, 2000, 5) {
                return Err(HubError::Rate);
            }
            a.device_id.clone()
        } else {
            if st.devices.len() >= l.max_devices
                || st.by_user.get(&a.user_id).copied().unwrap_or(0) >= l.max_devices_per_user
            {
                return Err(HubError::TooMany);
            }
            let id = (st.new_id)();
            let dev = Device {
                id: id.clone(),
                name: String::new(),
                kind: String::new(),
                user_id: a.user_id,
                user_name: String::new(),
                v: VERSION,
                caps: Capabilities::default(),
                online: false,
                state: DeviceState::idle(),
                state_at: 0,
                session_id: a.session_id.clone(),
            };
            st.devices.insert(
                id.clone(),
                DeviceRec { dev, conn: None, seen: now, reports: Bucket::default(), announce: Bucket::default() },
            );
            *st.by_user.entry(a.user_id).or_insert(0) += 1;
            id
        };
        let d = st.devices.get_mut(&id).ok_or(HubError::NoDevice)?;
        d.dev.user_name = a.user_name;
        d.dev.name = a.name;
        d.dev.kind = a.kind;
        d.dev.v = a.v;
        d.dev.caps = a.caps.negotiate();
        d.seen = now;
        let out = d.dev.clone();
        st.touched(&id);
        drop(st);
        self.shared.wake.notify_one();
        Ok(out)
    }

    /// Opens a device's channel. An earlier channel of the same device ends: the app reconnected, and one device has
    /// one channel.
    pub fn attach(&self, id: &str, user_id: i64, session: &str) -> Result<(Conn, Device), HubError> {
        let now = self.now();
        let mut st = self.shared.lock();
        st.sweep(now, &self.shared.limits);
        st.next += 1;
        let conn_id = st.next;
        let (tx, rx) = mpsc::channel(self.shared.limits.queue_len.max(1));
        let (ended_tx, ended_rx) = watch::channel(None);
        let replaced = {
            let d = st.own(id, user_id, session)?;
            let old = d.conn.replace(ConnRec { id: conn_id, tx, ended: ended_tx });
            d.dev.online = true;
            d.seen = now;
            if let Some(o) = &old {
                o.end("replaced");
            }
            old.is_some()
        };
        if replaced {
            st.fail_pending(id, &failed(CommandCode::Offline, "That device reconnected before it answered."));
        }
        st.touched(id);
        let dev = st.devices.get(id).map(|d| d.dev.clone()).ok_or(HubError::NoDevice)?;
        drop(st);
        self.shared.wake.notify_one();
        Ok((Conn { id: conn_id, rx, ended: ended_rx }, dev))
    }

    /// The channel's handler saying it has ended. The device is offline at once: nothing more can be sent to it, and
    /// whatever was waiting fails now, not after a timeout. It has the announce grace to come back as the same device.
    pub fn detach(&self, id: &str, conn_id: u64) {
        let now = self.now();
        let mut st = self.shared.lock();
        let Some(d) = st.devices.get_mut(id) else { return };
        if d.conn.as_ref().is_none_or(|c| c.id != conn_id) {
            return;
        }
        if let Some(c) = d.conn.take() {
            c.end("closed");
        }
        d.dev.online = false;
        d.seen = now;
        st.fail_pending(id, &failed(CommandCode::Offline, "That device has gone."));
        st.touched(id);
        drop(st);
        self.shared.wake.notify_one();
    }

    /// A device saying goodbye, or its sign-in ending.
    pub fn remove(&self, id: &str, user_id: i64, session: &str) -> Result<(), HubError> {
        let mut st = self.shared.lock();
        st.own(id, user_id, session)?;
        st.drop_device(id, "removed");
        Ok(())
    }

    /// Forgets every device of a sign-in that has ended.
    pub fn remove_session(&self, session: &str) {
        let mut st = self.shared.lock();
        let ids: Vec<String> =
            st.devices.iter().filter(|(_, d)| d.dev.session_id == session).map(|(k, _)| k.clone()).collect();
        for id in ids {
            st.drop_device(&id, "signed-out");
        }
    }

    /// Forgets every device of an account, except those of the sign-in `keep` (empty for none): "sign out everywhere
    /// else", a new password, an account deleted.
    pub fn remove_user(&self, user_id: i64, keep: &str) {
        let mut st = self.shared.lock();
        let ids: Vec<String> = st
            .devices
            .iter()
            .filter(|(_, d)| d.dev.user_id == user_id && (keep.is_empty() || d.dev.session_id != keep))
            .map(|(k, _)| k.clone())
            .collect();
        for id in ids {
            st.drop_device(&id, "signed-out");
        }
    }

    /// A device saying what it is doing. It is also its heartbeat.
    pub fn report(&self, id: &str, user_id: i64, session: &str, state: &DeviceState) -> Result<(), HubError> {
        let state = state.clean();
        let now = self.now();
        let every = self.shared.limits.state_every.as_millis() as i64;
        let burst = self.shared.limits.state_burst;
        let mut st = self.shared.lock();
        let d = st.own(id, user_id, session)?;
        if !d.reports.take(now, every, burst) {
            return Err(HubError::Rate);
        }
        d.seen = now;
        d.dev.state = state;
        d.dev.state_at = now;
        st.touched(id);
        Ok(())
    }

    /// Everyone here, by name. The caller shows each account only what it may see.
    pub fn devices(&self) -> Vec<Device> {
        let now = self.now();
        let mut st = self.shared.lock();
        st.sweep(now, &self.shared.limits);
        let mut out: Vec<Device> = st.devices.values().map(|d| d.dev.clone()).collect();
        out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        out
    }

    /// One device, if it is here.
    pub fn device(&self, id: &str) -> Option<Device> {
        let now = self.now();
        let mut st = self.shared.lock();
        st.sweep(now, &self.shared.limits);
        st.devices.get(id).map(|d| d.dev.clone())
    }

    /// Starts watching for changes.
    pub fn subscribe(&self, user_id: i64) -> Result<Sub, HubError> {
        let l = &self.shared.limits;
        let mut st = self.shared.lock();
        if st.subs.len() >= l.max_subscribers
            || st.subs_by_user.get(&user_id).copied().unwrap_or(0) >= l.max_subscribers_per_user
        {
            return Err(HubError::TooManySubs);
        }
        st.next += 1;
        let id = st.next;
        let wake = Arc::new(Notify::new());
        st.subs.insert(id, SubRec { user: user_id, dirty: BTreeSet::new(), wake: wake.clone() });
        *st.subs_by_user.entry(user_id).or_insert(0) += 1;
        Ok(Sub { id, shared: self.shared.clone(), wake })
    }

    /// Counts one command against an account's rate, and says whether it may go.
    pub fn allow_command(&self, user_id: i64) -> bool {
        let now = self.now();
        let l = &self.shared.limits;
        let mut st = self.shared.lock();
        st.sweep(now, l);
        st.callers.take(&user_id.to_string(), now, l.command_every.as_millis() as i64, l.command_burst)
    }

    /// Gives a device a command and waits for its answer. Returns `Ok` when the device said it did it, and the reason
    /// otherwise. It never waits on a device that isn't here, and never leaves a command in a queue nobody is reading:
    /// a full queue is "busy", said at once. `owner_id` is whose device the caller was allowed to control; a device
    /// that has since become someone else's is "offline" to them.
    pub async fn send(&self, id: &str, owner_id: i64, cmd: Command) -> Result<(), CommandError> {
        self.send_until(id, owner_id, cmd, std::future::pending()).await
    }

    /// [`Hub::send`] that also stops waiting when `gone` finishes (the caller's request ended). Dropping the future
    /// stops it too, and leaves nothing waiting.
    pub async fn send_until(
        &self,
        id: &str,
        owner_id: i64,
        mut cmd: Command,
        gone: impl Future<Output = ()>,
    ) -> Result<(), CommandError> {
        let now = self.now();
        let mut rx = {
            let mut st = self.shared.lock();
            st.sweep(now, &self.shared.limits);
            let Some(d) = st.devices.get(id).filter(|d| d.dev.user_id == owner_id && d.conn.is_some()) else {
                return Err(failed(CommandCode::Offline, "That device isn't connected."));
            };
            if cmd.needs().is_some_and(|need| !d.dev.caps.has(need)) {
                return Err(failed(CommandCode::Unsupported, "That device can't do that."));
            }
            cmd.v = d.dev.v;
            cmd.sent_at = now;
            let tx = d.conn.as_ref().map(|c| c.tx.clone());
            let cid = (st.new_id)();
            cmd.id = cid.clone();
            let Some(tx) = tx else {
                return Err(failed(CommandCode::Offline, "That device isn't connected."));
            };
            match tx.try_send(cmd) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(_)) => {
                    return Err(failed(
                        CommandCode::Busy,
                        "That device has too many commands waiting. Try again in a moment.",
                    ));
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    return Err(failed(CommandCode::Offline, "That device isn't connected."));
                }
            }
            let (otx, orx) = oneshot::channel();
            st.pending.insert(cid.clone(), Pending { device: id.to_owned(), tx: otx });
            drop(st);
            (orx, Guard { shared: self.shared.clone(), id: cid })
        };
        let (rx, guard) = (&mut rx.0, &rx.1);
        let timeout = tokio::select! {
            r = &mut *rx => return r.unwrap_or_else(|_| Err(failed(CommandCode::Offline, "That device has gone."))),
            () = tokio::time::sleep(self.shared.limits.ack_timeout) => failed(CommandCode::Timeout, "That device didn't answer."),
            () = gone => failed(CommandCode::Timeout, "The request ended before that device answered."),
        };
        guard.forget();
        // It may have answered just as the wait ended.
        if let Ok(r) = rx.try_recv() {
            return r;
        }
        Err(timeout)
    }

    /// A device answering a command: done, or not and why.
    pub fn ack(
        &self,
        id: &str,
        user_id: i64,
        session: &str,
        command_id: &str,
        ok: bool,
        why: &str,
    ) -> Result<(), HubError> {
        let now = self.now();
        let mut st = self.shared.lock();
        st.own(id, user_id, session)?.seen = now;
        if st.pending.get(command_id).is_none_or(|p| p.device != id) {
            return Err(HubError::NoCommand);
        }
        let Some(p) = st.pending.remove(command_id) else { return Err(HubError::NoCommand) };
        let answer = if ok {
            Ok(())
        } else {
            let why = clip(why, 200);
            let why = if why.is_empty() { "That device couldn't do that.".to_owned() } else { why };
            Err(CommandError { code: CommandCode::Refused, message: why })
        };
        let _ = p.tx.send(answer);
        Ok(())
    }

    /// How much the hub is holding.
    pub fn counts(&self) -> Counts {
        let st = self.shared.lock();
        Counts { devices: st.devices.len(), subs: st.subs.len(), pending: st.pending.len() }
    }
}

/// Takes a waiting command off the books when the caller stops waiting, however it stops.
struct Guard {
    shared: Arc<Shared>,
    id: String,
}

impl Guard {
    fn forget(&self) {
        self.shared.lock().pending.remove(&self.id);
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.forget();
    }
}
