// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the watch-party tests share: a room engine on a clock the test moves, and small helpers.

#![allow(clippy::unwrap_used, dead_code)]

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use wms_together::{
    Engine, ManualClock, MemberState, Options, PartyCommand as Command, PartyConfig as Config, Policy, Report,
    RoomSettings, RoomView, User,
};

pub const START: i64 = 1_800_000_000_000;

pub struct World {
    pub e: Engine,
    pub clock: Arc<ManualClock>,
    pub hidden: Arc<Mutex<HashMap<i64, HashSet<i64>>>>,
}

pub fn world(change: impl FnOnce(&mut Config)) -> World {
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
    pub fn pass(&self, d: Duration) {
        self.clock.pass(d);
    }
    pub fn ms(&self) -> i64 {
        use wms_together::Clock;
        self.clock.now_ms()
    }
    pub fn hide(&self, user: i64, item: i64) {
        self.hidden.lock().unwrap().entry(user).or_default().insert(item);
    }
    pub fn create(&mut self, u: &User, items: &[i64]) -> RoomView {
        self.e.create(u, Options { items: items.to_vec(), ..Options::default() }).unwrap()
    }
    pub fn join(&mut self, u: &User, key: &str) -> RoomView {
        self.e.join(u, key).unwrap()
    }
    pub fn run(&mut self, v: &RoomView, user: i64, c: Command) -> RoomView {
        self.e.command(&v.id, &v.you, user, c).unwrap()
    }
    pub fn ready(&mut self, v: &RoomView, user: i64) {
        let cur = self.e.view(&v.id, &v.you, user).unwrap();
        self.e.report(&v.id, &v.you, user, Report::Ready, cur.state.rev).unwrap();
    }
    pub fn view(&self, v: &RoomView, user: i64) -> RoomView {
        self.e.view(&v.id, &v.you, user).unwrap()
    }
}

pub fn person(id: i64) -> User {
    User { id, name: format!("p{id}"), seat: "s".into() }
}

pub fn state_of(v: &RoomView, member: &str) -> Option<MemberState> {
    v.members.iter().find(|m| m.id == member).map(|m| m.state)
}

pub fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

pub fn c(kind: &str) -> Command {
    Command::of(kind)
}

pub fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}
