// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Watch parties: starting, joining and leaving one, steering it, and each seat's stream of it.
//!
//! The rooms and their rules are in `wms-together`. What is here is who is asking (their sign-in, their profile's
//! switch and screen time, whether they run the server), the contract's words on one side and the rooms' on the other,
//! and the seat's stream. A seat is a member's place in a room, which joining gave them; every operation on a room
//! names it, and the rooms check it is the caller's every time.

use std::time::Duration;

use axum::response::Response;
use bytes::Bytes;
use http::StatusCode;
use serde::Serialize;
use tokio::sync::mpsc;
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::SyncplayApi};
use wms_core::{self as core, Change, Events, Feature, Viewer};
use wms_together::{
    MemberState, Options, PartyCommand, PartyError, PartyStream, Policy, RateKind, Report, RoomSettings, RoomView,
    Service, Standing, User,
    party::{CODE_LEN, cmd, normal_code},
    sync::{DRIFT_RATE, DRIFT_SEEK, DRIFT_SETTLED, DRIFT_STILL},
};

use super::{problem, unavailable};
use crate::{App, Caller, events};

/// How often a member's player pings. The rooms count a member away after a few missed.
const PING_EVERY: Duration = Duration::from_secs(5);
/// What a seat's commands are counted against: the rooms' own numbers for [`RateKind::Command`].
const COMMAND_EVERY_MS: i32 = 250;
const COMMAND_BURST: i32 = 12;

/// A refusal from the rooms, as the contract says it.
pub(crate) fn party_problem(error: PartyError) -> Problem {
    let words = error.to_string();
    let (status, code, title) = match &error {
        PartyError::NoRoom => (StatusCode::NOT_FOUND, "no_room", "There's no such watch party"),
        // As if the room weren't there: nobody learns of a room they aren't in.
        PartyError::NotMember => (StatusCode::NOT_FOUND, "not_member", "There's no such watch party"),
        PartyError::NoMember => (StatusCode::NOT_FOUND, "no_member", "There's no such member"),
        PartyError::NotHost => (StatusCode::FORBIDDEN, "not_host", "Only the host can do that"),
        PartyError::NotAllowed => (StatusCode::FORBIDDEN, "host_only", "Only the host controls this watch party"),
        PartyError::CantSee => (StatusCode::FORBIDDEN, "cant_watch", "This profile can't watch that"),
        PartyError::TimeUp => (StatusCode::FORBIDDEN, "screen_time", "This profile's screen time is over"),
        PartyError::Full => (StatusCode::CONFLICT, "full", "That watch party is full"),
        PartyError::TooMany | PartyError::TooManyInvites => {
            (StatusCode::TOO_MANY_REQUESTS, "too_many", "There are too many of those")
        }
        PartyError::Stale(_) => (StatusCode::CONFLICT, "stale", "Someone else changed the watch party first"),
        PartyError::EndOfQueue => (StatusCode::CONFLICT, "end_of_queue", "There's nothing more in the queue"),
        PartyError::TooFast => (StatusCode::TOO_MANY_REQUESTS, "too_fast", "Too many messages"),
        PartyError::BadQueue | PartyError::BadValue | PartyError::BadCommand => {
            (StatusCode::BAD_REQUEST, "bad_request", "That didn't work. Reload the page and try again.")
        }
        PartyError::Unavailable => return unavailable(&words),
    };
    let problem = Problem::new(status, code, title).detail(words);
    if matches!(error, PartyError::TooFast) { problem.retry_after(Duration::from_secs(1)) } else { problem }
}

fn disabled() -> Problem {
    Problem::new(StatusCode::FORBIDDEN, "disabled", "Watch parties are turned off")
        .detail("Watch parties are turned off on this server.")
}

fn bad(detail: &str, field: &str) -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "bad_request", "That didn't work. Reload the page and try again.")
        .detail(detail)
        .field(field)
}

/// What other people are shown for an account.
fn shown_name(account: &core::Account) -> String {
    account.display_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| account.name.clone())
}

/// Who is acting, as the rooms know them: the account, and the sign-in and window that make a seat theirs.
fn person(viewer: &Viewer, window: Option<&str>) -> User {
    User {
        id: viewer.account.id,
        name: shown_name(&viewer.account),
        seat: format!("{}:{}", viewer.session, window.unwrap_or_default()),
    }
}

/// Whether a seat is one of this sign-in's, whatever window it is in.
fn of_session(user: &User, session: i64) -> bool {
    user.seat.split_once(':').is_some_and(|(s, _)| s == session.to_string())
}

fn standing(viewer: &Viewer) -> Standing {
    Standing {
        admin: viewer.is_admin(),
        adult: viewer.account.role.is_adult(),
        profile_allows: viewer.limits.can(Feature::WatchParties),
    }
}

/// Title ids are numbers to the rooms and words in the contract. One that isn't a number is refused.
fn titles(ids: &[String], field: &str) -> Result<Vec<i64>, Problem> {
    ids.iter()
        .enumerate()
        .map(|(i, id)| id.parse::<i64>().map_err(|_| bad("A title id is a number in words.", &format!("{field}/{i}"))))
        .collect()
}

/// A title id in words; a title the member may not see is an empty word.
fn word(id: i64) -> String {
    if id <= 0 { String::new() } else { id.to_string() }
}

fn policy(p: Policy) -> SyncPolicy {
    match p {
        Policy::Host => SyncPolicy::Host,
        Policy::Everyone => SyncPolicy::Everyone,
    }
}

fn from_policy(p: Option<SyncPolicy>) -> Result<Option<Policy>, Problem> {
    match p {
        None => Ok(None),
        Some(SyncPolicy::Host) => Ok(Some(Policy::Host)),
        Some(SyncPolicy::Everyone) => Ok(Some(Policy::Everyone)),
        Some(SyncPolicy::Unknown) => Err(bad("The policy is host or everyone.", "/policy")),
    }
}

fn member_state(s: MemberState) -> SyncMemberState {
    match s {
        MemberState::Ready => SyncMemberState::Ready,
        MemberState::Loading => SyncMemberState::Loading,
        MemberState::Buffering => SyncMemberState::Buffering,
        MemberState::Lagging => SyncMemberState::Lagging,
        MemberState::Away => SyncMemberState::Away,
        MemberState::Blocked => SyncMemberState::Blocked,
        MemberState::TimeUp => SyncMemberState::TimeUp,
    }
}

fn int(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

fn secs(d: Duration) -> i32 {
    i32::try_from(d.as_secs()).unwrap_or(i32::MAX)
}

fn millis(d: Duration) -> i32 {
    i32::try_from(d.as_millis()).unwrap_or(i32::MAX)
}

fn big(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// A room as the contract says it, for the member it was made for.
fn room(v: RoomView) -> SyncRoom {
    SyncRoom {
        members: v
            .members
            .into_iter()
            .map(|m| SyncMember {
                id: m.id,
                user_id: m.user_id.to_string(),
                name: m.name,
                host: m.host,
                you: m.you.then_some(true),
                state: member_state(m.state),
                rtt_ms: m.rtt_ms,
            })
            .collect(),
        queue: v.queue.into_iter().map(word).collect(),
        state: SyncRoomState {
            rev: big(v.state.rev),
            seq: big(v.state.seq),
            item_id: (v.state.item_id > 0).then(|| v.state.item_id.to_string()),
            index: int(v.state.index),
            position_sec: v.state.position_sec,
            at_ms: v.state.at_ms,
            paused: v.state.paused,
            waiting: v.state.waiting,
            rate: v.state.rate,
        },
        id: v.id,
        code: v.code,
        name: v.name,
        policy: policy(v.policy),
        wait_for_all: v.wait_for_all,
        host_id: v.host_id,
        you: v.you,
        can_control: v.can_control,
        blocked: v.blocked,
        time_up: v.time_up,
        server_time_ms: v.server_time_ms,
        lead_ms: v.lead_ms,
    }
}

/// Ends every room, when the owner has turned watch parties off.
fn close_all(service: &Service) {
    let closed = service.party().with(|rooms| if rooms.rooms() > 0 { rooms.close_all("turned off") } else { 0 });
    if closed > 0 {
        tracing::info!(cat = "remotectl", rooms = closed, "watch parties turned off: every room ended");
    }
}

fn limits(service: &Service) -> SyncLimits {
    let c = service.party().with(|rooms| rooms.config().clone());
    SyncLimits {
        rooms: int(c.max_rooms),
        rooms_per_account: int(c.max_rooms_per_user),
        members: int(c.max_members),
        queue: int(c.max_queue),
        invites: int(c.max_invites),
        invite_sec: secs(c.invite_ttl),
        code_length: int(CODE_LEN),
        command_every_ms: COMMAND_EVERY_MS,
        command_burst: COMMAND_BURST,
        ping_every_sec: secs(PING_EVERY),
        away_sec: secs(c.away_after),
        seat_grace_sec: secs(c.seat_grace),
        wait_timeout_sec: secs(c.wait_timeout),
        empty_close_sec: secs(c.empty_close),
        min_lead_ms: millis(c.min_lead),
        max_lead_ms: millis(c.max_lead),
        drift_still_sec: DRIFT_STILL,
        drift_settled_sec: DRIFT_SETTLED,
        drift_seek_sec: DRIFT_SEEK,
        drift_rate: DRIFT_RATE,
    }
}

impl App {
    fn party_service(&self) -> Result<&Service, Problem> {
        self.together.as_ref().ok_or_else(|| unavailable("Watch parties aren't available on this server."))
    }

    /// The start of every operation but the first: the rooms are there, and the server has watch parties on. When the
    /// owner has turned them off, any room still open ends now.
    async fn party_gate(&self) -> Result<&Service, Problem> {
        let service = self.party_service()?;
        if !service.settings().await.syncplay {
            close_all(service);
            return Err(disabled());
        }
        Ok(service)
    }

    /// The same, for a profile that is to take part: its own switch for watch parties is on too.
    async fn party_member<'a>(&'a self, caller: &'a Caller) -> Result<(&'a Service, &'a Viewer), Problem> {
        let service = self.party_gate().await?;
        let viewer = caller.viewer()?;
        viewer.may(Feature::WatchParties).map_err(problem)?;
        Ok((service, viewer))
    }

    /// Refuses a profile whose screen time is over, and tells the rooms, where its seats sit out until it has more.
    async fn party_time(&self, service: &Service, viewer: &Viewer) -> Result<(), Problem> {
        let verdict = self.core.screen_time(viewer, viewer.account.id).await.map_err(problem)?;
        if verdict.allowed {
            return Ok(());
        }
        service.party().with(|rooms| rooms.set_time_up(viewer.account.id, true));
        Err(party_problem(PartyError::TimeUp))
    }
}

impl SyncplayApi for App {
    async fn get_syncplay(&self, caller: Caller) -> Outcome<SyncplayInfo> {
        let service = self.party_service()?;
        let viewer = caller.viewer()?;
        let settings = service.settings().await;
        let who = standing(viewer);
        let time = self.core.screen_time(viewer, viewer.account.id).await.map_err(problem)?.allowed;
        let rooms = if settings.syncplay {
            let me = person(viewer, None);
            service.party().with(|rooms| rooms.rooms_for(&me))
        } else {
            Vec::new()
        };
        Ok(SyncplayInfo {
            enabled: settings.syncplay,
            can_start: time && settings.may_start_party(&who),
            can_join: time && settings.may_join_party(&who),
            limits: limits(service),
            rooms: rooms
                .into_iter()
                .map(|l| SyncListing {
                    id: l.id,
                    name: l.name,
                    host_name: l.host_name,
                    members: int(l.members),
                    member_id: (!l.member_id.is_empty()).then_some(l.member_id),
                    invited: l.invited.then_some(true),
                })
                .collect(),
            server_time_ms: service.now_ms(),
        }
        .into())
    }

    async fn create_sync_room(&self, caller: Caller, body: SyncRoomDraft) -> Outcome<SyncRoom> {
        let (service, viewer) = self.party_member(&caller).await?;
        if !service.settings().await.may_start_party(&standing(viewer)) {
            return Err(Problem::new(StatusCode::FORBIDDEN, "cant_start", "This profile can't start a watch party")
                .detail("Only some profiles may start a watch party on this server. Any may join one with its code."));
        }
        self.party_time(service, viewer).await?;
        let options = Options {
            name: body.name.unwrap_or_default(),
            items: titles(&body.items, "/items")?,
            index: usize::try_from(body.index.unwrap_or(0)).unwrap_or(usize::MAX),
            policy: from_policy(body.policy)?,
            wait_for_all: body.wait_for_all,
            position_sec: body.position_sec.unwrap_or(0.0),
        };
        let me = person(viewer, body.window.as_deref());
        let made = service.party().with(|rooms| rooms.create(&me, options)).map_err(party_problem)?;
        Ok(room(made).into())
    }

    async fn join_sync_room(&self, caller: Caller, body: SyncJoin) -> Outcome<SyncRoom> {
        let (service, viewer) = self.party_member(&caller).await?;
        let given = [&body.code, &body.invite, &body.room_id].iter().filter(|k| k.is_some()).count();
        if given != 1 {
            return Err(bad("Give exactly one of code, invite and roomId.", "/code"));
        }
        self.party_time(service, viewer).await?;
        let me = person(viewer, body.window.as_deref());
        let account = viewer.account.id.to_string();
        let joined = service.party().with(|rooms| {
            // Every try counts, so that neither a code nor a secret can be guessed.
            if !rooms.allow(RateKind::Join, &account) {
                return Err(PartyError::TooFast);
            }
            match (&body.code, &body.invite, &body.room_id) {
                (Some(code), _, _) => rooms.join(&me, &normal_code(code)),
                (_, Some(secret), _) => rooms.join_link(&me, secret),
                (_, _, Some(id)) => rooms.join(&me, id),
                _ => Err(PartyError::NoRoom),
            }
        });
        Ok(room(joined.map_err(party_problem)?).into())
    }

    async fn get_sync_room(&self, caller: Caller, room_id: String, query: GetSyncRoomQuery) -> Outcome<SyncRoom> {
        let (service, viewer) = self.party_member(&caller).await?;
        let user = viewer.account.id;
        let seen = service.party().with(|rooms| rooms.view(&room_id, &query.member, user));
        Ok(room(seen.map_err(party_problem)?).into())
    }

    async fn change_sync_room(&self, caller: Caller, room_id: String, body: SyncRoomChange) -> Outcome<SyncRoom> {
        let (service, viewer) = self.party_member(&caller).await?;
        let user = viewer.account.id;
        let change =
            RoomSettings { name: body.name, policy: from_policy(body.policy)?, wait_for_all: body.wait_for_all };
        let changed = service.party().with(|rooms| {
            rooms.set(&room_id, &body.member, user, change)?;
            rooms.view(&room_id, &body.member, user)
        });
        Ok(room(changed.map_err(party_problem)?).into())
    }

    async fn close_sync_room(&self, caller: Caller, room_id: String, query: CloseSyncRoomQuery) -> Outcome<()> {
        let service = self.party_gate().await?;
        let viewer = caller.viewer()?;
        let member = query.member.unwrap_or_default();
        let (user, admin) = (viewer.account.id, viewer.is_admin());
        service.party().with(|rooms| rooms.close(&room_id, &member, user, admin)).map_err(party_problem)?;
        tracing::info!(
            cat = "remotectl",
            session = %format!("party-{room_id}"),
            by = %viewer.account.name,
            "watch party closed by hand"
        );
        Ok(().into())
    }

    async fn stream_sync_room(&self, caller: Caller, room_id: String, query: StreamSyncRoomQuery) -> Outcome<Response> {
        let (service, viewer) = self.party_member(&caller).await?;
        // Watches the sign-in: when it ends, or its profile loses watch parties, so does the seat.
        let signed_in = self.core.events(viewer, None).map_err(|_| {
            Problem::new(StatusCode::TOO_MANY_REQUESTS, "too_many", "Too many streams are open")
                .detail("Too many streams are open for this account.")
                .fix("Close one, or wait a moment.")
        })?;
        let user = viewer.account.id;
        let stream = service.party().listen(&room_id, &query.member, user).map_err(party_problem)?;
        let (tx, rx) = mpsc::channel(4);
        let seat = Seat { room: room_id, member: query.member, viewer: viewer.clone() };
        tokio::spawn(follow(self.core.clone(), service.clone(), seat, stream, signed_in, tx));
        Ok(events::fed(rx).into())
    }

    async fn leave_sync_room(&self, caller: Caller, room_id: String, body: SyncSeat) -> Outcome<()> {
        let service = self.party_gate().await?;
        let user = caller.viewer()?.account.id;
        service.party().with(|rooms| rooms.leave(&room_id, &body.member, user)).map_err(party_problem)?;
        Ok(().into())
    }

    async fn hand_over_sync_room(&self, caller: Caller, room_id: String, body: SyncHandOver) -> Outcome<()> {
        let (service, viewer) = self.party_member(&caller).await?;
        let (user, admin) = (viewer.account.id, viewer.is_admin());
        let member = body.member.unwrap_or_default();
        let handed = service.party().with(|rooms| rooms.transfer(&room_id, &member, user, &body.to, admin));
        handed.map_err(party_problem)?;
        Ok(().into())
    }

    async fn kick_sync_member(&self, caller: Caller, room_id: String, body: SyncKick) -> Outcome<()> {
        let (service, viewer) = self.party_member(&caller).await?;
        let (user, admin) = (viewer.account.id, viewer.is_admin());
        let member = body.member.unwrap_or_default();
        let taken = service.party().with(|rooms| rooms.kick(&room_id, &member, user, &body.whom, admin));
        taken.map_err(party_problem)?;
        Ok(().into())
    }

    async fn invite_to_sync_room(&self, caller: Caller, room_id: String, body: SyncInviteDraft) -> Outcome<SyncInvite> {
        let (service, viewer) = self.party_member(&caller).await?;
        let user = viewer.account.id;
        let accounts: Vec<i64> = body
            .accounts
            .unwrap_or_default()
            .iter()
            .enumerate()
            .map(|(i, id)| {
                id.parse::<i64>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| bad("An account id is a number in words.", &format!("/accounts/{i}")))
            })
            .collect::<Result<_, _>>()?;
        let made = service.party().with(|rooms| {
            let link = rooms.invite_link(&room_id, &body.member, user)?;
            if !accounts.is_empty() {
                rooms.invite(&room_id, &body.member, user, &accounts)?;
            }
            Ok(link)
        });
        let (secret, expires_at_ms) = made.map_err(party_problem)?;
        self.tell_of_invitation(viewer, &room_id, &accounts, expires_at_ms / 1000).await;
        Ok(SyncInvite { secret, expires_at_ms }.into())
    }

    async fn send_sync_command(&self, caller: Caller, room_id: String, body: SyncCommand) -> Outcome<SyncRoom> {
        let (service, viewer) = self.party_member(&caller).await?;
        self.party_time(service, viewer).await?;
        let kind = body.r#type.as_str();
        if kind == cmd::SEEK && body.position_sec.is_none() {
            return Err(bad("A seek says where.", "/positionSec"));
        }
        let command = PartyCommand {
            kind: kind.to_owned(),
            position_sec: body.position_sec.unwrap_or(0.0),
            index: usize::try_from(body.index.unwrap_or(0)).unwrap_or(usize::MAX),
            rate: body.rate.unwrap_or(0.0),
            items: titles(body.queue.as_deref().unwrap_or_default(), "/queue")?,
            if_seq: body.if_seq.map(|s| u64::try_from(s).unwrap_or(u64::MAX)),
        };
        let user = viewer.account.id;
        let done = service.party().command(&room_id, &body.member, user, command).map_err(party_problem)?;
        Ok(room(done).into())
    }

    async fn report_sync_state(&self, caller: Caller, room_id: String, body: SyncReport) -> Outcome<()> {
        let (service, viewer) = self.party_member(&caller).await?;
        let what = match body.state {
            SyncPlayerState::Ready => Report::Ready,
            SyncPlayerState::Buffering => Report::Buffering,
            SyncPlayerState::Unknown => return Err(bad("The state is ready or buffering.", "/state")),
        };
        let rev = u64::try_from(body.rev).unwrap_or(0);
        let user = viewer.account.id;
        service.party().report(&room_id, &body.member, user, what, rev).map_err(party_problem)?;
        Ok(().into())
    }

    async fn ping_sync_room(&self, caller: Caller, room_id: String, body: SyncPing) -> Outcome<SyncPong> {
        let service = self.party_gate().await?;
        let t1 = service.now_ms();
        let user = caller.viewer()?.account.id;
        let rtt = body.rtt_ms.unwrap_or(0.0);
        service.party().ping(&room_id, &body.member, user, rtt).map_err(party_problem)?;
        Ok(SyncPong { t0: body.t0, t1, t2: service.now_ms() }.into())
    }
}

/// Whose stream it is.
struct Seat {
    room: String,
    member: String,
    viewer: Viewer,
}

/// Writes one event, and says whether there is still someone to read it.
async fn tell(tx: &mpsc::Sender<Bytes>, name: &str, data: &impl Serialize) -> bool {
    match events::named(name, data) {
        Some(bytes) => tx.send(bytes).await.is_ok(),
        None => false,
    }
}

/// Why a seat has no room to see.
fn gone(error: &PartyError) -> &'static str {
    if matches!(error, PartyError::NoRoom) { "ended" } else { "removed" }
}

/// Writes the room as the seat sees it now. `Ok(false)` when nobody is reading any more; the reason when the seat has
/// no room to see.
async fn show(service: &Service, seat: &Seat, tx: &mpsc::Sender<Bytes>) -> Result<bool, &'static str> {
    let user = seat.viewer.account.id;
    match service.party().with(|rooms| rooms.view(&seat.room, &seat.member, user)) {
        Ok(view) => Ok(tell(tx, "room", &room(view)).await),
        Err(error) => Err(gone(&error)),
    }
}

/// A seat's stream: the room now, then again whenever it changes, and closed with why it ended. The rooms hold only
/// the newest change for a stream, so a slow reader gets the room as it is, never a backlog. While it is open the
/// stream also keeps an eye on the seat's account: its sign-in, its profile's switch and limits, and its screen time.
async fn follow(
    core: core::Core,
    service: Service,
    seat: Seat,
    mut stream: PartyStream,
    mut signed_in: Events,
    tx: mpsc::Sender<Bytes>,
) {
    let party = service.party().clone();
    let user = seat.viewer.account.id;
    let session = seat.viewer.session;
    let beat = service.beat();
    let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + beat, beat);
    let mut reason = match show(&service, &seat, &tx).await {
        Ok(false) => return,
        Err(why) => why,
        Ok(true) => loop {
            tokio::select! {
                () = tx.closed() => return,
                changed = stream.changed() => match changed {
                    Some(()) => match show(&service, &seat, &tx).await {
                        Ok(true) => {}
                        Ok(false) => return,
                        Err(why) => break why,
                    },
                    // The seat or the room is gone, or another stream took the seat.
                    None => match party.with(|rooms| rooms.view(&seat.room, &seat.member, user)) {
                        Ok(_) => break "replaced",
                        Err(error) => break gone(&error),
                    },
                },
                change = signed_in.next() => match change {
                    Ok(Some((_, Change::Me(_) | Change::Accounts))) => match core.limits(&seat.viewer, user).await {
                        Ok(limits) if !limits.can(Feature::WatchParties) => {
                            party.with(|rooms| {
                                rooms.drop_seats(|u| u.id == user);
                                rooms.uninvite(user);
                            });
                            break "not-allowed";
                        }
                        // What it may see may have changed: the rooms ask again.
                        _ => party.with(|rooms| rooms.recheck(user)),
                    },
                    Ok(Some(_)) => {}
                    // The sign-in ended (signed out, another profile, the account deleted): its seats go with it.
                    _ => {
                        party.with(|rooms| rooms.drop_seats(|u| of_session(u, session)));
                        break "signed-out";
                    }
                },
                _ = ticks.tick() => {
                    if !service.settings().await.syncplay {
                        close_all(&service);
                        break "disabled";
                    }
                    // A failure to find out is no reason to stop: the member's own player enforces its time too.
                    let up = core.screen_time_guarding(user).await.is_ok_and(|v| !v.allowed);
                    party.with(|rooms| rooms.set_time_up(user, up));
                    if tx.send(events::still_here()).await.is_err() {
                        return;
                    }
                },
            }
        },
    };
    // A room that ended because the owner turned watch parties off says so, whichever stream noticed first.
    if reason == "ended" && !service.settings().await.syncplay {
        reason = "disabled";
    }
    tell(&tx, "closed", &serde_json::json!({ "reason": reason })).await;
    tracing::debug!(cat = "remotectl", session = %format!("party-{}", seat.room), why = reason, "watch party stream ended");
}
