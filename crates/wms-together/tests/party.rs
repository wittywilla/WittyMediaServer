// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Watch parties: the Go engine's tests, one for one, on a clock the test moves.

#![allow(clippy::unwrap_used)]

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use wms_together::{
    Engine, ManualClock, MemberState, Options, PartyCommand as Command, PartyConfig as Config, PartyError, Policy,
    Report, RoomSettings, RoomView, User, party::cmd,
};

const START: i64 = 1_800_000_000_000;

struct World {
    e: Engine,
    clock: Arc<ManualClock>,
    hidden: Arc<Mutex<HashMap<i64, HashSet<i64>>>>,
}

fn world(change: impl FnOnce(&mut Config)) -> World {
    let clock = Arc::new(ManualClock::new(START));
    let hidden: Arc<Mutex<HashMap<i64, HashSet<i64>>>> = Arc::default();
    let h = hidden.clone();
    let see = move |u: i64, item: i64| !h.lock().unwrap().get(&u).is_some_and(|s| s.contains(&item));
    let mut cfg = Config::default();
    change(&mut cfg);
    let mut e = Engine::new(cfg, clock.clone(), Arc::new(see));
    let n = Arc::new(AtomicU64::new(0));
    let n2 = n.clone();
    e.set_makers(
        move || format!("id{}", n.fetch_add(1, Ordering::SeqCst) + 1),
        move || format!("CDE{:03}", n2.fetch_add(1, Ordering::SeqCst) + 1),
    );
    World { e, clock, hidden }
}

impl World {
    fn pass(&self, d: Duration) {
        self.clock.pass(d);
    }
    fn ms(&self) -> i64 {
        use wms_together::Clock;
        self.clock.now_ms()
    }
    fn hide(&self, user: i64, item: i64) {
        self.hidden.lock().unwrap().entry(user).or_default().insert(item);
    }
    fn create(&mut self, u: &User, items: &[i64]) -> RoomView {
        self.e.create(u, Options { items: items.to_vec(), ..Options::default() }).unwrap()
    }
    fn join(&mut self, u: &User, key: &str) -> RoomView {
        self.e.join(u, key).unwrap()
    }
    fn run(&mut self, v: &RoomView, user: i64, c: Command) -> RoomView {
        self.e.command(&v.id, &v.you, user, c).unwrap()
    }
    fn ready(&mut self, v: &RoomView, user: i64) {
        let cur = self.e.view(&v.id, &v.you, user).unwrap();
        self.e.report(&v.id, &v.you, user, Report::Ready, cur.state.rev).unwrap();
    }
    fn view(&self, v: &RoomView, user: i64) -> RoomView {
        self.e.view(&v.id, &v.you, user).unwrap()
    }
}

fn person(id: i64) -> User {
    User { id, name: format!("p{id}"), seat: "s".into() }
}

fn state_of(v: &RoomView, member: &str) -> Option<MemberState> {
    v.members.iter().find(|m| m.id == member).map(|m| m.state)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn c(kind: &str) -> Command {
    Command::of(kind)
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

#[test]
fn a_room_starts_paused_and_plays_a_little_in_the_future() {
    let mut w = world(|_| {});
    let host = w.create(&person(1), &[10]);
    assert!(
        host.state.paused
            && host.state.item_id == 10
            && host.policy == Policy::Host
            && host.wait_for_all
            && host.can_control
    );
    let guest = w.join(&person(2), &host.code);
    assert!(guest.state.item_id == 10 && !guest.can_control && guest.host_id == host.you);
    w.ready(&host, 1);
    w.ready(&guest, 2);
    let v = w.run(&host, 1, c(cmd::PLAY));
    assert!(!v.state.paused && !v.state.waiting);
    // It starts the minimum lead from now: everyone hears of it before it happens.
    assert_eq!(v.state.at_ms - w.ms(), 300);
    assert_eq!(v.state.position_at(w.ms()), 0.0);
    w.pass(secs(10) + Duration::from_millis(300));
    assert!(near(w.view(&guest, 2).state.position_at(w.ms()), 10.0));
    // Pausing pins it where the server says it is, not where the pauser's player was.
    let p = w.run(&host, 1, c(cmd::PAUSE));
    assert!(p.state.paused && near(p.state.position_sec, 10.0));
    w.pass(secs(60));
    assert!(near(w.view(&guest, 2).state.position_at(w.ms()), 10.0), "paused, and it moved");
}

#[test]
fn the_lead_follows_the_slowest_member() {
    let mut w = world(|_| {});
    let host = w.create(&person(1), &[10]);
    let guest = w.join(&person(2), &host.code);
    w.ready(&host, 1);
    w.ready(&guest, 2);
    for (rtt, want) in [(40.0, 300), (600.0, 800), (9000.0, 2500), (f64::NAN, 2500)] {
        w.e.ping(&guest.id, &guest.you, 2, rtt).unwrap();
        w.run(&host, 1, c(cmd::PAUSE));
        let v = w.run(&host, 1, c(cmd::PLAY));
        assert_eq!(v.state.at_ms - w.ms(), want, "rtt {rtt}");
    }
}

#[test]
fn host_only_and_everyone() {
    let mut w = world(|_| {});
    let host = w.create(&person(1), &[10]);
    let guest = w.join(&person(2), &host.code);
    assert!(matches!(w.e.command(&guest.id, &guest.you, 2, c(cmd::PLAY)), Err(PartyError::NotAllowed)));
    // Another account using the guest's seat id is nobody.
    assert!(matches!(w.e.command(&guest.id, &guest.you, 3, c(cmd::PLAY)), Err(PartyError::NotMember)));
    let everyone = RoomSettings { policy: Some(Policy::Everyone), ..RoomSettings::default() };
    assert!(matches!(w.e.set(&guest.id, &guest.you, 2, everyone.clone()), Err(PartyError::NotHost)));
    w.e.set(&host.id, &host.you, 1, everyone).unwrap();
    let v = w.run(&guest, 2, Command { position_sec: 30.0, ..c(cmd::SEEK) });
    assert!(near(v.state.position_sec, 30.0) && v.can_control);
    // An unknown policy can't be said in the type; the wire form refuses it.
    assert!(serde_json::from_str::<Policy>("\"nobody\"").is_err());
    assert_eq!(serde_json::to_string(&Policy::Everyone).unwrap(), "\"everyone\"");
}

#[test]
fn bad_commands_are_refused() {
    let mut w = world(|_| {});
    let host = w.create(&person(1), &[10, 11]);
    let cases: Vec<(&str, Command)> = vec![
        ("unknown", c("dance")),
        ("seek NaN", Command { position_sec: f64::NAN, ..c(cmd::SEEK) }),
        ("seek negative", Command { position_sec: -1.0, ..c(cmd::SEEK) }),
        ("seek infinite", Command { position_sec: f64::INFINITY, ..c(cmd::SEEK) }),
        ("rate zero", c(cmd::RATE)),
        ("rate huge", Command { rate: 16.0, ..c(cmd::RATE) }),
        ("previous", c(cmd::PREVIOUS)),
        ("select", Command { index: 2, ..c(cmd::SELECT) }),
        ("empty queue", c(cmd::QUEUE)),
        ("bad queue", Command { items: vec![0], ..c(cmd::QUEUE) }),
    ];
    for (name, command) in cases {
        let before = w.view(&host, 1).state;
        assert!(w.e.command(&host.id, &host.you, 1, command).is_err(), "{name}: accepted");
        assert_eq!(w.view(&host, 1).state, before, "{name}: a refused command changed the room");
    }
}

/// Commands are applied in the order the server gets them, and each is a new seq.
#[test]
fn ordering_and_if_seq() {
    let mut w = world(|c| c.max_queue = 10);
    let host = w.create(&person(1), &[10, 11, 12]);
    w.e.set(&host.id, &host.you, 1, RoomSettings { policy: Some(Policy::Everyone), ..RoomSettings::default() })
        .unwrap();
    let guest = w.join(&person(2), &host.code);
    let a = w.run(&host, 1, Command { position_sec: 100.0, ..c(cmd::SEEK) });
    let b = w.run(&guest, 2, Command { position_sec: 200.0, ..c(cmd::SEEK) });
    assert!(b.state.seq == a.state.seq + 1 && b.state.rev > a.state.rev && near(b.state.position_sec, 200.0));
    // The episode ends on both screens at once and both press next, each having seen seq N.
    let seq = b.state.seq;
    let first = w.e.command(&host.id, &host.you, 1, Command { if_seq: Some(seq), ..c(cmd::NEXT) }).unwrap();
    assert_eq!(first.state.item_id, 11);
    let Err(PartyError::Stale(second)) =
        w.e.command(&guest.id, &guest.you, 2, Command { if_seq: Some(seq), ..c(cmd::NEXT) })
    else {
        panic!("the second press wasn't stale");
    };
    // The refusal carries the room as it is, so the loser's player follows it.
    assert!(second.state.item_id == 11 && second.state.seq == first.state.seq);
    // Playing while playing is accepted and changes nothing.
    w.ready(&host, 1);
    w.ready(&guest, 2);
    let p1 = w.run(&host, 1, c(cmd::PLAY));
    let p2 = w.run(&guest, 2, c(cmd::PLAY));
    assert!(p2.state.seq == p1.state.seq && p2.state.rev == p1.state.rev);
    w.e.command(&host.id, &host.you, 1, c(cmd::NEXT)).unwrap();
    assert!(matches!(w.e.command(&host.id, &host.you, 1, c(cmd::NEXT)), Err(PartyError::EndOfQueue)));
}

/// Many people pressing things at once: every command lands, one at a time, and the room ends in a state one of them
/// asked for.
#[test]
fn concurrent_commands() {
    use wms_together::PartyHub;
    let clock = Arc::new(ManualClock::new(START));
    let hub = PartyHub::new(Config::default(), clock, Arc::new(wms_together::SeeAll));
    let host = hub
        .with(|e| {
            e.create(&person(1), Options { items: vec![10], policy: Some(Policy::Everyone), ..Options::default() })
        })
        .unwrap();
    let mut views = vec![host.clone()];
    for u in 2..=8 {
        views.push(hub.with(|e| e.join(&person(u), &host.code)).unwrap());
    }
    let start = hub.with(|e| e.view(&host.id, &host.you, 1)).unwrap().state;
    const EACH: usize = 50;
    let threads: Vec<_> = views
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let (hub, v) = (hub.clone(), v.clone());
            std::thread::spawn(move || {
                let user = i as i64 + 1;
                for n in 0..EACH {
                    // The per-member rate would refuse some of these; go straight at the engine's order.
                    hub.with(|e| {
                        e.command(&v.id, &v.you, user, Command { position_sec: (i * 1000 + n) as f64, ..c(cmd::SEEK) })
                    })
                    .unwrap();
                    let _ = hub.with(|e| e.report(&v.id, &v.you, user, Report::Ready, 0));
                    hub.with(|e| e.ping(&v.id, &v.you, user, 20.0)).unwrap();
                    hub.with(Engine::tick);
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let end = hub.with(|e| e.view(&host.id, &host.you, 1)).unwrap().state;
    assert_eq!(end.seq - start.seq, (views.len() * EACH) as u64, "commands were lost");
    assert_eq!(
        end.position_sec as usize % 1000,
        EACH - 1,
        "it ended at {}, which is nobody's last seek",
        end.position_sec
    );
}

#[test]
fn wait_for_everyone_and_its_timeout() {
    let mut w = world(|_| {});
    let host = w.create(&person(1), &[10]);
    let a = w.join(&person(2), &host.code);
    let b = w.join(&person(3), &host.code);
    w.ready(&host, 1);
    w.ready(&a, 2);
    // b hasn't loaded yet: play holds.
    let v = w.run(&host, 1, c(cmd::PLAY));
    assert!(v.state.waiting && !v.state.paused && state_of(&v, &b.you) == Some(MemberState::Loading));
    w.pass(secs(5));
    w.e.tick();
    let v = w.view(&host, 1);
    assert!(v.state.waiting && v.state.position_at(w.ms()) == 0.0, "it went on without them after 5s");
    // b loads: it starts, a moment from now.
    w.ready(&b, 3);
    let v = w.view(&host, 1);
    assert!(!v.state.waiting && v.state.at_ms - w.ms() == 300);
    // b stalls mid-film: everyone holds, where the room was.
    w.pass(secs(20) + Duration::from_millis(300));
    w.e.report(&b.id, &b.you, 3, Report::Buffering, v.state.rev).unwrap();
    let v = w.view(&a, 2);
    assert!(
        v.state.waiting && near(v.state.position_sec, 20.0) && state_of(&v, &b.you) == Some(MemberState::Buffering)
    );
    // b never recovers. After the timeout the room goes on without them.
    for _ in 0..14 {
        w.pass(secs(1));
        w.e.tick();
    }
    assert!(w.view(&a, 2).state.waiting, "it gave up before the timeout");
    w.pass(secs(1));
    w.e.tick();
    let v = w.view(&a, 2);
    assert!(!v.state.waiting && state_of(&v, &b.you) == Some(MemberState::Lagging) && near(v.state.position_sec, 20.0));
    // Still stalling: for the next minute that can't stop the room again.
    w.pass(secs(5));
    let _ = w.e.report(&b.id, &b.you, 3, Report::Buffering, v.state.rev);
    assert!(!w.view(&a, 2).state.waiting, "one stalled member froze the room twice in a row");
    // Once they catch up they count again, and after the cooldown can hold the room again.
    w.ready(&b, 3);
    assert_eq!(state_of(&w.view(&a, 2), &b.you), Some(MemberState::Ready));
    w.pass(secs(120));
    for (x, u) in [(&host, 1), (&a, 2), (&b, 3)] {
        w.e.ping(&x.id, &x.you, u, 30.0).unwrap(); // nobody went away meanwhile
    }
    let _ = w.e.report(&b.id, &b.you, 3, Report::Buffering, v.state.rev);
    assert!(w.view(&a, 2).state.waiting, "after the cooldown a stall should hold the room");
}

#[test]
fn without_wait_for_everyone_nobody_holds_the_room() {
    let mut w = world(|_| {});
    let host =
        w.e.create(&person(1), Options { items: vec![10], wait_for_all: Some(false), ..Options::default() }).unwrap();
    let guest = w.join(&person(2), &host.code);
    let v = w.run(&host, 1, c(cmd::PLAY));
    assert!(!v.state.waiting, "it waited");
    let _ = w.e.report(&guest.id, &guest.you, 2, Report::Buffering, v.state.rev);
    assert!(!w.view(&host, 1).state.waiting, "it waited");
    // Turning it on while someone is stalled holds it now.
    w.e.set(&host.id, &host.you, 1, RoomSettings { wait_for_all: Some(true), ..RoomSettings::default() }).unwrap();
    assert!(w.view(&host, 1).state.waiting, "it didn't wait");
}

/// A "ready" that was sent before a seek is about the old place.
#[test]
fn a_stale_ready_doesnt_count() {
    let mut w = world(|_| {});
    let host = w.create(&person(1), &[10]);
    let guest = w.join(&person(2), &host.code);
    w.ready(&host, 1);
    w.ready(&guest, 2);
    let playing = w.run(&host, 1, c(cmd::PLAY));
    w.pass(secs(5));
    let seeked = w.run(&host, 1, Command { position_sec: 600.0, ..c(cmd::SEEK) });
    assert!(seeked.state.waiting && near(seeked.state.position_sec, 600.0));
    // The guest's "ready" from before the seek arrives late.
    let _ = w.e.report(&guest.id, &guest.you, 2, Report::Ready, playing.state.rev);
    w.ready(&host, 1);
    let v = w.view(&host, 1);
    assert!(v.state.waiting && state_of(&v, &guest.you) == Some(MemberState::Loading));
    w.ready(&guest, 2);
    let v = w.view(&host, 1);
    assert!(!v.state.waiting && near(v.state.position_sec, 600.0));
}

#[test]
fn a_late_joiner_gets_the_state_and_doesnt_stop_the_room() {
    let mut w = world(|_| {});
    let host = w.create(&person(1), &[10]);
    w.ready(&host, 1);
    w.run(&host, 1, c(cmd::PLAY));
    w.pass(secs(90) + Duration::from_millis(300));
    w.e.ping(&host.id, &host.you, 1, 20.0).unwrap();
    let late = w.join(&person(2), &host.code);
    assert!(!late.state.paused && !late.state.waiting && late.state.item_id == 10);
    assert!(
        near(late.state.position_at(late.server_time_ms), 90.0),
        "the late joiner is told {}",
        late.state.position_at(late.server_time_ms)
    );
    assert_eq!(state_of(&late, &late.you), Some(MemberState::Lagging));
    assert!(!w.view(&host, 1).state.waiting, "joining stopped the room");
    w.ready(&late, 2);
    assert_eq!(state_of(&w.view(&host, 1), &late.you), Some(MemberState::Ready));
    // From now on they are waited for like anyone.
    let rev = w.view(&late, 2).state.rev;
    w.e.report(&late.id, &late.you, 2, Report::Buffering, rev).unwrap();
    assert!(w.view(&host, 1).state.waiting, "a member who had caught up stalled, and the room didn't wait");
}

#[test]
fn reconnect_keeps_the_seat_within_the_grace() {
    let mut w = world(|_| {});
    let host = w.create(&person(1), &[10]);
    let guest = w.join(&person(2), &host.code);
    w.ready(&host, 1);
    w.ready(&guest, 2);
    let stream = w.e.listen(&guest.id, &guest.you, 2).unwrap();
    w.run(&host, 1, c(cmd::PLAY));
    // The guest's connection drops: away at once, so nobody waits for them.
    w.e.unlisten(&guest.id, &guest.you, stream.id);
    assert_eq!(state_of(&w.view(&host, 1), &guest.you), Some(MemberState::Away));
    w.pass(secs(60));
    w.e.ping(&host.id, &host.you, 1, 20.0).unwrap();
    w.e.tick();
    // Back within the grace, from the same sign-in: the same seat.
    let back = w.join(&person(2), &host.code);
    assert!(back.you == guest.you && back.members.len() == 2);
    assert_ne!(state_of(&back, &guest.you), Some(MemberState::Away), "still away after coming back");
    // The same account on another device is another seat.
    let other = w.join(&User { id: 2, name: "p2".into(), seat: "phone".into() }, &host.code);
    assert!(other.you != guest.you && other.members.len() == 3);
    // Past the grace the seat is gone, and the old seat id is nobody.
    w.pass(secs(180));
    w.e.ping(&host.id, &host.you, 1, 20.0).unwrap();
    w.e.tick();
    assert!(matches!(w.e.view(&guest.id, &guest.you, 2), Err(PartyError::NotMember)));
    assert_eq!(w.view(&host, 1).members.len(), 1);
}

#[test]
fn a_member_unheard_for_20_seconds_is_away_and_holds_nobody_up() {
    let mut w = world(|c| c.wait_timeout = secs(600));
    let host = w.create(&person(1), &[10]);
    let guest = w.join(&person(2), &host.code);
    w.ready(&host, 1);
    w.run(&host, 1, c(cmd::PLAY));
    assert!(w.view(&host, 1).state.waiting, "the guest hasn't loaded");
    w.pass(secs(20));
    w.e.ping(&host.id, &host.you, 1, 20.0).unwrap();
    w.e.tick();
    assert!(w.view(&host, 1).state.waiting, "20 seconds is not yet away");
    w.pass(Duration::from_millis(1100));
    w.e.ping(&host.id, &host.you, 1, 20.0).unwrap();
    w.e.tick();
    let v = w.view(&host, 1);
    assert_eq!(state_of(&v, &guest.you), Some(MemberState::Away));
    assert!(!v.state.waiting, "the room went on waiting for someone away");
}

#[test]
fn a_stream_replaced_or_a_seat_lost_closes_the_channel() {
    let mut w = world(|_| {});
    let host = w.create(&person(1), &[10]);
    let guest = w.join(&person(2), &host.code);
    let mut first = w.e.listen(&guest.id, &guest.you, 2).unwrap();
    let mut second = w.e.listen(&guest.id, &guest.you, 2).unwrap();
    // The second closes the first.
    while first.rx.try_recv().is_ok() {}
    assert!(matches!(first.rx.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)));
    // The first stream's handler ending mustn't make the member away: the second is open.
    w.e.unlisten(&guest.id, &guest.you, first.id);
    assert_ne!(state_of(&w.view(&host, 1), &guest.you), Some(MemberState::Away), "away, with a stream open");
    w.e.kick(&host.id, &host.you, 1, &guest.you).unwrap();
    while second.rx.try_recv().is_ok() {}
    assert!(
        matches!(second.rx.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)),
        "the kicked seat's stream stayed open"
    );
    assert!(matches!(w.e.view(&guest.id, &guest.you, 2), Err(PartyError::NotMember)));
    assert!(w.e.kick(&guest.id, &guest.you, 2, &host.you).is_err(), "a guest kicked the host");
}

#[test]
fn host_transfer() {
    let mut w = world(|_| {});
    let host = w.create(&person(1), &[10]);
    let a = w.join(&person(2), &host.code);
    w.pass(secs(1));
    let b = w.join(&person(3), &host.code);
    assert!(matches!(w.e.transfer(&a.id, &a.you, 2, &b.you), Err(PartyError::NotHost)));
    assert!(matches!(w.e.transfer(&host.id, &host.you, 1, "nobody"), Err(PartyError::NoMember)));
    w.e.transfer(&host.id, &host.you, 1, &b.you).unwrap();
    let v = w.view(&host, 1);
    assert!(v.host_id == b.you && !v.can_control);
    w.e.command(&b.id, &b.you, 3, Command { position_sec: 5.0, ..c(cmd::SEEK) }).unwrap();
    // The host leaves: whoever has been there longest takes over.
    w.e.leave(&b.id, &b.you, 3).unwrap();
    assert_eq!(w.view(&a, 2).host_id, host.you);
    // The host vanishes without leaving: once their seat is given up, the next takes over.
    w.pass(secs(180));
    w.e.ping(&a.id, &a.you, 2, 20.0).unwrap();
    w.e.tick();
    let v = w.view(&a, 2);
    assert!(v.host_id == a.you && v.members.len() == 1 && v.can_control);
}

#[test]
fn only_the_host_closes_and_an_empty_room_closes_itself() {
    let mut w = world(|_| {});
    let host = w.create(&person(1), &[10]);
    let guest = w.join(&person(2), &host.code);
    assert!(matches!(w.e.close(&guest.id, &guest.you, 2, false), Err(PartyError::NotHost)));
    assert!(matches!(w.e.close(&host.id, "not-a-seat", 9, false), Err(PartyError::NotMember)));
    let mut stream = w.e.listen(&guest.id, &guest.you, 2).unwrap();
    w.e.close(&host.id, &host.you, 1, false).unwrap();
    while stream.rx.try_recv().is_ok() {}
    assert!(matches!(stream.rx.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)));
    assert!(matches!(w.e.join(&person(2), &host.code), Err(PartyError::NoRoom)));
    // An administrator closes any room, with no seat in it.
    let other = w.create(&person(1), &[10]);
    w.e.close(&other.id, "", 99, true).unwrap();
    assert_eq!(w.e.rooms(), 0);
    // Everyone leaves: the room and its code last a while, then go.
    let room = w.create(&person(1), &[10]);
    w.ready(&room, 1);
    w.run(&room, 1, c(cmd::PLAY));
    w.pass(secs(30));
    w.e.leave(&room.id, &room.you, 1).unwrap();
    w.pass(secs(240));
    w.e.tick();
    let back = w.join(&person(3), &room.code);
    // It stopped where it was when the last person left, and its first arrival runs it.
    assert!(back.state.paused && back.state.position_sec >= 29.0 && back.host_id == back.you);
    w.e.leave(&back.id, &back.you, 3).unwrap();
    w.pass(secs(301));
    w.e.tick();
    assert_eq!(w.e.rooms(), 0, "an empty room stayed open");
    // No room outlives a day, whoever is in it.
    let old = w.create(&person(1), &[10]);
    for _ in 0..25 {
        w.pass(secs(3600));
        w.e.ping(&old.id, &old.you, 1, 20.0).unwrap();
    }
    w.e.tick();
    assert_eq!(w.e.rooms(), 0, "a day-old room stayed open");
}

/// A room never widens what an account may see.
#[test]
fn permission_refusals() {
    let mut w = world(|_| {});
    w.hide(2, 10); // person 2 may not see item 10
    w.hide(2, 12);
    // Making a room for something you can't see.
    assert!(matches!(
        w.e.create(&person(2), Options { items: vec![11, 10], ..Options::default() }),
        Err(PartyError::CantSee)
    ));
    let host = w.create(&person(1), &[10, 11, 12]);
    // Joining while it plays something you can't see: refused, with nothing about the room.
    assert!(matches!(w.e.join(&person(2), &host.code), Err(PartyError::CantSee)));
    assert_eq!(w.view(&host, 1).members.len(), 1, "the refused account got a seat");
    // On to something they can see: now they may join, and see only that.
    w.run(&host, 1, c(cmd::NEXT));
    let guest = w.join(&person(2), &host.code);
    assert!(guest.state.item_id == 11 && !guest.blocked);
    assert_eq!(guest.queue, vec![0, 11, 0], "the queue shows what they may not see");
    w.ready(&host, 1);
    w.ready(&guest, 2);
    // And on to something they can't: they stay seated, see no item, and hold nobody up.
    w.run(&host, 1, c(cmd::PLAY));
    w.run(&host, 1, c(cmd::NEXT));
    let g = w.view(&guest, 2);
    assert!(
        g.blocked && g.state.item_id == 0 && !g.can_control && state_of(&g, &guest.you) == Some(MemberState::Blocked)
    );
    w.ready(&host, 1);
    let h = w.view(&host, 1);
    assert!(!h.state.waiting && h.state.item_id == 12, "the room waits for someone who may not watch");
    // Even where everyone may control, someone who can't see it can't steer it.
    w.e.set(&host.id, &host.you, 1, RoomSettings { policy: Some(Policy::Everyone), ..RoomSettings::default() })
        .unwrap();
    assert!(matches!(
        w.e.command(&guest.id, &guest.you, 2, Command { position_sec: 9.0, ..c(cmd::SEEK) }),
        Err(PartyError::CantSee)
    ));
    // Nor put something in the queue that they can't see.
    w.run(&host, 1, c(cmd::PREVIOUS));
    assert!(matches!(
        w.e.command(&guest.id, &guest.you, 2, Command { items: vec![11, 12], ..c(cmd::QUEUE) }),
        Err(PartyError::CantSee)
    ));
    // A new queue from the host is worked out again for everyone.
    w.run(&host, 1, Command { items: vec![12, 11], index: 1, ..c(cmd::QUEUE) });
    let g = w.view(&guest, 2);
    assert!(!g.blocked && g.queue[0] == 0 && g.queue[1] == 11 && g.state.item_id == 11);
}

/// Adding to the queue, or moving things in it, around what is playing doesn't start it again.
#[test]
fn queue_around_what_is_playing() {
    let mut w = world(|c| c.max_queue = 10);
    let host = w.create(&person(1), &[10, 11]);
    let guest = w.join(&person(2), &host.code);
    w.ready(&host, 1);
    w.ready(&guest, 2);
    w.run(&host, 1, c(cmd::PLAY));
    w.pass(secs(30));
    let before = w.view(&guest, 2);
    // 12 is put first and 13 last: 10 is now second, and still playing.
    let v = w.run(&host, 1, Command { items: vec![12, 10, 11, 13], index: 1, ..c(cmd::QUEUE) });
    assert!(
        v.state.item_id == 10
            && v.state.index == 1
            && v.state.seq == before.state.seq + 1
            && !v.state.paused
            && !v.state.waiting
    );
    assert!(near(v.state.position_at(w.ms()), before.state.position_at(w.ms())) && v.state.at_ms == before.state.at_ms);
    for m in w.view(&guest, 2).members {
        assert_eq!(m.state, MemberState::Ready, "{} has to load again", m.name);
    }
    // Pointing at something else is a change of item, from its start, as before.
    let v = w.run(&host, 1, Command { items: vec![12, 10, 11, 13], index: 2, ..c(cmd::QUEUE) });
    assert!(v.state.item_id == 11 && near(v.state.position_sec, 0.0) && v.state.waiting);
}

#[test]
fn invites_and_lists() {
    let mut w = world(|c| c.max_invites = 2);
    w.hide(4, 10);
    let host = w.create(&person(1), &[10]);
    // The id alone opens nothing.
    assert!(matches!(w.e.join(&person(2), &host.id), Err(PartyError::NoRoom)));
    assert!(matches!(w.e.join(&person(2), "NOSUCH"), Err(PartyError::NoRoom)));
    let guest = w.join(&person(3), &host.code);
    assert!(matches!(w.e.invite(&guest.id, &guest.you, 3, &[2]), Err(PartyError::NotHost)));
    w.e.invite(&host.id, &host.you, 1, &[2, 4, 2]).unwrap();
    assert!(matches!(w.e.invite(&host.id, &host.you, 1, &[5]), Err(PartyError::TooManyInvites)));
    let list = w.e.rooms_for(&person(2));
    assert!(
        list.len() == 1 && list[0].invited && list[0].host_name == "p1" && list[0].member_id.is_empty(),
        "{list:?}"
    );
    assert!(w.e.rooms_for(&person(9)).is_empty(), "a stranger sees the room");
    let joined = w.join(&person(2), &host.id);
    assert_eq!(joined.state.item_id, 10);
    let l = w.e.rooms_for(&person(2));
    assert!(l.len() == 1 && !l[0].invited && l[0].member_id == joined.you, "{l:?}");
    // An invitation is not permission to see it.
    assert!(matches!(w.e.join(&person(4), &host.id), Err(PartyError::CantSee)));
    // Codes are forgiving about how they're typed.
    let code = host.code.clone();
    let typed = format!(" {}-{} ", code[..3].to_lowercase(), &code[3..]);
    assert_eq!(wms_together::party::normal_code(&typed), code);
    let again = w.join(&person(3), &typed);
    assert_eq!(again.you, guest.you);
}

#[test]
fn limits() {
    let mut w = world(|c| {
        c.max_rooms = 3;
        c.max_rooms_per_user = 2;
        c.max_members = 2;
        c.max_queue = 3;
    });
    let make = |w: &mut World, u: i64, items: &[i64], index: usize, pos: f64| {
        w.e.create(&person(u), Options { items: items.to_vec(), index, position_sec: pos, ..Options::default() })
    };
    assert!(matches!(make(&mut w, 1, &[1, 2, 3, 4], 0, 0.0), Err(PartyError::BadQueue)));
    assert!(matches!(make(&mut w, 1, &[], 0, 0.0), Err(PartyError::BadQueue)));
    assert!(matches!(make(&mut w, 1, &[1], 1, 0.0), Err(PartyError::BadQueue)));
    assert!(matches!(make(&mut w, 1, &[1], 0, f64::INFINITY), Err(PartyError::BadValue)));
    let a = w.create(&person(1), &[1]);
    w.create(&person(1), &[1]);
    assert!(matches!(make(&mut w, 1, &[1], 0, 0.0), Err(PartyError::TooMany)), "a third room for one account");
    w.create(&person(2), &[1]);
    assert!(matches!(make(&mut w, 3, &[1], 0, 0.0), Err(PartyError::TooMany)), "a fourth room on the server");
    w.join(&person(4), &a.code);
    assert!(matches!(w.e.join(&person(5), &a.code), Err(PartyError::Full)));
    // A long name is cut.
    let name = "é".repeat(100);
    w.e.set(&a.id, &a.you, 1, RoomSettings { name: Some(name), ..RoomSettings::default() }).unwrap();
    assert_eq!(w.e.view(&a.id, &a.you, 1).unwrap().name.chars().count(), 60);
    // The defaults are the documented ones.
    let d = Config::default();
    assert_eq!((d.max_rooms, d.max_rooms_per_user, d.max_members, d.max_queue, d.max_invites), (32, 2, 16, 200, 32));
    assert_eq!(
        (d.min_lead, d.max_lead, d.wait_timeout),
        (Duration::from_millis(300), Duration::from_millis(2500), secs(15))
    );
    assert_eq!((d.away_after, d.seat_grace, d.empty_close, d.max_age), (secs(20), secs(120), secs(300), secs(86_400)));
}

#[test]
fn random_codes_are_typeable() {
    let mut seen = HashSet::new();
    for _ in 0..200 {
        let c = wms_together::party::random_code();
        assert_eq!(c.len(), wms_together::party::CODE_LEN);
        assert_eq!(wms_together::party::normal_code(&c), c);
        assert!(!c.chars().any(|r| "0O1IL".contains(r)), "{c} holds a letter that is misread");
        seen.insert(c);
    }
    assert!(seen.len() >= 199, "codes repeat");
}

#[test]
fn rate() {
    let mut w = world(|_| {});
    let host = w.create(&person(1), &[10]);
    w.ready(&host, 1);
    w.run(&host, 1, c(cmd::PLAY));
    w.pass(secs(10) + Duration::from_millis(300));
    let v = w.run(&host, 1, Command { rate: 2.0, ..c(cmd::RATE) });
    assert!(near(v.state.position_sec, 10.0) && v.state.rate == 2.0);
    w.pass(secs(5));
    let p = w.view(&host, 1).state.position_at(w.ms());
    assert!(near(p, 20.0), "at double speed it reached {p}");
}

#[test]
fn commands_reports_and_pings_are_rate_limited_per_member() {
    use wms_together::{PartyHub, SeeAll};
    let clock = Arc::new(ManualClock::new(START));
    let hub = PartyHub::new(Config::default(), clock.clone(), Arc::new(SeeAll));
    let host = hub.with(|e| e.create(&person(1), Options { items: vec![10], ..Options::default() })).unwrap();
    let guest = hub.with(|e| e.join(&person(2), &host.code)).unwrap();
    // 12 at once, then it says slow down.
    let sent = (0..30)
        .filter(|_| hub.command(&host.id, &host.you, 1, Command { position_sec: 1.0, ..c(cmd::SEEK) }).is_ok())
        .count();
    assert_eq!(sent, 12);
    assert!(matches!(hub.command(&host.id, &host.you, 1, c(cmd::PAUSE)), Err(PartyError::TooFast)));
    // Another member's allowance is their own.
    assert!(hub.ping(&host.id, &guest.you, 2, 10.0).is_ok());
    let pings = (0..30).filter(|_| hub.ping(&host.id, &guest.you, 2, 10.0).is_ok()).count();
    assert_eq!(pings, 9, "ten pings at once, one already used");
    assert!(matches!(hub.report(&host.id, &guest.you, 2, Report::Ready, 0), Ok(())));
    // It recovers.
    clock.pass(Duration::from_secs(2));
    assert!(hub.command(&host.id, &host.you, 1, c(cmd::PAUSE)).is_ok());
}

/// Room events are logged under the room's session, and a room code or member id never reaches a log.
#[test]
fn room_logs_carry_the_session_and_never_codes_or_member_ids() {
    use std::io::Write;
    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);
    impl Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Sink {
        type Writer = Sink;
        fn make_writer(&'a self) -> Sink {
            self.clone()
        }
    }
    let sink = Sink::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(sink.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::DEBUG)
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        // Tests in this file run side by side, most with no subscriber. One of them can reach a log line first and
        // leave it marked "nobody listens" in tracing's shared cache, which would hide it here: ask again now.
        tracing::callsite::rebuild_interest_cache();
        let mut w = world(|_| {});
        let host = w.create(&person(1), &[10]);
        let a = w.join(&person(2), &host.code);
        let b = w.join(&person(3), &host.code);
        w.ready(&host, 1);
        w.ready(&a, 2);
        w.run(&host, 1, c(cmd::PLAY));
        w.pass(secs(16));
        w.e.tick();
        let out = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
        assert!(out.contains("watch party stopped waiting for members still loading"), "{out}");
        assert!(out.contains(&format!("session=party-{}", host.id)), "{out}");
        assert!(out.contains("p3"), "it names who it stopped waiting for: {out}");
        for secret in [host.code.as_str(), b.you.as_str(), a.you.as_str(), host.you.as_str()] {
            assert!(!out.contains(secret), "{secret} was logged: {out}");
        }
    });
}

/// Idle costs nothing: with no rooms the driver waits to be woken, and with one it sleeps until something is due.
#[tokio::test(start_paused = true)]
async fn the_driver_sleeps_until_something_is_due() {
    use wms_together::{PartyHub, SeeAll};
    struct Tokio(tokio::time::Instant);
    impl wms_together::Clock for Tokio {
        fn now_ms(&self) -> i64 {
            START + self.0.elapsed().as_millis() as i64
        }
    }
    let hub = PartyHub::new(Config::default(), Arc::new(Tokio(tokio::time::Instant::now())), Arc::new(SeeAll));
    let driver = tokio::spawn(hub.clone().run());
    tokio::time::sleep(secs(3600)).await;
    assert_eq!(hub.with(|e| e.next_deadline()), None, "nothing is due with no rooms");
    let host = hub.with(|e| e.create(&person(1), Options { items: vec![10], ..Options::default() })).unwrap();
    let guest = hub.with(|e| e.join(&person(2), &host.code)).unwrap();
    let mut stream = hub.listen(&host.id, &guest.you, 2).unwrap();
    // The host keeps in touch; the guest's stream is open, then goes quiet.
    tokio::time::sleep(secs(19)).await;
    hub.ping(&host.id, &host.you, 1, 10.0).unwrap();
    tokio::time::sleep(secs(2)).await;
    let v = hub.with(|e| e.view(&host.id, &host.you, 1)).unwrap();
    assert_eq!(state_of(&v, &guest.you), Some(MemberState::Away), "away after 20 seconds, with nobody asking");
    // The seat is given up after two minutes.
    tokio::time::sleep(secs(100)).await;
    hub.ping(&host.id, &host.you, 1, 10.0).unwrap();
    tokio::time::sleep(secs(2)).await;
    assert_eq!(hub.with(|e| e.view(&host.id, &host.you, 1)).unwrap().members.len(), 1);
    while stream.changed().await.is_some() {}
    // Empty, it closes after five minutes.
    hub.with(|e| e.leave(&host.id, &host.you, 1)).unwrap();
    tokio::time::sleep(secs(301)).await;
    assert_eq!(hub.with(|e| e.rooms()), 0);
    driver.abort();
}
