// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The remote-control hub: the Go hub's tests, one for one.

#![allow(clippy::unwrap_used)]

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use wms_together::{
    Announce, Capabilities, Command, CommandCode, Device, Hub, HubError, Limits, ManualClock,
    protocol::{DeviceState, MAX_QUEUE_ITEMS, MAX_TRACKS, Track},
};

fn hub(change: impl FnOnce(&mut Limits)) -> (Hub, Arc<ManualClock>) {
    let clock = Arc::new(ManualClock::new(1_800_000_000_000));
    let mut l = Limits { ack_timeout: Duration::from_millis(200), ..Limits::default() };
    change(&mut l);
    (Hub::new(l, clock.clone()), clock)
}

fn caps(features: &[&str]) -> Capabilities {
    Capabilities {
        media_kinds: vec!["video".into(), "audio".into()],
        features: features.iter().map(|s| (*s).to_owned()).collect(),
    }
}

fn announce(h: &Hub, user: i64, session: &str) -> Device {
    h.announce(Announce {
        user_id: user,
        user_name: "someone".into(),
        session_id: session.into(),
        v: 1,
        name: "Living room".into(),
        kind: "tv".into(),
        caps: caps(&["seek", "volume", "queue"]),
        ..Announce::default()
    })
    .unwrap()
}

fn code(r: Result<(), wms_together::CommandError>) -> Option<CommandCode> {
    r.err().map(|e| e.code)
}

fn play(item: i64) -> Command {
    Command { kind: "play".into(), item_id: item, ..Command::default() }
}

#[test]
fn announce_negotiates() {
    let (h, _) = hub(|_| {});
    let d = h
        .announce(Announce {
            user_id: 1,
            session_id: "a".into(),
            v: 7,
            name: "  Kitchen\0 tablet  ".into(),
            kind: "fridge".into(),
            caps: Capabilities {
                media_kinds: vec!["video".into(), "hologram".into()],
                features: vec!["seek".into(), "smell".into(), "rate".into()],
            },
            ..Announce::default()
        })
        .unwrap();
    // A newer client is spoken to in the server's version; what the server doesn't know is dropped.
    assert_eq!((d.v, d.kind.as_str(), d.name.as_str(), d.online), (1, "other", "Kitchen tablet", false));
    assert_eq!(d.caps.media_kinds.join(","), "video");
    assert_eq!(d.caps.features.join(","), "seek,rate");
    let too_old = h.announce(Announce { user_id: 1, session_id: "a".into(), v: 0, ..Announce::default() });
    assert!(too_old.is_ok(), "no version means the server's");
    // Announcing again with its id is the same device; with someone else's id, a new one.
    let again = h
        .announce(Announce {
            user_id: 1,
            session_id: "a".into(),
            device_id: d.id.clone(),
            name: "Renamed".into(),
            kind: "tablet".into(),
            ..Announce::default()
        })
        .unwrap();
    assert_eq!((again.id.as_str(), again.name.as_str()), (d.id.as_str(), "Renamed"));
    let thief = h
        .announce(Announce {
            user_id: 2,
            session_id: "b".into(),
            device_id: d.id.clone(),
            name: "Mine now".into(),
            ..Announce::default()
        })
        .unwrap();
    assert_ne!(thief.id, d.id, "another account took over a device by naming its id");
    let got = h.device(&d.id).unwrap();
    assert_eq!((got.user_id, got.name.as_str()), (1, "Renamed"));
    // An unnamed device gets a plain name.
    assert_eq!(announce_unnamed(&h).name, "A other device");
}

fn announce_unnamed(h: &Hub) -> Device {
    h.announce(Announce { user_id: 9, session_id: "z".into(), ..Announce::default() }).unwrap()
}

#[test]
fn old_protocol_version_is_refused() {
    // Version 0 means "the server's"; the oldest accepted is 1, so nothing below it can be said in a u32.
    let (h, _) = hub(|_| {});
    assert!(h.announce(Announce { user_id: 1, session_id: "a".into(), v: 1, ..Announce::default() }).is_ok());
    assert_eq!(
        HubError::Version.to_string(),
        "this app speaks an older Remote Protocol than the server accepts: update the app"
    );
}

#[test]
fn presence_expires() {
    let (h, clock) = hub(|_| {});
    let dropped = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = dropped.clone();
    h.on_drop(move |d, why| seen.lock().unwrap().push(format!("{} {why}", d.id)));
    let never = announce(&h, 1, "a");
    let d = announce(&h, 1, "b");
    let (conn, _) = h.attach(&d.id, 1, "b").unwrap();
    assert!(h.device(&d.id).unwrap().online);
    // One that never opens its channel is forgotten after 30 seconds.
    clock.pass(Duration::from_secs(31));
    h.report(&d.id, 1, "b", &DeviceState::default()).unwrap();
    assert!(h.device(&never.id).is_none(), "a device that never opened its channel is still listed");
    // The channel drops: offline at once, gone after the grace.
    h.detach(&d.id, conn.id());
    let got = h.device(&d.id).unwrap();
    assert!(!got.online);
    let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    let r = rt.block_on(h.send(&d.id, 1, Command::of("pause")));
    assert_eq!(code(r), Some(CommandCode::Offline));
    // It may come back as itself within the grace.
    clock.pass(Duration::from_secs(20));
    h.attach(&d.id, 1, "b").unwrap();
    // Open but silent: gone once it has missed its heartbeats (75 seconds).
    clock.pass(Duration::from_secs(76));
    assert!(h.device(&d.id).is_none(), "a silent device is still listed");
    assert_eq!(h.counts().devices, 0);
    assert_eq!(*dropped.lock().unwrap(), vec![format!("{} expired", never.id), format!("{} idle", d.id)]);
    assert_eq!(h.limits().heartbeat_every, Duration::from_secs(30));
}

#[test]
fn only_its_own_sign_in_speaks_for_a_device() {
    let (h, _) = hub(|_| {});
    let d = announce(&h, 1, "a");
    let results = [
        h.attach(&d.id, 2, "a").map(|_| ()),
        h.attach(&d.id, 1, "b").map(|_| ()),
        h.report(&d.id, 2, "a", &DeviceState::default()),
        h.ack(&d.id, 1, "b", "x", true, ""),
        h.remove(&d.id, 2, "a"),
        h.remove(&d.id, 1, "b"),
        h.report("nope", 1, "a", &DeviceState::default()),
    ];
    for r in results {
        assert!(matches!(r, Err(HubError::NotYours | HubError::NoDevice)), "{r:?}");
    }
    h.remove(&d.id, 1, "a").unwrap();
}

#[tokio::test(start_paused = true)]
async fn commands_are_delivered_and_answered() {
    let (h, _) = hub(|l| l.ack_timeout = Duration::from_secs(5));
    let d = announce(&h, 1, "a");
    let (mut conn, _) = h.attach(&d.id, 1, "a").unwrap();
    // The device: does what it's told, except rewinding.
    let device = {
        let (h, id) = (h.clone(), d.id.clone());
        tokio::spawn(async move {
            while let Some(cmd) = conn.recv().await {
                if cmd.kind == "seek" && cmd.by_sec.is_some_and(|s| s < 0.0) {
                    h.ack(&id, 1, "a", &cmd.id, false, "This is a live programme.").unwrap();
                    continue;
                }
                assert!(!cmd.id.is_empty() && cmd.v == 1 && cmd.sent_at != 0, "{cmd:?}");
                h.ack(&id, 1, "a", &cmd.id, true, "").unwrap();
            }
        })
    };
    h.send(&d.id, 1, play(5)).await.unwrap();
    let e =
        h.send(&d.id, 1, Command { kind: "seek".into(), by_sec: Some(-10.0), ..Command::default() }).await.unwrap_err();
    assert_eq!((e.code, e.message.as_str()), (CommandCode::Refused, "This is a live programme."));
    // It never said it could change sound tracks, so it is never asked to.
    let audio = Command { kind: "audio".into(), audio: Some("2".into()), ..Command::default() };
    assert_eq!(code(h.send(&d.id, 1, audio).await), Some(CommandCode::Unsupported));
    // The caller was allowed to control account 1's device; this id is no longer that.
    assert_eq!(code(h.send(&d.id, 2, Command::of("pause")).await), Some(CommandCode::Offline));
    assert_eq!(code(h.send("nope", 1, Command::of("pause")).await), Some(CommandCode::Offline));
    assert_eq!(h.counts().pending, 0);
    assert_eq!(h.ack(&d.id, 1, "a", "long-gone", true, ""), Err(HubError::NoCommand));
    device.abort();
}

#[tokio::test(start_paused = true)]
async fn a_command_is_never_lost_silently() {
    let (h, _) = hub(|l| l.queue_len = 2);
    let d = announce(&h, 1, "a");
    let (_conn, _) = h.attach(&d.id, 1, "a").unwrap();
    // The device reads nothing: two wait, and time out; the third is refused at once.
    let waiting: Vec<_> = (0..2)
        .map(|_| {
            let (h, id) = (h.clone(), d.id.clone());
            tokio::spawn(async move { h.send(&id, 1, Command::of("pause")).await })
        })
        .collect();
    while h.counts().pending < 2 {
        tokio::task::yield_now().await;
    }
    let began = tokio::time::Instant::now();
    assert_eq!(code(h.send(&d.id, 1, Command::of("pause")).await), Some(CommandCode::Busy));
    assert_eq!(began.elapsed(), Duration::ZERO, "a full queue made the caller wait");
    for w in waiting {
        assert_eq!(code(w.await.unwrap()), Some(CommandCode::Timeout));
    }
    assert_eq!(h.counts().pending, 0);

    // The channel drops while one waits: it fails now, not at the timeout.
    let (h2, _) = hub(|l| l.ack_timeout = Duration::from_secs(60));
    let d2 = announce(&h2, 1, "a");
    let (mut conn2, _) = h2.attach(&d2.id, 1, "a").unwrap();
    let stop = |h: &Hub, id: &str| {
        let (h, id) = (h.clone(), id.to_owned());
        tokio::spawn(async move { h.send(&id, 1, Command::of("stop")).await })
    };
    let waiter = stop(&h2, &d2.id);
    conn2.recv().await.unwrap();
    let began = tokio::time::Instant::now();
    h2.detach(&d2.id, conn2.id());
    assert_eq!(code(waiter.await.unwrap()), Some(CommandCode::Offline));
    assert!(began.elapsed() < Duration::from_secs(5));

    // The device reconnects while one waits: the old channel ends and the command fails.
    let (mut conn3, _) = h2.attach(&d2.id, 1, "a").unwrap();
    let waiter = stop(&h2, &d2.id);
    conn3.recv().await.unwrap();
    let (mut conn4, _) = h2.attach(&d2.id, 1, "a").unwrap();
    assert_eq!(code(waiter.await.unwrap()), Some(CommandCode::Offline));
    assert_eq!(conn3.ended().await, "replaced");
    assert_eq!(conn3.why().as_deref(), Some("replaced"));
    // The old channel's handler finishing doesn't take the new one down.
    h2.detach(&d2.id, conn3.id());
    assert!(h2.device(&d2.id).unwrap().online, "the old channel ending put the device offline");

    // The caller gives up: the command stops waiting.
    let (cancel, cancelled) = tokio::sync::oneshot::channel::<()>();
    let waiter = {
        let (h, id) = (h2.clone(), d2.id.clone());
        tokio::spawn(async move {
            h.send_until(&id, 1, Command::of("stop"), async {
                let _ = cancelled.await;
            })
            .await
        })
    };
    conn4.recv().await.unwrap();
    cancel.send(()).unwrap();
    assert_eq!(code(waiter.await.unwrap()), Some(CommandCode::Timeout));
    assert_eq!(h2.counts().pending, 0);

    // The caller's future is dropped: nothing is left waiting.
    let waiter = stop(&h2, &d2.id);
    conn4.recv().await.unwrap();
    waiter.abort();
    let _ = waiter.await;
    assert_eq!(h2.counts().pending, 0);

    // The device is removed while one waits.
    let waiter = stop(&h2, &d2.id);
    conn4.recv().await.unwrap();
    h2.remove_session("a");
    assert_eq!(code(waiter.await.unwrap()), Some(CommandCode::Offline));
    assert_eq!(conn4.ended().await, "signed-out");
}

#[test]
fn state_is_tidied_and_rate_limited() {
    let (h, clock) = hub(|_| {});
    let d = announce(&h, 1, "a");
    let long = "x".repeat(500);
    let st = DeviceState {
        status: "playing".into(),
        item_id: 9,
        position_sec: f64::NAN,
        duration_sec: f64::INFINITY,
        rate: -2.0,
        volume: Some(3.0),
        audio: long.clone(),
        audio_tracks: (0..100).map(|_| Track { id: "t".into(), label: long.clone(), lang: String::new() }).collect(),
        queue: vec![9, -1],
        screen: long,
        ..DeviceState::default()
    };
    h.report(&d.id, 1, "a", &st).unwrap();
    let got = h.device(&d.id).unwrap();
    let s = &got.state;
    assert_eq!(s.position_sec, 0.0);
    assert!(s.duration_sec.is_finite());
    assert_eq!((s.rate, s.volume), (1.0, Some(1.0)));
    assert_eq!((s.audio.len(), s.audio_tracks.len(), s.audio_tracks[0].label.len()), (64, MAX_TRACKS, 80));
    assert!(s.queue.is_empty());
    assert_eq!(s.screen.len(), 40);
    assert_ne!(got.state_at, 0);
    // Idle is idle: no leftovers from what played before.
    clock.pass(Duration::from_secs(1));
    h.report(
        &d.id,
        1,
        "a",
        &DeviceState { status: "dancing".into(), item_id: 9, position_sec: 50.0, ..DeviceState::default() },
    )
    .unwrap();
    let s = h.device(&d.id).unwrap().state;
    assert_eq!((s.status.as_str(), s.item_id, s.position_sec), ("idle", 0, 0.0));
    // A burst is allowed, a flood is not, and it recovers.
    let refused = (0..20).filter(|_| h.report(&d.id, 1, "a", &DeviceState::default()) == Err(HubError::Rate)).count();
    assert!((10..20).contains(&refused), "{refused} of 20 refused");
    clock.pass(Duration::from_secs(1));
    h.report(&d.id, 1, "a", &DeviceState::default()).unwrap();
}

#[test]
fn command_rate() {
    let (h, clock) = hub(|l| l.command_burst = 3);
    for i in 0..3 {
        assert!(h.allow_command(1), "{i}");
    }
    assert!(!h.allow_command(1), "a fourth in the same instant");
    assert!(h.allow_command(2), "one account's flood slowed another");
    clock.pass(Duration::from_secs(1));
    assert!(h.allow_command(1), "it never recovered");
}

#[test]
fn limits_on_devices_and_watchers() {
    let (h, _) = hub(|l| {
        l.max_devices = 3;
        l.max_devices_per_user = 2;
        l.max_subscribers = 3;
        l.max_subscribers_per_user = 2;
    });
    announce(&h, 1, "a");
    announce(&h, 1, "b");
    assert_eq!(
        h.announce(Announce { user_id: 1, session_id: "c".into(), ..Announce::default() }).unwrap_err(),
        HubError::TooMany
    );
    announce(&h, 2, "d");
    assert_eq!(
        h.announce(Announce { user_id: 3, session_id: "e".into(), ..Announce::default() }).unwrap_err(),
        HubError::TooMany
    );
    let a = h.subscribe(1).unwrap();
    let _b = h.subscribe(1).unwrap();
    assert!(matches!(h.subscribe(1), Err(HubError::TooManySubs)));
    let _c = h.subscribe(2).unwrap();
    assert!(matches!(h.subscribe(3), Err(HubError::TooManySubs)));
    a.close();
    a.close(); // twice is once
    assert!(h.subscribe(3).is_ok());
}

#[test]
fn the_default_limits_are_the_documented_ones() {
    let l = Limits::default();
    assert_eq!(
        (l.max_devices, l.max_devices_per_user, l.max_subscribers, l.max_subscribers_per_user, l.queue_len),
        (128, 16, 64, 8, 16)
    );
    assert_eq!(
        (l.state_every, l.state_burst, l.command_every, l.command_burst),
        (Duration::from_millis(500), 6, Duration::from_millis(200), 20)
    );
    assert_eq!(
        (l.announce_grace, l.idle_after, l.heartbeat_every, l.ack_timeout),
        (Duration::from_secs(30), Duration::from_secs(75), Duration::from_secs(30), Duration::from_secs(8))
    );
}

/// A controller that isn't reading holds nobody up, and when it looks it sees the latest.
#[tokio::test]
async fn a_slow_watcher_misses_steps_not_the_latest() {
    let (h, clock) = hub(|_| {});
    let sub = h.subscribe(1).unwrap();
    let d = announce(&h, 1, "a");
    let other = announce(&h, 1, "b");
    for i in 0..500 {
        clock.pass(Duration::from_secs(1));
        let st =
            DeviceState { status: "playing".into(), item_id: 1, position_sec: f64::from(i), ..DeviceState::default() };
        h.report(&d.id, 1, "a", &st).unwrap();
        let _ = h.report(&other.id, 1, "b", &DeviceState::default()); // keeps it from going quiet
    }
    tokio::time::timeout(Duration::from_secs(1), sub.changed()).await.expect("nothing to say after 500 changes");
    let ids = sub.take();
    assert_eq!(ids.len(), 2, "500 changes to 2 devices came out as {} entries", ids.len());
    assert_eq!(h.device(&d.id).unwrap().state.position_sec, 499.0);
    assert!(sub.take().is_empty(), "the same changes twice");
    // A device going is a change too.
    h.remove(&other.id, 1, "b").unwrap();
    assert_eq!(sub.take(), vec![other.id.clone()]);
}

fn f(v: f64) -> Option<f64> {
    Some(v)
}
fn s(v: &str) -> Option<String> {
    Some(v.to_owned())
}

#[test]
fn command_check() {
    let c = |kind: &str| Command::of(kind);
    let good = vec![
        play(4),
        Command {
            queue: vec![4, 5],
            queue_index: 1,
            position_sec: f(12.5),
            audio: s("1"),
            subtitle: s("off"),
            ..c("play")
        },
        Command { item_id: 5, queue: vec![4, 5], queue_index: 1, ..c("play") },
        c("pause"),
        c("resume"),
        c("stop"),
        c("next"),
        c("previous"),
        Command { position_sec: f(0.0), ..c("seek") },
        Command { by_sec: f(-30.0), ..c("seek") },
        Command { level: f(0.4), ..c("volume") },
        Command { muted: Some(true), ..c("mute") },
        Command { audio: s("2"), ..c("audio") },
        Command { subtitle: s("off"), ..c("subtitle") },
        Command { rate: f(1.5), ..c("rate") },
        Command { key: "select".into(), ..c("navigate") },
        Command { from: "abc".into(), ..c("cast") },
        Command { v: 1, ..c("pause") },
    ];
    for g in &good {
        assert_eq!(g.check(), Ok(()), "{g:?}");
    }
    let bad = vec![
        c(""),
        c("explode"),
        c("play"),
        Command { item_id: 4, queue_index: 2, ..c("play") },
        Command { queue: vec![4], queue_index: 1, ..c("play") },
        Command { queue: vec![4, 0], ..c("play") },
        Command { item_id: 9, queue: vec![4, 5], ..c("play") },
        Command { queue: vec![1; MAX_QUEUE_ITEMS + 1], ..c("play") },
        Command { item_id: 4, position_sec: f(-1.0), ..c("play") },
        Command { item_id: 4, position_sec: f(f64::NAN), ..c("play") },
        c("seek"),
        Command { position_sec: f(1.0), by_sec: f(1.0), ..c("seek") },
        Command { by_sec: f(f64::NEG_INFINITY), ..c("seek") },
        c("volume"),
        Command { level: f(1.5), ..c("volume") },
        c("mute"),
        c("audio"),
        Command { audio: s(&"a".repeat(65)), ..c("audio") },
        Command { subtitle: s(""), ..c("subtitle") },
        Command { rate: f(0.0), ..c("rate") },
        Command { rate: f(100.0), ..c("rate") },
        c("navigate"),
        Command { key: "eject".into(), ..c("navigate") },
        c("cast"),
    ];
    for b in &bad {
        assert!(b.check().is_err(), "accepted: {b:?}");
    }
    for (kind, want) in [
        ("seek", Some("seek")),
        ("next", Some("queue")),
        ("mute", Some("volume")),
        ("audio", Some("audio")),
        ("subtitle", Some("subtitles")),
        ("rate", Some("rate")),
        ("navigate", Some("navigate")),
        ("pause", None),
        ("stop", None),
    ] {
        assert_eq!(c(kind).needs(), want, "{kind}");
    }
    assert_eq!(Command { queue: vec![1, 2], ..c("play") }.needs(), Some("queue"));
    assert_eq!(play(1).needs(), None, "one item doesn't need the queue feature");
    assert_eq!(Command { queue: vec![1, 2], ..c("play") }.items(), vec![1, 2]);
    assert_eq!(play(7).items(), vec![7]);
}

#[test]
fn messages_are_written_the_way_the_clients_read_them() {
    let cmd = Command { kind: "seek".into(), by_sec: Some(-5.0), ..Command::default() };
    let json = serde_json::to_value(&cmd).unwrap();
    assert_eq!(json, serde_json::json!({"type": "seek", "bySec": -5.0}));
    let back: Command =
        serde_json::from_value(serde_json::json!({"type": "play", "itemId": 3, "queueIndex": 0})).unwrap();
    assert_eq!((back.kind.as_str(), back.item_id), ("play", 3));
    assert_eq!(serde_json::to_value(CommandCode::Unsupported).unwrap(), "unsupported");
}

/// Everything at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hub_under_load() {
    let (h, _) = hub(|l| {
        l.state_every = Duration::ZERO;
        l.command_every = Duration::ZERO;
        l.ack_timeout = Duration::from_secs(5);
    });
    let mut ids = Vec::new();
    let mut tasks = Vec::new();
    for i in 0..6_i64 {
        let session = format!("s{i}");
        let user = i % 2 + 1;
        let d = announce(&h, user, &session);
        ids.push(d.id.clone());
        let (mut conn, _) = h.attach(&d.id, user, &session).unwrap();
        let h = h.clone();
        tasks.push(tokio::spawn(async move {
            while let Some(cmd) = conn.recv().await {
                let _ = h.ack(&d.id, user, &session, &cmd.id, true, "");
                let _ = h.report(
                    &d.id,
                    user,
                    &session,
                    &DeviceState { status: "playing".into(), item_id: 1, ..DeviceState::default() },
                );
            }
        }));
    }
    let sub = h.subscribe(1).unwrap();
    let watcher = tokio::spawn({
        let h = h.clone();
        async move {
            loop {
                sub.changed().await;
                sub.take();
                h.devices();
            }
        }
    });
    let mut senders = Vec::new();
    for (i, id) in ids.iter().enumerate() {
        let (h, id) = (h.clone(), id.clone());
        senders.push(tokio::spawn(async move {
            for _ in 0..40 {
                h.allow_command(i as i64);
                h.send(&id, (i % 2) as i64 + 1, Command::of("pause")).await.unwrap();
                h.sweep();
            }
        }));
    }
    for s in senders {
        s.await.unwrap();
    }
    watcher.abort();
    for t in tasks {
        t.abort();
    }
    let _ = watcher.await;
    assert_eq!(h.counts().pending, 0);
}

/// Idle costs nothing: with no devices the driver waits to be woken, and with one it sleeps until it is due.
#[tokio::test(start_paused = true)]
async fn the_driver_sleeps_until_the_next_device_is_due() {
    struct Tokio(tokio::time::Instant);
    impl wms_together::Clock for Tokio {
        fn now_ms(&self) -> i64 {
            1_800_000_000_000 + self.0.elapsed().as_millis() as i64
        }
    }
    let h = Hub::new(Limits::default(), Arc::new(Tokio(tokio::time::Instant::now())));
    let sub = h.subscribe(1).unwrap();
    let driver = tokio::spawn(h.clone().run());
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(h.next_deadline(), None);
    let d = announce(&h, 1, "a");
    let (mut conn, _) = h.attach(&d.id, 1, "a").unwrap();
    sub.take();
    // Silent for 75 seconds: the driver forgets it without anyone asking.
    tokio::time::sleep(Duration::from_secs(74)).await;
    assert_eq!(h.counts().devices, 1);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(h.counts().devices, 0);
    assert_eq!(conn.ended().await, "idle");
    assert_eq!(sub.take(), vec![d.id]);
    driver.abort();
}
