// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Notifications: new episodes, finished recordings, failed scans, and updates for modules and the server.
//!
//! They stay on the server, kept for each profile until it reads and clears them. One has the same id on every device, and
//! read or removed on one it is gone from all. A person's sleeping devices are reached through the push service each
//! device chose, encrypted so that only the device can read them. An administrator may also have their own notifications
//! sent on to a channel they set up and own (email through their SMTP server, or a webhook). Nothing else ever leaves. This crate holds the rules only: the routes come from `wms-http`.
//!
//! [`Notifications`] is the profile's side (the bell, the choices). [`Sender`] is the channels' side: it keeps each
//! administrator's channels, the server's mail settings, and a queue that never makes anyone wait.

mod address;
mod channels;
mod device;
mod home;
mod mail;
mod push;
mod service;
mod store;
mod webhook;

pub use channels::{Channel, Payload, QUEUE_SIZE, Sender, Smtp, check_channel, check_smtp};
pub use device::{Device, LockScreen, Permission, Person, PushAddress, PushKind, Quiet, Show, show};
pub use home::{Heard, Home, HomeSetup, LastCall, Played};
pub use push::{MAX_TEXT, Made, Maker, Message, Push, check_push};
pub use service::Service;
pub use store::{Changes, Choice, Join, JoinedWords, Kind, Note, Notifications, Told};

/// This crate's database steps, for `Db::steps(AREA, STEPS)` when the server starts.
pub const STEPS: &[&str] = &[
    include_str!("../migrations/0001_start.sql"),
    include_str!("../migrations/0002_devices.sql"),
    include_str!("../migrations/0003_home.sql"),
    include_str!("../migrations/0004_asks.sql"),
];

/// The name of this crate's tables in the database.
pub const AREA: &str = "notify";

/// This crate's area of the database.
pub fn area() -> wms_db::Area {
    wms_db::Area::new(AREA, STEPS)
}

/// Why a notification could not be kept or sent.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The database refused something.
    #[error("the database: {0}")]
    Db(#[from] wms_db::Error),
    /// SQLite refused something.
    #[error("the database: {0}")]
    Sqlite(wms_db::rusqlite::Error),
    /// A channel or mail server that can't be used as it's written. The words say what to change.
    #[error("{0}")]
    BadChannel(String),
    /// A kind of notification this server doesn't have.
    #[error("unknown kind: {0}")]
    UnknownKind(String),
    /// More than can be done at once.
    #[error("too many at once")]
    TooMany,
    /// Sending went wrong. The words say how, and never hold an address with a token in it.
    #[error("{0}")]
    Delivery(String),
}

impl Error {
    pub(crate) fn bad(words: &str) -> Error {
        Error::BadChannel(words.into())
    }
}

impl From<wms_db::rusqlite::Error> for Error {
    fn from(error: wms_db::rusqlite::Error) -> Self {
        wms_db::report(&error);
        Error::Sqlite(error)
    }
}
