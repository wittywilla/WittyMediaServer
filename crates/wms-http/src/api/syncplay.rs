// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Watch parties: ending a room, and leaving one.
//!
//! The rooms and their rules are in `wms-together`. A seat is a member's place in a room, which joining gave them.

use http::StatusCode;
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::SyncplayApi};
use wms_together::{PartyError, Service};

use super::unavailable;
use crate::{App, Caller};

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
            (StatusCode::BAD_REQUEST, "bad_request", "The request isn't right")
        }
    };
    let problem = Problem::new(status, code, title).detail(words);
    if matches!(error, PartyError::TooFast) { problem.retry_after(std::time::Duration::from_secs(1)) } else { problem }
}

impl App {
    /// The start of every operation here: the rooms are there, and the server has watch parties on.
    async fn party_gate(&self) -> Result<&Service, Problem> {
        let service =
            self.together.as_ref().ok_or_else(|| unavailable("Watch parties aren't available on this server."))?;
        if !service.settings().await.syncplay {
            return Err(Problem::new(StatusCode::FORBIDDEN, "disabled", "Watch parties are turned off")
                .detail("Watch parties are turned off on this server."));
        }
        Ok(service)
    }
}

impl SyncplayApi for App {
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

    async fn leave_sync_room(&self, caller: Caller, room_id: String, body: SyncSeat) -> Outcome<()> {
        let service = self.party_gate().await?;
        let user = caller.viewer()?.account.id;
        service.party().with(|rooms| rooms.leave(&room_id, &body.member, user)).map_err(party_problem)?;
        Ok(().into())
    }
}
