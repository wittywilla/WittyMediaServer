// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Wakes: the times modules asked to be started at (`putWake`). They are kept in the database, and one task sleeps
//! until the next one is due. One that came due while the server or the module was off fires when it starts.

use crate::{Inner, data::Failed, host::Call};
use jiff::Timestamp;
use rusqlite::params;
use serde_json::json;
use std::{
    collections::HashSet,
    sync::{Arc, PoisonError, Weak},
    time::Duration,
};
use tokio::sync::Notify;
use witty_api::{
    Problem,
    host::{WakePut, events::WAKE_DUE},
};

/// The most wakes a module may have.
pub const MOST_WAKES: i64 = 64;

/// How far ahead a wake may be, in seconds: 366 days.
const FURTHEST: i64 = 366 * 86_400;

/// The longest the timer sleeps at once while a wake is set, so that a change of the computer's clock, or a sleep of
/// the computer itself, is noticed. With no wake set it sleeps until one is.
const LONGEST: Duration = Duration::from_secs(300);

/// A wake that is due.
#[derive(Debug, Clone)]
struct Due {
    module: String,
    key: String,
    at: i64,
    process: String,
}

/// Checks a key of a wake or an activity: 1 to 64 characters of a-z, 0-9 and -.
pub(crate) fn key_fits(key: &str) -> Result<(), Problem> {
    let plain = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-';
    if (1..=64).contains(&key.len()) && key.bytes().all(plain) {
        Ok(())
    } else {
        Err(Problem::mismatch("key is 1 to 64 characters of a-z, 0-9 and -"))
    }
}

impl Inner {
    /// `putWake`.
    pub(crate) async fn put_wake(&self, c: &Call, key: String, b: WakePut) -> Result<(), Problem> {
        key_fits(&key)?;
        let now = Timestamp::now().as_second();
        if b.at <= now || b.at > now + FURTHEST {
            let why = "at is a time after now and at most 366 days ahead, in seconds since 1970";
            return Err(Problem::mismatch(why));
        }
        let process = b.process.unwrap_or_default();
        let known = |i: &Self| {
            let all = i.running.read().unwrap_or_else(PoisonError::into_inner);
            all.get(&c.module).is_some_and(|m| m.processes.contains_key(&process))
        };
        if !process.is_empty() && !known(self) {
            let why = format!("the module has no process {process:?}");
            return Err(Problem::new(400, "WM1005", "Unknown process", why)
                .fix("Name one of the module's processes, or leave process out for the main one."));
        }
        let (module, at) = (c.module.clone(), b.at);
        let write = move |tx: &rusqlite::Transaction<'_>| -> Result<(), Failed> {
            let sql = "SELECT count(*) FROM module_wakes WHERE module = ?1 AND key <> ?2";
            if tx.query_row(sql, [&module, &key], |r| r.get::<_, i64>(0))? >= MOST_WAKES {
                let why = format!("the module may have at most {MOST_WAKES} wakes");
                return Err(Failed::Said(Problem::new(409, "WM4022", "Too many wakes", why).fix("Remove one first.")));
            }
            tx.execute(
                "INSERT INTO module_wakes (module, key, at, process) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (module, key) DO UPDATE SET at = excluded.at, process = excluded.process",
                params![module, key, at, process],
            )?;
            Ok(())
        };
        self.db.write(write).await?;
        self.bell.notify_one();
        Ok(())
    }

    /// `deleteWake`.
    pub(crate) async fn delete_wake(&self, c: &Call, key: String) -> Result<(), Problem> {
        let module = c.module.clone();
        let write = move |tx: &rusqlite::Transaction<'_>| -> Result<(), Failed> {
            match tx.execute("DELETE FROM module_wakes WHERE module = ?1 AND key = ?2", [&module, &key])? {
                0 => {
                    let why = format!("there is no wake {key:?}");
                    Err(Failed::Said(Problem::new(404, "WM4001", "It isn't there", why)))
                }
                _ => Ok(()),
            }
        };
        Ok(self.db.write(write).await?)
    }

    /// When the next wake of a module that is on is due.
    async fn next_wake(&self) -> Result<Option<i64>, crate::Error> {
        let on = self.on();
        let read = move |db: &rusqlite::Connection| -> Result<Option<i64>, crate::Error> {
            let mut q = db.prepare_cached("SELECT module, min(at) FROM module_wakes GROUP BY module")?;
            let all = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?;
            let all = all.collect::<Result<Vec<(String, i64)>, _>>()?;
            Ok(all.into_iter().filter(|(m, _)| on.contains(m)).map(|(_, at)| at).min())
        };
        self.db.read(read).await
    }

    /// The modules that are on.
    fn on(&self) -> HashSet<String> {
        self.running.read().unwrap_or_else(PoisonError::into_inner).keys().cloned().collect()
    }

    /// Fires what is due at `now`. The event is kept in the module's outbox before the wake goes, so a crash between
    /// the two tells the module twice rather than never.
    async fn fire_wakes(&self, now: i64) -> Result<(), crate::Error> {
        let on = self.on();
        let read = move |db: &rusqlite::Connection| -> Result<Vec<Due>, crate::Error> {
            let sql = "SELECT module, key, at, process FROM module_wakes WHERE at <= ?1 ORDER BY at, module, key";
            let mut q = db.prepare_cached(sql)?;
            let one = |r: &rusqlite::Row<'_>| {
                Ok(Due { module: r.get(0)?, key: r.get(1)?, at: r.get(2)?, process: r.get(3)? })
            };
            let all = q.query_map([now], one)?.collect::<Result<Vec<Due>, _>>()?;
            Ok(all.into_iter().filter(|d| on.contains(&d.module)).collect())
        };
        let due = self.db.read(read).await?;
        for d in &due {
            self.tell(&d.module, WAKE_DUE, json!({ "key": d.key, "at": d.at }));
            self.wake_process(d);
        }
        self.db
            .write(move |tx| {
                for d in due {
                    // One the module has set again meanwhile stays.
                    let sql = "DELETE FROM module_wakes WHERE module = ?1 AND key = ?2 AND at = ?3";
                    tx.execute(sql, params![d.module, d.key, d.at])?;
                }
                Ok::<_, crate::Error>(())
            })
            .await
    }

    /// Starts the process a wake names, without waiting for it: another module's wake may be due too.
    fn wake_process(&self, d: &Due) {
        let m = self.running.read().unwrap_or_else(PoisonError::into_inner).get(&d.module).cloned();
        let Some(m) = m else { return };
        let name = if d.process.is_empty() { m.manifest.main().unwrap_or("main") } else { &d.process };
        let Some(p) = m.processes.get(name).cloned() else {
            tracing::warn!(module = d.module, process = name, key = d.key, "a wake names a process that isn't there");
            return;
        };
        let (module, key) = (d.module.clone(), d.key.clone());
        tokio::spawn(async move {
            if let Err(problem) = p.acquire().await.map(drop) {
                tracing::warn!(module, key, %problem, "a wake couldn't start its module");
            }
        });
    }
}

/// Fires every module's wakes when their time comes. `bell` rings when a wake is set or a module starts.
pub(crate) async fn timer(modules: Weak<Inner>, bell: Arc<Notify>) {
    loop {
        let Some(m) = modules.upgrade() else { return };
        let now = Timestamp::now().as_second();
        let next = match m.next_wake().await {
            Ok(Some(at)) if at <= now => m.fire_wakes(now).await.map(|()| Some(now)),
            other => other,
        };
        drop(m);
        let wait = match next {
            // Fired: the next one may be due as well.
            Ok(Some(at)) if at <= now => continue,
            Ok(Some(at)) => Duration::from_secs(at.abs_diff(now)).min(LONGEST),
            Ok(None) => {
                bell.notified().await;
                continue;
            }
            Err(error) => {
                tracing::error!(%error, "the modules' wakes can't be read");
                LONGEST
            }
        };
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = bell.notified() => {}
        }
    }
}
