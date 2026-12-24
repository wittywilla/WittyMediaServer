// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Scheduled backups: when the next one is due, what is kept, the key that lets a protected one be made without asking,
//! and the loop a server runs. Nothing here polls: [`serve`] sleeps until something is due or the schedule changes, so a
//! server with no schedule does nothing at all.

use std::{path::PathBuf, pin::Pin, sync::Arc, time::Duration};

use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

use crate::{Error, Folders, Hooks, Key, Manifest, ModuleFiles, Options, create, create::now, parts};

/// The setting that holds the schedule, as JSON.
pub const SCHEDULE_SETTING: &str = "backup-schedule";
/// The setting that holds the backup key (a secret: never in a plain backup, never restored).
pub const KEY_SETTING: &str = "backup-key";
/// The setting that holds when the last scheduled backup was made, in seconds since 1970.
pub const LAST_SETTING: &str = "backup-last";
/// The setting that holds why the last scheduled backup failed, or nothing when it worked.
pub const LAST_ERROR_SETTING: &str = "backup-last-error";
/// The setting that holds when the schedule was set, which the first backup is counted from.
pub const SINCE_SETTING: &str = "backup-since";

/// How often a backup is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Frequency {
    /// Never.
    #[default]
    Off,
    /// Every day.
    Daily,
    /// Once a week.
    Weekly,
}

/// The automatic backups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    /// How often.
    pub frequency: Frequency,
    /// The hour of the day, 0 to 23.
    pub hour: u8,
    /// The day of the week for weekly ones, 0 (Sunday) to 6.
    pub weekday: u8,
    /// How many scheduled backups are kept, 1 to 365.
    pub keep: u32,
    /// What they hold.
    pub parts: Vec<String>,
    /// Whether the server holds a key, so they are password protected. Not stored here: see [`KEY_SETTING`].
    #[serde(default, skip_serializing)]
    pub protected: bool,
}

impl Default for Schedule {
    fn default() -> Self {
        Schedule {
            frequency: Frequency::Off,
            hour: 3,
            weekday: 0,
            keep: 7,
            parts: parts::default_parts().iter().map(|s| (*s).into()).collect(),
            protected: false,
        }
    }
}

impl Schedule {
    /// Checks the numbers and the parts, and puts the parts in order.
    pub fn validate(mut self) -> Result<Schedule, Error> {
        if self.hour > 23 || self.weekday > 6 {
            return Err(Error::Failed("That isn't a time.".into()));
        }
        if !(1..=365).contains(&self.keep) {
            return Err(Error::Failed("Keep between 1 and 365 backups.".into()));
        }
        self.parts = parts::clean_parts(&self.parts)?.into_iter().map(Into::into).collect();
        Ok(self)
    }

    /// Whether this keeps fewer than `before` did, which removes backups at the next run, so a person confirms it.
    pub fn keeps_fewer_than(&self, before: &Schedule) -> bool {
        self.keep < before.keep
    }
}

/// Somewhere the schedule's settings are kept: the server's settings table.
pub trait Store: Send + Sync {
    /// A setting's value.
    fn get(&self, key: &str) -> Option<String>;
    /// Keeps a setting.
    fn set(&self, key: &str, value: &str) -> Result<(), Error>;
}

/// A change to the schedule, as the settings page and the command send it.
#[derive(Debug, Clone)]
pub struct Change {
    /// The new schedule.
    pub schedule: Schedule,
    /// A password that protects the scheduled backups: the key made from it is kept.
    pub password: Option<String>,
    /// Takes the password away, so they are plain again.
    pub clear_password: bool,
}

/// The schedule as kept. One that can't be read is the default, and the server goes on.
pub fn load(store: &dyn Store) -> Schedule {
    let mut s: Schedule = store.get(SCHEDULE_SETTING).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    s.protected = store.get(KEY_SETTING).is_some_and(|v| !v.is_empty());
    s
}

/// Keeps a change. When the schedule was set, or its times changed, that moment is what the first backup is counted
/// from, so one missed while the machine was off is caught up on. Returns the schedule as kept.
pub fn save(store: &dyn Store, change: Change, at: i64) -> Result<Schedule, Error> {
    let schedule = change.schedule.validate()?;
    let before = load(store);
    match change.password.as_deref() {
        Some(p) if !p.is_empty() => store.set(KEY_SETTING, &Key::derive(p)?.to_text())?,
        _ if change.clear_password => store.set(KEY_SETTING, "")?,
        _ => {}
    }
    let moved =
        before.frequency != schedule.frequency || before.hour != schedule.hour || before.weekday != schedule.weekday;
    if schedule.frequency != Frequency::Off && (moved || store.get(SINCE_SETTING).is_none_or(|v| v.is_empty())) {
        store.set(SINCE_SETTING, &at.to_string())?;
    }
    store.set(SCHEDULE_SETTING, &serde_json::to_string(&schedule).map_err(|e| Error::Failed(e.to_string()))?)?;
    Ok(load(store))
}

/// When the schedule next falls due, after `last` (or after `now` when there's been none), in seconds since 1970. `None`
/// when it is off. `utc_offset` is the seconds the local time is ahead of UTC: the hour and the weekday are the
/// person's own.
pub fn next_due(schedule: &Schedule, last: Option<i64>, now: i64, utc_offset: i32) -> Option<i64> {
    if schedule.frequency == Frequency::Off {
        return None;
    }
    let base = last.filter(|l| *l > 0).unwrap_or(now);
    let local = base + i64::from(utc_offset);
    let mut day = local.div_euclid(86_400);
    let hour = i64::from(schedule.hour) * 3600;
    loop {
        let at = day * 86_400 + hour;
        // 1970-01-01 was a Thursday; 0 is Sunday.
        let weekday = (day + 4).rem_euclid(7);
        if at > local && (schedule.frequency == Frequency::Daily || weekday == i64::from(schedule.weekday)) {
            return Some(at - i64::from(utc_offset));
        }
        day += 1;
    }
}

/// What one scheduled run made and removed.
#[derive(Debug)]
pub struct Ran {
    /// The new archive.
    pub path: PathBuf,
    /// Its manifest.
    pub manifest: Manifest,
    /// The older scheduled backups removed to keep only the newest few.
    pub pruned: Vec<String>,
}

/// Makes one scheduled backup, and then removes all but the newest few. Pruning follows only a backup that was made
/// whole: one that failed never takes the whole ones before it. `module_files` is what the modules said when they were
/// told of it.
pub fn run_once(
    folders: &Folders,
    schedule: &Schedule,
    key: Option<Key>,
    server_version: &str,
    module_files: Vec<ModuleFiles>,
    hooks: Hooks,
) -> Result<Ran, Error> {
    let (path, manifest) = create(Options {
        folders: Some(folders.clone()),
        parts: schedule.parts.clone(),
        key,
        server_version: server_version.into(),
        auto: true,
        module_files,
        hooks,
        ..Options::default()
    })?;
    let pruned = parts::prune(folders, schedule.keep as usize);
    Ok(Ran { path, manifest, pruned })
}

/// How the server shares its one backup slot with the schedule, and learns how a scheduled run went.
pub trait Jobs: Send + Sync {
    /// Takes the slot for a scheduled backup, with what reports its progress and lets it be stopped. `None` while
    /// something else holds it: the schedule looks again in ten minutes.
    fn begin(&self) -> Option<Hooks>;
    /// Tells the modules that a backup of these parts is about to be made, and gives what they said.
    fn prepare<'a>(&'a self, _parts: &'a [String]) -> Pin<Box<dyn Future<Output = Vec<ModuleFiles>> + Send + 'a>> {
        Box::pin(async { Vec::new() })
    }
    /// Hears that the backup it prepared for is over, and whether it worked.
    fn finished<'a>(&'a self, _parts: &'a [String], _worked: bool) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async {})
    }
    /// Gives the slot back, with how it went.
    fn end(&self, outcome: Result<&Ran, &Error>);

    /// Hears when scheduled backups begin to fail, with why, and when one worked again: once each, not at every try.
    fn failing(&self, _why: Option<&str>) {}
}

/// Keeps how a scheduled backup went, and says so when that changed.
fn went(store: &dyn Store, jobs: &dyn Jobs, error: Option<&str>) {
    let failed_before = store.get(LAST_ERROR_SETTING).is_some_and(|e| !e.is_empty());
    let _ = store.set(LAST_ERROR_SETTING, error.unwrap_or_default());
    if error.is_some() != failed_before {
        jobs.failing(error);
    }
}

/// Runs the schedule for as long as it is awaited. It sleeps until a backup is due; `poke` wakes it when the schedule
/// changes, and with no schedule on it sleeps until then, doing nothing. `folders` says where, `offset` gives the local
/// time's distance from UTC when asked. A failed backup is tried again in an hour, and said in the log and in
/// [`LAST_ERROR_SETTING`].
pub async fn serve(
    store: Arc<dyn Store>,
    folders: impl Fn() -> Folders + Send + Sync + 'static,
    server_version: String,
    poke: Arc<Notify>,
    offset: impl Fn() -> i32 + Send + Sync + 'static,
    jobs: Arc<dyn Jobs>,
) {
    let folders = Arc::new(folders);
    loop {
        let schedule = load(store.as_ref());
        let mut last = store.get(LAST_SETTING).and_then(|v| v.parse::<i64>().ok()).filter(|n| *n > 0);
        // Before its first backup a schedule is counted from when it was set, not from now: counted from now, every
        // start put the first one off to the next time round.
        if schedule.frequency != Frequency::Off && last.is_none() {
            match store.get(SINCE_SETTING).and_then(|v| v.parse::<i64>().ok()).filter(|n| *n > 0) {
                Some(since) => last = Some(since),
                None => {
                    let _ = store.set(SINCE_SETTING, &now().to_string());
                }
            }
        }
        let wait =
            next_due(&schedule, last, now(), offset()).map(|due| Duration::from_secs((due - now()).max(60) as u64));
        let sleep = async {
            match wait {
                Some(d) => tokio::time::sleep(d).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = poke.notified() => continue,
            () = sleep => {}
        }
        let key = store.get(KEY_SETTING).and_then(|t| Key::from_text(&t));
        if schedule.protected && key.is_none() {
            tracing::warn!("the backup key can't be read, so no scheduled backup was made");
            went(store.as_ref(), jobs.as_ref(), Some("The saved password can't be read. Set it again."));
            let _ = store.set(LAST_SETTING, &now().to_string());
            continue;
        }
        let Some(hooks) = jobs.begin() else {
            // Something else is running: look again soon.
            tokio::select! {
                () = poke.notified() => {}
                () = tokio::time::sleep(Duration::from_secs(600)) => {}
            }
            continue;
        };
        let (f, version, plan) = (folders(), server_version.clone(), schedule.clone());
        let told = jobs.prepare(&schedule.parts).await;
        let made = tokio::task::spawn_blocking(move || run_once(&f, &plan, key, &version, told, hooks)).await;
        let made = made.unwrap_or_else(|error| {
            tracing::error!(%error, "a scheduled backup broke off");
            Err(Error::Failed("The scheduled backup broke off. The server's log has the details.".into()))
        });
        jobs.finished(&schedule.parts, made.is_ok()).await;
        jobs.end(made.as_ref());
        match made {
            Ok(ran) => {
                tracing::info!(file = %ran.path.display(), pruned = ran.pruned.len(), "a scheduled backup was made");
                let _ = store.set(LAST_SETTING, &now().to_string());
                went(store.as_ref(), jobs.as_ref(), None);
            }
            Err(error) => {
                tracing::warn!(%error, "a scheduled backup failed");
                went(store.as_ref(), jobs.as_ref(), Some(&error.to_string()));
                tokio::time::sleep(Duration::from_secs(3600)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, sync::Mutex};

    use super::*;

    fn at(day: i64, hour: i64) -> i64 {
        day * 86_400 + hour * 3600
    }

    #[test]
    fn the_next_backup_is_the_next_time_the_hour_comes_round() {
        let daily = Schedule { frequency: Frequency::Daily, hour: 3, ..Schedule::default() };
        // Day 10 is a Sunday-ish day; what matters is the hour.
        assert_eq!(next_due(&daily, None, at(10, 1), 0), Some(at(10, 3)));
        assert_eq!(next_due(&daily, None, at(10, 3), 0), Some(at(11, 3)));
        assert_eq!(next_due(&daily, None, at(10, 20), 0), Some(at(11, 3)));
        // Counted from the last one made, so one missed while the machine was off is due at once.
        assert_eq!(next_due(&daily, Some(at(5, 4)), at(10, 20), 0), Some(at(6, 3)));
        // The hour is the person's own.
        assert_eq!(next_due(&daily, None, at(10, 1), 3600), Some(at(10, 2)));
        assert_eq!(next_due(&Schedule::default(), None, 1, 0), None);
    }

    #[test]
    fn a_weekly_backup_waits_for_its_weekday() {
        // 1970-01-04 (day 3) was a Sunday.
        let weekly = |weekday| Schedule { frequency: Frequency::Weekly, hour: 3, weekday, ..Schedule::default() };
        assert_eq!(next_due(&weekly(0), None, at(3, 1), 0), Some(at(3, 3)));
        assert_eq!(next_due(&weekly(0), None, at(3, 5), 0), Some(at(10, 3)));
        assert_eq!(next_due(&weekly(3), None, at(3, 5), 0), Some(at(6, 3)));
    }

    #[test]
    fn the_numbers_are_checked() {
        let ok = Schedule::default();
        assert!(ok.clone().validate().is_ok());
        for bad in [
            Schedule { hour: 24, ..ok.clone() },
            Schedule { weekday: 7, ..ok.clone() },
            Schedule { keep: 0, ..ok.clone() },
            Schedule { keep: 366, ..ok.clone() },
            Schedule { parts: vec!["x".into()], ..ok.clone() },
            Schedule { parts: vec![], ..ok.clone() },
        ] {
            assert!(bad.validate().is_err());
        }
        assert!(Schedule { keep: 3, ..ok.clone() }.keeps_fewer_than(&ok));
    }

    #[derive(Default)]
    struct Map(Mutex<HashMap<String, String>>);

    impl Store for Map {
        fn get(&self, key: &str) -> Option<String> {
            self.0.lock().expect("lock").get(key).cloned()
        }

        fn set(&self, key: &str, value: &str) -> Result<(), Error> {
            self.0.lock().expect("lock").insert(key.into(), value.into());
            Ok(())
        }
    }

    #[test]
    fn a_change_keeps_the_schedule_and_the_key() {
        let store = Map::default();
        assert_eq!(load(&store), Schedule::default());
        let schedule = Schedule { frequency: Frequency::Weekly, hour: 5, weekday: 2, keep: 4, ..Schedule::default() };
        let kept = save(
            &store,
            Change { schedule: schedule.clone(), password: Some("long enough".into()), clear_password: false },
            99,
        )
        .expect("saved");
        assert!(kept.protected);
        assert_eq!(kept.keep, 4);
        assert_eq!(store.get(SINCE_SETTING).as_deref(), Some("99"));
        assert!(Key::from_text(&store.get(KEY_SETTING).expect("key")).is_some());
        // The same times again keep what the first backup is counted from.
        save(&store, Change { schedule: schedule.clone(), password: None, clear_password: false }, 500).expect("again");
        assert_eq!(store.get(SINCE_SETTING).as_deref(), Some("99"));
        assert!(
            !save(&store, Change { schedule, password: None, clear_password: true }, 600).expect("cleared").protected
        );
        assert!(
            save(
                &store,
                Change { schedule: Schedule::default(), password: Some("short".into()), clear_password: false },
                1
            )
            .is_err()
        );
    }
}
