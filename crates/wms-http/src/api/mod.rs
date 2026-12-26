// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The handlers: the contract's words on one side, the rules on the other. Nothing is decided here.

use http::StatusCode;
use jiff::Timestamp;
use witty_client_api::{Invalid, Secret, types::*};
use wms_api::Problem;
use wms_core as core;

pub(crate) use canvas::{Canvases, find_canvas};
pub(crate) use metafolder::Meta;
pub(crate) use signed::Signed;

mod about;
mod accounts;
mod activity;
pub(crate) mod admin;
pub(crate) mod after_update;
mod agents;
mod album_extras;
mod artwork_check;
pub(crate) mod backup;
mod bookmarks;
mod bring;
pub(crate) use bring::Bringing;
mod upgrade;
pub(crate) use upgrade::Upgrading;
mod browse;
mod canvas;
mod canvas_ready;
mod checks;
mod collections;
mod commands;
mod comments;
mod convert;
mod convert_library;
mod creators;
mod data_location;
mod diag;
mod diagnoser;
pub(crate) use diag::KeptFigures;
mod editor;
mod frames;
mod fs;
mod genres;
mod health;
mod history;
mod house;
mod items;
mod karaoke;
pub(crate) use karaoke::Karaoke;
pub use karaoke::KaraokeSetup;
mod home_automation;
mod libraries;
mod logos;
mod look_pages;
mod looks;
mod lyrics;
mod markers;
mod me;
mod me_extra;
mod menu_extras;
mod meta;
mod metafolder;
mod module_box;
mod module_confirm;
mod module_export;
mod module_menus;
pub(crate) mod module_pages;
mod module_plays;
mod module_rooms;
mod module_steps;
mod modules;
mod music;
mod music_browse;
mod music_edit;
mod music_tidy;
mod name;
mod notifications;
pub(crate) use notifications::connect as connect_notifications;
mod offline;
pub(crate) mod p2p;
mod people;
mod photos;
mod places;
mod playback;
mod player_settings;
mod playing_extra;
mod podcasts;
mod providers;
mod queue;
mod ranged;
mod read_aloud;
mod reader;
pub(crate) mod remote;
mod remote_control;
mod repair;
mod reset;
mod saved_views;
mod scan;
mod screen_diff;
mod screens;
pub(crate) mod security;
mod server;
mod settings;
mod setup;
mod share;
mod shows;
mod signed;
mod song_videos;
mod specials;
mod stations;
mod store;
mod store_pictures;
pub(crate) use store::TASK as MODULE_TASK;
mod stream;
pub(crate) use stream::sound_type;
mod syncplay;
pub use playback::StartedDisc;
pub(crate) use remote_control::SignedInPlayers;
mod tasks;
mod title_media;
mod title_requests;
mod title_tools;
mod transcode_manager;
mod update;
mod update_channel;
mod upkeep_extra;
mod uploads;
mod views;
mod wittyinfo;
mod you;

pub(crate) use setup::site;

pub use modules::person as module_person;

/// An error from the rules, as the contract says it.
pub(crate) fn problem(error: core::Error) -> Problem {
    let words = error.to_string();
    match error {
        core::Error::NotFound => Problem::not_found(),
        core::Error::WrongPassword => {
            Problem::new(StatusCode::FORBIDDEN, "wrong_password", "Wrong name or password").detail(words)
        }
        core::Error::PinNeeded => Problem::new(StatusCode::FORBIDDEN, "parents_pin", "The parents' PIN is needed")
            .detail(words)
            .field("/parentsPin"),
        core::Error::WrongPin => Problem::new(StatusCode::FORBIDDEN, "wrong_pin", "That isn't the parents' PIN")
            .detail(words)
            .field("/parentsPin"),
        core::Error::WrongPairingPin { left } => {
            Problem::new(StatusCode::FORBIDDEN, "pairing_pin", "That isn't the device's PIN")
                .detail(words)
                .field("/pin")
                .tries_left(left.into())
        }
        core::Error::CodeNeeded => {
            Problem::new(StatusCode::UNAUTHORIZED, "code_needed", "A two-step sign-in code is needed")
                .detail(words)
                .field("/code")
        }
        core::Error::CodeWrong => {
            Problem::new(StatusCode::FORBIDDEN, "code_wrong", "That code isn't right").detail(words).field("/code")
        }
        core::Error::TwoFactorSetup => {
            Problem::new(StatusCode::FORBIDDEN, "two_factor_setup", "Two-step sign-in has to be set up").detail(words)
        }
        core::Error::TwoFactorAway => {
            Problem::new(StatusCode::FORBIDDEN, "two_factor_away", "Only at home").detail(words)
        }
        core::Error::AccountEnded => {
            Problem::new(StatusCode::FORBIDDEN, "account_ended", "This account has ended").detail(words)
        }
        core::Error::ConfirmNeeded => {
            Problem::new(StatusCode::FORBIDDEN, "confirm_needed", "Your password is needed again").detail(words)
        }
        core::Error::SetupCode => Problem::new(StatusCode::FORBIDDEN, "setup_code", "The setup code is needed")
            .detail(words)
            .field("/setupCode"),
        core::Error::TooManyTries { wait } => {
            Problem::new(StatusCode::TOO_MANY_REQUESTS, "too_many_tries", "Too many tries")
                .detail(words)
                .retry_after(wait)
                .retry_at(Timestamp::now().checked_add(wait).unwrap_or(Timestamp::MAX).to_string())
        }
        core::Error::Busy => Problem::new(StatusCode::TOO_MANY_REQUESTS, "busy", "Too many at once")
            .detail(words)
            .retry_after(std::time::Duration::from_secs(5)),
        core::Error::ScreenTime(v) if v.reason == Some(core::Reason::Episodes) => {
            Problem::new(StatusCode::FORBIDDEN, "episode_limit", "That's all the episodes for today").detail(words)
        }
        core::Error::ScreenTime(_) => {
            Problem::new(StatusCode::FORBIDDEN, "screen_time", "This profile's screen time is over").detail(words)
        }
        core::Error::FeatureOff(_) => {
            Problem::new(StatusCode::FORBIDDEN, "feature_off", "That's turned off for this profile").detail(words)
        }
        core::Error::NotAllowed(_) => {
            Problem::new(StatusCode::FORBIDDEN, "not_allowed", "That isn't allowed").detail(words)
        }
        core::Error::Conflict(_) => {
            Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now").detail(words)
        }
        core::Error::LimitsUnread(_) => {
            Problem::new(StatusCode::CONFLICT, "limits_unreadable", "This profile's limits can't be read")
                .detail("Until someone who looks after it starts them anew, everything is refused for this profile.")
        }
        core::Error::SetupUnfinished => {
            Problem::new(StatusCode::SERVICE_UNAVAILABLE, "setup_unfinished", "This server isn't set up yet")
                .detail(words)
        }
        core::Error::Invalid { field, .. } => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
                .detail(words)
                .field(field)
        }
        core::Error::Database(_) | core::Error::Crypto(_) | core::Error::Kept(_) => Problem::internal(&words),
    }
}

/// An error from the library, as the contract says it.
pub(crate) fn library_problem(error: wms_library::Error) -> Problem {
    match error {
        wms_library::Error::Core(error) => problem(error),
        wms_library::Error::NotFound => Problem::not_found(),
        wms_library::Error::Stale(current) => {
            // Who asks isn't known here, so no module is told of. The queue's own calls say it for the person asking.
            Problem::stale_queue(queue::queue(*current, Some(&[])))
        }
        wms_library::Error::Full => Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "queue_full", "The queue is full")
            .detail("A queue holds up to 1000 entries."),
        wms_library::Error::Fixed(words) => {
            Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now").detail(words)
        }
        wms_library::Error::Conflict(words) => {
            Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now").detail(words)
        }
        wms_library::Error::Invalid { field, message } => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
                .detail(message)
                .field(format!("/{field}"))
        }
        wms_library::Error::Source(words) => {
            Problem::new(StatusCode::BAD_GATEWAY, "source", "A metadata source didn't help").detail(words)
        }
        e @ (wms_library::Error::Database(_) | wms_library::Error::Db(_)) => Problem::internal(&e),
    }
}

/// What `startsAt` answers when it is neither a letter nor `#`.
pub(crate) fn not_a_letter() -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
        .detail("`startsAt` is one letter, a to z, or #.")
        .field("/startsAt")
}

/// One kind of word for another, where both sides spell it the same way (an enum of the contract and one of the rules).
fn same<A: serde::Serialize, B: serde::de::DeserializeOwned>(a: &A) -> Option<B> {
    serde_json::from_value(serde_json::to_value(a).ok()?).ok()
}

/// What a missing service answers: this server was started without that area. `what` names it in a sentence, such as
/// "Updates aren't available on this server".
pub(crate) fn unavailable(what: &str) -> Problem {
    Problem::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "That isn't available").detail(what)
}

/// An id from an address. One that isn't a number leads nowhere, like one nobody has.
fn number(id: &str) -> Result<i64, Problem> {
    id.parse().map_err(|_| Problem::not_found())
}

/// Guests look and don't keep anything: lists, likes and follows are for the other profiles.
fn not_guest(viewer: &wms_core::Viewer) -> Result<(), Problem> {
    if viewer.account.role == core::Role::Guest {
        return Err(problem(core::Error::NotAllowed("A guest can't keep lists, likes or follows.")));
    }
    Ok(())
}

fn when(seconds: i64) -> String {
    Timestamp::from_second(seconds).unwrap_or(Timestamp::UNIX_EPOCH).to_string()
}

/// A time an app wrote, such as 2026-05-02T19:30:00Z, in Unix seconds.
fn time_of(text: &str, field: &str) -> Result<i64, Problem> {
    text.parse::<Timestamp>().map(Timestamp::as_second).map_err(|_| {
        Problem::new(http::StatusCode::BAD_REQUEST, "invalid", "That isn't a time").field(field.to_owned())
    })
}

fn role(r: core::Role) -> Role {
    match r {
        core::Role::Admin => Role::Admin,
        core::Role::Adult => Role::Adult,
        core::Role::Kids => Role::Kids,
        core::Role::Guest => Role::Guest,
    }
}

/// A picture, from how it's kept. One that can't be read shows the first letter.
fn picture(kept: Option<&str>) -> Option<Picture> {
    let (shape, colour) = kept?.split_once(':')?;
    let word = |w: &str| serde_json::Value::String(w.into());
    Some(Picture {
        shape: serde_json::from_value(word(shape)).ok()?,
        colour: serde_json::from_value(word(colour)).ok()?,
    })
}

/// A picture, as it's kept. The contract's checks have made sure both words are known.
fn kept_picture(p: Option<Picture>) -> Result<Option<String>, Problem> {
    let Some(p) = p else { return Ok(None) };
    let word = |v: serde_json::Result<serde_json::Value>| match v {
        Ok(serde_json::Value::String(w)) => Ok(w),
        _ => Err(Problem::internal(&"a picture's words")),
    };
    Ok(Some(format!("{}:{}", word(serde_json::to_value(p.shape))?, word(serde_json::to_value(p.colour))?)))
}

fn account(a: core::Account) -> Account {
    Account {
        id: a.id.to_string(),
        picture: picture(a.picture.as_deref()),
        name: a.name,
        display_name: a.display_name,
        role: role(a.role),
        has_password: a.has_password,
        two_factor: a.two_factor,
        show_username: a.show_username,
        created_at: when(a.created_at),
        last_day: None,
    }
}

pub(crate) fn task(t: core::Task) -> Task {
    let state = match t.state {
        core::TaskState::Running => TaskState::Running,
        core::TaskState::Paused => TaskState::Paused,
        core::TaskState::Done => TaskState::Done,
        core::TaskState::Failed => TaskState::Failed,
        core::TaskState::Cancelled => TaskState::Cancelled,
        core::TaskState::Interrupted => TaskState::Interrupted,
    };
    let can_resume = t.can_resume();
    let can_cancel = t.can_cancel && matches!(t.state, core::TaskState::Running | core::TaskState::Paused);
    Task {
        can_resume,
        can_cancel,
        fix: t.fix,
        id: t.id.to_string(),
        kind: t.kind,
        title: t.title,
        state,
        percent: t.percent.map(Into::into),
        detail: t.detail,
        started_at: when(t.started_at),
        ended_at: t.ended_at.map(when),
        done: t.done,
        total: t.total,
        unit: t.unit,
        by: t.by.map(|a| a.to_string()),
        library: t.library.map(|(id, name)| TaskLibrary { id: id.to_string(), name }),
        admin_only: t.admin_only,
        can_pause: t.can_pause,
        can_retry: t.can_retry,
    }
}

fn text(secret: Secret) -> String {
    secret.expose().to_owned()
}
