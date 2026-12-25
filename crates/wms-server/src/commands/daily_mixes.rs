// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Each person's mixes for the day, made in the night, one person after another and only while nobody plays anything.
//! A server that sleeps at night makes them when it is next left alone.

use std::time::Duration;

use wms_core::Core;
use wms_library::Library;

/// How often it is looked at.
const EVERY: Duration = Duration::from_secs(20 * 60);
/// The hours they are made in, on the server's clock. Later in the day, what is missing is made as well.
const FROM_HOUR: i8 = 3;
/// Between one library of one person and the next, so that a small computer has time for other things.
const REST: Duration = Duration::from_secs(2);

/// Looks every twenty minutes, for as long as the server runs.
pub async fn watch(core: Core, library: Library) {
    let mut every = tokio::time::interval(EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // Not while the server starts.
    every.tick().await;
    loop {
        every.tick().await;
        let now = jiff::ZonedDateTime::now();
        if now.hour() < FROM_HOUR || core.playing_now() > 0 {
            continue;
        }
        let day = now.date();
        let day = i64::from(day.year()) * 10_000 + i64::from(day.month()) * 100 + i64::from(day.day());
        if let Err(error) = make(&core, &library, day).await {
            tracing::warn!(%error, "the mixes of the day couldn't be made");
        }
    }
}

async fn make(core: &Core, library: &Library, day: i64) -> Result<(), String> {
    for account in core.accounts_for_server().await.map_err(|e| e.to_string())? {
        // As they are limited now: a child's mixes hold only what the child may hear.
        let Ok(Some(viewer)) = core.viewer_for(account.id).await else { continue };
        for music in library.daily_mixes_due(&viewer, day).await.map_err(|e| e.to_string())? {
            // Somebody wants the computer: the rest waits.
            if core.playing_now() > 0 {
                return Ok(());
            }
            let made = library.make_daily_mixes(&viewer, music, day).await.map_err(|e| e.to_string())?;
            tracing::debug!(account = account.id, library = music, made, "mixes for the day");
            tokio::time::sleep(REST).await;
        }
    }
    Ok(())
}
