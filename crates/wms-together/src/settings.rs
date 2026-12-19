// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The three switches the owner has for remote control and watch parties.
//!
//! * `syncplay` (SET-148): watch parties on the server, `1` or `0`; default `1`. With `0` no profile can start or join one.
//! * `syncplayCreate` (SET-149): who may start a watch party: `everyone` (default), `adults`, or `admins`.
//! * `remoteControl` (SET-159): allow playing on other devices, `1` or `0`; default `1`.
//!
//! The settings table and its screens belong to wms-core, so this module gives the core what it needs to register
//! them: the keys, the defaults, a check for a value, and the rule each switch makes.

use std::str::FromStr;

use thiserror::Error;

/// The setting for watch parties on the server.
pub const SYNCPLAY: &str = "syncplay";
/// The setting for who may start a watch party.
pub const SYNCPLAY_CREATE: &str = "syncplayCreate";
/// The setting for remote control.
pub const REMOTE_CONTROL: &str = "remoteControl";

/// Every key here, with its default, as the settings table keeps them (text).
pub const DEFAULTS: [(&str, &str); 3] = [(SYNCPLAY, "1"), (SYNCPLAY_CREATE, "everyone"), (REMOTE_CONTROL, "1")];

/// A value that isn't one of the choices.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SettingError {
    /// No such setting here.
    #[error("{0} isn't a setting for watch parties or remote control")]
    UnknownKey(String),
    /// A value outside the choices.
    #[error("{key} can be {choices}")]
    BadValue {
        /// The setting.
        key: &'static str,
        /// What it may be.
        choices: &'static str,
    },
}

/// Who may start a watch party.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WhoMayStart {
    /// Any profile.
    #[default]
    Everyone,
    /// Administrators and adults.
    Adults,
    /// Only administrators.
    Admins,
}

impl WhoMayStart {
    /// The text the settings table keeps.
    pub fn as_str(self) -> &'static str {
        match self {
            WhoMayStart::Everyone => "everyone",
            WhoMayStart::Adults => "adults",
            WhoMayStart::Admins => "admins",
        }
    }
}

impl FromStr for WhoMayStart {
    type Err = SettingError;

    fn from_str(s: &str) -> Result<WhoMayStart, SettingError> {
        match s {
            "everyone" => Ok(WhoMayStart::Everyone),
            "adults" => Ok(WhoMayStart::Adults),
            "admins" => Ok(WhoMayStart::Admins),
            _ => Err(SettingError::BadValue { key: SYNCPLAY_CREATE, choices: "everyone, adults or admins" }),
        }
    }
}

/// Who is asking, as far as these rules care.
#[derive(Debug, Clone, Copy, Default)]
pub struct Standing {
    /// An administrator.
    pub admin: bool,
    /// An adult (or an account with no kind set).
    pub adult: bool,
    /// The profile's own switch for watch parties is on. With it off, the server's setting can't give them back.
    pub profile_allows: bool,
}

/// The three settings, as values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TogetherSettings {
    /// Watch parties are on.
    pub syncplay: bool,
    /// Who may start one.
    pub syncplay_create: WhoMayStart,
    /// Remote control is on.
    pub remote_control: bool,
}

impl Default for TogetherSettings {
    fn default() -> TogetherSettings {
        TogetherSettings { syncplay: true, syncplay_create: WhoMayStart::Everyone, remote_control: true }
    }
}

/// Checks a value for one of these keys: `1` or `0`, or one of the choices.
pub fn check(key: &str, value: &str) -> Result<(), SettingError> {
    match key {
        SYNCPLAY | REMOTE_CONTROL if value == "0" || value == "1" => Ok(()),
        SYNCPLAY => Err(SettingError::BadValue { key: SYNCPLAY, choices: "1 or 0" }),
        REMOTE_CONTROL => Err(SettingError::BadValue { key: REMOTE_CONTROL, choices: "1 or 0" }),
        SYNCPLAY_CREATE => value.parse::<WhoMayStart>().map(|_| ()),
        _ => Err(SettingError::UnknownKey(key.to_owned())),
    }
}

impl TogetherSettings {
    /// Reads the settings from a lookup of the table's text values; what is missing or unreadable is the default.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> TogetherSettings {
        let d = TogetherSettings::default();
        TogetherSettings {
            syncplay: get(SYNCPLAY).map_or(d.syncplay, |v| v != "0"),
            syncplay_create: get(SYNCPLAY_CREATE).and_then(|v| v.parse().ok()).unwrap_or(d.syncplay_create),
            remote_control: get(REMOTE_CONTROL).map_or(d.remote_control, |v| v != "0"),
        }
    }

    /// Whether this account may start a watch party. The profile's own switch comes first.
    pub fn may_start_party(&self, who: &Standing) -> bool {
        if !self.syncplay || !who.profile_allows {
            return false;
        }
        match self.syncplay_create {
            WhoMayStart::Everyone => true,
            WhoMayStart::Adults => who.admin || who.adult,
            WhoMayStart::Admins => who.admin,
        }
    }

    /// Whether this account may join one it has the code for: watch parties are on and its profile allows them.
    pub fn may_join_party(&self, who: &Standing) -> bool {
        self.syncplay && who.profile_allows
    }
}
