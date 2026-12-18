// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The three switches: watch parties, who may start one, and remote control.

#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use wms_together::{
    SettingError, Standing, TogetherSettings, WhoMayStart,
    settings::{DEFAULTS, REMOTE_CONTROL, SYNCPLAY, SYNCPLAY_CREATE, check},
};

fn who(admin: bool, adult: bool, profile_allows: bool) -> Standing {
    Standing { admin, adult, profile_allows }
}

#[test]
fn defaults_and_checks() {
    assert_eq!(DEFAULTS, [("syncplay", "1"), ("syncplayCreate", "everyone"), ("remoteControl", "1")]);
    for (key, value) in DEFAULTS {
        assert_eq!(check(key, value), Ok(()));
    }
    for v in ["0", "1"] {
        assert_eq!(check(SYNCPLAY, v), Ok(()));
        assert_eq!(check(REMOTE_CONTROL, v), Ok(()));
    }
    for v in ["everyone", "adults", "admins"] {
        assert_eq!(check(SYNCPLAY_CREATE, v), Ok(()));
    }
    for (key, value) in [(SYNCPLAY, "2"), (SYNCPLAY, ""), (REMOTE_CONTROL, "yes"), (SYNCPLAY_CREATE, "kids")] {
        assert!(matches!(check(key, value), Err(SettingError::BadValue { .. })), "{key}={value}");
    }
    assert!(matches!(check("other", "1"), Err(SettingError::UnknownKey(_))));
    assert_eq!(TogetherSettings::default(), TogetherSettings::from_lookup(|_| None));
}

#[test]
fn reading_the_table() {
    let table: HashMap<&str, &str> = [("syncplay", "0"), ("syncplayCreate", "admins"), ("remoteControl", "0")].into();
    let s = TogetherSettings::from_lookup(|k| table.get(k).map(|v| (*v).to_owned()));
    assert_eq!(s, TogetherSettings { syncplay: false, syncplay_create: WhoMayStart::Admins, remote_control: false });
    let odd: HashMap<&str, &str> = [("syncplayCreate", "nonsense")].into();
    assert_eq!(
        TogetherSettings::from_lookup(|k| odd.get(k).map(|v| (*v).to_owned())).syncplay_create,
        WhoMayStart::Everyone
    );
    assert_eq!(WhoMayStart::Adults.as_str(), "adults");
}

#[test]
fn syncplay_turned_off_for_a_profile() {
    let on = TogetherSettings::default();
    // With watch parties off for the profile, the server's setting can't give them back.
    assert!(!on.may_start_party(&who(true, true, false)));
    assert!(!on.may_join_party(&who(true, true, false)));
    assert!(on.may_start_party(&who(false, false, true)));
    // With them off on the server, nobody starts or joins.
    let off = TogetherSettings { syncplay: false, ..on };
    assert!(!off.may_start_party(&who(true, true, true)));
    assert!(!off.may_join_party(&who(true, true, true)));
    // Who may start.
    let adults = TogetherSettings { syncplay_create: WhoMayStart::Adults, ..on };
    assert!(adults.may_start_party(&who(false, true, true)) && adults.may_start_party(&who(true, false, true)));
    assert!(!adults.may_start_party(&who(false, false, true)));
    assert!(adults.may_join_party(&who(false, false, true)), "anyone may join one they have the code for");
    let admins = TogetherSettings { syncplay_create: WhoMayStart::Admins, ..on };
    assert!(admins.may_start_party(&who(true, false, true)));
    assert!(!admins.may_start_party(&who(false, true, true)));
}
