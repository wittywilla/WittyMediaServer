// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The work modules ask the server to do for them: what each module that is on declares, and when it's next due.

use std::{sync::PoisonError, time::Duration};

use jiff::{SignedDuration, Timestamp, civil::Time, tz::TimeZone};
use tokio::sync::watch;

use crate::Modules;

/// How long a module has been on before the first of its jobs runs, so that starting the server stays quick.
const SETTLE: SignedDuration = SignedDuration::from_mins(2);

/// The most often a job runs, whatever its module asks for.
const LEAST: Duration = Duration::from_secs(60);

/// A job of a module that is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleJob {
    /// The module.
    pub module: String,
    /// The module's name, for people.
    pub module_name: String,
    /// The job, as the module names it.
    pub id: String,
    /// What it does, for people.
    pub label: String,
    /// How long after one run the next begins.
    pub every: Option<Duration>,
    /// The time of day it runs at, on the server's clock.
    pub at: Option<Time>,
    /// Whether it runs once each time the module is turned on or the server starts.
    pub at_start: bool,
    /// Whether an administrator may start it.
    pub by_hand: bool,
    /// Since when the module has been on.
    pub since: Timestamp,
    /// When the first of its jobs may run.
    pub settled: Timestamp,
    /// When it runs again because the module was too busy for it, whatever else it waits for.
    pub again: Option<Timestamp>,
}

impl ModuleJob {
    /// When it's next due, given when it last began. `None`: only when someone starts it. One that was missed while
    /// the server was off is due soon after it starts.
    pub fn due(&self, last: Option<Timestamp>, zone: &TimeZone) -> Option<Timestamp> {
        let settled = self.settled;
        if let Some(again) = self.again {
            return Some(again.max(settled));
        }
        let at_start = (self.at_start && last.is_none_or(|last| last < self.since)).then_some(settled);
        let every = self.every.and_then(|every| match last {
            Some(last) => last.checked_add(SignedDuration::try_from(every.max(LEAST)).ok()?).ok(),
            None => Some(settled),
        });
        let at = self.at.and_then(|at| next_at(at, last.unwrap_or(self.since), zone));
        [at_start, every, at].into_iter().flatten().min().map(|due| due.max(settled))
    }
}

/// Now, in whole seconds, as the task list keeps when work began.
pub(crate) fn this_second() -> Timestamp {
    Timestamp::from_second(Timestamp::now().as_second()).unwrap_or_default()
}

/// The first time after `after` that the clock shows `at`.
fn next_at(at: Time, after: Timestamp, zone: &TimeZone) -> Option<Timestamp> {
    let day = after.to_zoned_datetime(zone.clone()).date();
    [Some(day), day.tomorrow().ok()]
        .into_iter()
        .flatten()
        .filter_map(|day| Some(day.to_datetime(at).to_zoned_datetime(zone.clone()).ok()?.timestamp()))
        .find(|time| *time > after)
}

impl Modules {
    /// The jobs of every module that is on.
    pub fn jobs(&self) -> Vec<ModuleJob> {
        let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
        let again = self.0.put_off.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let settle = if self.0.eager { SignedDuration::ZERO } else { SETTLE };
        let mut jobs: Vec<ModuleJob> = running
            .iter()
            .flat_map(|(id, m)| {
                let again = &again;
                m.manifest.extends.jobs.iter().map(move |j| ModuleJob {
                    again: again.get(&(id.clone(), j.id.clone())).copied(),
                    module: id.clone(),
                    module_name: m.manifest.name.clone(),
                    id: j.id.clone(),
                    label: j.label.clone(),
                    every: witty_manifest::duration(&j.every),
                    at: Time::strptime("%H:%M", &j.at).ok(),
                    at_start: j.at_start,
                    by_hand: j.by_hand,
                    since: m.since,
                    settled: m.since.checked_add(settle).unwrap_or(m.since),
                })
            })
            .collect();
        drop(running);
        jobs.sort_by(|a, b| (&a.module_name, &a.module, &a.id).cmp(&(&b.module_name, &b.module, &b.id)));
        jobs
    }

    /// Hears each time a module was turned on or off.
    pub fn turned(&self) -> watch::Receiver<()> {
        self.0.turned.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(text: &str) -> Timestamp {
        text.parse().expect("a time")
    }

    fn job(every: Option<u64>, at: Option<&str>, at_start: bool) -> ModuleJob {
        ModuleJob {
            module: "echo".into(),
            module_name: "Echo".into(),
            id: "tidy".into(),
            label: "Tidy up".into(),
            every: every.map(Duration::from_secs),
            at: at.map(|at| Time::strptime("%H:%M", at).expect("a time of day")),
            at_start,
            by_hand: true,
            since: time("2026-06-10T12:00:00Z"),
            settled: time("2026-06-10T12:02:00Z"),
            again: None,
        }
    }

    #[test]
    fn a_job_is_due_as_its_module_says() {
        let utc = TimeZone::UTC;
        let settled = Some(time("2026-06-10T12:02:00Z"));
        assert_eq!(job(None, None, false).due(None, &utc), None, "only by hand");

        let hourly = job(Some(3600), None, false);
        assert_eq!(hourly.due(None, &utc), settled, "it never ran");
        assert_eq!(hourly.due(Some(time("2026-06-10T12:30:00Z")), &utc), Some(time("2026-06-10T13:30:00Z")));
        assert_eq!(hourly.due(Some(time("2026-06-09T01:00:00Z")), &utc), settled, "missed while the server was off");
        let restless = job(Some(1), None, false).due(Some(time("2026-06-10T13:00:00Z")), &utc);
        assert_eq!(restless, Some(time("2026-06-10T13:01:00Z")), "at most once a minute");

        let once = job(None, None, true);
        assert_eq!(once.due(Some(time("2026-06-10T11:00:00Z")), &utc), settled, "not since it was turned on");
        assert_eq!(once.due(Some(time("2026-06-10T12:02:00Z")), &utc), None);

        let busy = ModuleJob { again: Some(time("2026-06-10T12:40:00Z")), ..hourly };
        assert_eq!(busy.due(Some(time("2026-06-10T12:30:00Z")), &utc), Some(time("2026-06-10T12:40:00Z")));
    }

    #[test]
    fn a_time_of_day_is_the_servers_own() {
        let nightly = job(None, Some("03:30"), false);
        assert_eq!(nightly.due(None, &TimeZone::UTC), Some(time("2026-06-11T03:30:00Z")));
        assert_eq!(nightly.due(Some(time("2026-06-11T03:30:00Z")), &TimeZone::UTC), Some(time("2026-06-12T03:30:00Z")));
        let two_hours_ahead = TimeZone::fixed(jiff::tz::offset(2));
        assert_eq!(nightly.due(None, &two_hours_ahead), Some(time("2026-06-11T01:30:00Z")));
        let missed = nightly.due(Some(time("2026-06-08T03:30:00Z")), &TimeZone::UTC);
        assert_eq!(missed, Some(time("2026-06-10T12:02:00Z")), "missed while the server was off");
        // Whichever comes first, when a job says more than one.
        let both = job(Some(3600), Some("12:45"), false);
        assert_eq!(both.due(Some(time("2026-06-10T12:30:00Z")), &TimeZone::UTC), Some(time("2026-06-10T12:45:00Z")));
    }
}
