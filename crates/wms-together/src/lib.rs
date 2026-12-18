// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Things people do together: one device steering another, and watch parties.
//!
//! * [`hub`] and [`protocol`] are the remote-control protocol: devices announce themselves, keep a channel open, and
//!   are sent commands that they answer.
//! * [`party`] is watch parties: one authoritative room state that every member's player follows, and [`sync`] is the
//!   arithmetic a player does to keep in step.
//! * [`settings`] is the three switches the owner has for them.
//! * [`service`] is what the HTTP layer holds: both of the above, who may control which device, and the few questions
//!   they ask of the rest of the server.
//!
//! Nothing here knows about HTTP. The rules are plain state machines that never read the real clock: they are given a
//! [`Clock`], so a test walks them second by second without sleeping. The async parts ([`Hub::run`],
//! [`PartyHub`]) sleep until the next thing is due, and not at all while there is nothing to wait for.

#![forbid(unsafe_code)]

pub mod hub;
pub mod party;
pub mod protocol;
pub mod rate;
pub mod service;
pub mod settings;
pub mod sync;
pub mod time;

pub use hub::{Announce, CommandCode, CommandError, Conn, Device, Hub, HubError, Limits, Sub};
pub use party::{
    CanSee, Command as PartyCommand, Config as PartyConfig, Engine, Listing, MemberState, MemberView, Options,
    PartyError, PartyHub, PartyStream, Policy, RateKind, Report, RoomSettings, RoomState, RoomView, SeeAll, User,
};
pub use protocol::{Capabilities, Command, DeviceState, Sender, Track};
pub use service::{
    BEAT, ControlError, Controller, DeviceView, Fixed, ItemInfo, Items, NoItems, Seen, Sent, Service, Switches, TimeUp,
    Watcher, cast_from,
};
pub use settings::{SettingError, Standing, TogetherSettings, WhoMayStart};
pub use time::{Clock, ManualClock, SystemClock};
