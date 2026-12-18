// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Parental limits meeting watch parties: screen time, a change of what an account may see, ended sign-ins.

#![allow(clippy::unwrap_used)]

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use wms_together::{
    Engine, ManualClock, MemberState, Options, PartyCommand as Command, PartyConfig, PartyError, Policy, Report,
    RoomSettings, User,
};

type Hidden = Arc<Mutex<HashMap<i64, HashSet<i64>>>>;

fn engine() -> (Engine, Hidden) {
    let hidden: Arc<Mutex<HashMap<i64, HashSet<i64>>>> = Arc::default();
    let h = hidden.clone();
    let see = move |u: i64, item: i64| !h.lock().unwrap().get(&u).is_some_and(|s| s.contains(&item));
    (Engine::new(PartyConfig::default(), Arc::new(ManualClock::new(1_800_000_000_000)), Arc::new(see)), hidden)
}

fn person(id: i64) -> User {
    User { id, name: format!("p{id}"), seat: "s".into() }
}

/// A member whose screen time is over sits out: the room doesn't wait for them, they can't steer it and aren't told what
/// it plays. They keep the seat, and are back with more time.
#[test]
fn a_member_whose_time_is_up_sits_out() {
    let (mut e, _) = engine();
    let room = e.create(&person(1), Options { items: vec![10], ..Options::default() }).unwrap();
    e.set(&room.id, &room.you, 1, RoomSettings { policy: Some(Policy::Everyone), ..RoomSettings::default() }).unwrap();
    let seat = e.join(&person(2), &room.code).unwrap();
    e.report(&room.id, &room.you, 1, Report::Ready, room.state.rev).unwrap();
    // Playing is asked for; the child's player never says it is ready.
    let v = e.command(&room.id, &room.you, 1, Command::of("play")).unwrap();
    assert!(v.state.waiting, "the room should be waiting for the child: {:?}", v.state);
    e.set_time_up(2, true);
    let v = e.view(&room.id, &room.you, 1).unwrap();
    assert!(!v.state.waiting && !v.state.paused, "the room still waits for a member whose time is up");
    assert_eq!(v.members.iter().find(|m| m.user_id == 2).map(|m| m.state), Some(MemberState::TimeUp));
    let mine = e.view(&seat.id, &seat.you, 2).unwrap();
    assert!(mine.time_up && !mine.can_control && mine.state.item_id == 0, "{mine:?}");
    assert!(matches!(e.command(&seat.id, &seat.you, 2, Command::of("pause")), Err(PartyError::TimeUp)));
    // Saying it again changes nothing, and tells nobody.
    let rev = v.state.rev;
    e.set_time_up(2, true);
    assert_eq!(e.view(&room.id, &room.you, 1).unwrap().state.rev, rev, "the room changed when nothing did");
    e.set_time_up(2, false);
    let mine = e.view(&seat.id, &seat.you, 2).unwrap();
    assert!(!mine.time_up && mine.can_control && mine.state.item_id == 10, "{mine:?}");
    // Back in a room that is playing: it catches up without stopping the others.
    assert!(!e.view(&room.id, &room.you, 1).unwrap().state.waiting, "a member coming back stopped the room");
    assert_eq!(e.seated(), vec![1, 2]);
}

/// `recheck` asks again what a member may see; `drop_seats` and `uninvite` take seats and invitations away.
#[test]
fn recheck_drop_seats_and_uninvite() {
    let (mut e, hidden) = engine();
    let guest = User { id: 2, name: "p2".into(), seat: "phone:a".into() };
    let room = e.create(&person(1), Options { items: vec![10, 11], ..Options::default() }).unwrap();
    let seat = e.join(&guest, &room.code).unwrap();
    // The guest's limits change: what is playing is no longer theirs to see.
    hidden.lock().unwrap().entry(2).or_default().insert(10);
    e.recheck(2);
    let mine = e.view(&seat.id, &seat.you, 2).unwrap();
    assert!(mine.blocked && mine.state.item_id == 0 && mine.queue == vec![0, 11], "{mine:?}");
    e.recheck(99); // nobody's seat: nothing happens
    // A second seat of the same account on another sign-in; only the first sign-in ends.
    let tv_user = User { id: 2, name: "p2".into(), seat: "tv:b".into() };
    assert!(e.join(&tv_user, &room.id).is_err(), "joined by the room's id without an invitation");
    e.invite(&room.id, &room.you, 1, &[2, 3]).unwrap();
    hidden.lock().unwrap().remove(&2);
    let tv = e.join(&tv_user, &room.id).unwrap();
    assert_eq!(e.drop_seats(|u| u.id == 2 && u.seat == "phone:a"), 1);
    assert!(matches!(e.view(&seat.id, &seat.you, 2), Err(PartyError::NotMember)));
    assert!(e.view(&tv.id, &tv.you, 2).is_ok(), "the seat of the sign-in that didn't end");
    let list = e.rooms_for(&person(3));
    assert!(list.len() == 1 && list[0].invited, "{list:?}");
    e.uninvite(3);
    assert!(e.rooms_for(&person(3)).is_empty());
}
