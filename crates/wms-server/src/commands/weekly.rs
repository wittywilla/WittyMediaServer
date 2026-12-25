// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The weekly letter: on Friday evening, one notification to each person who chose it, with what is new this week and
//! what they are part way through. Whoever has neither gets none.

use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::civil::Weekday;
use wms_core::{Core, Viewer};
use wms_library::{Browse, BrowseSort, ItemKind, Library};
use wms_notify::{Kind, Note, Service};
use wms_words::{counted, isolate};

/// How often the clock is looked at.
const EVERY: Duration = Duration::from_secs(30 * 60);
/// From this hour on a Friday, on the server's clock.
const FROM_HOUR: i8 = 17;
const WEEK: i64 = 7 * 24 * 60 * 60;
/// Under the data folder: the day the last letters went out.
const KEPT: &str = "weekly-letter";

/// Whether letters are due: it is Friday evening, and none went out today.
fn due(now: &jiff::ZonedDateTime, last: &str) -> bool {
    now.weekday() == Weekday::Friday && now.hour() >= FROM_HOUR && last != now.date().to_string()
}

/// Looks every half hour, for as long as the server runs.
pub async fn watch(core: Core, library: Library, notify: Service, data: PathBuf) {
    let mut every = tokio::time::interval(EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let kept = data.join(KEPT);
    loop {
        every.tick().await;
        let now = jiff::ZonedDateTime::now();
        let last = tokio::fs::read_to_string(&kept).await.unwrap_or_default();
        if !due(&now, last.trim()) {
            continue;
        }
        // Noted first: a letter that fails is better than one that comes again every half hour.
        if let Err(error) = note(&kept, &now.date().to_string()).await {
            tracing::warn!(%error, "the weekly letters wait: when they went out couldn't be kept");
            continue;
        }
        send(&core, &library, &notify, now.timestamp().as_second()).await;
    }
}

async fn note(kept: &Path, day: &str) -> std::io::Result<()> {
    tokio::fs::write(kept, day).await
}

async fn send(core: &Core, library: &Library, notify: &Service, now: i64) {
    let accounts = match core.accounts_for_server().await {
        Ok(a) => a,
        Err(error) => return tracing::warn!(%error, "the weekly letters couldn't be written"),
    };
    let mut sent = 0;
    for account in accounts {
        if !notify.notes().wants(account.id, Kind::Weekly).await {
            continue;
        }
        let Ok(Some(viewer)) = core.viewer_for(account.id).await else { continue };
        let Some(letter) = letter(library, &viewer, now).await else { continue };
        match notify.notes().send(&[account.id], letter, &format!("weekly:{}", now / WEEK)).await {
            Ok(n) => sent += n,
            Err(error) => tracing::warn!(%error, "a weekly letter couldn't be sent"),
        }
    }
    tracing::info!(sent, "the weekly letters went out");
}

/// The first few names, and how many more there are.
fn named(names: &[String], all: usize) -> String {
    let mut words = names.iter().take(3).map(|n| isolate(n)).collect::<Vec<_>>().join(", ");
    let more = all.saturating_sub(names.len().min(3));
    if more > 0 {
        words += &format!(" {}", counted("and {count} more", "and {count} more", more as u64));
    }
    words
}

/// What one person is told, from what their limits let them see. None when there is nothing to tell.
async fn letter(library: &Library, viewer: &Viewer, now: i64) -> Option<Note> {
    let new = |kinds: Vec<ItemKind>| Browse {
        kinds,
        added_since: Some(now - WEEK),
        sort: BrowseSort::Added,
        limit: 3,
        ..Browse::default()
    };
    let titles = [ItemKind::Movie, ItemKind::Show, ItemKind::Album, ItemKind::Book, ItemKind::Comic, ItemKind::Video];
    let titles = library.browse(viewer, new(titles.to_vec())).await.ok()?;
    let episodes = library.browse(viewer, new(vec![ItemKind::Episode])).await.ok()?;
    let going = library.continue_watching(viewer, 20).await.ok()?;
    let mut lines = Vec::new();
    if titles.total > 0 {
        let names: Vec<String> = titles.items.iter().map(|i| i.title.clone()).collect();
        lines.push(format!("New: {}.", named(&names, titles.total)));
    }
    if episodes.total > 0 {
        let n = episodes.total as u64;
        lines.push(counted("{count} new episode.", "{count} new episodes.", n));
    }
    if !going.is_empty() {
        let names: Vec<String> = going.iter().map(|i| i.title.clone()).collect();
        lines.push(format!("Part way through: {}.", named(&names, going.len())));
    }
    if lines.is_empty() {
        return None;
    }
    let mut note = Note::new(Kind::Weekly, "Your week");
    note.body = lines.join(" ");
    note.link = "/page/coming%2Fletter".into();
    note.expires = now + WEEK;
    Some(note)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_go_out_once_on_friday_evening() {
        let at =
            |t: &str| t.parse::<jiff::civil::DateTime>().expect("a time").to_zoned_datetime(jiff::tz::TimeZone::UTC);
        let at = |t: &str| at(t).expect("a time that exists");
        assert!(due(&at("2026-12-25T17:00:00"), "2026-12-18"));
        assert!(!due(&at("2026-12-25T16:59:00"), "2026-12-18"));
        assert!(!due(&at("2026-12-25T21:00:00"), "2026-12-25"));
        assert!(!due(&at("2026-12-26T17:00:00"), "2026-12-18"));
    }
}
