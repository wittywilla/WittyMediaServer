// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules show on the server's Tasks page while they do it (`putActivity`). An activity goes when the module
//! takes it away, and when the process that set it stops, however it stops. The server draws them
//! ([`Server::activity`](crate::Server::activity)); here is whose each is.

use crate::{Inner, State, host::Call, wakes::key_fits};
use std::{
    collections::HashMap,
    sync::{MutexGuard, PoisonError},
};
use witty_api::{Problem, host::ActivityPut};

/// The most activities a module may show at once.
pub const MOST_ACTIVITIES: usize = 16;

/// The process that shows each activity, by the module and the activity's key.
pub(crate) type Shown = HashMap<(String, String), String>;

impl Inner {
    fn shown(&self) -> MutexGuard<'_, Shown> {
        self.activities.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `putActivity`.
    pub(crate) async fn put_activity(&self, c: &Call, key: String, b: ActivityPut) -> Result<(), Problem> {
        key_fits(&key)?;
        if !(1..=100).contains(&b.title.chars().count()) {
            return Err(Problem::mismatch("title is 1 to 100 characters"));
        }
        if b.progress.is_some_and(|p| !(0.0..=1.0).contains(&p)) {
            return Err(Problem::mismatch("progress is 0 to 1"));
        }
        if b.detail.as_ref().is_some_and(|d| d.chars().count() > 200) {
            return Err(Problem::mismatch("detail is at most 200 characters"));
        }
        let server = self.server().await?;
        let mut shown = self.shown();
        // Looked at while the list is held: a process that stops from here on takes the activity away with it.
        if !self.process_lives(&c.module, &c.process) {
            return Err(Problem::new(503, "WM5004", "The module is off", format!("{} has stopped", c.process)));
        }
        let at = (c.module.clone(), key);
        if !shown.contains_key(&at) && shown.keys().filter(|(m, _)| *m == c.module).count() >= MOST_ACTIVITIES {
            let why = format!("the module may have at most {MOST_ACTIVITIES} activities on the Tasks page");
            return Err(Problem::new(409, "WM4023", "Too many activities", why).fix("Remove one first."));
        }
        server.activity(&at.0, &at.1, Some(b));
        shown.insert(at, c.process.clone());
        Ok(())
    }

    /// `deleteActivity`. One that isn't there is gone already.
    pub(crate) fn delete_activity(&self, c: &Call, key: String) {
        let mut shown = self.shown();
        let at = (c.module.clone(), key);
        if shown.remove(&at).is_some()
            && let Some(server) = self.server.get()
        {
            server.activity(&at.0, &at.1, None);
        }
    }

    /// Takes away what a process that stopped was showing. When it crashed, `crashed` says how, and what it was doing
    /// is kept as failed.
    pub(crate) fn end_activities(&self, module: &str, process: &str, crashed: Option<&str>) {
        let mut shown = self.shown();
        shown.retain(|(m, key), p| {
            let gone = m == module && p == process;
            if let Some(server) = self.server.get().filter(|_| gone) {
                match crashed {
                    Some(why) => server.activity_failed(m, key, why),
                    None => server.activity(m, key, None),
                }
            }
            !gone
        });
    }

    pub(crate) fn process_lives(&self, module: &str, process: &str) -> bool {
        let all = self.running.read().unwrap_or_else(PoisonError::into_inner);
        let state = all.get(module).and_then(|m| m.processes.get(process)).map(|p| p.state());
        matches!(state, Some(State::Starting | State::Running))
    }
}
