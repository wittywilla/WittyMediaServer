// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looks at the drives that hold the libraries and the server's data, and tells the administrators once when one is
//! nearly full. It says so again only after the drive had room again and then ran low once more.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use wms_core::Core;
use wms_db::Db;
use wms_diag::machine::{DiskSpace, disk_at};

use super::areas::tell_administrators;

/// How often the drives are looked at.
const EVERY: Duration = Duration::from_secs(3600);
/// Under the data folder: the drives that are low, and since when.
const KEPT: &str = "low-drives.json";
const GB: u64 = 1_000_000_000;

/// The free room under which a drive is nearly full: a twentieth of it, or 10 GB (a tenth, on a small drive) where that
/// is more.
fn mark(total: u64) -> u64 {
    (total / 20).max((10 * GB).min(total / 10))
}

/// What is low now, from what was low before. A drive stays low until it has a quarter more than the mark free, so that
/// one hovering at the mark isn't told of again and again; one that can't be read stays as it was.
fn now_low(before: &BTreeMap<PathBuf, u64>, seen: &BTreeMap<PathBuf, DiskSpace>, now: u64) -> BTreeMap<PathBuf, u64> {
    let mut low = before.clone();
    for (drive, space) in seen {
        let mark = mark(space.total);
        if space.free < mark {
            low.entry(drive.clone()).or_insert(now);
        } else if space.free >= mark.saturating_add(mark / 4) {
            low.remove(drive);
        }
    }
    low
}

/// Looks every hour, starting now, for as long as the server runs.
pub async fn watch(core: Core, db: Db, notify: wms_notify::Service, data: PathBuf) {
    let mut every = tokio::time::interval(EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        look(&core, &db, &notify, &data).await;
    }
}

async fn look(core: &Core, db: &Db, notify: &wms_notify::Service, data: &Path) {
    let mut folders: BTreeSet<PathBuf> = BTreeSet::from([data.to_owned()]);
    match core.libraries_for_server().await {
        Ok(libraries) => folders.extend(libraries.into_iter().flat_map(|l| l.folders).map(PathBuf::from)),
        Err(error) => tracing::warn!(%error, "the libraries' drives couldn't be looked at"),
    }
    // A network drive may be slow to answer.
    let seen = tokio::task::spawn_blocking(move || {
        folders.iter().filter_map(|f| disk_at(f).ok()).filter(|(_, s)| s.total > 0).collect::<BTreeMap<_, _>>()
    });
    let Ok(seen) = seen.await else { return };
    let kept = data.join(KEPT);
    let before: BTreeMap<PathBuf, u64> =
        std::fs::read(&kept).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let low = now_low(&before, &seen, now);
    if low != before {
        let written = serde_json::to_vec(&low).map_err(std::io::Error::other).and_then(|b| std::fs::write(&kept, b));
        if let Err(error) = written {
            tracing::warn!(%error, "which drives are nearly full couldn't be kept");
        }
    }
    for (drive, since) in &low {
        let Some(space) = seen.get(drive) else { continue };
        if space.free >= mark(space.total) {
            continue;
        }
        let mut note = wms_notify::Note::new(wms_notify::Kind::Server, "A drive is nearly full");
        note.body = format!(
            "{} has {:.1} GB free. Make room picks what may go.",
            drive.display(),
            space.free as f64 / GB as f64
        );
        note.link = "/page/room%2Fmake".into();
        note.urgent = true;
        // Sent once: the same words about the same spell of being low are never kept twice.
        tell_administrators(db, notify, note, &format!("drive:{since}:{}", drive.display())).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_is_low_once_until_it_has_room_again() {
        let drive = PathBuf::from("/media");
        let seen = |free| BTreeMap::from([(drive.clone(), DiskSpace { free: free * GB, total: 1000 * GB })]);
        let first = now_low(&BTreeMap::new(), &seen(40), 1);
        assert_eq!(first.get(&drive), Some(&1));
        assert_eq!(now_low(&first, &seen(55), 2), first, "not yet clear of the mark");
        assert_eq!(now_low(&first, &BTreeMap::new(), 2), first, "not there");
        let after = now_low(&first, &seen(70), 3);
        assert!(after.is_empty());
        assert_eq!(now_low(&after, &seen(10), 4).get(&drive), Some(&4));
        assert_eq!((mark(32 * GB), mark(100 * GB), mark(4000 * GB)), (32 * GB / 10, 10 * GB, 200 * GB));
    }
}
