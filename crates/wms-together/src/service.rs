// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the HTTP layer holds: the remote-control hub, the watch parties, and the few things they ask of the rest of the
//! server, as small traits.
//!
//! Who may control which device, what a controller is shown, and how a command is checked are decided here, so that the
//! routes only translate. The server's own questions (the three switches, which titles an account may see) are asked
//! through [`Switches`] and [`Items`], which the server fills in as the parts they come from are built.

use std::{collections::HashSet, fmt, future::Future, pin::Pin, sync::Arc, time::Duration};

use serde::Serialize;
use thiserror::Error;
use tokio::{sync::watch, task::JoinHandle};
use tracing::{debug, info, warn};

use crate::{
    CanSee, Clock, Command, CommandCode, CommandError, Device, Hub, HubError, Limits, PartyConfig, PartyHub,
    SystemClock, TogetherSettings, protocol::DeviceState,
};

/// A boxed answer, so that a trait of questions can be used through a pointer.
pub type Answer<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Where the server's switches for these features are read from. They can change while the server runs, so each
/// question asks again.
pub trait Switches: Send + Sync + 'static {
    /// The switches as they are now.
    fn read(&self) -> Answer<'_, TogetherSettings>;
}

/// Switches that never change. [`Fixed::default`] has every default.
#[derive(Debug, Clone, Copy, Default)]
pub struct Fixed(pub TogetherSettings);

impl Switches for Fixed {
    fn read(&self) -> Answer<'_, TogetherSettings> {
        Box::pin(std::future::ready(self.0))
    }
}

/// What a person is told of an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemInfo {
    /// Its title.
    pub title: String,
    /// What kind of item it is, in the library's own words.
    pub kind: String,
}

/// What the library tells these features, which must answer quickly (from memory, or a read already at hand): it is
/// asked while a lock is held.
pub trait Items: Send + Sync + 'static {
    /// The item, if it exists and this account may see it. A missing item and a hidden one look the same.
    fn find(&self, user_id: i64, item_id: i64) -> Option<ItemInfo>;
}

/// A library with nothing in it, which is what a server without one has.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoItems;

impl Items for NoItems {
    fn find(&self, _: i64, _: i64) -> Option<ItemInfo> {
        None
    }
}

struct Visible(Arc<dyn Items>);

impl CanSee for Visible {
    fn can_see(&self, user_id: i64, item_id: i64) -> bool {
        self.0.find(user_id, item_id).is_some()
    }
}

/// Who is asking, as remote control needs to know.
#[derive(Debug, Clone, Default)]
pub struct Controller {
    /// The account.
    pub id: i64,
    /// What others are shown for it.
    pub name: String,
    /// The sign-in the request came from.
    pub session: String,
    /// An administrator has said this account may control devices signed in as other accounts.
    pub controls_others: bool,
}

impl Controller {
    /// Whether this account may see and steer that device.
    pub fn may_control(&self, device: &Device) -> bool {
        device.user_id == self.id || self.controls_others
    }
}

/// A device as one account sees it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceView {
    /// The device itself, with only what the account may see of what it is playing.
    #[serde(flatten)]
    pub device: Device,
    /// It is signed in as the caller's own account.
    pub mine: bool,
    /// And from this very sign-in, which is how an app finds itself in the list.
    pub this_session: bool,
    /// What it is playing, when the caller may see that.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The kind of that item.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_kind: Option<String>,
    /// It is playing something the caller may not see.
    #[serde(skip_serializing_if = "is_false")]
    pub hidden: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// What a controller's stream is told next.
#[derive(Debug, Clone)]
pub enum Seen {
    /// A device appeared or changed.
    Device(Box<DeviceView>),
    /// A device left, or may no longer be controlled.
    Gone(String),
}

/// What a controller's stream has shown so far, so that it can say what has changed.
#[derive(Debug, Default)]
pub struct Watcher {
    shown: HashSet<String>,
}

/// Why a command wasn't sent. Each has a stable code and an HTTP status for the route to give.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ControlError {
    /// The command isn't one.
    #[error("{0}")]
    BadCommand(String),
    /// Too many commands from this account.
    #[error("too many messages: slow down")]
    Rate,
    /// No such device, as far as this caller may know.
    #[error("{0}")]
    NoDevice(&'static str),
    /// The device isn't connected.
    #[error("That device isn't connected.")]
    Offline,
    /// A hand-over from a device that plays nothing.
    #[error("That device isn't playing anything to hand over.")]
    NothingPlaying,
    /// Screen time is over for the caller.
    #[error("Screen time is over for this profile.")]
    ScreenTime,
    /// Screen time is over for the profile the device is signed in as.
    #[error("Screen time is over for the profile that device is signed in as.")]
    ScreenTimeThere,
    /// An item the caller may not see, or that isn't there.
    #[error("no such item")]
    NoItem,
    /// The device's own account may not play it.
    #[error("The account that device is signed in as isn't allowed to play that.")]
    NotAllowedThere,
    /// The device doesn't play that kind of thing.
    #[error("That device can't play that kind of thing.")]
    Unsupported,
    /// The device didn't do it.
    #[error("{}", .0.message)]
    Failed(CommandError),
}

/// Screen time, as it stands for the two accounts a play involves.
#[derive(Debug, Clone, Copy, Default)]
pub struct TimeUp {
    /// The caller's.
    pub caller: bool,
    /// The account the device is signed in as. Only asked about when it isn't the caller's.
    pub owner: bool,
}

/// What a sent command came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sent {
    /// For a hand-over: whether the device that was taken over from stopped.
    pub source_stopped: Option<bool>,
}

struct Inner {
    hub: Hub,
    party: PartyHub,
    switches: Arc<dyn Switches>,
    items: Arc<dyn Items>,
    beat: Duration,
    clock: Arc<dyn Clock>,
    grants: watch::Sender<u64>,
}

/// Remote control and watch parties, as the HTTP layer uses them. Cheap to clone.
#[derive(Clone)]
pub struct Service {
    inner: Arc<Inner>,
}

impl fmt::Debug for Service {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Service").finish_non_exhaustive()
    }
}

/// How often a long stream writes a keep-alive and looks at its sign-in again.
pub const BEAT: Duration = Duration::from_secs(20);

fn rc_session(id: &str) -> String {
    format!("rc-{id}")
}

impl Service {
    /// A service with the real clock and the default limits. It does nothing until it is used; [`Service::start`] starts
    /// the two tasks that keep presence and rooms honest, and they too sleep until something is due.
    pub fn new(switches: impl Switches, items: impl Items) -> Service {
        Service::with(switches, items, Limits::default(), PartyConfig::default(), BEAT, Arc::new(SystemClock))
    }

    /// The same with every number chosen. For tests, which choose short ones.
    pub fn with(
        switches: impl Switches,
        items: impl Items,
        limits: Limits,
        party: PartyConfig,
        beat: Duration,
        clock: Arc<dyn Clock>,
    ) -> Service {
        let items: Arc<dyn Items> = Arc::new(items);
        let hub = Hub::new(limits, clock.clone());
        let now = clock.clone();
        hub.on_drop(|d, why| {
            info!(cat = "remotectl", session = %rc_session(&d.id), why, device = %d.name, "remote device forgotten");
        });
        let party = PartyHub::new(party, clock, Arc::new(Visible(items.clone())));
        let (grants, _) = watch::channel(0);
        let switches = Arc::new(switches);
        Service { inner: Arc::new(Inner { hub, party, switches, items, beat, clock: now, grants }) }
    }

    /// Starts the two tasks. Each sleeps until something is due, and not at all while there is nothing to wait for.
    pub fn start(&self) -> [JoinHandle<()>; 2] {
        [tokio::spawn(self.inner.hub.clone().run()), tokio::spawn(self.inner.party.clone().run())]
    }

    /// The remote-control hub.
    pub fn hub(&self) -> &Hub {
        &self.inner.hub
    }

    /// The watch parties.
    pub fn party(&self) -> &PartyHub {
        &self.inner.party
    }

    /// How often a long stream looks at its sign-in again.
    pub fn beat(&self) -> Duration {
        self.inner.beat
    }

    /// The server's switches as they are now.
    pub async fn settings(&self) -> TogetherSettings {
        self.inner.switches.read().await
    }

    /// What is told of an item, when this account may see it.
    pub fn item(&self, user_id: i64, item_id: i64) -> Option<ItemInfo> {
        if item_id <= 0 { None } else { self.inner.items.find(user_id, item_id) }
    }

    /// Says that who may control whose devices has changed, so that open controller streams look again.
    pub fn grants_changed(&self) {
        self.inner.grants.send_modify(|n| *n += 1);
    }

    /// Waits for [`Service::grants_changed`].
    pub fn grants(&self) -> watch::Receiver<u64> {
        self.inner.grants.subscribe()
    }

    /// The server's time in milliseconds, which is what devices and controllers are told.
    pub fn now_ms(&self) -> i64 {
        self.inner.clock.now_ms()
    }

    /// A device as this controller is shown it: what it is playing only if they may see that.
    pub fn view(&self, who: &Controller, device: Device) -> DeviceView {
        let mine = device.user_id == who.id;
        let mut view = DeviceView {
            mine,
            this_session: mine && device.session_id == who.session,
            title: None,
            item_kind: None,
            hidden: false,
            device,
        };
        let playing = view.device.state.item_id;
        if playing == 0 {
            return view;
        }
        if let Some(info) = self.item(who.id, playing) {
            view.title = Some(info.title);
            view.item_kind = Some(info.kind);
            // The queue is the device account's; the caller is shown only their part of it.
            for id in &mut view.device.state.queue {
                if *id != playing && self.item(who.id, *id).is_none() {
                    *id = 0;
                }
            }
            return view;
        }
        // Not for this account: that it is playing, and nothing about what.
        let st = &view.device.state;
        let shown = DeviceState {
            v: st.v,
            status: st.status.clone(),
            rate: 1.0,
            volume: st.volume,
            muted: st.muted,
            screen: st.screen.clone(),
            ..DeviceState::default()
        };
        view.device.state = shown;
        view.hidden = true;
        view
    }

    /// The devices this controller may control, as they are shown.
    pub fn list(&self, who: &Controller) -> Vec<DeviceView> {
        let devices = self.inner.hub.devices();
        devices.into_iter().filter(|d| who.may_control(d)).map(|d| self.view(who, d)).collect()
    }

    /// One device, if this controller may control it.
    pub fn device(&self, who: &Controller, id: &str) -> Option<Device> {
        self.inner.hub.device(id).filter(|d| who.may_control(d))
    }

    /// Whether a command sends a device off playing, which a profile whose screen time is over may not do.
    pub fn starts_playing(kind: &str) -> bool {
        matches!(kind, "play" | "resume" | "next" | "previous" | "cast")
    }

    /// Checks and sends a command, and waits for the device's answer.
    ///
    /// The caller's rate is counted first, as in every version before. A device that isn't this controller's is "no such
    /// device", the same as one that doesn't exist.
    pub async fn send(
        &self,
        who: &Controller,
        device: &str,
        mut cmd: Command,
        time: TimeUp,
    ) -> Result<Sent, ControlError> {
        let hub = &self.inner.hub;
        // What the server fills in is the server's to fill in.
        cmd.id.clear();
        cmd.sender = None;
        cmd.sent_at = 0;
        cmd.check().map_err(ControlError::BadCommand)?;
        if !hub.allow_command(who.id) {
            return Err(ControlError::Rate);
        }
        let Some(target) = self.device(who, device) else { return Err(ControlError::NoDevice("no such device")) };
        if !target.online {
            return Err(ControlError::Offline);
        }
        let mut source = None;
        if cmd.kind == "cast" {
            let Some(from) = self.device(who, &cmd.from) else {
                return Err(ControlError::NoDevice("no such device to take over from"));
            };
            if from.id == target.id {
                return Err(ControlError::BadCommand("a device can't take over from itself".into()));
            }
            let Some(play) = cast_from(&from, &target, self.inner.clock.now_ms()) else {
                return Err(ControlError::NothingPlaying);
            };
            cmd = play;
            source = Some(from);
        }
        if Service::starts_playing(&cmd.kind) {
            self.check_play(who, &target, &cmd, time)?;
        }
        cmd.sender = Some(crate::Sender { user_name: who.name.clone(), device_id: String::new() });
        debug!(cat = "remotectl", session = %rc_session(&target.id), command = %cmd.kind, by = %who.name, "remote command sent");
        let stop = Command { sender: cmd.sender.clone(), ..Command::of("stop") };
        let kind = cmd.kind.clone();
        if let Err(error) = hub.send(&target.id, target.user_id, cmd).await {
            warn!(cat = "remotectl", session = %rc_session(&target.id), command = %kind, code = error.code.as_str(), by = %who.name, "remote command failed");
            return Err(ControlError::Failed(error));
        }
        let Some(from) = source else { return Ok(Sent { source_stopped: None }) };
        // The new device has it; the old one stops. If it won't, the hand-over still happened.
        let stopped = hub.send(&from.id, from.user_id, stop).await;
        if let Err(error) = &stopped {
            info!(cat = "remotectl", session = %rc_session(&from.id), to = %target.id, code = error.code.as_str(), "remote hand-over: the old device didn't stop");
        }
        Ok(Sent { source_stopped: Some(stopped.is_ok()) })
    }

    /// Whether the caller may have this device play these items: each must be something the caller may see, something
    /// the device's own account may see, and of a kind the device said it plays.
    fn check_play(&self, who: &Controller, device: &Device, cmd: &Command, time: TimeUp) -> Result<(), ControlError> {
        // Neither a caller whose time is up nor a device whose profile's time is up starts anything.
        if time.caller {
            return Err(ControlError::ScreenTime);
        }
        let there = device.user_id != who.id;
        if there && time.owner {
            return Err(ControlError::ScreenTimeThere);
        }
        for id in cmd.items() {
            // Hidden and missing are one answer, as everywhere else.
            let Some(info) = self.item(who.id, id) else { return Err(ControlError::NoItem) };
            if there && self.item(device.user_id, id).is_none() {
                return Err(ControlError::NotAllowedThere);
            }
            if !device.caps.plays(&info.kind) {
                return Err(ControlError::Unsupported);
            }
        }
        Ok(())
    }
}

/// Turns "take over from that device" into a play: what it is playing, where it has got to, with the sound and
/// subtitles it has chosen. `None` when it is playing nothing.
pub fn cast_from(source: &Device, target: &Device, now_ms: i64) -> Option<Command> {
    let st = &source.state;
    if st.item_id == 0 || st.status == "idle" {
        return None;
    }
    let mut position = st.position_sec;
    if st.status == "playing" {
        position += (now_ms - source.state_at) as f64 / 1000.0 * st.rate;
    }
    if st.duration_sec > 0.0 && position > st.duration_sec {
        position = st.duration_sec;
    }
    let mut cmd = Command::of("play");
    cmd.item_id = st.item_id;
    cmd.position_sec = Some(position.max(0.0));
    if st.queue.len() > 1 && target.caps.has("queue") {
        cmd.queue = st.queue.clone();
        cmd.queue_index = st.queue_index;
    }
    if !st.audio.is_empty() {
        cmd.audio = Some(st.audio.clone());
    }
    if !st.subtitle.is_empty() {
        cmd.subtitle = Some(st.subtitle.clone());
    }
    Some(cmd)
}

impl Watcher {
    /// Everything a controller may see, and from now on what has been shown.
    pub fn snapshot(&mut self, service: &Service, who: &Controller) -> Vec<DeviceView> {
        let list = service.list(who);
        self.shown = list.iter().map(|d| d.device.id.clone()).collect();
        list
    }

    /// What to say of the devices that changed.
    pub fn changes(&mut self, service: &Service, who: &Controller, ids: &[String]) -> Vec<Seen> {
        let mut out = Vec::new();
        for id in ids {
            match service.device(who, id) {
                Some(device) => {
                    self.shown.insert(id.clone());
                    out.push(Seen::Device(Box::new(service.view(who, device))));
                }
                None if self.shown.remove(id) => out.push(Seen::Gone(id.clone())),
                None => {}
            }
        }
        out
    }
}

/// How a hub refusal is told.
impl HubError {
    /// A stable word for programs.
    pub fn code(self) -> &'static str {
        match self {
            HubError::NoDevice | HubError::NotYours => "no_device",
            HubError::TooMany | HubError::TooManySubs => "too_many",
            HubError::Version => "version",
            HubError::Rate => "rate",
            HubError::NoCommand => "no_command",
        }
    }
}

impl CommandCode {
    /// The HTTP status for it: 503 when the device has too many commands waiting, 504 when it didn't answer, and 409
    /// when its state doesn't allow it (offline, can't do it, or said no).
    pub fn status(self) -> u16 {
        match self {
            CommandCode::Busy => 503,
            CommandCode::Timeout => 504,
            _ => 409,
        }
    }
}
