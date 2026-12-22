// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Remote control and watch parties, through the same typed client the apps use, and the two streams by hand.

#![allow(clippy::unwrap_used)]

mod support;

use std::{
    fmt::Debug,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use http::{Request, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper_util::{client::legacy::Client as Http, rt::TokioExecutor};
use serde_json::{Value, json};
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, Secret, types::*};
use wms_together::{
    ItemInfo, Items, Limits, Options, PartyConfig, Service, Switches, SystemClock, TogetherSettings, User,
    service::Answer,
};

/// What an item is called here: 7 and 9 are videos, 6 is a photo, 8 is a video one account can't see.
#[derive(Clone)]
struct Titles {
    hidden_from: Arc<AtomicI64>,
}

impl Items for Titles {
    fn find(&self, user: i64, item: i64) -> Option<ItemInfo> {
        let kind = match item {
            6 => "photo",
            7 | 8 => "video",
            _ => return None,
        };
        if item == 8 && self.hidden_from.load(Ordering::SeqCst) == user {
            return None;
        }
        Some(ItemInfo { title: format!("Test {kind} {item}"), kind: kind.into() })
    }
}

/// The two switches, which a test turns.
struct Toggles {
    remote: Arc<AtomicBool>,
    party: Arc<AtomicBool>,
}

impl Switches for Toggles {
    fn read(&self) -> Answer<'_, TogetherSettings> {
        let settings = TogetherSettings {
            remote_control: self.remote.load(Ordering::SeqCst),
            syncplay: self.party.load(Ordering::SeqCst),
            ..TogetherSettings::default()
        };
        Box::pin(std::future::ready(settings))
    }
}

const LONG: Duration = Duration::from_secs(300);

struct World {
    server: Server,
    service: Service,
    owner: Client<Wire>,
    owner_id: i64,
    ada_id: i64,
    bo_id: i64,
    hidden_from: Arc<AtomicI64>,
    remote: Arc<AtomicBool>,
    party: Arc<AtomicBool>,
}

/// A server with the service, an administrator `owner`, and two adults, `ada` and `bo`.
async fn world(beat: Duration) -> World {
    world_with(beat, 50).await
}

/// The same, where an account may send `burst` commands at once.
async fn world_with(beat: Duration, burst: u32) -> World {
    world_party(beat, burst, PartyConfig::default()).await
}

/// The same, with the watch parties' numbers chosen.
async fn world_party(beat: Duration, burst: u32, rooms: PartyConfig) -> World {
    let (remote, party) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicBool::new(true)));
    let hidden_from = Arc::new(AtomicI64::new(0));
    let limits = Limits { command_burst: burst, ..Limits::default() };
    let toggles = Toggles { remote: remote.clone(), party: party.clone() };
    let titles = Titles { hidden_from: hidden_from.clone() };
    let service = Service::with(toggles, titles, limits, rooms, beat, Arc::new(SystemClock));
    service.start();
    let server = Server::start_built({
        let service = service.clone();
        move |app| app.together(service)
    })
    .await;
    let owner = server.owner().await;
    let mut ids = Vec::new();
    for name in ["ada", "bo"] {
        let new =
            NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
        ids.push(owner.create_account(&new).await.unwrap().id.parse::<i64>().unwrap());
    }
    let owner_id = owner.get_me().await.unwrap().id.parse().unwrap();
    World { server, service, owner, owner_id, ada_id: ids[0], bo_id: ids[1], hidden_from, remote, party }
}

/// A new sign-in of an account, and its token for the streams.
async fn login(server: &Server, name: &str) -> (Client<Wire>, Secret) {
    let token = server.token(name).await;
    (server.client().with_token(token.clone()), token)
}

fn problem<T: Debug>(result: Result<T, Error>) -> Box<Problem> {
    match result {
        Err(Error::Problem(problem)) => problem,
        other => panic!("expected a problem, not {other:?}"),
    }
}

fn is<T: Debug>(result: Result<T, Error>, status: i32, code: &str) -> Box<Problem> {
    let problem = problem(result);
    assert_eq!((problem.status, problem.code.as_str()), (status, code), "{problem:?}");
    problem
}

fn announce(value: Value) -> RemoteAnnounce {
    serde_json::from_value(value).unwrap()
}

fn state(value: Value) -> RemoteDeviceState {
    serde_json::from_value(value).unwrap()
}

fn command(value: Value) -> RemoteCommand {
    serde_json::from_value(value).unwrap()
}

fn answer(id: &str, ok: bool, error: Option<&str>) -> RemoteAnswer {
    RemoteAnswer { id: id.into(), ok, error: error.map(Into::into) }
}

/// A device that plays video, and can seek and keep a queue.
async fn tv(client: &Client<Wire>, name: &str) -> String {
    let said = json!({ "name": name, "kind": "tv", "capabilities": { "mediaKinds": ["video"], "features": ["seek", "queue"] } });
    client.announce_remote_device(&announce(said)).await.unwrap().device_id
}

/// A stream of events, read as they come.
struct Stream {
    body: Incoming,
    text: String,
}

/// Opens a stream. It answers with the stream, or with what was said when it isn't one.
async fn open(server: &Server, path: &str, token: &Secret) -> Result<Stream, (StatusCode, Value)> {
    let http: Http<_, Full<Bytes>> = Http::builder(TokioExecutor::new()).build_http();
    let request = Request::get(format!("http://{}{path}", server.address))
        .header(header::AUTHORIZATION, format!("Bearer {}", token.expose()))
        .body(Full::new(Bytes::new()))
        .unwrap();
    let answered = http.request(request).await.unwrap();
    let status = answered.status();
    if status != StatusCode::OK {
        let text = answered.into_body().collect().await.unwrap().to_bytes();
        return Err((status, serde_json::from_slice(&text).unwrap()));
    }
    assert_eq!(answered.headers()[header::CONTENT_TYPE], "text/event-stream");
    Ok(Stream { body: answered.into_body(), text: String::new() })
}

impl Stream {
    /// The next event's name and data, or `None` once the stream is over.
    async fn next(&mut self) -> Option<(String, Value)> {
        loop {
            if let Some((message, rest)) = self.text.split_once("\n\n") {
                let (message, rest) = (message.to_owned(), rest.to_owned());
                self.text = rest;
                // A line that only shows the connection works.
                if message.starts_with(':') {
                    continue;
                }
                let (name, data) = message.strip_prefix("event: ").unwrap().split_once("\ndata: ").unwrap();
                return Some((name.to_owned(), serde_json::from_str(data).unwrap()));
            }
            let frame = tokio::time::timeout(Duration::from_secs(10), self.body.frame()).await;
            let frame = frame.expect("no event came").and_then(Result::ok)?;
            if let Some(data) = frame.data_ref() {
                self.text.push_str(std::str::from_utf8(data).unwrap());
            }
        }
    }

    /// The next event, which must be this one.
    async fn expect(&mut self, name: &str) -> Value {
        let (got, data) = self.next().await.unwrap_or_else(|| panic!("the stream ended, wanted {name}"));
        assert_eq!(got, name, "{data}");
        data
    }
}

/// Reads a controller's stream to its end, which must be for `reason`. It may first be told of the device going, or
/// of everything again: those race the end.
async fn until_bye(watching: &mut Stream, reason: &str) {
    loop {
        let (name, data) = watching.next().await.unwrap();
        if name == "bye" {
            assert_eq!(data["reason"], reason);
            return;
        }
        assert!(["snapshot", "device", "gone"].contains(&name.as_str()), "{name}");
    }
}

fn channel_path(id: &str) -> String {
    format!("/api/v2/remote-control/devices/{id}/channel")
}

#[tokio::test]
async fn a_server_without_the_service_says_so_everywhere() {
    let server = Server::start_bare().await;
    let owner = server.owner().await;
    let id = "x";
    let body = RemoteAccountChange { control_others: true };
    is(owner.get_remote_control().await, 503, "unavailable");
    is(owner.list_remote_control_accounts().await, 503, "unavailable");
    is(owner.set_remote_control_account("1", &body).await, 503, "unavailable");
    is(owner.list_remote_devices().await, 503, "unavailable");
    is(owner.announce_remote_device(&announce(json!({}))).await, 503, "unavailable");
    is(owner.forget_remote_device(id).await, 503, "unavailable");
    is(owner.report_remote_state(id, &state(json!({}))).await, 503, "unavailable");
    is(owner.answer_remote_command(id, &answer("c", true, None)).await, 503, "unavailable");
    is(owner.send_remote_command(id, &command(json!({ "type": "pause" }))).await, 503, "unavailable");
    is(owner.close_sync_room(id, &CloseSyncRoomQuery::default()).await, 503, "unavailable");
    is(owner.leave_sync_room(id, &SyncSeat { member: "m".into() }).await, 503, "unavailable");
    is(owner.get_syncplay().await, 503, "unavailable");
    is(
        owner.join_sync_room(&SyncJoin { code: Some("ABCDEF".into()), ..SyncJoin::default() }).await,
        503,
        "unavailable",
    );
    is(owner.ping_sync_room(id, &SyncPing { member: "m".into(), t0: 1.0, rtt_ms: None }).await, 503, "unavailable");
    let token = server.token("owner").await;
    for path in ["/api/v2/remote-control/devices/x/channel", "/api/v2/remote-control/events"] {
        let (status, _, text) = server.raw("GET", path, Some(token.expose()), None).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{path}");
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["code"], "unavailable");
    }
}

#[tokio::test]
async fn the_feature_says_what_it_offers_and_to_whom() {
    let w = world(LONG).await;
    let (ada, _) = login(&w.server, "ada").await;
    let info = ada.get_remote_control().await.unwrap();
    assert!(info.enabled && info.can_control && !info.control_others);
    assert_eq!((info.v, info.min_v), (1, 1));
    assert!(info.kinds.contains(&"tv".to_owned()) && info.features.contains(&"seek".to_owned()));
    assert!(info.media_kinds.contains(&"video".to_owned()) && info.navigate_keys.contains(&"select".to_owned()));
    assert_eq!((info.limits.command_queue, info.limits.state_bytes, info.limits.command_bytes), (16, 32768, 8192));
    assert_eq!(info.limits.queue_items, 200);
    // With the server's switch off nobody may steer, and it says so.
    w.remote.store(false, Ordering::SeqCst);
    let info = ada.get_remote_control().await.unwrap();
    assert!(!info.enabled && !info.can_control);
}

#[tokio::test]
async fn a_profile_with_remote_control_off_sees_and_steers_no_devices() {
    let w = world(LONG).await;
    let (ada, token) = login(&w.server, "ada").await;
    let id = tv(&ada, "Test TV").await;
    let mut watching = open(&w.server, "/api/v2/remote-control/events", &token).await.unwrap();
    watching.expect("snapshot").await;

    let off =
        witty_client_api::types::Limits { off: Some(vec![LimitFeature::RemoteControl]), ..Default::default() };
    w.owner.set_limits(&w.ada_id.to_string(), &off).await.unwrap();

    // A stream that was open ends, and nothing of the controlling side answers.
    until_bye(&mut watching, "disabled").await;
    is(ada.list_remote_devices().await, 403, "feature_off");
    is(ada.send_remote_command(&id, &command(json!({ "type": "pause" }))).await, 403, "feature_off");
    let (status, said) = open(&w.server, "/api/v2/remote-control/events", &token).await.err().unwrap();
    assert_eq!((status, said["code"].as_str()), (StatusCode::FORBIDDEN, Some("feature_off")));
    assert!(!ada.get_remote_control().await.unwrap().can_control);
    // The profile's own screen can still be a device, for whoever may steer it.
    tv(&ada, "Other TV").await;
}

#[tokio::test]
async fn a_device_is_steered_from_another_sign_in_and_forgotten() {
    let w = world(LONG).await;
    let (device, token) = login(&w.server, "ada").await;
    let (phone, _) = login(&w.server, "ada").await;
    let id = tv(&device, "Test TV").await;
    let unconnected = tv(&device, "Spare").await;

    // A name given, a kind kept, and only what both sides know of what it can do.
    let said =
        announce(json!({ "name": "Other", "kind": "toaster", "capabilities": { "features": ["seek", "teleport"] } }));
    let other = device.announce_remote_device(&said).await.unwrap();
    assert_eq!((other.kind.as_str(), other.capabilities.features), ("other", Some(vec!["seek".to_owned()])));
    assert!(other.heartbeat_sec > 0 && other.open_within_sec > 0 && other.server_time_ms > 0);

    let mut channel = open(&w.server, &channel_path(&id), &token).await.unwrap();
    let hello = channel.expect("hello").await;
    assert_eq!((hello["deviceId"].as_str(), hello["v"].as_i64()), (Some(id.as_str()), Some(1)));

    // The device's own sign-in is told it's this one, another sign-in of the account isn't.
    let mine = device.list_remote_devices().await.unwrap();
    let found = mine.devices.iter().find(|d| d.id == id).unwrap();
    assert!(found.online && found.mine && found.this_session && found.state.status.as_deref() == Some("idle"));
    let theirs = phone.list_remote_devices().await.unwrap();
    assert!(theirs.devices.iter().all(|d| d.mine && !d.this_session) && theirs.server_time_ms > 0);

    // What it is playing is shown with its title, and a queue is shown only as far as it may be seen.
    let playing = state(json!({ "status": "playing", "itemId": "7", "positionSec": 31, "durationSec": 5400, "rate": 1,
        "volume": 0.5, "queue": ["7", "9"], "queueIndex": 0, "audioTracks": [{ "id": "a1", "label": "English" }] }));
    assert!(device.report_remote_state(&id, &playing).await.unwrap().server_time_ms > 0);
    let shown = phone.list_remote_devices().await.unwrap().devices.into_iter().find(|d| d.id == id).unwrap();
    assert_eq!(
        (shown.title.as_deref(), shown.item_kind.as_deref(), shown.hidden),
        (Some("Test video 7"), Some("video"), None)
    );
    assert_eq!(shown.state.queue, Some(vec!["7".to_owned(), "0".to_owned()]));
    assert_eq!(shown.state.audio_tracks.unwrap()[0].label.as_deref(), Some("English"));

    // A command reaches the device, which answers it.
    let sending = tokio::spawn({
        let (phone, id) = (phone.clone(), id.clone());
        async move { phone.send_remote_command(&id, &command(json!({ "type": "pause" }))).await }
    });
    let sent = channel.expect("command").await;
    assert_eq!((sent["type"].as_str(), sent["sender"]["userName"].as_str()), (Some("pause"), Some("ada")));
    assert!(sent["sentAt"].as_i64().unwrap() > 0);
    device.answer_remote_command(&id, &answer(sent["id"].as_str().unwrap(), true, None)).await.unwrap();
    assert_eq!(sending.await.unwrap().unwrap().source_stopped, None);

    // A play carries the item, and is answered the same way.
    let sending = tokio::spawn({
        let (phone, id) = (phone.clone(), id.clone());
        async move {
            phone.send_remote_command(&id, &command(json!({ "type": "play", "itemId": "7", "positionSec": 12 }))).await
        }
    });
    let sent = channel.expect("command").await;
    assert_eq!((sent["itemId"].as_str(), sent["positionSec"].as_f64()), (Some("7"), Some(12.0)));
    device.answer_remote_command(&id, &answer(sent["id"].as_str().unwrap(), true, None)).await.unwrap();
    sending.await.unwrap().unwrap();

    // A device that says no is passed on, with its words.
    let sending = tokio::spawn({
        let (phone, id) = (phone.clone(), id.clone());
        async move { phone.send_remote_command(&id, &command(json!({ "type": "resume" }))).await }
    });
    let sent = channel.expect("command").await;
    device.answer_remote_command(&id, &answer(sent["id"].as_str().unwrap(), false, Some("Not now"))).await.unwrap();
    let refused = is(sending.await.unwrap(), 409, "refused");
    assert_eq!(refused.detail.as_deref(), Some("Not now"));
    // The same answer twice is nothing waiting.
    is(device.answer_remote_command(&id, &answer(sent["id"].as_str().unwrap(), true, None)).await, 404, "no_command");

    // What can't go is refused before it reaches the device.
    is(phone.send_remote_command(&id, &command(json!({ "type": "volume" }))).await, 400, "bad_command");
    is(phone.send_remote_command(&id, &command(json!({ "type": "juggle" }))).await, 400, "bad_command");
    is(
        phone.send_remote_command(&id, &command(json!({ "type": "play", "itemId": "seven" }))).await,
        400,
        "bad_command",
    );
    is(phone.send_remote_command(&id, &command(json!({ "type": "mute", "muted": true }))).await, 409, "unsupported");
    is(phone.send_remote_command(&id, &command(json!({ "type": "play", "itemId": "6" }))).await, 409, "unsupported");
    is(phone.send_remote_command(&id, &command(json!({ "type": "play", "itemId": "99" }))).await, 404, "no_item");
    w.hidden_from.store(w.ada_id, Ordering::SeqCst);
    is(phone.send_remote_command(&id, &command(json!({ "type": "play", "itemId": "8" }))).await, 404, "no_item");
    w.hidden_from.store(0, Ordering::SeqCst);
    is(phone.send_remote_command(&unconnected, &command(json!({ "type": "pause" }))).await, 409, "offline");
    is(phone.send_remote_command("nothing", &command(json!({ "type": "pause" }))).await, 404, "no_device");

    // Only the sign-in that announced a device is the device: another of the same account is a stranger to it.
    is(phone.forget_remote_device(&id).await, 404, "no_device");
    is(phone.report_remote_state(&id, &playing).await, 404, "no_device");
    is(phone.answer_remote_command(&id, &answer("c", true, None)).await, 404, "no_device");
    let (status, _) = open(&w.server, &channel_path(&id), &w.server.token("ada").await).await.err().unwrap();
    assert_eq!(status, StatusCode::NOT_FOUND);

    device.forget_remote_device(&id).await.unwrap();
    assert!(phone.list_remote_devices().await.unwrap().devices.iter().all(|d| d.id != id));
    assert_eq!(channel.expect("bye").await["reason"], "removed");
    assert!(channel.next().await.is_none());
}

#[tokio::test]
async fn taking_over_hands_what_is_playing_to_another_device() {
    let w = world(LONG).await;
    let (ada, token) = login(&w.server, "ada").await;
    let (old, new) = (tv(&ada, "Old").await, tv(&ada, "New").await);
    let mut at_old = open(&w.server, &channel_path(&old), &token).await.unwrap();
    let mut at_new = open(&w.server, &channel_path(&new), &token).await.unwrap();
    at_old.expect("hello").await;
    at_new.expect("hello").await;
    let paused = state(
        json!({ "status": "paused", "itemId": "7", "positionSec": 100, "durationSec": 5000, "rate": 1, "audio": "a1" }),
    );
    ada.report_remote_state(&old, &paused).await.unwrap();
    // It hands over from something that isn't there, to itself, and from something that plays nothing.
    is(ada.send_remote_command(&new, &command(json!({ "type": "cast", "from": "nothing" }))).await, 404, "no_device");
    is(ada.send_remote_command(&new, &command(json!({ "type": "cast", "from": new }))).await, 400, "bad_command");
    is(ada.send_remote_command(&old, &command(json!({ "type": "cast", "from": new }))).await, 409, "nothing_playing");

    let sending = tokio::spawn({
        let (ada, new, old) = (ada.clone(), new.clone(), old.clone());
        async move { ada.send_remote_command(&new, &command(json!({ "type": "cast", "from": old }))).await }
    });
    let play = at_new.expect("command").await;
    assert_eq!(
        (play["type"].as_str(), play["itemId"].as_str(), play["positionSec"].as_f64()),
        (Some("play"), Some("7"), Some(100.0))
    );
    assert_eq!(play["audio"], "a1");
    ada.answer_remote_command(&new, &answer(play["id"].as_str().unwrap(), true, None)).await.unwrap();
    let stop = at_old.expect("command").await;
    assert_eq!(stop["type"], "stop");
    ada.answer_remote_command(&old, &answer(stop["id"].as_str().unwrap(), true, None)).await.unwrap();
    assert_eq!(sending.await.unwrap().unwrap().source_stopped, Some(true));
}

#[tokio::test]
async fn only_an_administrators_word_lets_an_account_steer_another_accounts_devices() {
    let w = world(LONG).await;
    let (ada, _) = login(&w.server, "ada").await;
    let id = tv(&ada, "Ada's TV").await;
    ada.report_remote_state(
        &id,
        &state(json!({ "status": "playing", "itemId": "8", "positionSec": 5, "durationSec": 50, "rate": 1 })),
    )
    .await
    .unwrap();
    // Not even an administrator sees another account's devices without being given them.
    assert!(w.owner.list_remote_devices().await.unwrap().devices.is_empty());
    is(w.owner.send_remote_command(&id, &command(json!({ "type": "pause" }))).await, 404, "no_device");

    // Nobody but an administrator says who may.
    let allow = RemoteAccountChange { control_others: true };
    is(ada.set_remote_control_account(&w.ada_id.to_string(), &allow).await, 403, "forbidden");
    is(ada.list_remote_control_accounts().await, 403, "forbidden");
    is(w.owner.set_remote_control_account("abc", &allow).await, 400, "invalid");
    is(w.owner.set_remote_control_account("999999", &allow).await, 404, "not_found");
    let listed = w.owner.list_remote_control_accounts().await.unwrap();
    assert!(listed.enabled && listed.accounts.len() == 3 && listed.accounts.iter().all(|a| !a.control_others));
    let admin = listed.accounts.iter().find(|a| a.id == w.owner_id.to_string()).unwrap();
    assert_eq!((admin.name.as_str(), admin.role), ("owner", Role::Admin));
    let owner_token = w.server.token("owner").await;
    let path = format!("/api/v2/remote-control/accounts/{}", w.bo_id);
    let (status, _, text) =
        w.server.raw("PUT", &path, Some(owner_token.expose()), Some(("application/json", "{}"))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{text}");

    let given = w.owner.set_remote_control_account(&w.owner_id.to_string(), &allow).await.unwrap();
    assert!(given.control_others);
    assert!(w.owner.get_remote_control().await.unwrap().control_others);
    let seen = w.owner.list_remote_devices().await.unwrap().devices;
    assert_eq!(seen.len(), 1);
    assert!(!seen[0].mine && seen[0].user_name == "ada");
    assert_eq!(seen[0].title.as_deref(), Some("Test video 8"));
    // What it plays is shown only to those who may see it.
    w.hidden_from.store(w.owner_id, Ordering::SeqCst);
    let seen = w.owner.list_remote_devices().await.unwrap().devices;
    assert_eq!((seen[0].hidden, seen[0].title.clone(), seen[0].state.item_id.clone()), (Some(true), None, None));
    w.hidden_from.store(0, Ordering::SeqCst);
    // The device isn't connected, which is told to the one who may steer it.
    is(w.owner.send_remote_command(&id, &command(json!({ "type": "pause" }))).await, 409, "offline");

    let taken = RemoteAccountChange { control_others: false };
    assert!(!w.owner.set_remote_control_account(&w.owner_id.to_string(), &taken).await.unwrap().control_others);
    assert!(w.owner.list_remote_devices().await.unwrap().devices.is_empty());
}

#[tokio::test]
async fn a_controller_is_told_as_devices_come_change_and_go() {
    let w = world(LONG).await;
    let (ada, token) = login(&w.server, "ada").await;
    let owner_token = w.server.token("owner").await;
    let mut watching = open(&w.server, "/api/v2/remote-control/events", &token).await.unwrap();
    assert_eq!(watching.expect("snapshot").await["devices"], json!([]));
    let mut owner_watching = open(&w.server, "/api/v2/remote-control/events", &owner_token).await.unwrap();
    owner_watching.expect("snapshot").await;

    let id = tv(&ada, "Test TV").await;
    let shown = watching.expect("device").await;
    assert_eq!((shown["id"].as_str(), shown["online"].as_bool()), (Some(id.as_str()), Some(false)));
    ada.report_remote_state(
        &id,
        &state(json!({ "status": "playing", "itemId": "7", "positionSec": 1, "durationSec": 9, "rate": 1 })),
    )
    .await
    .unwrap();
    let shown = watching.expect("device").await;
    assert_eq!((shown["state"]["status"].as_str(), shown["title"].as_str()), (Some("playing"), Some("Test video 7")));

    // The owner isn't told of it until allowed, and then is told of everything.
    let allow = RemoteAccountChange { control_others: true };
    w.owner.set_remote_control_account(&w.owner_id.to_string(), &allow).await.unwrap();
    let all = owner_watching.expect("snapshot").await;
    assert_eq!(all["devices"].as_array().unwrap().len(), 1);
    // Everyone watching looks again when who may control what changes.
    assert_eq!(watching.expect("snapshot").await["devices"].as_array().unwrap().len(), 1);

    ada.forget_remote_device(&id).await.unwrap();
    assert_eq!(watching.expect("gone").await["id"], id.as_str());
    assert_eq!(owner_watching.expect("gone").await["id"], id.as_str());
}

#[tokio::test]
async fn an_account_may_have_only_so_many_streams_open() {
    let w = world(LONG).await;
    let (_, token) = login(&w.server, "ada").await;
    let mut open_ones = Vec::new();
    for _ in 0..8 {
        open_ones.push(open(&w.server, "/api/v2/remote-control/events", &token).await.unwrap());
    }
    let (status, problem) = open(&w.server, "/api/v2/remote-control/events", &token).await.err().unwrap();
    assert_eq!((status, problem["code"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("too_many")));
    // Closing one makes room.
    open_ones.pop();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(open(&w.server, "/api/v2/remote-control/events", &token).await.is_ok());
}

#[tokio::test]
async fn a_stream_ends_with_the_sign_in_it_was_opened_by() {
    let w = world(LONG).await;
    let (ada, token) = login(&w.server, "ada").await;
    let id = tv(&ada, "Test TV").await;
    let mut channel = open(&w.server, &channel_path(&id), &token).await.unwrap();
    channel.expect("hello").await;
    let mut watching = open(&w.server, "/api/v2/remote-control/events", &token).await.unwrap();
    watching.expect("snapshot").await;

    let viewer = w.server.core.viewer(token.expose()).await.unwrap().unwrap();
    w.server.core.sign_out(&viewer, viewer.session).await.unwrap();
    assert_eq!(channel.expect("bye").await["reason"], "signed-out");
    until_bye(&mut watching, "signed-out").await;
    assert!(channel.next().await.is_none() && watching.next().await.is_none());
    // The device went with the sign-in.
    assert!(w.service.hub().device(&id).is_none());
}

#[tokio::test]
async fn turning_the_feature_off_ends_what_is_open_and_refuses_the_rest() {
    let w = world(Duration::from_millis(100)).await;
    let (ada, token) = login(&w.server, "ada").await;
    let id = tv(&ada, "Test TV").await;
    let mut channel = open(&w.server, &channel_path(&id), &token).await.unwrap();
    channel.expect("hello").await;
    let mut watching = open(&w.server, "/api/v2/remote-control/events", &token).await.unwrap();
    watching.expect("snapshot").await;

    w.remote.store(false, Ordering::SeqCst);
    assert_eq!(channel.expect("bye").await["reason"], "disabled");
    until_bye(&mut watching, "disabled").await;
    let off = is(ada.list_remote_devices().await, 403, "disabled");
    assert!(off.detail.unwrap().contains("turned off"));
    is(ada.announce_remote_device(&announce(json!({}))).await, 403, "disabled");
    is(ada.send_remote_command(&id, &command(json!({ "type": "pause" }))).await, 403, "disabled");
    let (status, problem) = open(&w.server, "/api/v2/remote-control/events", &token).await.err().unwrap();
    assert_eq!((status, problem["code"].as_str()), (StatusCode::FORBIDDEN, Some("disabled")));
    // The administrator's own answers still work, and say it is off.
    assert!(!w.owner.list_remote_control_accounts().await.unwrap().enabled);
}

/// One request with a body, as it was written.
async fn post(
    server: &Server,
    token: &Secret,
    path: &str,
    kind: &str,
    body: &str,
) -> (StatusCode, http::HeaderMap, String) {
    server.raw("POST", path, Some(token.expose()), Some((kind, body))).await
}

#[tokio::test]
async fn messages_that_are_too_fast_or_too_big_or_not_json_are_refused() {
    let w = world_with(LONG, 5).await;
    let (ada, token) = login(&w.server, "ada").await;
    let id = tv(&ada, "Test TV").await;
    let json = "application/json";
    let path = format!("/api/v2/remote-control/devices/{id}/state");
    let big = format!(r#"{{"status":"idle","screen":"{}"}}"#, "x".repeat(40_000));
    let (status, _, text) = post(&w.server, &token, &path, json, &big).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{text}");
    let (status, _, text) = post(&w.server, &token, &path, "text/plain", r#"{"status":"idle"}"#).await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{text}");

    // An account's commands are counted before the device is looked for: five at once, and then slowly.
    let path = "/api/v2/remote-control/devices/nothing/commands";
    for _ in 0..5 {
        let (status, _, _) = post(&w.server, &token, path, json, r#"{"type":"pause"}"#).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let (status, headers, text) = post(&w.server, &token, path, json, r#"{"type":"pause"}"#).await;
    assert_eq!((status, headers["retry-after"].to_str().unwrap()), (StatusCode::TOO_MANY_REQUESTS, "1"), "{text}");
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["code"], "rate");
}

#[tokio::test]
async fn a_watch_party_is_ended_by_its_host_or_an_administrator_and_left_by_its_members() {
    let w = world(LONG).await;
    let (ada, bo) = (w.server.sign_in("ada").await, w.server.sign_in("bo").await);
    let party = w.service.party();
    let seat = |id: i64, name: &str| User { id, name: name.into(), seat: format!("{name}:window") };
    let make = || {
        let room =
            party.with(|e| e.create(&seat(w.ada_id, "ada"), Options { items: vec![7], ..Options::default() })).unwrap();
        let joined = party.with(|e| e.join(&seat(w.bo_id, "bo"), &room.code)).unwrap();
        (room.id, room.you, joined.you)
    };
    let query = |member: &str| CloseSyncRoomQuery { member: Some(member.into()) };

    let (room, host, guest) = make();
    // Only the host ends it: not a guest, not someone passing the host's seat off as theirs, not anyone without one.
    is(bo.close_sync_room(&room, &query(&guest)).await, 403, "not_host");
    is(bo.close_sync_room(&room, &query(&host)).await, 404, "not_member");
    is(ada.close_sync_room(&room, &CloseSyncRoomQuery::default()).await, 404, "not_member");
    is(ada.close_sync_room("nothing", &query(&host)).await, 404, "no_room");
    ada.close_sync_room(&room, &query(&host)).await.unwrap();
    is(ada.close_sync_room(&room, &query(&host)).await, 404, "no_room");

    // An administrator needs no seat.
    let (room, _, _) = make();
    w.owner.close_sync_room(&room, &CloseSyncRoomQuery::default()).await.unwrap();
    assert_eq!(party.with(|e| e.rooms()), 0);

    // A member gives their seat up, once, and nobody gives up another's.
    let (room, host, guest) = make();
    is(ada.leave_sync_room(&room, &SyncSeat { member: guest.clone() }).await, 404, "not_member");
    bo.leave_sync_room(&room, &SyncSeat { member: guest.clone() }).await.unwrap();
    is(bo.leave_sync_room(&room, &SyncSeat { member: guest }).await, 404, "not_member");
    is(bo.leave_sync_room("nothing", &SyncSeat { member: host.clone() }).await, 404, "no_room");
    assert_eq!(party.with(|e| e.view(&room, &host, w.ada_id)).unwrap().members.len(), 1);

    // With watch parties off for the server, neither works.
    w.party.store(false, Ordering::SeqCst);
    is(ada.close_sync_room(&room, &query(&host)).await, 403, "disabled");
    is(ada.leave_sync_room(&room, &SyncSeat { member: host }).await, 403, "disabled");
}

/// A room of these titles, as the typed client starts one.
fn draft(items: &[&str]) -> SyncRoomDraft {
    SyncRoomDraft {
        items: items.iter().map(|i| (*i).to_owned()).collect(),
        index: None,
        position_sec: None,
        name: None,
        policy: None,
        wait_for_all: None,
        window: None,
    }
}

fn by_code(code: &str) -> SyncJoin {
    SyncJoin { code: Some(code.into()), ..SyncJoin::default() }
}

fn order(member: &str, kind: &str) -> SyncCommand {
    SyncCommand {
        member: member.into(),
        r#type: kind.into(),
        position_sec: None,
        index: None,
        rate: None,
        queue: None,
        if_seq: None,
    }
}

fn seat(member: &str) -> GetSyncRoomQuery {
    GetSyncRoomQuery { member: member.into() }
}

fn party_path(room: &SyncRoom) -> String {
    format!("/api/v2/syncplay/rooms/{}/events?member={}", room.id, room.you)
}

/// Reads a seat's stream until the room is as `wanted` says, passing over the rooms on the way there.
async fn until_room(stream: &mut Stream, wanted: impl Fn(&Value) -> bool) -> Value {
    loop {
        let (name, data) = stream.next().await.expect("the stream ended");
        assert_eq!(name, "room", "{data}");
        if wanted(&data) {
            return data;
        }
    }
}

/// Reads a seat's stream to its end, which must be for `reason`.
async fn until_closed(stream: &mut Stream, reason: &str) {
    loop {
        let (name, data) = stream.next().await.expect("the stream ended without saying why");
        if name == "closed" {
            assert_eq!(data["reason"], reason);
            assert!(stream.next().await.is_none(), "the stream went on after closed");
            return;
        }
        assert_eq!(name, "room", "{data}");
    }
}

#[tokio::test]
async fn a_watch_party_is_started_joined_and_left_and_ends_with_its_last_member() {
    let w = world(LONG).await;
    let (ada, bo) = (w.server.sign_in("ada").await, w.server.sign_in("bo").await);
    let info = ada.get_syncplay().await.unwrap();
    assert!(info.enabled && info.can_start && info.can_join && info.rooms.is_empty());
    assert_eq!((info.limits.members, info.limits.queue, info.limits.code_length), (16, 200, 6));

    let room = ada.create_sync_room(&SyncRoomDraft { name: Some("Test night".into()), ..draft(&["7", "6"]) }).await;
    let room = room.unwrap();
    assert!(room.state.paused && room.host_id == room.you && room.can_control && room.members.len() == 1);
    assert_eq!((room.name.as_str(), room.queue.clone()), ("Test night", vec!["7".to_owned(), "6".to_owned()]));
    assert_eq!(room.state.item_id.as_deref(), Some("7"));
    // A code is typed however it is typed.
    let typed = format!("{}-{}", room.code[..3].to_lowercase(), &room.code[3..]);
    let guest = bo.join_sync_room(&by_code(&typed)).await.unwrap();
    assert!(guest.id == room.id && guest.host_id == room.you && !guest.can_control && guest.members.len() == 2);
    // Joining again from the same sign-in is the same seat.
    assert_eq!(bo.join_sync_room(&by_code(&room.code)).await.unwrap().you, guest.you);
    let listed = bo.get_syncplay().await.unwrap().rooms;
    assert!(listed.len() == 1 && listed[0].member_id.as_deref() == Some(guest.you.as_str()), "{listed:?}");
    assert_eq!((listed[0].host_name.as_str(), listed[0].members), ("ada", 2));
    is(bo.join_sync_room(&by_code("ZZZZZZ")).await, 404, "no_room");
    // A room's id alone opens nothing.
    let id = SyncJoin { room_id: Some(room.id.clone()), ..SyncJoin::default() };
    is(w.owner.join_sync_room(&id).await, 404, "no_room");
    is(bo.join_sync_room(&SyncJoin::default()).await, 400, "bad_request");

    bo.leave_sync_room(&room.id, &SyncSeat { member: guest.you.clone() }).await.unwrap();
    let left = ada.get_sync_room(&room.id, &seat(&room.you)).await.unwrap();
    assert_eq!(left.members.len(), 1);
    is(bo.get_sync_room(&room.id, &seat(&guest.you)).await, 404, "not_member");
    // The last one out ends it.
    ada.leave_sync_room(&room.id, &SyncSeat { member: room.you.clone() }).await.unwrap();
    assert_eq!(w.service.party().with(|e| e.rooms()), 0);
    is(ada.get_sync_room(&room.id, &seat(&room.you)).await, 404, "no_room");
    is(bo.join_sync_room(&by_code(&room.code)).await, 404, "no_room");
    assert!(ada.get_syncplay().await.unwrap().rooms.is_empty());
}

#[tokio::test]
async fn the_hosts_play_pause_and_seek_reach_every_member_through_the_events() {
    let w = world(LONG).await;
    let (ada, ada_token) = login(&w.server, "ada").await;
    let (bo, bo_token) = login(&w.server, "bo").await;
    let draft = SyncRoomDraft { wait_for_all: Some(false), ..draft(&["7"]) };
    let room = ada.create_sync_room(&draft).await.unwrap();
    let guest = bo.join_sync_room(&by_code(&room.code)).await.unwrap();
    let mut host_stream = open(&w.server, &party_path(&room), &ada_token).await.unwrap();
    let mut guest_stream = open(&w.server, &party_path(&guest), &bo_token).await.unwrap();
    let first = guest_stream.expect("room").await;
    assert_eq!((first["you"].as_str(), first["state"]["itemId"].as_str()), (Some(guest.you.as_str()), Some("7")));
    host_stream.expect("room").await;

    let played = ada.send_sync_command(&room.id, &order(&room.you, "play")).await.unwrap();
    assert!(!played.state.paused && played.state.at_ms >= played.server_time_ms, "a start is set a moment ahead");
    for stream in [&mut host_stream, &mut guest_stream] {
        let seen = until_room(stream, |r| r["state"]["paused"] == false).await;
        assert_eq!(seen["state"]["seq"], played.state.seq);
    }
    ada.send_sync_command(&room.id, &order(&room.you, "pause")).await.unwrap();
    for stream in [&mut host_stream, &mut guest_stream] {
        until_room(stream, |r| r["state"]["paused"] == true).await;
    }
    let seek = SyncCommand { position_sec: Some(42.5), ..order(&room.you, "seek") };
    ada.send_sync_command(&room.id, &seek).await.unwrap();
    for stream in [&mut host_stream, &mut guest_stream] {
        until_room(stream, |r| r["state"]["positionSec"] == 42.5).await;
    }
    // A guest doesn't steer a room only its host controls, nor does someone with another's seat.
    is(bo.send_sync_command(&room.id, &order(&guest.you, "play")).await, 403, "host_only");
    is(bo.send_sync_command(&room.id, &order(&room.you, "play")).await, 404, "not_member");
    is(ada.send_sync_command(&room.id, &order(&room.you, "dance")).await, 400, "bad_request");
    is(ada.send_sync_command(&room.id, &order(&room.you, "seek")).await, 400, "bad_request");
    // With the room open to everyone, a guest may.
    let open_to_all = SyncRoomChange {
        member: room.you.clone(),
        name: Some("n".repeat(80)),
        policy: Some(SyncPolicy::Everyone),
        wait_for_all: None,
    };
    let changed = ada.change_sync_room(&room.id, &open_to_all).await.unwrap();
    assert_eq!((changed.policy, changed.name.len()), (SyncPolicy::Everyone, 60), "a name is cut to 60 characters");
    let change = SyncRoomChange { member: guest.you.clone(), ..open_to_all };
    is(bo.change_sync_room(&room.id, &change).await, 403, "not_host");
    bo.send_sync_command(&room.id, &order(&guest.you, "play")).await.unwrap();
    until_room(&mut host_stream, |r| r["state"]["paused"] == false).await;
    // A player says it is ready; a ping says the server's times.
    let report = SyncReport { member: guest.you.clone(), state: SyncPlayerState::Ready, rev: 1000 };
    bo.report_sync_state(&room.id, &report).await.unwrap();
    let pong = bo.ping_sync_room(&room.id, &SyncPing { member: guest.you.clone(), t0: 5.0, rtt_ms: Some(30.0) }).await;
    let pong = pong.unwrap();
    assert!(pong.t0 == 5.0 && pong.t1 > 0 && pong.t2 >= pong.t1, "{pong:?}");
    // Ending the room ends every member's stream, saying so.
    ada.close_sync_room(&room.id, &CloseSyncRoomQuery { member: Some(room.you.clone()) }).await.unwrap();
    until_closed(&mut guest_stream, "ended").await;
    until_closed(&mut host_stream, "ended").await;
}

#[tokio::test]
async fn only_the_host_or_an_administrator_takes_a_seat_away_or_hands_the_room_on() {
    let w = world(LONG).await;
    let (ada, ada_token) = login(&w.server, "ada").await;
    let bo = w.server.sign_in("bo").await;
    let room = ada.create_sync_room(&draft(&["7"])).await.unwrap();
    let guest = bo.join_sync_room(&by_code(&room.code)).await.unwrap();
    let hand = |member: &str, to: &str| SyncHandOver { member: Some(member.into()), to: to.into() };
    let kick = |member: &str, whom: &str| SyncKick { member: Some(member.into()), whom: whom.into() };

    is(bo.kick_sync_member(&room.id, &kick(&guest.you, &room.you)).await, 403, "not_host");
    is(bo.hand_over_sync_room(&room.id, &hand(&guest.you, &guest.you)).await, 403, "not_host");
    // Someone else's seat is not the caller's to use.
    is(bo.hand_over_sync_room(&room.id, &hand(&room.you, &guest.you)).await, 404, "not_member");
    is(ada.hand_over_sync_room(&room.id, &hand(&room.you, "nobody")).await, 404, "no_member");
    ada.hand_over_sync_room(&room.id, &hand(&room.you, &guest.you)).await.unwrap();
    assert_eq!(bo.get_sync_room(&room.id, &seat(&guest.you)).await.unwrap().host_id, guest.you);
    // The host it was is a guest now.
    is(ada.kick_sync_member(&room.id, &kick(&room.you, &guest.you)).await, 403, "not_host");
    let mut ada_stream = open(&w.server, &party_path(&room), &ada_token).await.unwrap();
    ada_stream.expect("room").await;
    bo.kick_sync_member(&room.id, &kick(&guest.you, &room.you)).await.unwrap();
    until_closed(&mut ada_stream, "removed").await;
    is(ada.get_sync_room(&room.id, &seat(&room.you)).await, 404, "not_member");

    // An administrator needs no seat for either. The host's own seat isn't taken this way.
    let back = ada.join_sync_room(&by_code(&room.code)).await.unwrap();
    let no_seat = |to: &str| SyncHandOver { member: None, to: to.into() };
    w.owner.hand_over_sync_room(&room.id, &no_seat(&back.you)).await.unwrap();
    assert_eq!(ada.get_sync_room(&room.id, &seat(&back.you)).await.unwrap().host_id, back.you);
    let whom = |whom: &str| SyncKick { member: None, whom: whom.into() };
    is(w.owner.kick_sync_member(&room.id, &whom(&back.you)).await, 404, "no_member");
    w.owner.kick_sync_member(&room.id, &whom(&guest.you)).await.unwrap();
    assert_eq!(ada.get_sync_room(&room.id, &seat(&back.you)).await.unwrap().members.len(), 1);
    // Without a seat, someone who isn't an administrator does neither.
    is(bo.kick_sync_member(&room.id, &whom(&back.you)).await, 404, "not_member");
    is(bo.hand_over_sync_room(&room.id, &no_seat(&back.you)).await, 404, "not_member");
}

#[tokio::test]
async fn an_invitation_works_once_and_runs_out() {
    let rooms = PartyConfig { invite_ttl: Duration::from_secs(1), ..PartyConfig::default() };
    let w = world_party(LONG, 50, rooms).await;
    let (ada, bo) = (w.server.sign_in("ada").await, w.server.sign_in("bo").await);
    let room = ada.create_sync_room(&draft(&["7"])).await.unwrap();
    let invite = |accounts: Option<Vec<String>>| SyncInviteDraft { member: room.you.clone(), accounts };
    let link = |secret: &str| SyncJoin { invite: Some(secret.into()), ..SyncJoin::default() };

    let made = ada.invite_to_sync_room(&room.id, &invite(None)).await.unwrap();
    assert!(made.expires_at_ms > room.server_time_ms && made.secret.len() >= 40);
    let seated = bo.join_sync_room(&link(&made.secret)).await.unwrap();
    assert_eq!(seated.id, room.id);
    is(w.owner.join_sync_room(&link(&made.secret)).await, 404, "no_room");
    // Only the host invites.
    let theirs = SyncInviteDraft { member: seated.you.clone(), accounts: None };
    is(bo.invite_to_sync_room(&room.id, &theirs).await, 403, "not_host");

    // An invited account finds the room in its list and joins by its id; the link runs out unused.
    let late = ada.invite_to_sync_room(&room.id, &invite(Some(vec![w.owner_id.to_string()]))).await.unwrap();
    let listed = w.owner.get_syncplay().await.unwrap().rooms;
    assert!(listed.len() == 1 && listed[0].invited == Some(true) && listed[0].member_id.is_none(), "{listed:?}");
    tokio::time::sleep(Duration::from_millis(1200)).await;
    is(w.owner.join_sync_room(&link(&late.secret)).await, 404, "no_room");
    assert!(w.owner.get_syncplay().await.unwrap().rooms.is_empty(), "an invitation that ran out is still listed");
    let id = SyncJoin { room_id: Some(room.id.clone()), ..SyncJoin::default() };
    is(w.owner.join_sync_room(&id).await, 404, "no_room");
    // Inside its time, the account's invitation lets it in.
    ada.invite_to_sync_room(&room.id, &invite(Some(vec![w.owner_id.to_string()]))).await.unwrap();
    assert_eq!(w.owner.join_sync_room(&id).await.unwrap().members.len(), 3);
    let wrong = invite(Some(vec!["someone".into()]));
    is(ada.invite_to_sync_room(&room.id, &wrong).await, 400, "bad_request");
}

#[tokio::test]
async fn a_kid_cant_join_a_room_playing_something_over_their_limit() {
    let w = world(LONG).await;
    let new =
        NewAccount { name: "kid".into(), password: Some(PASSWORD.into_secret()), role: Role::Kids, picture: None };
    let kid_id = w.owner.create_account(&new).await.unwrap().id;
    let (ada, kid) = (w.server.sign_in("ada").await, w.server.sign_in("kid").await);
    // A child's profile starts with watch parties off.
    let room = ada.create_sync_room(&draft(&["8"])).await.unwrap();
    is(kid.join_sync_room(&by_code(&room.code)).await, 403, "feature_off");
    assert!(!kid.get_syncplay().await.unwrap().can_join);
    // A parent turns them on, with an age limit and no screen time rules. Title 8 is rated above the limit, so the
    // library hides it from the kid.
    use witty_client_api::types::Limits as ProfileLimits;
    let limits = ProfileLimits {
        ages: Some(AgeLimit { age: 12, unrated: false }),
        off: Some(vec![]),
        time: None,
        ..ProfileLimits::default()
    };
    w.owner.set_limits(&kid_id, &limits).await.unwrap();
    w.hidden_from.store(kid_id.parse().unwrap(), Ordering::SeqCst);
    let kid = w.server.sign_in("kid").await;
    let refused = is(kid.join_sync_room(&by_code(&room.code)).await, 403, "cant_watch");
    assert!(!refused.detail.unwrap_or_default().contains("Test video 8"), "it says what is playing");
    assert_eq!(ada.get_sync_room(&room.id, &seat(&room.you)).await.unwrap().members.len(), 1);
    // Nor does an invitation get them past it.
    let draft_invite = SyncInviteDraft { member: room.you.clone(), accounts: None };
    let secret = ada.invite_to_sync_room(&room.id, &draft_invite).await.unwrap().secret;
    let link = SyncJoin { invite: Some(secret), ..SyncJoin::default() };
    is(kid.join_sync_room(&link).await, 403, "cant_watch");
    // Nor can they start one with it.
    is(kid.create_sync_room(&draft(&["8"])).await, 403, "cant_watch");

    // In a room playing something they may watch, they're blocked, and told nothing, once it moves on to that title.
    let ok = ada.create_sync_room(&draft(&["7"])).await.unwrap();
    let seated = kid.join_sync_room(&by_code(&ok.code)).await.unwrap();
    assert!(!seated.blocked && seated.state.item_id.as_deref() == Some("7"));
    let queue = SyncCommand { queue: Some(vec!["7".into(), "8".into()]), index: Some(1), ..order(&ok.you, "queue") };
    ada.send_sync_command(&ok.id, &queue).await.unwrap();
    let now = kid.get_sync_room(&ok.id, &seat(&seated.you)).await.unwrap();
    assert!(now.blocked && now.state.item_id.is_none() && now.queue == vec!["7".to_owned(), String::new()], "{now:?}");
    is(kid.send_sync_command(&ok.id, &order(&seated.you, "pause")).await, 403, "cant_watch");
}

#[tokio::test]
async fn with_watch_parties_off_every_operation_refuses_and_every_room_ends() {
    let w = world(Duration::from_millis(100)).await;
    let (ada, ada_token) = login(&w.server, "ada").await;
    let room = ada.create_sync_room(&draft(&["7"])).await.unwrap();
    let mut stream = open(&w.server, &party_path(&room), &ada_token).await.unwrap();
    stream.expect("room").await;

    w.party.store(false, Ordering::SeqCst);
    until_closed(&mut stream, "disabled").await;
    assert_eq!(w.service.party().with(|e| e.rooms()), 0, "a room outlived the switch");
    let off = ada.get_syncplay().await.unwrap();
    assert!(!off.enabled && !off.can_start && !off.can_join && off.rooms.is_empty());
    let (id, me) = (room.id.as_str(), room.you.clone());
    is(ada.create_sync_room(&draft(&["7"])).await, 403, "disabled");
    is(ada.join_sync_room(&by_code(&room.code)).await, 403, "disabled");
    is(ada.get_sync_room(id, &seat(&me)).await, 403, "disabled");
    let change = SyncRoomChange { member: me.clone(), name: Some("x".into()), policy: None, wait_for_all: None };
    is(ada.change_sync_room(id, &change).await, 403, "disabled");
    is(ada.close_sync_room(id, &CloseSyncRoomQuery { member: Some(me.clone()) }).await, 403, "disabled");
    is(ada.leave_sync_room(id, &SyncSeat { member: me.clone() }).await, 403, "disabled");
    is(ada.hand_over_sync_room(id, &SyncHandOver { member: Some(me.clone()), to: me.clone() }).await, 403, "disabled");
    is(ada.kick_sync_member(id, &SyncKick { member: Some(me.clone()), whom: me.clone() }).await, 403, "disabled");
    let invite = SyncInviteDraft { member: me.clone(), accounts: None };
    is(ada.invite_to_sync_room(id, &invite).await, 403, "disabled");
    is(ada.send_sync_command(id, &order(&me, "play")).await, 403, "disabled");
    let report = SyncReport { member: me.clone(), state: SyncPlayerState::Ready, rev: 1 };
    is(ada.report_sync_state(id, &report).await, 403, "disabled");
    is(ada.ping_sync_room(id, &SyncPing { member: me.clone(), t0: 1.0, rtt_ms: None }).await, 403, "disabled");
    let (status, problem) = open(&w.server, &party_path(&room), &ada_token).await.err().unwrap();
    assert_eq!((status, problem["code"].as_str()), (StatusCode::FORBIDDEN, Some("disabled")));

    // On again, it all works.
    w.party.store(true, Ordering::SeqCst);
    ada.create_sync_room(&draft(&["7"])).await.unwrap();
}

#[tokio::test]
async fn rooms_members_commands_and_tries_are_limited() {
    let rooms = PartyConfig { max_rooms: 3, max_members: 2, ..PartyConfig::default() };
    let w = world_party(LONG, 50, rooms).await;
    let (ada, bo) = (w.server.sign_in("ada").await, w.server.sign_in("bo").await);
    // Two rooms an account, and three on the server.
    let room = ada.create_sync_room(&draft(&["7"])).await.unwrap();
    ada.create_sync_room(&draft(&["7"])).await.unwrap();
    is(ada.create_sync_room(&draft(&["7"])).await, 429, "too_many");
    bo.create_sync_room(&draft(&["7"])).await.unwrap();
    is(w.owner.create_sync_room(&draft(&["7"])).await, 429, "too_many");
    // Two in a room.
    bo.join_sync_room(&by_code(&room.code)).await.unwrap();
    is(w.owner.join_sync_room(&by_code(&room.code)).await, 409, "full");

    // A seat's commands: a dozen at once, then a few a second. However slowly the requests go, a burst is cut short.
    let path = format!("/api/v2/syncplay/rooms/{}/commands", room.id);
    let body = serde_json::to_string(&order(&room.you, "pause")).unwrap();
    let token = w.server.token("ada").await;
    let mut taken = 0;
    let refused = loop {
        let (status, headers, text) = post(&w.server, &token, &path, "application/json", &body).await;
        if status != StatusCode::OK {
            break (status, headers, text);
        }
        taken += 1;
        assert!(taken < 40, "a flood of commands was never cut short");
    };
    let (status, headers, text) = refused;
    assert!(taken >= 12, "only {taken} commands were taken");
    assert_eq!((status, headers["retry-after"].to_str().unwrap()), (StatusCode::TOO_MANY_REQUESTS, "1"), "{text}");
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["code"], "too_fast");

    // An account's tries at codes and links: ten, then it must wait, right or wrong.
    for n in 0..10 {
        is(ada.join_sync_room(&by_code(&format!("ZZZZZ{n}"))).await, 404, "no_room");
    }
    let slow = is(ada.join_sync_room(&by_code(&room.code)).await, 429, "too_fast");
    assert!(slow.detail.is_some());
    // A message too big is refused before anything reads it.
    let big = format!(r#"{{"member":"{}","type":"queue","queue":["{}"]}}"#, room.you, "7".repeat(9000));
    let (status, _, _) = post(&w.server, &token, &path, "application/json", &big).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn a_seat_goes_with_its_sign_in_and_with_its_profiles_switch() {
    let w = world(LONG).await;
    let ada = w.server.sign_in("ada").await;
    let room = ada.create_sync_room(&draft(&["7"])).await.unwrap();
    let (bo, bo_token) = login(&w.server, "bo").await;
    let guest = bo.join_sync_room(&by_code(&room.code)).await.unwrap();
    let mut stream = open(&w.server, &party_path(&guest), &bo_token).await.unwrap();
    stream.expect("room").await;
    // A second stream for the same seat takes it over.
    let mut second = open(&w.server, &party_path(&guest), &bo_token).await.unwrap();
    second.expect("room").await;
    until_closed(&mut stream, "replaced").await;
    // Signing out takes the sign-in's seats with it.
    let viewer = w.server.core.viewer(bo_token.expose()).await.unwrap().unwrap();
    w.server.core.sign_out(&viewer, viewer.session).await.unwrap();
    until_closed(&mut second, "signed-out").await;
    assert_eq!(ada.get_sync_room(&room.id, &seat(&room.you)).await.unwrap().members.len(), 1);

    // An administrator turns watch parties off for a profile: its seats go at once.
    let (bo, bo_token) = login(&w.server, "bo").await;
    let guest = bo.join_sync_room(&by_code(&room.code)).await.unwrap();
    let mut stream = open(&w.server, &party_path(&guest), &bo_token).await.unwrap();
    stream.expect("room").await;
    let off = witty_client_api::types::Limits { off: Some(vec![LimitFeature::WatchParties]), ..Default::default() };
    w.owner.set_limits(&w.bo_id.to_string(), &off).await.unwrap();
    until_closed(&mut stream, "not-allowed").await;
    assert_eq!(ada.get_sync_room(&room.id, &seat(&room.you)).await.unwrap().members.len(), 1);
    is(bo.join_sync_room(&by_code(&room.code)).await, 403, "feature_off");
}

/// With the library itself, as the server runs: the parties and the remote control know its titles, and no more of
/// them than each account may see.
#[tokio::test]
async fn parties_and_remote_control_know_the_librarys_titles() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let (film, grown_up, song) = server
        .db
        .write(|tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            let add = |kind: &str, title: &str, age: i64| {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, added_at, updated_at)
                     VALUES (1, ?1, ?2, ?2, ?2, ?3, 0, 0)",
                    wms_db::rusqlite::params![kind, title, age],
                )
                .map(|_| tx.last_insert_rowid().to_string())
            };
            let made =
                (add("movie", "Paper Boats", 0)?, add("movie", "Night Harbour", 18)?, add("track", "Low Tide", 0)?);
            Ok::<_, wms_db::Error>(made)
        })
        .await
        .unwrap();
    let new =
        NewAccount { name: "kid".into(), password: Some(PASSWORD.into_secret()), role: Role::Kids, picture: None };
    let kid_id = owner.create_account(&new).await.unwrap().id;
    let limits = witty_client_api::types::Limits {
        ages: Some(AgeLimit { age: 12, unrated: false }),
        off: Some(vec![]),
        time: None,
        ..witty_client_api::types::Limits::default()
    };
    owner.set_limits(&kid_id, &limits).await.unwrap();
    let kid = server.sign_in("kid").await;

    // A title that isn't there and one over a kid's limit look the same.
    is(owner.create_sync_room(&draft(&["999"])).await, 403, "cant_watch");
    let late = owner.create_sync_room(&draft(&[&grown_up])).await.unwrap();
    is(kid.join_sync_room(&by_code(&late.code)).await, 403, "cant_watch");
    let room = owner.create_sync_room(&draft(&[&film])).await.unwrap();
    let guest = kid.join_sync_room(&by_code(&room.code)).await.unwrap();
    assert!(!guest.blocked && guest.state.item_id.as_deref() == Some(film.as_str()), "{guest:?}");
    let playing = owner.send_sync_command(&room.id, &order(&room.you, "play")).await.unwrap();
    assert!(!playing.state.paused);

    // A TV that plays video is asked to play a film, and not a song.
    let (device, token) = login(&server, "owner").await;
    let id = tv(&device, "Test TV").await;
    let mut channel = open(&server, &channel_path(&id), &token).await.unwrap();
    channel.expect("hello").await;
    let sending = tokio::spawn({
        let (owner, id, film) = (owner.clone(), id.clone(), film.clone());
        async move { owner.send_remote_command(&id, &command(json!({ "type": "play", "itemId": film }))).await }
    });
    let sent = channel.expect("command").await;
    assert_eq!(sent["itemId"].as_str(), Some(film.as_str()));
    device.answer_remote_command(&id, &answer(sent["id"].as_str().unwrap(), true, None)).await.unwrap();
    sending.await.unwrap().unwrap();
    let refused = owner.send_remote_command(&id, &command(json!({ "type": "play", "itemId": song }))).await;
    is(refused, 409, "unsupported");
    let now = state(json!({ "status": "playing", "itemId": film, "positionSec": 3, "durationSec": 60, "rate": 1 }));
    device.report_remote_state(&id, &now).await.unwrap();
    let shown = owner.list_remote_devices().await.unwrap().devices;
    assert_eq!((shown[0].title.as_deref(), shown[0].item_kind.as_deref()), (Some("Paper Boats"), Some("video")));
}
