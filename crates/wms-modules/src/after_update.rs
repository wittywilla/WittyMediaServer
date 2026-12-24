// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! After the server is updated to a new minor version, or goes between builds named by their date and numbered releases,
//! modules that are on may be made for the older one. They don't run, so only administrators can use the server until
//! each of those is updated, removed or kept off for now. A patch never asks for this, and neither does a new server. It
//! ends by itself once nothing needs a choice.

use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use rusqlite::{OptionalExtension, params};
use wms_update::{
    post_update::{LAST_RUN_LINE, LAST_RUN_VERSION, POST_UPDATE_FROM},
    version::{line_of, read, shown},
};

use crate::{Actor, Error, Modules, manage, manage::Managed};

/// The modules to keep off for now, as a JSON list of ids.
const KEPT_OFF: &str = "postUpdateKeptOff";
/// How long an answer of "it still waits" is good for, so that everyone asking doesn't mean everyone looking.
const LOOK_AGAIN: Duration = Duration::from_secs(3);

/// What can be done about a module made for the older version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Situation {
    /// A version made for this server is ready.
    NeedsUpdate,
    /// There is none yet.
    NotReady,
    /// Its makers took its version back.
    Withdrawn,
    /// Its store can't be reached, so nobody knows.
    Offline,
}

/// A module that is on and doesn't run on this server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The version installed.
    pub version: String,
    /// What can be done about it.
    pub situation: Situation,
    /// The version to update to.
    pub offer: Option<String>,
    /// A version that is here and waits, as it asks for more than was agreed to.
    pub pending: Option<String>,
    /// Why its makers took it back, or why its store can't be reached.
    pub why: Option<String>,
    /// Whether an administrator keeps it off for now. One with a version to update to asks again.
    pub kept_off: bool,
}

/// How things stand after an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    /// The version updated from, while only administrators can use the server.
    pub from: Option<String>,
    /// Every module that is on and doesn't run on this server.
    pub choices: Vec<Choice>,
}

impl Standing {
    /// The modules that still need a choice.
    pub fn left(&self) -> impl Iterator<Item = &Choice> {
        self.choices.iter().filter(|c| !c.kept_off)
    }
}

/// What the server remembers from one version to the next. Clones are the same one.
#[derive(Debug, Clone)]
pub struct AfterUpdate(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    modules: Modules,
    waiting: AtomicBool,
    looked: tokio::sync::Mutex<Option<Instant>>,
}

/// Whether modules made for the server `last` may not be for `now`: it is of a later release line, never a patch, and
/// never a step back. Going between a date and a number always counts, as nothing says which of the two is later.
/// `line` is the release line the last one was kept with, which a build named by its date doesn't say itself.
fn new_release(last: &str, line: Option<&str>, now: &str) -> bool {
    let Some((was, is)) = read(last).zip(read(now)) else { return false };
    if was.in_progress() != is.in_progress() {
        return true;
    }
    let was = if was.in_progress() { line.and_then(|l| l.parse().ok()) } else { line_of(last) };
    // When it isn't known it is looked at, which is over at once unless a module doesn't run.
    was != line_of(now) && was < line_of(now)
}

fn line_text(version: &str) -> String {
    line_of(version).map(|l| l.to_string()).unwrap_or_default()
}

impl AfterUpdate {
    /// Compares the version that last ran with this one, and remembers this one unless something waits.
    pub async fn look(modules: Modules) -> Result<AfterUpdate, Error> {
        let this = AfterUpdate(Arc::new(Inner {
            modules,
            waiting: AtomicBool::new(false),
            looked: tokio::sync::Mutex::default(),
        }));
        let now = this.version();
        let last = this.get(LAST_RUN_VERSION).await?;
        let line = this.get(LAST_RUN_LINE).await?;
        this.0.modules.follow_server(last.as_deref()).await?;
        let from = match this.get(POST_UPDATE_FROM).await?.filter(|v| !v.is_empty()) {
            Some(from) => Some(from),
            None => last.clone().filter(|last| new_release(last, line.as_deref(), now)),
        };
        match from {
            Some(from) => {
                this.set(vec![(POST_UPDATE_FROM, from.clone())]).await?;
                this.0.waiting.store(true, Ordering::Release);
                match this.standing().await {
                    Ok(standing) if standing.left().next().is_none() => this.conclude(&Actor::default()).await?,
                    Ok(_) => tracing::warn!(from, to = now, "modules need a choice before everyone can use the server"),
                    // Nobody knows whether one does: it is looked at again as soon as someone comes ([`Self::waits`]).
                    Err(error) => tracing::error!(%error, "what waits after the update couldn't be read"),
                }
            }
            None if last.as_deref() != Some(now) || line.as_deref() != Some(&line_text(now)) => {
                this.set(vec![(LAST_RUN_VERSION, now.to_owned()), (LAST_RUN_LINE, line_text(now))]).await?;
            }
            None => {}
        }
        Ok(this)
    }

    fn version(&self) -> &str {
        &self.0.modules.0.version
    }

    async fn get(&self, key: &'static str) -> Result<Option<String>, Error> {
        let read = self.0.modules.0.db.read(move |c| {
            let sql = "SELECT value FROM settings WHERE key = ?1";
            Ok::<_, Error>(c.query_row(sql, [key], |r| r.get(0)).optional()?)
        });
        read.await
    }

    async fn set(&self, values: Vec<(&'static str, String)>) -> Result<(), Error> {
        let write = self.0.modules.0.db.write(move |tx| {
            for (key, value) in values {
                let sql =
                    "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
                tx.execute(sql, params![key, value])?;
            }
            Ok::<_, Error>(())
        });
        write.await
    }

    async fn kept_off(&self) -> Result<BTreeSet<String>, Error> {
        let list = self.get(KEPT_OFF).await?;
        Ok(list.and_then(|l| serde_json::from_str(&l).ok()).unwrap_or_default())
    }

    /// Whether only administrators can use the server. Costs nothing once it's over.
    pub async fn waits(&self) -> bool {
        if !self.0.waiting.load(Ordering::Acquire) {
            return false;
        }
        let mut looked = self.0.looked.lock().await;
        if looked.is_some_and(|t| t.elapsed() < LOOK_AGAIN) {
            return self.0.waiting.load(Ordering::Acquire);
        }
        *looked = Some(Instant::now());
        // The last module may have been updated or removed anywhere: in the store, or by itself.
        match self.settle(&Actor::default()).await {
            Ok(standing) => standing.from.is_some(),
            Err(error) => {
                tracing::error!(%error, "what waits after the update couldn't be read");
                true
            }
        }
    }

    /// How things stand, as the stores said last.
    pub async fn standing(&self) -> Result<Standing, Error> {
        let m = &self.0.modules;
        let (kept_off, stores) = (self.kept_off().await?, m.stores().await?);
        let managed: std::collections::BTreeMap<_, _> = m.managed().await?.into_iter().collect();
        let mut choices = Vec::new();
        for i in m.list().await?.into_iter().filter(|i| i.enabled) {
            let Some(now) = managed.get(&i.id).filter(|now| now.needs_update || now.withdrawn.is_some()) else {
                continue;
            };
            let unreachable = stores.iter().filter(|s| s.enabled && now.store.as_ref().is_none_or(|id| *id == s.id));
            let unreachable = unreachable.filter_map(|s| s.problem.clone()).next();
            let (situation, why) = situation(now, unreachable);
            let offer = now.latest.clone();
            choices.push(Choice {
                kept_off: may_stay_off(situation) && kept_off.contains(&i.id),
                pending: now.pending.as_ref().map(|p| p.version.clone()),
                id: i.id,
                name: i.name,
                version: i.version,
                situation,
                offer,
                why,
            });
        }
        let from = if self.0.waiting.load(Ordering::Acquire) { self.get(POST_UPDATE_FROM).await? } else { None };
        Ok(Standing { from: from.filter(|v| !v.is_empty()), choices })
    }

    /// Lets everyone in when nothing needs a choice any more, and says how things stand.
    async fn settle(&self, by: &Actor) -> Result<Standing, Error> {
        let now = self.standing().await?;
        if now.from.is_none() || now.left().next().is_some() {
            return Ok(now);
        }
        self.conclude(by).await?;
        Ok(Standing { from: None, ..now })
    }

    async fn conclude(&self, by: &Actor) -> Result<(), Error> {
        let (now, by) = (self.version().to_owned(), by.clone());
        let kept =
            [(LAST_RUN_VERSION, now.clone()), (LAST_RUN_LINE, line_text(&now)), (POST_UPDATE_FROM, String::new())];
        self.set(kept.into()).await?;
        // Two may get here at once; one of them says so.
        if !self.0.waiting.swap(false, Ordering::AcqRel) {
            return Ok(());
        }
        tracing::info!(version = now, "everyone can use the server after its update");
        let (inner, version) = (&self.0.modules.0, now.clone());
        let admins = inner.db.write(move |tx| {
            manage::note(tx, "", "ready", Some(&version), &by, None)?;
            Ok::<_, Error>(crate::administrators(tx)?)
        });
        let mut note =
            wms_notify::Note::new(wms_notify::Kind::Server, format!("The server is ready on {}", shown(&now)));
        note.body = "Every module has had its choice after the update. Everyone can use the server again.".into();
        if let Err(error) = inner.notes.send(&admins.await?, note, &format!("after-update:{now}")).await {
            tracing::warn!(%error, "administrators couldn't be told that the server is ready");
        }
        Ok(())
    }

    /// Looks at the stores again, then lets everyone in when nothing needs a choice. What is left says what does.
    pub async fn finish(&self, by: &Actor) -> Result<Standing, Error> {
        if self.0.waiting.load(Ordering::Acquire) {
            self.0.modules.check().await?;
        }
        self.settle(by).await
    }

    /// The choice a module needs, or that it needs none.
    async fn choice(&self, id: &str) -> Result<Choice, Error> {
        let found = self.standing().await?.choices.into_iter().find(|c| c.id == id);
        found.ok_or_else(|| Error::Invalid("This module doesn't need a choice.".into()))
    }

    /// Leaves a module off that has no version for this server yet. It keeps everything it has, and runs again once it's
    /// updated.
    pub async fn keep_off(&self, id: &str, by: &Actor) -> Result<Standing, Error> {
        let c = self.choice(id).await?;
        if !may_stay_off(c.situation) {
            return Err(Error::Invalid(format!("There's something to do about {}: update it or remove it.", c.name)));
        }
        let mut off = self.kept_off().await?;
        off.insert(c.id.clone());
        self.set(vec![(KEPT_OFF, serde_json::to_string(&off).unwrap_or_else(|_| "[]".into()))]).await?;
        let actor = by.clone();
        let write = self.0.modules.0.db.write(move |tx| manage::note(tx, &c.id, "kept-off", None, &actor, None));
        write.await?;
        self.settle(by).await
    }

    /// Removes a module that needs a choice, and keeps its data. Libraries that need it don't stop this, as nobody could
    /// get to them: it answers which ones wait for it to come back.
    pub async fn remove(&self, id: &str, by: &Actor) -> Result<Vec<String>, Error> {
        self.choice(id).await?;
        let waiting = self.0.modules.remove_needed(id, by).await?;
        self.settle(by).await?;
        Ok(waiting)
    }
}

fn may_stay_off(s: Situation) -> bool {
    matches!(s, Situation::NotReady | Situation::Offline)
}

fn situation(now: &Managed, unreachable: Option<String>) -> (Situation, Option<String>) {
    match (&now.withdrawn, &now.latest, unreachable) {
        (Some(why), ..) => (Situation::Withdrawn, Some(why.clone())),
        (None, Some(_), _) => (Situation::NeedsUpdate, None),
        (None, None, _) if now.pending.is_some() => (Situation::NeedsUpdate, None),
        (None, None, Some(why)) => (Situation::Offline, Some(why)),
        (None, None, None) => (Situation::NotReady, None),
    }
}

#[cfg(test)]
mod tests {
    use super::new_release;

    #[test]
    fn only_a_new_release_line_or_kind_of_build_asks_for_choices() {
        for (last, now, asks) in [
            ("0.10.0", "0.11.0", true),
            ("0.10.0-alpha", "0.11.0-alpha.2", true),
            ("0.10.4", "1.0.0", true),
            ("0.10.0", "0.10.7", false),
            ("0.10.0-alpha", "0.10.0", false),
            ("0.11.0", "0.10.9", false),
            ("dev", "0.11.0", false),
        ] {
            assert_eq!(new_release(last, None, now), asks, "{last} to {now}");
        }
        // What a build named by its date leads to is kept beside it, and this source's is what the new one has.
        let line = wms_update::version::LINE;
        for (last, line, now, asks) in [
            ("2026.12.22-testing.1", line, "0.10.0-alpha", true),
            ("0.10.0-alpha", line, "2026.12.22-testing.1", true),
            ("2026.12.21-testing.1", line, "2026.12.22-testing.1", false),
            ("2026.12.21-testing.1", line, "2026.12.22-nightly.1", false),
            ("2026.12.21-testing.1", "0.9", "2026.12.22-testing.1", true),
            ("2026.12.21-testing.1", "", "2026.12.22-testing.1", true),
        ] {
            assert_eq!(new_release(last, Some(line), now), asks, "{last} of {line} to {now}");
        }
    }
}
