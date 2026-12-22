// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Watch parties: people in different places watching the same thing at the same moment.
//!
//! A room holds one authoritative state ("item 12 was at 61.5 seconds at server time T, playing at normal speed"), and
//! every member's player works out from that where it should be now ([`RoomState::position_at`], and
//! [`crate::sync::correct`] for what to do about being off). Nobody's player is the leader, so nobody's bad connection
//! drags the others about.
//!
//! [`Engine`] is plain data. It never reads the real clock and never sleeps: it is given a [`Clock`] and a [`CanSee`],
//! and [`Engine::tick`] moves time on. [`PartyHub`] is the engine behind a lock with a driver that calls `tick` exactly
//! when something is due, and sleeps while there are no rooms.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::sync::{Notify, mpsc};
use tracing::{debug, info, warn};

use crate::{rate::Buckets, time::Clock};

/// Command names a room knows.
pub mod cmd {
    /// Play.
    pub const PLAY: &str = "play";
    /// Pause.
    pub const PAUSE: &str = "pause";
    /// Seek to a position.
    pub const SEEK: &str = "seek";
    /// The next item in the queue.
    pub const NEXT: &str = "next";
    /// The previous item in the queue.
    pub const PREVIOUS: &str = "previous";
    /// A place in the queue.
    pub const SELECT: &str = "select";
    /// Change the speed.
    pub const RATE: &str = "rate";
    /// A new queue.
    pub const QUEUE: &str = "queue";
}

/// How many characters a name may have.
const MAX_ROOM_NAME: usize = 60;

/// The rules, and their numbers.
#[derive(Debug, Clone)]
pub struct Config {
    /// Rooms server-wide.
    pub max_rooms: usize,
    /// Rooms one account may host at once.
    pub max_rooms_per_user: usize,
    /// Members in one room.
    pub max_members: usize,
    /// Items in a queue.
    pub max_queue: usize,
    /// Invitations in one room: accounts invited and invitation links together.
    pub max_invites: usize,
    /// How long an invitation lasts, for an account or as a link.
    pub invite_ttl: Duration,
    /// The soonest a start is set ahead, so that the news of it reaches everyone first.
    pub min_lead: Duration,
    /// The furthest. Between them the lead follows the slowest member's round trip.
    pub max_lead: Duration,
    /// How long the room waits for members still loading before going on without them.
    pub wait_timeout: Duration,
    /// How long a member the room stopped waiting for can't make it wait again.
    pub wait_cooldown: Duration,
    /// A member not heard from for this long is away, and doesn't hold the room up.
    pub away_after: Duration,
    /// After this long unheard their seat is given up.
    pub seat_grace: Duration,
    /// A room with nobody in it closes after this.
    pub empty_close: Duration,
    /// And any room after this.
    pub max_age: Duration,
}

impl Default for Config {
    /// What suits a home server.
    fn default() -> Config {
        Config {
            max_rooms: 32,
            max_rooms_per_user: 2,
            max_members: 16,
            max_queue: 200,
            max_invites: 32,
            invite_ttl: Duration::from_secs(15 * 60),
            min_lead: Duration::from_millis(300),
            max_lead: Duration::from_millis(2500),
            wait_timeout: Duration::from_secs(15),
            wait_cooldown: Duration::from_secs(60),
            away_after: Duration::from_secs(20),
            seat_grace: Duration::from_secs(120),
            empty_close: Duration::from_secs(300),
            max_age: Duration::from_secs(24 * 3600),
        }
    }
}

fn ms(d: Duration) -> i64 {
    d.as_millis() as i64
}

/// Whether an account may see an item: its libraries and ratings, asked fresh each time. The engine asks it while it
/// holds its lock, so an answer must come quickly: from memory, or a read the library already has at hand.
pub trait CanSee: Send + Sync + 'static {
    /// Whether this account may see this item.
    fn can_see(&self, user_id: i64, item_id: i64) -> bool;
}

impl<F: Fn(i64, i64) -> bool + Send + Sync + 'static> CanSee for F {
    fn can_see(&self, user_id: i64, item_id: i64) -> bool {
        self(user_id, item_id)
    }
}

/// Everyone sees everything. For tests and servers with no limits to apply.
#[derive(Debug, Clone, Copy)]
pub struct SeeAll;

impl CanSee for SeeAll {
    fn can_see(&self, _: i64, _: i64) -> bool {
        true
    }
}

/// Who may play, pause and seek.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    /// Only the host.
    #[default]
    Host,
    /// Any member.
    Everyone,
}

/// What a member's player says about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Report {
    /// Loaded at the room's position, able to play.
    Ready,
    /// Stalled, or still loading.
    Buffering,
}

/// How a member appears to the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MemberState {
    /// Loaded and able to play.
    Ready,
    /// Hasn't said it's ready since the last change.
    Loading,
    /// Said it stalled.
    Buffering,
    /// The room stopped waiting for it.
    Lagging,
    /// Not heard from lately; its seat is kept for a while.
    Away,
    /// May not see what's playing.
    Blocked,
    /// Its account's screen time is over for now.
    TimeUp,
}

/// What went wrong, in words a person can act on.
#[derive(Debug, Clone, Error)]
pub enum PartyError {
    /// No such room.
    #[error("no such watch party")]
    NoRoom,
    /// Not in that room.
    #[error("you're not in that watch party")]
    NotMember,
    /// Host only.
    #[error("only the host can do that")]
    NotHost,
    /// The policy says the host only.
    #[error("only the host controls this watch party")]
    NotAllowed,
    /// Can't see what's playing.
    #[error("this watch party is playing something this account can't watch")]
    CantSee,
    /// The room is full.
    #[error("that watch party is full")]
    Full,
    /// Too many rooms.
    #[error("too many watch parties are open already")]
    TooMany,
    /// A queue of the wrong size.
    #[error("a watch party needs between one and the allowed number of things to watch")]
    BadQueue,
    /// Nothing more in the queue.
    #[error("there's nothing more in the queue that way")]
    EndOfQueue,
    /// An unknown command.
    #[error("that isn't a command a watch party knows")]
    BadCommand,
    /// A value that makes no sense.
    #[error("that value doesn't make sense")]
    BadValue,
    /// Someone else got in first. The room as it is now comes with it, so the loser's player follows it.
    #[error("someone else changed the watch party first")]
    Stale(Box<RoomView>),
    /// No such member.
    #[error("no such member")]
    NoMember,
    /// Too many invitations.
    #[error("too many people are invited already")]
    TooManyInvites,
    /// The account's screen time is over.
    #[error("this profile's screen time is over")]
    TimeUp,
    /// Messages came too fast.
    #[error("too many messages: slow down")]
    TooFast,
    /// The server couldn't make something it needs a secret for, such as an invitation.
    #[error("the server couldn't make that just now")]
    Unavailable,
}

/// Who is acting: an account, and the device it is on. `seat` is what makes a seat theirs when they come back: the same
/// account from the same sign-in gets the same seat.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct User {
    /// The account.
    pub id: i64,
    /// Its name, as the others see it.
    pub name: String,
    /// The sign-in and window.
    pub seat: String,
}

struct Member {
    id: String,
    user: User,
    joined: i64,
    seen: i64,
    ready: bool,
    /// Said "buffering" rather than merely not yet "ready".
    stalled: bool,
    lagging: bool,
    /// Its stream closed; cleared when it is heard from.
    away: bool,
    blocked: bool,
    /// Its account's screen time is over: it sits out until it has more.
    time_up: bool,
    cooldown: i64,
    rtt_ms: f64,
    /// By queue place: may this account see it.
    sees: Vec<bool>,
    sub: Option<(u64, mpsc::Sender<()>)>,
}

impl Member {
    fn counts(&self) -> bool {
        !self.away && !self.blocked && !self.time_up && !self.lagging
    }

    fn state(&self) -> MemberState {
        if self.blocked {
            MemberState::Blocked
        } else if self.time_up {
            MemberState::TimeUp
        } else if self.away {
            MemberState::Away
        } else if self.lagging {
            MemberState::Lagging
        } else if self.ready {
            MemberState::Ready
        } else if self.stalled {
            MemberState::Buffering
        } else {
            MemberState::Loading
        }
    }

    fn close_stream(&mut self) {
        self.sub = None;
    }
}

struct Room {
    id: String,
    code: String,
    name: String,
    session: String,
    policy: Policy,
    wait_for_all: bool,
    host: String,
    members: HashMap<String, Member>,
    /// Accounts invited, with when their invitation runs out.
    invited: HashMap<i64, i64>,
    /// Invitation links, by the hash of their secret, with when each runs out. The secret itself is never kept.
    links: HashMap<Vec<u8>, i64>,
    queue: Vec<i64>,
    index: usize,
    created: i64,
    empty_since: Option<i64>,
    /// While playing, the position at time t is `pos + (t - at) * rate`, and before `at` it is `pos`: a start is set a
    /// little ahead so everyone begins together.
    pos: f64,
    at: i64,
    paused: bool,
    waiting: bool,
    wait_since: i64,
    rate: f64,
    /// Goes up with every change anyone can see.
    rev: u64,
    /// Goes up with every command, for "I was looking at seq N when I pressed".
    seq: u64,
    /// A "ready" for an older rev than this is about something that has since changed.
    load_rev: u64,
}

impl Room {
    fn playing(&self) -> bool {
        !self.paused && !self.waiting
    }

    fn pos_at(&self, now: i64) -> f64 {
        if !self.playing() || now <= self.at {
            return self.pos;
        }
        self.pos + (now - self.at) as f64 / 1000.0 * self.rate
    }

    fn freeze(&mut self, now: i64) {
        self.pos = self.pos_at(now);
        self.at = now;
    }

    fn gate_open(&self) -> bool {
        self.members.values().all(|m| !m.counts() || m.ready)
    }

    fn changed(&mut self) {
        self.rev += 1;
        for m in self.members.values() {
            if let Some((_, tx)) = &m.sub {
                let _ = tx.try_send(());
            }
        }
    }

    /// A change every player must load again: a seek, another item. Everyone is "loading" until they say otherwise, and
    /// a "ready" still on its way about the old place doesn't count.
    fn reload(&mut self, now: i64) {
        self.load_rev = self.rev + 1;
        for m in self.members.values_mut() {
            m.ready = false;
            m.stalled = false;
            // A member the room gave up on gets another chance with each new thing to load, unless it has only just
            // been given up on.
            if m.lagging && now >= m.cooldown {
                m.lagging = false;
            }
        }
    }

    fn reblock(&mut self) {
        let index = self.index;
        for m in self.members.values_mut() {
            m.blocked = !m.sees.get(index).copied().unwrap_or(false);
        }
    }

    fn may_control(&self, m: &Member) -> bool {
        !m.blocked && !m.time_up && (self.policy == Policy::Everyone || m.id == self.host)
    }

    /// The member ids in the order they sat down.
    fn sorted(&self) -> Vec<String> {
        let mut v: Vec<&Member> = self.members.values().collect();
        v.sort_by(|a, b| a.joined.cmp(&b.joined).then_with(|| a.id.cmp(&b.id)));
        v.into_iter().map(|m| m.id.clone()).collect()
    }

    fn seat(&self, by: &User) -> Option<String> {
        self.members.values().find(|m| m.user.id == by.id && m.user.seat == by.seat).map(|m| m.id.clone())
    }

    fn invited_now(&self, user: i64, now: i64) -> bool {
        self.invited.get(&user).is_some_and(|until| *until > now)
    }

    /// Invitations still open, of both kinds.
    fn invitations(&self, now: i64) -> usize {
        self.invited.values().chain(self.links.values()).filter(|until| **until > now).count()
    }
}

fn lead(cfg: &Config, r: &Room) -> i64 {
    let worst = r.members.values().filter(|m| m.counts()).fold(0.0_f64, |w, m| w.max(m.rtt_ms));
    (worst as i64 + 200).clamp(ms(cfg.min_lead), ms(cfg.max_lead))
}

/// Sets the room going, a moment from now. The position is already pinned.
fn resume(cfg: &Config, r: &mut Room, now: i64) {
    r.waiting = false;
    r.at = now + lead(cfg, r);
}

/// Run after anything that could open or shut the gate: starts a room that was waiting for people who are now all ready,
/// and holds one that should be playing while somebody it waits for isn't.
fn settle(cfg: &Config, r: &mut Room, now: i64) {
    if r.paused {
        return;
    }
    let open = !r.wait_for_all || r.gate_open();
    if r.waiting && open {
        resume(cfg, r, now);
        r.changed();
    } else if !r.waiting && !open {
        r.freeze(now);
        r.waiting = true;
        r.wait_since = now;
        r.changed();
    }
}

/// Notes that a member is here.
fn heard(cfg: &Config, r: &mut Room, mid: &str, now: i64) {
    let Some(m) = r.members.get_mut(mid) else { return };
    m.seen = now;
    if m.away {
        m.away = false;
        r.changed();
        settle(cfg, r, now);
    }
}

/// Takes a seat away and, if it was the host's, hands the room on to whoever has been there longest and is still around.
fn remove_member(cfg: &Config, r: &mut Room, mid: &str, now: i64) {
    let Some(mut gone) = r.members.remove(mid) else { return };
    gone.close_stream();
    if r.host == mid {
        let order = r.sorted();
        let next = order
            .iter()
            .find(|id| r.members.get(*id).is_some_and(|m| !m.away))
            .or_else(|| order.first())
            .cloned()
            .unwrap_or_default();
        r.host = next;
        if let Some(h) = r.members.get(&r.host) {
            info!(cat = "remotectl", session = %r.session, from = %gone.user.name, to = %h.user.name, "watch party host handed on");
        }
    }
    if r.members.is_empty() {
        r.empty_since = Some(now);
        // Nobody is watching: it stops where it was, for whoever comes back.
        r.freeze(now);
        r.paused = true;
        r.waiting = false;
    }
    r.changed();
    settle(cfg, r, now);
}

fn clean_name(s: &str, default: &str) -> String {
    let cleaned: String = s.trim().chars().filter(|c| *c >= ' ' && *c != '\u{7f}').take(MAX_ROOM_NAME).collect();
    if cleaned.is_empty() { default.to_owned() } else { cleaned }
}

/// The room's state as sent to clients: everything a player needs to know where to be.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomState {
    /// Goes up with every change.
    pub rev: u64,
    /// Goes up with every command; send it back as `ifSeq` to have a command refused when someone else got in first.
    pub seq: u64,
    /// What's playing: 0 for a member who may not see it.
    pub item_id: i64,
    /// The place in the queue.
    pub index: usize,
    /// Was (or will be) the position at `at_ms`.
    pub position_sec: f64,
    /// A server time in milliseconds.
    pub at_ms: i64,
    /// Whether the room is paused.
    pub paused: bool,
    /// The room wants to play, and is holding for members who are still loading.
    pub waiting: bool,
    /// Playback speed.
    pub rate: f64,
}

impl RoomState {
    /// Where a player should be at a server time, in milliseconds.
    pub fn position_at(&self, server_ms: i64) -> f64 {
        if self.paused || self.waiting || server_ms <= self.at_ms {
            return self.position_sec;
        }
        self.position_sec + (server_ms - self.at_ms) as f64 / 1000.0 * self.rate
    }
}

/// One person in the room.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberView {
    /// Their seat.
    pub id: String,
    /// Their account.
    pub user_id: i64,
    /// Their name.
    pub name: String,
    /// Whether they host.
    pub host: bool,
    /// Whether this is the one looking.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub you: bool,
    /// How they appear.
    pub state: MemberState,
    /// Their round trip to the server, as their last ping measured it.
    pub rtt_ms: i64,
}

/// A room as one member sees it. What they may not see isn't in it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomView {
    /// The room's id.
    pub id: String,
    /// The short code people type.
    pub code: String,
    /// Its name.
    pub name: String,
    /// Who may control it.
    pub policy: Policy,
    /// Whether it waits for everyone to load.
    pub wait_for_all: bool,
    /// The host's seat.
    pub host_id: String,
    /// The viewer's seat.
    pub you: String,
    /// Whether the viewer may play, pause and seek.
    pub can_control: bool,
    /// The viewer may not see what's playing now.
    pub blocked: bool,
    /// The viewer's screen time is over: the room goes on without them, and they are told nothing more of what it plays
    /// until they have time again.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub time_up: bool,
    /// Who is there.
    pub members: Vec<MemberView>,
    /// Item ids, with 0 where this member may not see the item.
    pub queue: Vec<i64>,
    /// Where it is.
    pub state: RoomState,
    /// The server's time when this was made, in milliseconds.
    pub server_time_ms: i64,
    /// How far ahead a start is set now, in milliseconds.
    pub lead_ms: i64,
}

fn view(cfg: &Config, r: &Room, me: &str, now: i64) -> Result<RoomView, PartyError> {
    let m = r.members.get(me).ok_or(PartyError::NotMember)?;
    let mut v = RoomView {
        id: r.id.clone(),
        code: r.code.clone(),
        name: r.name.clone(),
        policy: r.policy,
        wait_for_all: r.wait_for_all,
        host_id: r.host.clone(),
        you: m.id.clone(),
        can_control: r.may_control(m),
        blocked: m.blocked,
        time_up: m.time_up,
        members: Vec::new(),
        queue: r
            .queue
            .iter()
            .enumerate()
            .map(|(i, id)| if m.sees.get(i).copied().unwrap_or(false) { *id } else { 0 })
            .collect(),
        state: RoomState {
            rev: r.rev,
            seq: r.seq,
            item_id: 0,
            index: r.index,
            position_sec: r.pos,
            at_ms: r.at,
            paused: r.paused,
            waiting: r.waiting,
            rate: r.rate,
        },
        server_time_ms: now,
        lead_ms: lead(cfg, r),
    };
    if !m.blocked && !m.time_up {
        v.state.item_id = r.queue.get(r.index).copied().unwrap_or(0);
    }
    for id in r.sorted() {
        if let Some(o) = r.members.get(&id) {
            v.members.push(MemberView {
                id: o.id.clone(),
                user_id: o.user.id,
                name: o.user.name.clone(),
                host: o.id == r.host,
                you: o.id == m.id,
                state: o.state(),
                rtt_ms: o.rtt_ms as i64,
            });
        }
    }
    Ok(v)
}

/// What a room is made with. `items` is the queue; the first plays first.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Its name; empty for "<name>'s watch party".
    pub name: String,
    /// The queue.
    pub items: Vec<i64>,
    /// Where in the queue to start.
    pub index: usize,
    /// Who may control it; the host by default.
    pub policy: Option<Policy>,
    /// Whether to wait for everyone; yes by default.
    pub wait_for_all: Option<bool>,
    /// Where in the first item to start.
    pub position_sec: f64,
}

/// What the host may change about a running room. `None` leaves a thing alone.
#[derive(Debug, Clone, Default)]
pub struct RoomSettings {
    /// A new name.
    pub name: Option<String>,
    /// A new policy.
    pub policy: Option<Policy>,
    /// Whether to wait for everyone.
    pub wait_for_all: Option<bool>,
}

/// A room in someone's list: one they sit in, or are invited to. It names the room and its host, never what is playing.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    /// The room's id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The host's name.
    pub host_name: String,
    /// How many are in it.
    pub members: usize,
    /// Their seat, when they have one from this sign-in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub member_id: String,
    /// Whether they are invited.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub invited: bool,
}

/// A command: play, pause, seek and the rest.
#[derive(Debug, Clone, Default)]
pub struct Command {
    /// One of the names in [`cmd`].
    pub kind: String,
    /// seek.
    pub position_sec: f64,
    /// select; and queue: where in the new queue to start.
    pub index: usize,
    /// rate.
    pub rate: f64,
    /// queue.
    pub items: Vec<i64>,
    /// When set, refuses the command unless the room is still at that seq: the way two people pressing "next" at the end
    /// of an episode skip one episode, not two.
    pub if_seq: Option<u64>,
}

impl Command {
    /// A command of one type with nothing else said.
    pub fn of(kind: &str) -> Command {
        Command { kind: kind.to_owned(), ..Command::default() }
    }
}

/// A member's open stream: it says "look again", and closes when the seat or the room is gone.
pub struct Listener {
    /// Which stream this is, for [`Engine::unlisten`].
    pub id: u64,
    /// Told whenever the room changed.
    pub rx: mpsc::Receiver<()>,
}

/// The rooms. They live in memory only: a restart ends every watch party, which is right for something that lasts an
/// evening and whose members' players would all have lost the server anyway.
pub struct Engine {
    cfg: Config,
    clock: Arc<dyn Clock>,
    see: Arc<dyn CanSee>,
    new_id: Box<dyn FnMut() -> String + Send>,
    new_code: Box<dyn FnMut() -> String + Send>,
    rooms: HashMap<String, Room>,
    by_code: HashMap<String, String>,
    /// Invitation links, by the hash of their secret, to their room.
    by_link: HashMap<Vec<u8>, String>,
    rates: Buckets,
    streams: u64,
}

/// Letters leave out what is misread aloud or on a TV across the room: 0 and O, 1, I and L.
pub const CODE_LETTERS: &str = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";

/// How long a room's code is: 31^6 is about 900 million, and tries are counted.
pub const CODE_LEN: usize = 6;

fn random_hex() -> String {
    let mut b = [0u8; 10];
    if getrandom::fill(&mut b).is_err() {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        b.copy_from_slice(&t.to_le_bytes()[..10]);
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A fresh random room code.
pub fn random_code() -> String {
    let mut b = [0u8; CODE_LEN];
    if getrandom::fill(&mut b).is_err() {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        b.copy_from_slice(&t.to_le_bytes()[..CODE_LEN]);
    }
    let letters = CODE_LETTERS.as_bytes();
    // 31 letters from a byte: the few values past the last whole run are folded in, which tilts the odds by under 1%:
    // nothing a code that is also rate-limited minds.
    b.iter().map(|x| char::from(letters[usize::from(*x) % letters.len()])).collect()
}

/// A code as people type it, made comparable: case, spaces and dashes don't matter.
pub fn normal_code(s: &str) -> String {
    s.trim().to_uppercase().chars().filter(|c| *c != ' ' && *c != '-').collect()
}

/// Which kind of message a rate limit is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateKind {
    /// Commands: 12 at once, then one every 250 ms.
    Command,
    /// Reports: 12 at once, then one every 250 ms.
    Report,
    /// Pings: 10 at once, then one every 500 ms.
    Ping,
    /// An account's tries at joining by a code or a link: 10 at once, then one every 3 seconds, so that guessing one
    /// takes lifetimes.
    Join,
}

impl Engine {
    /// Makes an engine.
    pub fn new(cfg: Config, clock: Arc<dyn Clock>, see: Arc<dyn CanSee>) -> Engine {
        Engine {
            cfg,
            clock,
            see,
            new_id: Box::new(random_hex),
            new_code: Box::new(random_code),
            rooms: HashMap::new(),
            by_code: HashMap::new(),
            by_link: HashMap::new(),
            rates: Buckets::default(),
            streams: 0,
        }
    }

    /// Replaces how ids and codes are made. For tests, which want them to count up.
    pub fn set_makers(
        &mut self,
        new_id: impl FnMut() -> String + Send + 'static,
        new_code: impl FnMut() -> String + Send + 'static,
    ) {
        self.new_id = Box::new(new_id);
        self.new_code = Box::new(new_code);
    }

    /// The rules in force.
    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// Counts one message of a kind against a member's rate, and says whether it may go.
    pub fn allow(&mut self, kind: RateKind, member: &str) -> bool {
        let now = self.clock.now_ms();
        let (tag, every, burst) = match kind {
            RateKind::Command => ("cmd", 250, 12),
            RateKind::Report => ("report", 250, 12),
            RateKind::Ping => ("ping", 500, 10),
            RateKind::Join => ("join", 3000, 10),
        };
        self.rates.take(&format!("{tag}:{member}"), now, every, burst)
    }

    fn sees_all(&self, user: i64, queue: &[i64]) -> Vec<bool> {
        queue.iter().map(|id| self.see.can_see(user, *id)).collect()
    }

    fn find(&self, key: &str) -> Option<String> {
        if self.rooms.contains_key(key) {
            return Some(key.to_owned());
        }
        self.by_code.get(&normal_code(key)).cloned()
    }

    /// Checks that this seat is this account's.
    fn check(&self, room: &str, member: &str, user: i64) -> Result<(), PartyError> {
        let r = self.rooms.get(room).ok_or(PartyError::NoRoom)?;
        match r.members.get(member) {
            Some(m) if m.user.id == user => Ok(()),
            _ => Err(PartyError::NotMember),
        }
    }

    fn room_mut(&mut self, room: &str) -> Result<&mut Room, PartyError> {
        self.rooms.get_mut(room).ok_or(PartyError::NoRoom)
    }

    /// Opens a room with its maker as host. It starts paused at the start (or where `o` says), so the host can wait for
    /// people before pressing play. The maker must be able to see everything in the queue: a queue is theirs to choose,
    /// and choosing what they can't see would be a way to learn it exists.
    pub fn create(&mut self, by: &User, o: Options) -> Result<RoomView, PartyError> {
        let now = self.clock.now_ms();
        if o.items.is_empty() || o.items.len() > self.cfg.max_queue || o.index >= o.items.len() {
            return Err(PartyError::BadQueue);
        }
        if !o.position_sec.is_finite() || o.position_sec < 0.0 {
            return Err(PartyError::BadValue);
        }
        if o.items.iter().any(|id| *id <= 0) {
            return Err(PartyError::BadQueue);
        }
        let sees = self.sees_all(by.id, &o.items);
        if sees.contains(&false) {
            return Err(PartyError::CantSee);
        }
        let hosting =
            self.rooms.values().filter(|r| r.members.get(&r.host).is_some_and(|h| h.user.id == by.id)).count();
        if self.rooms.len() >= self.cfg.max_rooms || hosting >= self.cfg.max_rooms_per_user {
            return Err(PartyError::TooMany);
        }
        let mut code = String::new();
        for _ in 0..8 {
            // A code nobody else has.
            let c = (self.new_code)();
            if !self.by_code.contains_key(&c) {
                code = c;
                break;
            }
        }
        if code.is_empty() {
            return Err(PartyError::TooMany);
        }
        let id = (self.new_id)();
        let member_id = (self.new_id)();
        let name = if o.name.trim().is_empty() {
            format!("{}'s watch party", clean_name(&by.name, "Someone"))
        } else {
            clean_name(&o.name, "")
        };
        let mut r = Room {
            session: format!("party-{id}"),
            id: id.clone(),
            code: code.clone(),
            name,
            policy: o.policy.unwrap_or_default(),
            wait_for_all: o.wait_for_all.unwrap_or(true),
            host: member_id.clone(),
            members: HashMap::new(),
            invited: HashMap::new(),
            links: HashMap::new(),
            queue: o.items,
            index: o.index,
            created: now,
            empty_since: None,
            pos: o.position_sec,
            at: now,
            paused: true,
            waiting: false,
            wait_since: 0,
            rate: 1.0,
            rev: 1,
            seq: 0,
            load_rev: 0,
        };
        r.members.insert(member_id.clone(), new_member(member_id.clone(), by, now, sees));
        info!(cat = "remotectl", session = %r.session, host = %by.name, queue = r.queue.len(), policy = ?r.policy, wait_for_all = r.wait_for_all, "watch party opened");
        let v = view(&self.cfg, &r, &member_id, now)?;
        self.by_code.insert(code, id.clone());
        self.rooms.insert(id, r);
        Ok(v)
    }

    /// Seats someone. `key` is the room's code, or its id for an account invited or coming back to their seat. A person
    /// who may not see what is playing is refused, and told only that: not what it is.
    ///
    /// Coming back from the same sign-in within the grace period is the same seat, host's included. A late joiner doesn't
    /// hold a playing room up: it gets the state and catches up, and counts towards "wait for everyone" once it has said
    /// it's ready.
    pub fn join(&mut self, by: &User, key: &str) -> Result<RoomView, PartyError> {
        let now = self.clock.now_ms();
        let Some(rid) = self.find(key) else {
            info!(cat = "remotectl", user = %by.name, "watch party join refused: no such room");
            return Err(PartyError::NoRoom);
        };
        let by_code = rid != key;
        let invited = self.rooms.get(&rid).is_some_and(|r| r.invited_now(by.id, now));
        self.enter(by, &rid, by_code || invited)
    }

    /// Seats someone with an invitation link's secret. A link works once and only until it runs out; one that has been
    /// used, has run out or was never made is "no such room", like a wrong code. It is used up only when it seats
    /// someone new: a person refused (full, or may not watch what is playing) still holds it.
    pub fn join_link(&mut self, by: &User, secret: &str) -> Result<RoomView, PartyError> {
        let now = self.clock.now_ms();
        let hash = link_hash(secret);
        let Some(rid) = self.by_link.get(&hash).cloned() else {
            info!(cat = "remotectl", user = %by.name, "watch party join refused: no such invitation");
            return Err(PartyError::NoRoom);
        };
        let open = self.rooms.get(&rid).and_then(|r| r.links.get(&hash)).is_some_and(|until| *until > now);
        if !open {
            self.forget_link(&rid, &hash);
            info!(cat = "remotectl", user = %by.name, "watch party join refused: the invitation ran out");
            return Err(PartyError::NoRoom);
        }
        let seated = self.rooms.get(&rid).and_then(|r| r.seat(by)).is_some();
        let view = self.enter(by, &rid, true)?;
        if !seated {
            self.forget_link(&rid, &hash);
        }
        Ok(view)
    }

    fn forget_link(&mut self, room: &str, hash: &[u8]) {
        self.by_link.remove(hash);
        if let Some(r) = self.rooms.get_mut(room) {
            r.links.remove(hash);
        }
    }

    /// Seats someone in a room they have found. `admitted` is whether what they came with lets them in: a code, an
    /// invitation. Their own seat is theirs again without it.
    fn enter(&mut self, by: &User, rid: &str, admitted: bool) -> Result<RoomView, PartyError> {
        let now = self.clock.now_ms();
        let cfg = &self.cfg;
        if let Some(r) = self.rooms.get_mut(rid) {
            if let Some(mid) = r.seat(by) {
                debug!(cat = "remotectl", session = %r.session, user = %by.name, "watch party seat taken again");
                if let Some(m) = r.members.get_mut(&mid) {
                    m.seen = now;
                    m.user.name = by.name.clone();
                    if m.away {
                        m.away = false;
                        r.changed();
                    }
                }
                return view(cfg, r, &mid, now);
            }
            if !admitted {
                info!(cat = "remotectl", session = %r.session, user = %by.name, "watch party join refused: not invited");
                return Err(PartyError::NoRoom); // an id alone opens nothing
            }
        }
        let queue = self.rooms.get(rid).map(|r| r.queue.clone()).unwrap_or_default();
        let sees = self.sees_all(by.id, &queue);
        let new_member_id = (self.new_id)();
        let cfg = &self.cfg;
        let r = self.rooms.get_mut(rid).ok_or(PartyError::NoRoom)?;
        if !sees.get(r.index).copied().unwrap_or(false) {
            info!(cat = "remotectl", session = %r.session, user = %by.name, "watch party join refused: can't see what's playing");
            return Err(PartyError::CantSee);
        }
        if r.members.len() >= cfg.max_members {
            info!(cat = "remotectl", session = %r.session, user = %by.name, "watch party join refused: full");
            return Err(PartyError::Full);
        }
        let mut m = new_member(new_member_id.clone(), by, now, sees);
        // Arriving while it plays: catch up without stopping it for the others.
        m.lagging = r.playing();
        r.members.insert(new_member_id.clone(), m);
        let invited = r.invited.remove(&by.id).is_some();
        r.empty_since = None;
        if !r.members.contains_key(&r.host) {
            r.host = new_member_id.clone(); // an empty room's first arrival runs it
        }
        r.changed();
        settle(cfg, r, now);
        info!(cat = "remotectl", session = %r.session, user = %by.name, members = r.members.len(), invited, "watch party joined");
        view(cfg, r, &new_member_id, now)
    }

    /// The room as a member sees it now.
    pub fn view(&self, room: &str, member: &str, user: i64) -> Result<RoomView, PartyError> {
        self.check(room, member, user)?;
        let r = self.rooms.get(room).ok_or(PartyError::NoRoom)?;
        view(&self.cfg, r, member, self.clock.now_ms())
    }

    /// Gives a seat up.
    pub fn leave(&mut self, room: &str, member: &str, user: i64) -> Result<(), PartyError> {
        let now = self.clock.now_ms();
        self.check(room, member, user)?;
        let cfg = &self.cfg;
        let r = self.rooms.get_mut(room).ok_or(PartyError::NoRoom)?;
        let name = r.members.get(member).map(|m| m.user.name.clone()).unwrap_or_default();
        remove_member(cfg, r, member, now);
        info!(cat = "remotectl", session = %r.session, user = %name, members = r.members.len(), "watch party left");
        // The last person to leave ends it: nobody is coming back to a room they all chose to leave. A room emptied by
        // seats running out waits a while instead, for people whose connection dropped.
        if r.members.is_empty() {
            self.close_room(room, "everyone left");
        }
        Ok(())
    }

    fn close_room(&mut self, id: &str, why: &str) {
        let now = self.clock.now_ms();
        if let Some(r) = self.rooms.remove(id) {
            info!(cat = "remotectl", session = %r.session, why, members = r.members.len(), open_secs = (now - r.created) / 1000, "watch party closed");
            self.by_code.remove(&r.code);
            for hash in r.links.keys() {
                self.by_link.remove(hash);
            }
            // Dropping the room drops every member's stream, which closes them.
        }
    }

    /// Ends a room for everyone. The host may; so may an administrator, who passes `admin` and needs no seat.
    pub fn close(&mut self, room: &str, member: &str, user: i64, admin: bool) -> Result<(), PartyError> {
        let r = self.rooms.get(room).ok_or(PartyError::NoRoom)?;
        if !admin {
            match r.members.get(member) {
                Some(m) if m.user.id == user => {
                    if m.id != r.host {
                        return Err(PartyError::NotHost);
                    }
                }
                _ => return Err(PartyError::NotMember),
            }
        }
        self.close_room(room, "closed");
        Ok(())
    }

    /// Ends every room: the owner turned watch parties off. Says how many there were.
    pub fn close_all(&mut self, why: &str) -> usize {
        let ids: Vec<String> = self.rooms.keys().cloned().collect();
        for id in &ids {
            self.close_room(id, why);
        }
        ids.len()
    }

    /// The host, or an administrator, who needs no seat.
    fn host_or_admin(&self, room: &str, member: &str, user: i64, admin: bool) -> Result<(), PartyError> {
        if admin {
            return if self.rooms.contains_key(room) { Ok(()) } else { Err(PartyError::NoRoom) };
        }
        self.host_only(room, member, user)
    }

    fn host_only(&self, room: &str, member: &str, user: i64) -> Result<(), PartyError> {
        self.check(room, member, user)?;
        let r = self.rooms.get(room).ok_or(PartyError::NoRoom)?;
        if r.host != member {
            return Err(PartyError::NotHost);
        }
        Ok(())
    }

    /// Makes another member the host. The host may, and so may an administrator, who passes `admin` and needs no seat.
    pub fn transfer(&mut self, room: &str, member: &str, user: i64, to: &str, admin: bool) -> Result<(), PartyError> {
        self.host_or_admin(room, member, user, admin)?;
        let r = self.room_mut(room)?;
        let Some(target) = r.members.get(to).map(|m| m.user.name.clone()) else { return Err(PartyError::NoMember) };
        if r.host != to {
            let from = r.members.get(&r.host).map(|m| m.user.name.clone()).unwrap_or_default();
            r.host = to.to_owned();
            r.changed();
            info!(cat = "remotectl", session = %r.session, from = %from, to = %target, "watch party host changed");
        }
        Ok(())
    }

    /// Takes another member's seat away. They can come back with the code; a host who minds closes the room and opens
    /// another. The host may, and so may an administrator, who passes `admin` and needs no seat; the host's own seat is
    /// not taken this way.
    pub fn kick(&mut self, room: &str, member: &str, user: i64, whom: &str, admin: bool) -> Result<(), PartyError> {
        let now = self.clock.now_ms();
        self.host_or_admin(room, member, user, admin)?;
        let cfg = &self.cfg;
        let r = self.rooms.get_mut(room).ok_or(PartyError::NoRoom)?;
        if whom == r.host || !r.members.contains_key(whom) {
            return Err(PartyError::NoMember);
        }
        let name = r.members.get(whom).map(|m| m.user.name.clone()).unwrap_or_default();
        let by = if admin {
            "an administrator".to_owned()
        } else {
            r.members.get(member).map(|m| m.user.name.clone()).unwrap_or_default()
        };
        remove_member(cfg, r, whom, now);
        info!(cat = "remotectl", session = %r.session, user = %name, by = %by, "watch party member removed");
        Ok(())
    }

    /// Changes a room's settings. Only the host may.
    pub fn set(&mut self, room: &str, member: &str, user: i64, s: RoomSettings) -> Result<(), PartyError> {
        let now = self.clock.now_ms();
        self.host_only(room, member, user)?;
        let cfg = &self.cfg;
        let r = self.rooms.get_mut(room).ok_or(PartyError::NoRoom)?;
        if let Some(p) = s.policy {
            r.policy = p;
        }
        if let Some(n) = s.name {
            r.name = clean_name(&n, &r.name);
        }
        if let Some(w) = s.wait_for_all {
            r.wait_for_all = w;
        }
        r.changed();
        settle(cfg, r, now);
        Ok(())
    }

    /// Lets accounts join by the room's id, from their own list of invitations, with no code to type. It doesn't let them
    /// see anything: joining still asks.
    /// Its invitation runs out after [`Config::invite_ttl`]; inviting an account again starts it afresh.
    pub fn invite(&mut self, room: &str, member: &str, user: i64, users: &[i64]) -> Result<(), PartyError> {
        let now = self.clock.now_ms();
        self.host_only(room, member, user)?;
        let (max, until) = (self.cfg.max_invites, now + ms(self.cfg.invite_ttl));
        let r = self.room_mut(room)?;
        let by = r.members.get(member).map(|m| m.user.name.clone()).unwrap_or_default();
        for u in users {
            if *u <= 0 {
                continue;
            }
            if !r.invited_now(*u, now) && r.invitations(now) >= max {
                info!(cat = "remotectl", session = %r.session, by = %by, invited = r.invited.len(), "watch party invitations refused: too many");
                return Err(PartyError::TooManyInvites);
            }
            r.invited.insert(*u, until);
        }
        info!(cat = "remotectl", session = %r.session, by = %by, accounts = users.len(), invited = r.invited.len(), "watch party invitations sent");
        Ok(())
    }

    /// Makes an invitation link: a secret that seats one person, once, in this room, until it runs out. Only the hash of
    /// the secret is kept, so the secret is said here and never again. Says the secret and when it runs out, in server
    /// milliseconds. Only the host may.
    pub fn invite_link(&mut self, room: &str, member: &str, user: i64) -> Result<(String, i64), PartyError> {
        let now = self.clock.now_ms();
        self.host_only(room, member, user)?;
        let (max, until) = (self.cfg.max_invites, now + ms(self.cfg.invite_ttl));
        let mut bytes = [0u8; 24];
        getrandom::fill(&mut bytes).map_err(|_| PartyError::Unavailable)?;
        let secret: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let hash = link_hash(&secret);
        let r = self.room_mut(room)?;
        if r.invitations(now) >= max {
            info!(cat = "remotectl", session = %r.session, "watch party invitation link refused: too many");
            return Err(PartyError::TooManyInvites);
        }
        r.links.insert(hash.clone(), until);
        info!(cat = "remotectl", session = %r.session, links = r.links.len(), "watch party invitation link made");
        self.by_link.insert(hash, room.to_owned());
        Ok((secret, until))
    }

    /// An account's rooms and invitations.
    pub fn rooms_for(&self, by: &User) -> Vec<Listing> {
        let now = self.clock.now_ms();
        let mut out: Vec<Listing> = self
            .rooms
            .values()
            .filter_map(|r| {
                let l = Listing {
                    id: r.id.clone(),
                    name: r.name.clone(),
                    host_name: r.members.get(&r.host).map(|h| h.user.name.clone()).unwrap_or_default(),
                    members: r.members.len(),
                    member_id: r.seat(by).unwrap_or_default(),
                    invited: r.invited_now(by.id, now),
                };
                (!l.member_id.is_empty() || l.invited).then_some(l)
            })
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    /// How many rooms are open.
    pub fn rooms(&self) -> usize {
        self.rooms.len()
    }

    /// Applies a command to the room. Commands are taken one at a time, in the order they reach the server; that order is
    /// the truth, whatever order they were pressed in. A command that would change nothing (play while playing) is
    /// accepted and changes nothing.
    pub fn command(&mut self, room: &str, member: &str, user: i64, c: Command) -> Result<RoomView, PartyError> {
        let now = self.clock.now_ms();
        // A new queue is checked for everyone first.
        let mut sees: HashMap<String, Vec<bool>> = HashMap::new();
        if c.kind == cmd::QUEUE {
            if c.items.is_empty()
                || c.items.len() > self.cfg.max_queue
                || c.index >= c.items.len()
                || c.items.iter().any(|id| *id <= 0)
            {
                return Err(PartyError::BadQueue);
            }
            if self.sees_all(user, &c.items).contains(&false) {
                return Err(PartyError::CantSee);
            }
            if let Some(r) = self.rooms.get(room) {
                for (id, m) in &r.members {
                    sees.insert(id.clone(), self.sees_all(m.user.id, &c.items));
                }
            }
        }
        self.check(room, member, user)?;
        let cfg = &self.cfg;
        let r = self.rooms.get_mut(room).ok_or(PartyError::NoRoom)?;
        heard(cfg, r, member, now);
        let Some(m) = r.members.get(member) else { return Err(PartyError::NotMember) };
        if !r.may_control(m) {
            return Err(if m.time_up {
                PartyError::TimeUp
            } else if m.blocked {
                PartyError::CantSee
            } else {
                PartyError::NotAllowed
            });
        }
        let name = m.user.name.clone();
        if c.if_seq.is_some_and(|s| s != r.seq) {
            debug!(cat = "remotectl", session = %r.session, command = %c.kind, user = %name, seq = r.seq, "watch party command was stale");
            return Err(PartyError::Stale(Box::new(view(cfg, r, member, now)?)));
        }
        debug!(cat = "remotectl", session = %r.session, command = %c.kind, user = %name, "watch party command");
        let mut kept = false; // a new queue that leaves what is playing as it is

        // Goes to another place in the queue, from its start.
        fn go(r: &mut Room, i: Option<usize>, now: i64) -> Result<(), PartyError> {
            let i = i.filter(|i| *i < r.queue.len()).ok_or(PartyError::EndOfQueue)?;
            r.index = i;
            r.pos = 0.0;
            r.at = now;
            r.reblock();
            r.reload(now);
            Ok(())
        }
        match c.kind.as_str() {
            cmd::PLAY => {
                if !r.paused {
                    return view(cfg, r, member, now);
                }
                r.paused = false;
                if r.wait_for_all && !r.gate_open() {
                    r.waiting = true;
                    r.wait_since = now;
                } else {
                    resume(cfg, r, now);
                }
            }
            cmd::PAUSE => {
                if r.paused {
                    return view(cfg, r, member, now);
                }
                r.freeze(now);
                r.paused = true;
                r.waiting = false;
            }
            cmd::SEEK => {
                if !c.position_sec.is_finite() || c.position_sec < 0.0 {
                    return Err(PartyError::BadValue);
                }
                r.pos = c.position_sec;
                r.at = now;
                r.reload(now);
            }
            cmd::NEXT => go(r, r.index.checked_add(1), now)?,
            cmd::PREVIOUS => go(r, r.index.checked_sub(1), now)?,
            cmd::SELECT => go(r, Some(c.index), now)?,
            cmd::RATE => {
                if !c.rate.is_finite() || !(0.5..=2.0).contains(&c.rate) {
                    return Err(PartyError::BadValue);
                }
                r.freeze(now);
                r.rate = c.rate;
            }
            cmd::QUEUE => {
                // A queue changed around what is playing (something added, taken out or moved, with index still pointing
                // at the same item) leaves it playing where it is: nobody loads again.
                kept = r.queue.get(r.index).is_some_and(|playing| *playing == c.items[c.index]);
                r.queue = c.items.clone();
                let len = r.queue.len();
                for (id, mm) in &mut r.members {
                    // A member who joined in the instant between sees nothing until they rejoin.
                    mm.sees = sees.remove(id).unwrap_or_else(|| vec![false; len]);
                }
                if kept {
                    r.index = c.index;
                    r.reblock();
                } else {
                    let _ = go(r, Some(c.index), now);
                }
            }
            _ => return Err(PartyError::BadCommand),
        }
        // After a reload a playing room holds until its members have loaded, or starts again a moment from now when it
        // doesn't wait for them.
        if !matches!(c.kind.as_str(), cmd::PLAY | cmd::PAUSE | cmd::RATE) && !kept && !r.paused {
            if r.wait_for_all && !r.gate_open() {
                r.waiting = true;
                r.wait_since = now;
            } else {
                resume(cfg, r, now);
            }
        }
        r.seq += 1;
        r.changed();
        view(cfg, r, member, now)
    }

    /// A member's player saying how it is doing. `rev` is the room's rev it has caught up with: "ready" for anything
    /// older than the last seek or change of item is about a place the room has since left, and is ignored.
    pub fn report(&mut self, room: &str, member: &str, user: i64, what: Report, rev: u64) -> Result<(), PartyError> {
        let now = self.clock.now_ms();
        self.check(room, member, user)?;
        let cfg = &self.cfg;
        let r = self.rooms.get_mut(room).ok_or(PartyError::NoRoom)?;
        heard(cfg, r, member, now);
        let load_rev = r.load_rev;
        let Some(m) = r.members.get_mut(member) else { return Err(PartyError::NotMember) };
        let (was, was_lagging) = (m.state(), m.lagging);
        match what {
            Report::Ready => {
                if rev < load_rev {
                    return Ok(());
                }
                m.ready = true;
                m.stalled = false;
                m.lagging = false;
            }
            Report::Buffering => {
                m.ready = false;
                m.stalled = true;
                // Someone the room has just stopped waiting for doesn't get to stop it again straight away: that is one
                // bad connection freezing everyone, a little at a time.
                if now < m.cooldown {
                    m.lagging = true;
                }
            }
        }
        if m.lagging && !was_lagging {
            info!(cat = "remotectl", session = %r.session, user = %m.user.name, rtt_ms = m.rtt_ms, "watch party member is lagging");
        }
        let changed = m.state() != was;
        if changed {
            r.changed();
        }
        settle(cfg, r, now);
        Ok(())
    }

    /// A member's heartbeat, with the round trip its last ping measured (in ms; 0 or less when it hasn't one yet). The
    /// caller answers with the server's time; see [`crate::sync::clock_offset`].
    pub fn ping(&mut self, room: &str, member: &str, user: i64, rtt_ms: f64) -> Result<(), PartyError> {
        let now = self.clock.now_ms();
        self.check(room, member, user)?;
        let cfg = &self.cfg;
        let r = self.rooms.get_mut(room).ok_or(PartyError::NoRoom)?;
        heard(cfg, r, member, now);
        if rtt_ms > 0.0
            && !rtt_ms.is_nan()
            && let Some(m) = r.members.get_mut(member)
        {
            m.rtt_ms = rtt_ms.min(10_000.0);
        }
        Ok(())
    }

    /// Every account with a seat in some room, once each, in order. The server asks it so as to look at those accounts'
    /// screen time and switches, and nobody else's.
    pub fn seated(&self) -> Vec<i64> {
        let mut v: Vec<i64> = self.rooms.values().flat_map(|r| r.members.values().map(|m| m.user.id)).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Says whether an account's screen time is over. While it is, its seats sit out: the room doesn't wait for them,
    /// they can't steer it, and they aren't told what it plays. They keep their seats, so that more time from a parent
    /// puts them straight back.
    pub fn set_time_up(&mut self, user: i64, up: bool) {
        let now = self.clock.now_ms();
        let cfg = &self.cfg;
        for r in self.rooms.values_mut() {
            let playing = r.playing();
            let mut touched = false;
            for m in r.members.values_mut().filter(|m| m.user.id == user && m.time_up != up) {
                m.time_up = up;
                touched = true;
                if !up {
                    // Its player has to load again, and catches up without stopping the others.
                    m.ready = false;
                    m.stalled = false;
                    m.lagging = playing;
                }
            }
            if touched {
                r.changed();
                settle(cfg, r, now);
            }
        }
    }

    /// Asks again what an account may see, in every room it has a seat in: after its limits changed. A member who may no
    /// longer see what is playing is blocked at once, like one who never could.
    pub fn recheck(&mut self, user: i64) {
        let now = self.clock.now_ms();
        let seats: Vec<(String, String, Vec<i64>)> = self
            .rooms
            .values()
            .flat_map(|r| {
                r.members.values().filter(|m| m.user.id == user).map(|m| (r.id.clone(), m.id.clone(), r.queue.clone()))
            })
            .collect();
        for (rid, mid, queue) in seats {
            let sees = self.sees_all(user, &queue);
            let cfg = &self.cfg;
            let Some(r) = self.rooms.get_mut(&rid) else { continue };
            let Some(m) = r.members.get_mut(&mid) else { continue };
            if m.sees == sees {
                continue;
            }
            m.sees = sees;
            let was = m.blocked;
            r.reblock();
            if let Some(m) = r.members.get_mut(&mid)
                && m.blocked
                && !was
            {
                m.ready = false;
                m.stalled = false;
            }
            r.changed();
            settle(cfg, r, now);
        }
    }

    /// Takes away every seat that `matches` says to: a sign-in that ended, an account that was deleted or may no longer
    /// use watch parties. Says how many went.
    pub fn drop_seats(&mut self, matches: impl Fn(&User) -> bool) -> usize {
        let now = self.clock.now_ms();
        let cfg = &self.cfg;
        let mut n = 0;
        for r in self.rooms.values_mut() {
            for mid in r.sorted() {
                if r.members.get(&mid).is_some_and(|m| matches(&m.user)) {
                    remove_member(cfg, r, &mid, now);
                    n += 1;
                }
            }
        }
        n
    }

    /// Takes back every invitation an account has: it was deleted, or may no longer use watch parties.
    pub fn uninvite(&mut self, user: i64) {
        for r in self.rooms.values_mut() {
            r.invited.remove(&user);
        }
    }

    /// A member's stream opening. It says "look again" and closes when the seat or the room is gone; [`Engine::view`]
    /// then says which. One seat has one stream: a second one closes the first.
    pub fn listen(&mut self, room: &str, member: &str, user: i64) -> Result<Listener, PartyError> {
        let now = self.clock.now_ms();
        self.check(room, member, user)?;
        self.streams += 1;
        let id = self.streams;
        let (tx, rx) = mpsc::channel(1);
        let cfg = &self.cfg;
        let r = self.rooms.get_mut(room).ok_or(PartyError::NoRoom)?;
        if let Some(m) = r.members.get_mut(member) {
            m.sub = Some((id, tx));
        }
        heard(cfg, r, member, now);
        Ok(Listener { id, rx })
    }

    /// A stream closing. The member is away at once, so the room doesn't wait for someone who has gone, but keeps the
    /// seat for the grace period. A stream already replaced by another changes nothing.
    pub fn unlisten(&mut self, room: &str, member: &str, stream: u64) {
        let now = self.clock.now_ms();
        let cfg = &self.cfg;
        let Some(r) = self.rooms.get_mut(room) else { return };
        let Some(m) = r.members.get_mut(member) else { return };
        if m.sub.as_ref().is_none_or(|(id, _)| *id != stream) {
            return;
        }
        m.sub = None;
        m.away = true;
        r.changed();
        settle(cfg, r, now);
    }

    /// When something is next due, in server milliseconds: a member going away or losing their seat, the room giving up
    /// waiting, an empty or old room closing. `None` when there are no rooms.
    pub fn next_deadline(&self) -> Option<i64> {
        let c = &self.cfg;
        let mut best: Option<i64> = None;
        let mut want = |t: i64| best = Some(best.map_or(t, |b| b.min(t)));
        for r in self.rooms.values() {
            want(r.created + ms(c.max_age) + 1);
            if let Some(e) = r.empty_since.filter(|_| r.members.is_empty()) {
                want(e + ms(c.empty_close) + 1);
            }
            for m in r.members.values() {
                want(m.seen + ms(c.seat_grace) + 1);
                if !m.away {
                    want(m.seen + ms(c.away_after) + 1);
                }
            }
            if r.waiting {
                want(r.wait_since + ms(c.wait_timeout));
            }
        }
        best
    }

    /// Moves time on: stops waiting for members who have taken too long, notices who has gone quiet, gives up seats
    /// nobody came back to, hands on a room whose host left, and closes rooms that are empty or too old.
    pub fn tick(&mut self) {
        let now = self.clock.now_ms();
        let mut ids: Vec<String> = self.rooms.keys().cloned().collect();
        ids.sort();
        for id in ids {
            let cfg = &self.cfg;
            let Some(r) = self.rooms.get_mut(&id) else { continue };
            if now - r.created > ms(cfg.max_age) {
                self.close_room(&id, "expired");
                continue;
            }
            // Invitations that ran out are forgotten as the room is looked at for other reasons: none sets a timer.
            r.invited.retain(|_, until| *until > now);
            let gone: Vec<Vec<u8>> =
                r.links.iter().filter(|(_, until)| **until <= now).map(|(h, _)| h.clone()).collect();
            for hash in &gone {
                r.links.remove(hash);
                self.by_link.remove(hash);
            }
            let Some(r) = self.rooms.get_mut(&id) else { continue };
            if r.members.is_empty() {
                if r.empty_since.is_some_and(|e| now - e > ms(cfg.empty_close)) {
                    self.close_room(&id, "empty");
                }
                continue;
            }
            for mid in r.sorted() {
                let Some(m) = r.members.get_mut(&mid) else { continue };
                let quiet = now - m.seen;
                if quiet > ms(cfg.seat_grace) {
                    let name = m.user.name.clone();
                    remove_member(cfg, r, &mid, now);
                    info!(cat = "remotectl", session = %r.session, user = %name, quiet_secs = quiet / 1000, "watch party seat given up: not heard from");
                } else if quiet > ms(cfg.away_after) && !m.away {
                    m.away = true;
                    debug!(cat = "remotectl", session = %r.session, user = %m.user.name, "watch party member away");
                    r.changed();
                }
            }
            if r.members.is_empty() {
                continue;
            }
            // A host who has gone away for good is replaced when their seat goes, above. One who is merely away keeps
            // the room: they are probably walking between rooms.
            if r.waiting && now - r.wait_since >= ms(cfg.wait_timeout) {
                let mut late = Vec::new();
                for mid in r.sorted() {
                    if let Some(m) = r.members.get_mut(&mid).filter(|m| m.counts() && !m.ready) {
                        m.lagging = true;
                        m.cooldown = now + ms(cfg.wait_cooldown);
                        late.push(m.user.name.clone());
                    }
                }
                if !late.is_empty() {
                    warn!(cat = "remotectl", session = %r.session, waited_secs = (now - r.wait_since) / 1000, lagging = ?late, "watch party stopped waiting for members still loading");
                }
                r.changed();
            }
            settle(cfg, r, now);
        }
    }
}

/// What is kept of an invitation link's secret.
fn link_hash(secret: &str) -> Vec<u8> {
    Sha256::digest(secret.trim().as_bytes()).to_vec()
}

fn new_member(id: String, user: &User, now: i64, sees: Vec<bool>) -> Member {
    Member {
        id,
        user: user.clone(),
        joined: now,
        seen: now,
        ready: false,
        stalled: false,
        lagging: false,
        away: false,
        blocked: false,
        time_up: false,
        cooldown: 0,
        rtt_ms: 0.0,
        sees,
        sub: None,
    }
}

struct Shared {
    engine: Mutex<Engine>,
    wake: Notify,
    clock: Arc<dyn Clock>,
}

/// The engine behind a lock, with its clock moved on exactly when something is due.
///
/// [`PartyHub::run`] sleeps until the next deadline (not at all while there are no rooms, which is the usual state), so
/// an idle server pays nothing for watch parties. Rate limits per member are applied by the three methods meant for the
/// HTTP routes: [`PartyHub::command`], [`PartyHub::report`] and [`PartyHub::ping`].
#[derive(Clone)]
pub struct PartyHub {
    shared: Arc<Shared>,
}

/// A member's open stream. Dropping it is the stream closing: the member is away, and keeps the seat for the grace
/// period.
pub struct PartyStream {
    hub: PartyHub,
    room: String,
    member: String,
    id: u64,
    rx: mpsc::Receiver<()>,
}

impl PartyStream {
    /// Waits for the room to change. `None` means the seat or the room is gone: ask [`Engine::view`] which.
    pub async fn changed(&mut self) -> Option<()> {
        self.rx.recv().await
    }
}

impl Drop for PartyStream {
    fn drop(&mut self) {
        let (room, member, id) = (self.room.clone(), self.member.clone(), self.id);
        self.hub.with(|e| e.unlisten(&room, &member, id));
    }
}

impl PartyHub {
    /// Makes the hub.
    pub fn new(cfg: Config, clock: Arc<dyn Clock>, see: Arc<dyn CanSee>) -> PartyHub {
        PartyHub {
            shared: Arc::new(Shared {
                engine: Mutex::new(Engine::new(cfg, clock.clone(), see)),
                wake: Notify::new(),
                clock,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Engine> {
        self.shared.engine.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs anything on the engine under its lock, then lets the driver look at its deadlines again.
    pub fn with<R>(&self, f: impl FnOnce(&mut Engine) -> R) -> R {
        let out = f(&mut self.lock());
        self.shared.wake.notify_one();
        out
    }

    /// A command, subject to the member's rate.
    pub fn command(&self, room: &str, member: &str, user: i64, c: Command) -> Result<RoomView, PartyError> {
        self.with(|e| {
            if e.allow(RateKind::Command, member) { e.command(room, member, user, c) } else { Err(PartyError::TooFast) }
        })
    }

    /// A report, subject to the member's rate.
    pub fn report(&self, room: &str, member: &str, user: i64, what: Report, rev: u64) -> Result<(), PartyError> {
        self.with(|e| {
            if e.allow(RateKind::Report, member) {
                e.report(room, member, user, what, rev)
            } else {
                Err(PartyError::TooFast)
            }
        })
    }

    /// A ping, subject to the member's rate. Answer with the server's times: see [`crate::sync::clock_offset`].
    pub fn ping(&self, room: &str, member: &str, user: i64, rtt_ms: f64) -> Result<(), PartyError> {
        self.with(|e| {
            if e.allow(RateKind::Ping, member) { e.ping(room, member, user, rtt_ms) } else { Err(PartyError::TooFast) }
        })
    }

    /// Opens a member's stream.
    pub fn listen(&self, room: &str, member: &str, user: i64) -> Result<PartyStream, PartyError> {
        let l = self.with(|e| e.listen(room, member, user))?;
        Ok(PartyStream { hub: self.clone(), room: room.to_owned(), member: member.to_owned(), id: l.id, rx: l.rx })
    }

    /// Moves time on and keeps it moving until the task is dropped: sleeps until something is due, ticks, and sleeps
    /// again. With no rooms it waits to be woken, using nothing.
    pub async fn run(self) {
        loop {
            let next = {
                let mut e = self.lock();
                e.tick();
                e.next_deadline()
            };
            match next {
                None => self.shared.wake.notified().await,
                Some(at) => {
                    let wait = Duration::from_millis((at - self.shared.clock.now_ms()).max(1) as u64);
                    tokio::select! {
                        () = tokio::time::sleep(wait) => {}
                        () = self.shared.wake.notified() => {}
                    }
                }
            }
        }
    }
}
