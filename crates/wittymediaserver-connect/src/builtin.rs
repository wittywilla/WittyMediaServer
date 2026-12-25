// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The WittyRelay every server has: other people's servers are let in with a code, and their devices then reach them
//! through this one where nothing else works. It shares the node's connection and port, and does nothing while nobody
//! has a code.

use std::{sync::Arc, time::UNIX_EPOCH};

use futures::StreamExt;
use libp2p::PeerId;
use wittyrelay::{
    circuit,
    codes::Given,
    config::Limits,
    desk::{Desk, Opening},
};
use wms_p2p::control::{Event, HelperSettings, RelayGuest, RelayHappened, RelayJoined, RelaySettings, RelayUse};

use crate::{node::Handle, shared::Shared};

/// How many servers one address may bring: friends in one house.
const PER_ADDRESS: i64 = 4;

fn limits(s: &RelaySettings) -> Limits {
    Limits {
        kbps: i64::from(s.kbps),
        total_kbps: i64::from(s.total_kbps),
        max_height: i64::from(s.max_height),
        data_mib: 0,
        minutes: 0,
        servers: i64::from(s.servers),
        circuits: i64::from(s.circuits),
        per_ip: PER_ADDRESS,
        ..Limits::default()
    }
}

/// Makes the relay for the node `me`. It lets nobody in until [`apply`] says who has a code.
pub fn open(
    shared: &Arc<Shared>,
    me: PeerId,
    name: &str,
    web: String,
    s: Option<&RelaySettings>,
) -> Result<(Arc<Desk>, circuit::Behaviour), String> {
    let (joined, changed) = (shared.clone(), shared.clone());
    Desk::open(
        me,
        Opening {
            name: name.to_owned(),
            web,
            limits: s.map(limits).unwrap_or_default(),
            // Whoever has a code was let in by the owner, wherever they are.
            allow_private: true,
            joined: Box::new(move |code, server| {
                joined.say(Event::RelayJoined(RelayJoined { code: code.to_owned(), server: server.to_string() }));
            }),
            changed: Box::new(move || changed.dirty.notify_one()),
        },
    )
}

/// Takes in what the owner chose. No code, or the relay turned off: nobody is let in and nothing is offered.
pub fn apply(desk: &Desk, handle: &Handle, s: &HelperSettings) {
    let Some(relay) = &s.relay else {
        desk.give_codes(Vec::new());
        handle.be_relay(false);
        return;
    };
    // The values were checked where they were chosen; one that can't be used leaves the ones before.
    let _ = desk.limit(&s.name, &limits(relay));
    let codes = relay.codes.iter().map(|c| Given {
        id: c.id.clone(),
        key: c.key.clone(),
        most: c.most,
        servers: c.servers.iter().filter_map(|p| p.parse().ok()).collect(),
    });
    desk.give_codes(codes.collect());
    handle.be_relay(!relay.codes.is_empty());
}

/// Answers registrations, or questions about what the relay allows.
pub async fn serve(desk: Arc<Desk>, handle: Handle, mut incoming: libp2p_stream::IncomingStreams, register: bool) {
    // A few at a time: strangers may ask too.
    let turns = Arc::new(tokio::sync::Semaphore::new(16));
    while let Some((peer, stream)) = incoming.next().await {
        let Ok(turn) = turns.clone().try_acquire_owned() else { continue };
        let (desk, handle) = (desk.clone(), handle.clone());
        tokio::spawn(async move {
            if register {
                desk.register(peer, handle.status.address_of(&peer).parse().ok(), stream).await;
            } else {
                desk.info(stream).await;
            }
            drop(turn);
        });
    }
}

/// How the relay is used, as the server reads it.
pub fn state(desk: &Desk) -> RelayUse {
    let (used, whole) = (desk.used(), |n: i64| u64::try_from(n).unwrap_or(0));
    RelayUse {
        circuits: whole(used.circuits),
        bytes: whole(used.bytes),
        bps: whole(used.bps),
        servers: used
            .servers
            .into_iter()
            .map(|g| RelayGuest {
                id: g.id.to_string(),
                name: g.name,
                circuits: whole(g.circuits),
                bytes: whole(g.bytes),
            })
            .collect(),
        happened: desk
            .happened()
            .into_iter()
            .map(|h| RelayHappened {
                at: h.at.duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0)),
                server: h.server.to_string(),
                name: h.name,
                refused: h.refused,
            })
            .collect(),
    }
}
