// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The time zone the server lives in: the one the `timeZone` setting names, or the computer's own. Bedtimes, the hour
//! backups are made and the times on the server's pages all go by it. There is one for the whole program, as there is
//! one clock on the wall, and a change counts at once.

use std::sync::{PoisonError, RwLock};

use jiff::{ZonedDateTime, tz::TimeZone};

static CHOSEN: RwLock<Option<TimeZone>> = RwLock::new(None);

/// Goes by the zone of this name from now on, or by the computer's own for an empty name or one nobody knows. Says
/// whether that changed anything.
pub fn follow(name: &str) -> bool {
    let zone = Some(name).filter(|n| !n.is_empty()).and_then(|n| TimeZone::get(n).ok());
    let mut chosen = CHOSEN.write().unwrap_or_else(PoisonError::into_inner);
    let changed = *chosen != zone;
    *chosen = zone;
    changed
}

/// The server's time zone.
pub fn zone() -> TimeZone {
    CHOSEN.read().unwrap_or_else(PoisonError::into_inner).clone().unwrap_or_else(TimeZone::system)
}

/// The time it is there.
pub fn now() -> ZonedDateTime {
    ZonedDateTime::now().with_time_zone(zone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_goes_by_the_zone_chosen_or_the_computers() {
        assert_eq!(zone(), TimeZone::system());
        assert!(follow("Pacific/Auckland") && !follow("Pacific/Auckland"));
        assert_eq!((zone().iana_name(), now().time_zone().iana_name()), (Some("Pacific/Auckland"), zone().iana_name()));
        assert!(follow("Mars/Olympus"));
        assert_eq!(zone(), TimeZone::system());
        assert!(!follow(""));
    }
}
