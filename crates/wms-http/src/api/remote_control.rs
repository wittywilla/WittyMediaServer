// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Remote control: one signed-in device playing on, and steering, another.
//!
//! The rules (who may control which device, what a controller is shown, how a command is checked) are in
//! `wms-together`. What is here is the contract's words on one side and those on the other, and the two long streams.

use std::time::Duration;

use axum::response::Response;
use bytes::Bytes;
use http::StatusCode;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::sync::{mpsc, watch};
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::RemoteControlApi};
use wms_core::{self as core, Change, Events, Feature, Viewer};
use wms_together::{
    Announce, Capabilities, Command, CommandError, Controller, DeviceState, HubError, Seen, Service, TimeUp, Watcher,
    protocol::{FEATURES, KINDS, MAX_QUEUE_ITEMS, MEDIA_KINDS, MIN_VERSION, NAVIGATE_KEYS, VERSION},
};

use super::{library_problem, problem, role, unavailable};
use crate::{App, Caller, events};

/// What a device may report, in bytes. The contract says the same.
const STATE_BYTES: i32 = 32 << 10;
/// What any other message may be.
const COMMAND_BYTES: i32 = 8 << 10;
/// How often at most a controller's stream is told of changes, however fast devices report.
const PACE: Duration = Duration::from_millis(250);

fn disabled() -> Problem {
    Problem::new(StatusCode::FORBIDDEN, "disabled", "Remote control is turned off")
        .detail("Remote control is turned off on this server.")
}

fn too_many() -> Problem {
    Problem::new(StatusCode::TOO_MANY_REQUESTS, "too_many", "Too many streams are open")
        .detail("Too many remote control streams are open for this account.")
        .fix("Close one, or wait a moment.")
}

fn rate() -> Problem {
    Problem::new(StatusCode::TOO_MANY_REQUESTS, "rate", "Too many messages")
        .detail("Slow down.")
        .retry_after(Duration::from_secs(1))
}

/// A refusal from the hub, as the contract says it.
fn hub_problem(error: HubError) -> Problem {
    match error {
        // The same answer for both: whether an id exists is not for another sign-in to learn.
        HubError::NoDevice | HubError::NotYours => no_device("There is no such device."),
        HubError::Rate => rate(),
        HubError::TooMany | HubError::TooManySubs => too_many(),
        HubError::Version => {
            Problem::new(StatusCode::BAD_REQUEST, "version", "That app is too old").detail(error.to_string())
        }
        HubError::NoCommand => {
            Problem::new(StatusCode::NOT_FOUND, "no_command", "No such command is waiting").detail(error.to_string())
        }
    }
}

fn no_device(detail: &str) -> Problem {
    Problem::new(StatusCode::NOT_FOUND, "no_device", "There's no such device").detail(detail)
}

fn failed(error: CommandError) -> Problem {
    let status = StatusCode::from_u16(error.code.status()).unwrap_or(StatusCode::CONFLICT);
    Problem::new(status, error.code.as_str(), "The device didn't do that").detail(error.message)
}

fn control_problem(error: wms_together::ControlError) -> Problem {
    use wms_together::ControlError as E;
    let words = error.to_string();
    let with = |status, code: &str, title: &str| Problem::new(status, code, title).detail(words.clone());
    match error {
        E::BadCommand(_) => with(StatusCode::BAD_REQUEST, "bad_command", "That isn't a command"),
        E::Rate => rate(),
        E::NoDevice(_) => no_device(&words),
        E::Offline => with(StatusCode::CONFLICT, "offline", "That device isn't connected"),
        E::NothingPlaying => with(StatusCode::CONFLICT, "nothing_playing", "There's nothing to hand over"),
        E::ScreenTime => with(StatusCode::FORBIDDEN, "screen_time", "This profile's screen time is over"),
        E::ScreenTimeThere => with(StatusCode::FORBIDDEN, "screen_time_there", "That profile's screen time is over"),
        E::NoItem => with(StatusCode::NOT_FOUND, "no_item", "There's no such item"),
        E::NotAllowedThere => {
            with(StatusCode::FORBIDDEN, "not_allowed_there", "That device isn't allowed to play that")
        }
        E::Unsupported => with(StatusCode::CONFLICT, "unsupported", "That device can't do that"),
        E::Failed(error) => failed(error),
    }
}

/// What other people are shown for an account.
fn shown_name(account: &core::Account) -> String {
    account.display_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| account.name.clone())
}

/// Ids are numbers inside the area's rules and words in the contract, like every other id. Turns the numbers of a
/// message going out into words.
fn worded(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            for (key, inner) in fields.iter_mut() {
                match (key.as_str(), &*inner) {
                    ("userId" | "itemId", Value::Number(n)) => *inner = Value::String(n.to_string()),
                    ("queue", Value::Array(ids)) => {
                        let words = ids.iter().map(|id| Value::String(id.to_string().trim_matches('"').to_owned()));
                        *inner = Value::Array(words.collect());
                    }
                    _ => worded(inner),
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(worded),
        _ => {}
    }
}

/// The reverse, for a message coming in. An id that isn't a number is no item.
fn numbered(value: &mut Value, code: &str, title: &str) -> Result<(), Problem> {
    let number = |word: &Value| match word.as_str().and_then(|w| w.parse::<i64>().ok()) {
        Some(n) => Ok(Value::from(n)),
        None => Err(Problem::new(StatusCode::BAD_REQUEST, code, title).detail("An item id is a number in words.")),
    };
    if let Value::Object(fields) = value {
        for (key, inner) in fields.iter_mut() {
            match key.as_str() {
                "itemId" => *inner = number(inner).map_err(|p| p.field("/itemId"))?,
                "queue" => {
                    if let Value::Array(ids) = inner {
                        for id in ids {
                            *id = number(id).map_err(|p| p.field("/queue"))?;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// A value of the contract, made from one of the area's.
fn into_contract<S: Serialize, T: DeserializeOwned>(value: &S) -> Result<T, Problem> {
    let mut json = serde_json::to_value(value).map_err(|e| Problem::internal(&e))?;
    worded(&mut json);
    serde_json::from_value(json).map_err(|e| Problem::internal(&e))
}

/// A value of the area's, made from one of the contract's. What can't be made is refused with `code`.
fn from_contract<T: DeserializeOwned>(value: &impl Serialize, code: &str, title: &str) -> Result<T, Problem> {
    let mut json = serde_json::to_value(value).map_err(|e| Problem::internal(&e))?;
    numbered(&mut json, code, title)?;
    serde_json::from_value(json).map_err(|e| Problem::new(StatusCode::BAD_REQUEST, code, title).detail(e.to_string()))
}

fn capabilities(c: Option<&RemoteCapabilities>) -> Capabilities {
    c.map(|c| Capabilities {
        media_kinds: c.media_kinds.clone().unwrap_or_default(),
        features: c.features.clone().unwrap_or_default(),
    })
    .unwrap_or_default()
}

fn ints(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

fn secs(d: Duration) -> i32 {
    i32::try_from(d.as_secs()).unwrap_or(i32::MAX)
}

fn millis(d: Duration) -> i32 {
    i32::try_from(d.as_millis()).unwrap_or(i32::MAX)
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_owned()).collect()
}

impl App {
    fn together_service(&self) -> Result<&Service, Problem> {
        self.together.as_ref().ok_or_else(|| unavailable("Remote control isn't available on this server."))
    }

    /// The start of every operation that isn't the administrator's: the feature is on, and who is asking.
    async fn remote_gate<'a>(&'a self, caller: &'a Caller) -> Result<(&'a Service, Controller, &'a Viewer), Problem> {
        let service = self.together_service()?;
        let viewer = caller.viewer()?;
        if !service.settings().await.remote_control {
            return Err(disabled());
        }
        let controls_others = self.core.controls_others(&viewer.account).await.map_err(problem)?;
        let who = Controller {
            id: viewer.account.id,
            name: shown_name(&viewer.account),
            session: viewer.session.to_string(),
            controls_others,
        };
        Ok((service, who, viewer))
    }
}

/// The devices of an account that play music and are open now.
#[derive(Debug)]
pub(crate) struct SignedInPlayers(pub(crate) Service);

impl wms_library_screens::Players for SignedInPlayers {
    fn players(&self, account: i64) -> Vec<(String, String)> {
        let own = self.0.hub().devices().into_iter().filter(|d| d.user_id == account && d.online);
        own.filter(|d| d.caps.plays("audio")).map(|d| (d.id, d.name)).collect()
    }
}

/// The names of what the contract's devices are made of, for the first operation.
fn limits(service: &Service) -> RemoteLimits {
    let l = service.hub().limits();
    RemoteLimits {
        devices_per_account: ints(l.max_devices_per_user),
        watchers_per_account: ints(l.max_subscribers_per_user),
        command_queue: ints(l.queue_len),
        state_bytes: STATE_BYTES,
        command_bytes: COMMAND_BYTES,
        state_every_ms: millis(l.state_every),
        command_every_ms: millis(l.command_every),
        heartbeat_sec: secs(l.heartbeat_every),
        idle_sec: secs(l.idle_after),
        reconnect_sec: secs(l.announce_grace),
        ack_timeout_ms: millis(l.ack_timeout),
        queue_items: ints(MAX_QUEUE_ITEMS),
    }
}

impl RemoteControlApi for App {
    async fn get_remote_control(&self, caller: Caller) -> Outcome<RemoteControlInfo> {
        let service = self.together_service()?;
        let viewer = caller.viewer()?;
        let on = service.settings().await.remote_control;
        let controls_others = self.core.controls_others(&viewer.account).await.map_err(problem)?;
        Ok(RemoteControlInfo {
            enabled: on,
            // Off for the profile, its own devices can still announce themselves and be steered by whoever may.
            can_control: on && viewer.limits.can(Feature::RemoteControl),
            v: i32::try_from(VERSION).unwrap_or(1),
            min_v: i32::try_from(MIN_VERSION).unwrap_or(1),
            control_others: controls_others,
            kinds: words(&KINDS),
            features: words(&FEATURES),
            media_kinds: words(&MEDIA_KINDS),
            navigate_keys: words(&NAVIGATE_KEYS),
            limits: limits(service),
        }
        .into())
    }

    async fn list_remote_control_accounts(&self, caller: Caller) -> Outcome<RemoteAccountList> {
        let service = self.together_service()?;
        let rows = self.core.who_controls_others(caller.viewer()?).await.map_err(problem)?;
        let accounts = rows
            .into_iter()
            .map(|(a, on)| RemoteAccount {
                id: a.id.to_string(),
                display_name: shown_name(&a),
                name: a.name,
                role: role(a.role),
                control_others: on,
            })
            .collect();
        Ok(RemoteAccountList { enabled: service.settings().await.remote_control, accounts }.into())
    }

    async fn set_remote_control_account(
        &self,
        caller: Caller,
        account_id: String,
        body: RemoteAccountChange,
    ) -> Outcome<RemoteAccount> {
        let service = self.together_service()?;
        let id: i64 = account_id.parse().map_err(|_| {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That isn't an account id").field("/accountId")
        })?;
        let viewer = caller.viewer()?;
        let account = self.core.set_controls_others(viewer, id, body.control_others).await.map_err(problem)?;
        // Whoever it is sees the difference now, not at their stream's next keep-alive.
        service.grants_changed();
        tracing::info!(
            cat = "remotectl",
            user = %account.name,
            allowed = body.control_others,
            by = %viewer.account.name,
            "remote control of other accounts' devices changed"
        );
        Ok(RemoteAccount {
            id: account.id.to_string(),
            display_name: shown_name(&account),
            name: account.name,
            role: role(account.role),
            control_others: body.control_others,
        }
        .into())
    }

    async fn list_remote_devices(&self, caller: Caller) -> Outcome<RemoteDeviceList> {
        let (service, who, viewer) = self.remote_gate(&caller).await?;
        viewer.may(Feature::RemoteControl).map_err(problem)?;
        let devices: Vec<RemoteDevice> = service.list(&who).iter().map(into_contract).collect::<Result<_, _>>()?;
        Ok(RemoteDeviceList { devices, server_time_ms: service.now_ms() }.into())
    }

    async fn announce_remote_device(&self, caller: Caller, body: RemoteAnnounce) -> Outcome<RemoteAnnounced> {
        let (service, who, _) = self.remote_gate(&caller).await?;
        let hub = service.hub();
        let announce = Announce {
            user_id: who.id,
            user_name: who.name.clone(),
            session_id: who.session.clone(),
            device_id: body.device_id.unwrap_or_default(),
            v: u32::try_from(body.v.unwrap_or(0)).unwrap_or(0),
            name: body.name.unwrap_or_default(),
            kind: body.kind.unwrap_or_default(),
            caps: capabilities(body.capabilities.as_ref()),
        };
        let device = hub.announce(announce).map_err(|error| {
            tracing::info!(cat = "remotectl", user = %who.name, %error, "remote device announce refused");
            hub_problem(error)
        })?;
        tracing::info!(
            cat = "remotectl",
            session = %format!("rc-{}", device.id),
            device = %device.name,
            kind = %device.kind,
            user = %who.name,
            v = device.v,
            "remote device announced"
        );
        let l = hub.limits();
        Ok(RemoteAnnounced {
            v: i32::try_from(device.v).unwrap_or(1),
            min_v: i32::try_from(MIN_VERSION).unwrap_or(1),
            device_id: device.id,
            name: device.name,
            kind: device.kind,
            capabilities: RemoteCapabilities {
                media_kinds: Some(device.caps.media_kinds),
                features: Some(device.caps.features),
            },
            heartbeat_sec: secs(l.heartbeat_every),
            open_within_sec: secs(l.announce_grace),
            server_time_ms: service.now_ms(),
        }
        .into())
    }

    async fn forget_remote_device(&self, caller: Caller, device_id: String) -> Outcome<()> {
        let (service, who, _) = self.remote_gate(&caller).await?;
        service.hub().remove(&device_id, who.id, &who.session).map_err(hub_problem)?;
        tracing::debug!(cat = "remotectl", session = %format!("rc-{device_id}"), user = %who.name, "remote device asked to be forgotten");
        Ok(().into())
    }

    async fn open_remote_channel(&self, caller: Caller, device_id: String) -> Outcome<Response> {
        let (service, who, viewer) = self.remote_gate(&caller).await?;
        // Watches the sign-in: when it ends, so does the channel, and the device goes with it.
        let signed_in = self.core.events(viewer, None).map_err(|_| too_many())?;
        let (conn, device) = service.hub().attach(&device_id, who.id, &who.session).map_err(|error| {
            tracing::debug!(cat = "remotectl", session = %format!("rc-{device_id}"), user = %who.name, %error, "remote device channel refused");
            hub_problem(error)
        })?;
        tracing::info!(cat = "remotectl", session = %format!("rc-{device_id}"), device = %device.name, user = %who.name, "remote device connected");
        let (tx, rx) = mpsc::channel(8);
        tokio::spawn(channel(service.clone(), who, device, conn, signed_in, tx));
        Ok(events::fed(rx).into())
    }

    async fn report_remote_state(
        &self,
        caller: Caller,
        device_id: String,
        body: RemoteDeviceState,
    ) -> Outcome<RemoteStateTaken> {
        let (service, who, _) = self.remote_gate(&caller).await?;
        let state: DeviceState = from_contract(&body, "invalid", "The state isn't right")?;
        service.hub().report(&device_id, who.id, &who.session, &state).map_err(hub_problem)?;
        Ok(RemoteStateTaken { server_time_ms: service.now_ms() }.into())
    }

    async fn answer_remote_command(&self, caller: Caller, device_id: String, body: RemoteAnswer) -> Outcome<()> {
        let (service, who, _) = self.remote_gate(&caller).await?;
        let why = body.error.as_deref().unwrap_or_default();
        let session = format!("rc-{device_id}");
        service.hub().ack(&device_id, who.id, &who.session, &body.id, body.ok, why).map_err(|error| {
            tracing::debug!(cat = "remotectl", session = %session, command = %body.id, %error, "remote command answer not taken");
            hub_problem(error)
        })?;
        tracing::debug!(cat = "remotectl", session = %session, command = %body.id, ok = body.ok, "remote command answered");
        Ok(().into())
    }

    async fn send_remote_command(
        &self,
        caller: Caller,
        device_id: String,
        body: RemoteCommand,
    ) -> Outcome<RemoteCommandDone> {
        let (service, who, viewer) = self.remote_gate(&caller).await?;
        // Whether this profile may play on other devices at all is the profile's own limit.
        viewer.may(Feature::RemoteControl).map_err(problem)?;
        let mut body = body;
        // A show is played by its next episode, as its own page plays it. The hub looks at the limits of both.
        if body.r#type == "play"
            && let Some(id) = body.item_id.as_deref().and_then(|id| id.parse().ok())
            && self.library.item_for(viewer.account.id, id).is_some_and(|i| i.kind == wms_library::ItemKind::Show)
            && let Some(next) = self.library.next_episode(viewer, id).await.map_err(library_problem)?
        {
            body.item_id = Some(next.id.to_string());
        }
        let command: Command = from_contract(&body, "bad_command", "That isn't a command")?;
        let mut time = TimeUp::default();
        if Service::starts_playing(&command.kind) {
            time.caller = !self.core.screen_time(viewer, viewer.account.id).await.map_err(problem)?.allowed;
            if let Some(device) = service.device(&who, &device_id).filter(|d| d.user_id != who.id) {
                // A failure to find out is no reason to refuse: the device's own player enforces its time too.
                time.owner = self.core.screen_time_guarding(device.user_id).await.is_ok_and(|v| !v.allowed);
            }
        }
        let sent = service.send(&who, &device_id, command, time).await.map_err(control_problem)?;
        Ok(RemoteCommandDone { source_stopped: sent.source_stopped }.into())
    }

    async fn stream_remote_events(&self, caller: Caller) -> Outcome<Response> {
        let (service, who, viewer) = self.remote_gate(&caller).await?;
        viewer.may(Feature::RemoteControl).map_err(problem)?;
        let signed_in = self.core.events(viewer, None).map_err(|_| too_many())?;
        let sub = service.hub().subscribe(who.id).map_err(hub_problem)?;
        let (tx, rx) = mpsc::channel(8);
        let account = viewer.account.clone();
        tokio::spawn(watching(self.core.clone(), service.clone(), (account, viewer.session), who, sub, signed_in, tx));
        Ok(events::fed(rx).into())
    }
}

/// Writes one event, and says whether there is still someone to read it.
async fn tell(tx: &mpsc::Sender<Bytes>, name: &str, data: &impl Serialize) -> bool {
    match events::named(name, data) {
        Some(bytes) => tx.send(bytes).await.is_ok(),
        None => false,
    }
}

async fn bye(tx: &mpsc::Sender<Bytes>, reason: &str) {
    tell(tx, "bye", &serde_json::json!({ "reason": reason })).await;
}

/// A device's channel: hello, a command for each thing it is asked to do, and bye with why it ended. Only the
/// device's own sign-in opens it.
async fn channel(
    service: Service,
    who: Controller,
    device: wms_together::Device,
    mut conn: wms_together::Conn,
    mut signed_in: Events,
    tx: mpsc::Sender<Bytes>,
) {
    let hub = service.hub().clone();
    let beat = service.beat();
    let session = format!("rc-{}", device.id);
    let mut why = String::from("the device closed it");
    let hello = serde_json::json!({
        "v": device.v,
        "deviceId": device.id,
        "capabilities": device.caps,
        "heartbeatSec": hub.limits().heartbeat_every.as_secs(),
        "serverTimeMs": service.now_ms(),
    });
    let mut open = tell(&tx, "hello", &hello).await;
    let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + beat, beat);
    while open {
        tokio::select! {
            () = tx.closed() => break,
            command = conn.recv() => match command {
                Some(command) => {
                    // A command that can't be written isn't lost quietly: the channel ends, and ending it fails
                    // everything still waiting for this device.
                    let mut json = serde_json::to_value(&command).unwrap_or_default();
                    worded(&mut json);
                    if !tell(&tx, "command", &json).await {
                        why = "a command could not be written to it".into();
                        break;
                    }
                }
                None => {
                    why = conn.why().unwrap_or_else(|| "closed".into());
                    bye(&tx, &why).await;
                    break;
                }
            },
            change = signed_in.next() => match change {
                Ok(Some(_)) => {}
                // The sign-in ended (signed out, another profile, the account deleted): the device is gone with it.
                _ => {
                    why = "signed-out".into();
                    let _ = hub.remove(&device.id, who.id, &who.session);
                    bye(&tx, &why).await;
                    break;
                }
            },
            _ = ticks.tick() => {
                if !service.settings().await.remote_control {
                    why = "disabled".into();
                    let _ = hub.remove(&device.id, who.id, &who.session);
                    bye(&tx, &why).await;
                    break;
                }
                hub.sweep();
                open = tx.send(events::still_here()).await.is_ok();
            },
        }
    }
    hub.detach(&device.id, conn.id());
    tracing::info!(cat = "remotectl", session = %session, why = %why, "remote device disconnected");
}

/// A controller's stream: every device it may control, then each that appears, changes or leaves. A controller that
/// reads slowly gets fewer, later, whole updates, never a backlog.
async fn watching(
    core: core::Core,
    service: Service,
    (account, session): (core::Account, i64),
    mut who: Controller,
    sub: wms_together::Sub,
    mut signed_in: Events,
    tx: mpsc::Sender<Bytes>,
) {
    let mut grants: watch::Receiver<u64> = service.grants();
    let mut watcher = Watcher::default();
    let beat = service.beat();
    let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + beat, beat);
    let mut again = true;
    // Done once the profile may no longer play on other devices, or the sign-in is over.
    let over = core.session_over_or(session, |v| !v.limits.can(Feature::RemoteControl));
    tokio::pin!(over);
    loop {
        if again {
            again = false;
            let devices: Vec<Value> = watcher
                .snapshot(&service, &who)
                .iter()
                .map(|d| {
                    let mut json = serde_json::to_value(d).unwrap_or_default();
                    worded(&mut json);
                    json
                })
                .collect();
            let snapshot = serde_json::json!({ "devices": devices, "serverTimeMs": service.now_ms() });
            if !tell(&tx, "snapshot", &snapshot).await {
                return;
            }
        }
        tokio::select! {
            () = tx.closed() => return,
            () = &mut over => {
                let signed = core.session_alive(session).await.unwrap_or(false);
                bye(&tx, if signed { "disabled" } else { "signed-out" }).await;
                return;
            }
            changed = grants.changed() => {
                if changed.is_err() {
                    return;
                }
                // Who may control whose devices just changed: say it all again now.
                who.controls_others = core.controls_others(&account).await.unwrap_or(false);
                again = true;
            }
            change = signed_in.next() => match change {
                Ok(Some((_, Change::Me(_) | Change::Accounts))) => {
                    who.controls_others = core.controls_others(&account).await.unwrap_or(false);
                    again = true;
                }
                Ok(Some(_)) => {}
                _ => {
                    bye(&tx, "signed-out").await;
                    return;
                }
            },
            () = sub.changed() => {
                tokio::select! {
                    () = tokio::time::sleep(PACE) => {}
                    () = tx.closed() => return,
                }
                let ids = sub.take();
                for seen in watcher.changes(&service, &who, &ids) {
                    let sent = match &seen {
                        Seen::Device(view) => {
                            let mut json = serde_json::to_value(view).unwrap_or_default();
                            worded(&mut json);
                            tell(&tx, "device", &json).await
                        }
                        Seen::Gone(id) => tell(&tx, "gone", &serde_json::json!({ "id": id })).await,
                    };
                    if !sent {
                        return;
                    }
                }
            }
            _ = ticks.tick() => {
                if !service.settings().await.remote_control {
                    bye(&tx, "disabled").await;
                    return;
                }
                service.hub().sweep();
                // What this account may control, or see, may have changed: say it all again.
                who.controls_others = core.controls_others(&account).await.unwrap_or(false);
                again = true;
            }
        }
    }
}
