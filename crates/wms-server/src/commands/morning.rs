// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Starts each person's morning music on the device they picked, and makes it louder little by little. Whoever turns it
//! down, pauses it or plays something else is left alone from then on.

use std::time::Duration;

use wms_core::Core;
use wms_library::{Library, Morning, may_have_morning};
use wms_notify::{Kind, Note, Service as Notify};
use wms_together::{Command, Controller, ControlError, Service, TimeUp};
use wms_words::isolate;

/// How often the clock is looked at.
const EVERY: Duration = Duration::from_secs(20);
/// How often it gets a little louder.
const STEP: Duration = Duration::from_secs(10);
/// How loud it begins, when it grows.
const QUIET: f64 = 0.05;
/// How far a device's own loudness may be from what it was given before it counts as turned by hand.
const NEAR: f64 = 0.04;

/// Looks at the clock for as long as the server runs.
pub async fn watch(core: Core, library: Library, together: Service, notify: Notify) {
    let mut every = tokio::time::interval(EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let due = match library.mornings_due(jiff::ZonedDateTime::now().datetime()).await {
            Ok(due) => due,
            Err(error) => {
                tracing::warn!(%error, "whose morning music is due couldn't be read");
                continue;
            }
        };
        for (account, morning) in due {
            let (core, library, together, notify) = (core.clone(), library.clone(), together.clone(), notify.clone());
            tokio::spawn(async move {
                let Err(why) = play(&core, &library, &together, account, &morning).await else { return };
                tracing::info!(account, why = %why, "morning music didn't start");
                let mut note = Note::new(Kind::People, "Your morning music didn't start");
                note.body = why;
                note.link = "/page/morning%2Fmusic".into();
                if let Err(error) = notify.notes().send(&[account], note, "").await {
                    tracing::warn!(%error, "someone wasn't told that their morning music didn't start");
                }
            });
        }
    }
}

/// How loud it is after `step` of `steps`.
fn loudness(step: u32, steps: u32, full: f64) -> f64 {
    if step >= steps {
        return full;
    }
    let from = QUIET.min(full);
    from + (full - from) * f64::from(step) / f64::from(steps)
}

/// Starts it and stays until it is as loud as it gets. What went wrong, in words for the person.
async fn play(core: &Core, library: &Library, together: &Service, account: i64, m: &Morning) -> Result<(), String> {
    let sorry = || "The server couldn't start it.".to_owned();
    // An account that is gone or turned off has no morning music, and nobody to tell.
    let Ok(Some(viewer)) = core.viewer_for(account).await else { return Ok(()) };
    if !may_have_morning(&viewer) {
        return Ok(());
    }
    if !together.settings().await.remote_control {
        return Err("Playing on other devices is turned off on this server.".into());
    }
    let songs = library.morning_songs(&viewer, &m.play).await.map_err(|_| sorry())?;
    let Some(first) = songs.first().copied() else {
        return Err("The music you picked isn't here any more.".into());
    };
    // Its own devices only, whatever else the account may control.
    let who = Controller {
        id: account,
        name: viewer.account.shown_name().to_owned(),
        session: String::new(),
        controls_others: false,
    };
    let there = together.device(&who, &m.device).filter(|d| d.online);
    let Some(device) = there else {
        return Err(format!("The app wasn't open on {}.", isolate(&m.device_name)));
    };
    if device.state.status == "playing" {
        return Ok(());
    }
    let full = m.loud.clamp(5, 100) as f64 / 100.0;
    let steps = u32::try_from(m.grows * 60).unwrap_or(0) / STEP.as_secs() as u32;
    let time = TimeUp { caller: !core.screen_time(&viewer, account).await.map_err(|_| sorry())?.allowed, owner: false };
    let volume = |level: f64| Command { level: Some(level), ..Command::of("volume") };
    // A device whose loudness is its own business plays at the one it has.
    let turns = device.caps.has("volume");
    let mut level = loudness(0, steps, full);
    // The play says how loud it begins, as a device that plays nothing has no loudness to set. It is said once more for
    // one that doesn't know that yet.
    let songs = Command { item_id: first, queue: songs, level: turns.then_some(level), ..Command::of("play") };
    together.send(&who, &device.id, songs, time).await.map_err(|e| told(&e))?;
    if turns {
        together.send(&who, &device.id, volume(level), time).await.ok();
    }
    tracing::info!(account, device = %device.name, "morning music began");
    if !turns {
        return Ok(());
    }
    let mut before = level;
    for step in 1..=steps {
        tokio::time::sleep(STEP).await;
        let Some(now) = together.device(&who, &device.id).filter(|d| d.online) else { return Ok(()) };
        // Not at the first two: those reports may still be of what it did before.
        if step > 2 && !matches!(now.state.status.as_str(), "playing" | "buffering") {
            return Ok(());
        }
        let by_hand = now.state.volume.is_some_and(|v| v < before - NEAR || v > level + NEAR);
        if step > 2 && (by_hand || now.state.muted) {
            return Ok(());
        }
        before = level;
        level = loudness(step, steps, full);
        if together.send(&who, &device.id, volume(level), time).await.is_err() {
            return Ok(());
        }
    }
    Ok(())
}

fn told(error: &ControlError) -> String {
    match error {
        ControlError::ScreenTime | ControlError::Offline | ControlError::Unsupported => error.to_string(),
        _ => "The device didn't start it. A browser may need a click on the page before it plays by itself.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_grows_from_quiet_to_what_was_chosen() {
        assert!((loudness(0, 60, 0.5) - QUIET).abs() < 1e-9);
        assert!((loudness(60, 60, 0.5) - 0.5).abs() < 1e-9);
        assert!((0..60).all(|n| loudness(n, 60, 0.5) < loudness(n + 1, 60, 0.5)));
        // At once, and never louder than what was chosen.
        assert!((loudness(0, 0, 0.5) - 0.5).abs() < 1e-9);
        assert!(loudness(0, 60, 0.03) <= 0.03);
    }
}
