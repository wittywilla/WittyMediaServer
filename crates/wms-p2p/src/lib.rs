// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Private connections away from home: the server's side.
//!
//! The libp2p node isn't in the server. A separate helper program holds it, and the server starts that helper only while
//! the owner has peer to peer turned on (see [`helper`]). This crate holds what the server decides and keeps:
//!
//! - the server's key, and the IDs that name keys ([`identity`]);
//! - the list of devices that may connect, and whether only they may;
//! - invites, which keep only the ID derived from their secret, and join codes ([`codes`]);
//! - the owner's choices ([`settings`]), in the area's own tables;
//! - each device's tries ([`history`]) and the node's counters, which the helper reports;
//! - the messages the two programs trade over the helper's standard input and output ([`control`]);
//! - the secret that makes a request a helper's: made fresh at each start, kept only in memory, and given to the helper
//!   only on its standard input.
//!
//! While off, nothing here runs: no helper, no timers, no network.

pub mod codes;
pub mod control;
pub mod describe;
pub mod helper;
pub mod history;
pub mod identity;
pub mod invitations;
mod invites;
pub mod process;
pub mod public;
pub mod relay;
mod service;
pub mod settings;
mod store;
mod tries;

use std::time::Duration;

pub use helper::{DEVICE_HEADER, FakeHelper, Helper, NoHelper, PATH_HEADER, Run, SECRET_HEADER, Seen, WEB_HEADER};
pub use identity::Seed;
pub use invitations::{FileWish, Lock, Maker, News, Way, What};
pub use invites::{Invite, invite_addrs};
pub use process::ProcessHelper;
pub use service::{
    Admit, Changed, Counts, DEVICES_ALL, DEVICES_EACH, DeviceView, Info, Offer, RelayView, STREAMS_PER_DEVICE, Service,
    SettingsChange, SignInCode, Status,
};
pub use settings::{Layers, OwnRelay, Settings, own_relay};
pub use store::{Device, clean_name};
pub use tries::TryLimit;

/// The address a request that came through the helper counts as coming from: one reserved for documentation, which is
/// nobody's and nobody's home. Whatever the connection underneath was, a request from away is never from the home
/// network, and never from this computer.
pub const AWAY_ADDRESS: std::net::IpAddr = std::net::IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 1));

/// Why something can't be done. Each has words fit to show.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// There's no such thing, or it isn't theirs.
    #[error("There's nothing here.")]
    NotFound,
    /// A value can't be used.
    #[error("{message}")]
    Invalid {
        /// The value, as a JSON Pointer into the request.
        field: String,
        /// What's wrong with it, in words.
        message: String,
    },
    /// The owner has to accept what a change risks first.
    #[error("{0}")]
    NeedsAccept(&'static str),
    /// It clashes with how things are.
    #[error("{0}")]
    Conflict(String),
    /// Peer to peer is off.
    #[error("Using this server away from home is off. An administrator can turn it on in Settings, Remote Access.")]
    Off,
    /// Too many at once, or too often.
    #[error("{words}")]
    Busy {
        /// What to tell the person.
        words: String,
        /// How long to wait.
        wait: Duration,
    },
    /// The helper can't be started or told.
    #[error("{0}")]
    Helper(String),
    /// Something failed that isn't the caller's fault.
    #[error(transparent)]
    Database(#[from] wms_db::Error),
    /// Something in the database can't be read.
    #[error("something kept in the database can't be read: {0}")]
    Kept(String),
    /// The system gave no random numbers.
    #[error("{0}")]
    Crypto(String),
}

impl From<wms_db::rusqlite::Error> for Error {
    fn from(error: wms_db::rusqlite::Error) -> Self {
        Error::Database(error.into())
    }
}

impl Error {
    pub(crate) fn invalid(field: impl Into<String>, message: impl Into<String>) -> Self {
        Error::Invalid { field: field.into(), message: message.into() }
    }
}

/// The area's steps from no tables to the newest. A released step never changes.
const STEPS: &[&str] = &[
    include_str!("../migrations/0001_p2p.sql"),
    include_str!("../migrations/0002_relay.sql"),
    include_str!("../migrations/0003_invitations.sql"),
    include_str!("../migrations/0004_public.sql"),
];

/// This crate's area of the database. A backup is only restored into a server that lists it.
pub fn area() -> wms_db::Area {
    wms_db::Area::new("p2p", STEPS)
}

/// Seconds since 1970.
pub(crate) fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
