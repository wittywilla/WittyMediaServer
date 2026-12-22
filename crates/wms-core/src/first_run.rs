// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! First-run setup: which step it is on, whether it is finished, and what became of the setup steps modules declare.
//!
//! First run is finished once an administrator says so. A server with accounts and no record of first run at all was
//! set up without one (an account made another way, or data from before first run was recorded), and counts as
//! finished: nobody who can sign in is sent through setup again.
//!
//! Until it is finished only administrators can sign in, to finish it, and no device can ask to be let in with a code:
//! an app never opens on a server that is half set up.

use std::collections::BTreeMap;

use wms_db::rusqlite::{Connection, OptionalExtension, params};
use wms_update::{
    post_update::{LAST_RUN_LINE, LAST_RUN_VERSION, POST_UPDATE_FROM},
    version::line_of,
};

use crate::{Change, Core, Error, accounts, now};

/// `0` while first run goes on, `1` once it is finished.
const DONE: &str = "setupDone";
/// The step first run is on.
const STEP: &str = "setupStep";
/// The steps done, with commas between them.
const STEPS_DONE: &str = "setupSteps";
/// The server version first run was finished on.
const FINISHED_ON: &str = "setupVersion";
/// When the first-run notice was acknowledged.
const NOTICE: &str = "noticeAcknowledged";
/// Before a module's setup step: `moduleStep/<module>/<step>`.
const MODULE_STEP: &str = "moduleStep/";

fn get(c: &Connection, key: &str) -> Result<Option<String>, Error> {
    let mut query = c.prepare_cached("SELECT value FROM settings WHERE key = ?1")?;
    Ok(query.query_row([key], |r| r.get(0)).optional()?)
}

fn set(c: &Connection, key: &str, value: &str) -> Result<(), Error> {
    let sql = "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
    c.execute(sql, params![key, value])?;
    Ok(())
}

/// Records that first run has started, in the write that makes the first account.
pub(crate) fn begun(c: &Connection) -> Result<(), Error> {
    set(c, DONE, "0")
}

/// A step of first-run setup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupStep {
    /// Hello, and the notice.
    Welcome,
    /// The first account.
    Account,
    /// Which modules to use.
    Modules,
    /// The libraries.
    Media,
    /// How the server looks.
    Look,
    /// All done.
    Ready,
}

impl SetupStep {
    /// Every step, in order.
    pub const ALL: [SetupStep; 6] = [
        SetupStep::Welcome,
        SetupStep::Account,
        SetupStep::Modules,
        SetupStep::Media,
        SetupStep::Look,
        SetupStep::Ready,
    ];

    fn word(self) -> &'static str {
        match self {
            SetupStep::Welcome => "welcome",
            SetupStep::Account => "account",
            SetupStep::Modules => "modules",
            SetupStep::Media => "media",
            SetupStep::Look => "look",
            SetupStep::Ready => "ready",
        }
    }

    fn read(word: &str) -> Option<SetupStep> {
        SetupStep::ALL.into_iter().find(|s| s.word() == word)
    }
}

/// Where first-run setup is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstRun {
    /// Whether it is finished.
    pub complete: bool,
    /// The step it is on.
    pub step: SetupStep,
    /// The steps done, in order.
    pub done: Vec<SetupStep>,
}

/// Whether first run is finished.
pub(crate) fn complete(c: &Connection) -> Result<bool, Error> {
    Ok(!accounts::none(c)? && get(c, DONE)?.as_deref() != Some("0"))
}

fn read(c: &Connection) -> Result<FirstRun, Error> {
    if complete(c)? {
        return Ok(FirstRun { complete: true, step: SetupStep::Ready, done: SetupStep::ALL.into() });
    }
    let step = get(c, STEP)?.and_then(|w| SetupStep::read(&w)).unwrap_or(SetupStep::Welcome);
    let done = get(c, STEPS_DONE)?.unwrap_or_default();
    Ok(FirstRun { complete: false, step, done: done.split(&[','][..]).filter_map(SetupStep::read).collect() })
}

/// What became of a module's setup step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcome {
    /// Put off.
    Later,
    /// Gone through.
    Done,
}

impl Core {
    /// Where first-run setup is.
    pub async fn first_run(&self) -> Result<FirstRun, Error> {
        self.inner.db.read(read).await
    }

    /// Saves the step first run is on and the steps done. Who may ask is for the caller to check.
    pub async fn save_first_run(&self, step: SetupStep, done: Vec<SetupStep>) -> Result<FirstRun, Error> {
        let write = self.inner.db.write(move |tx| {
            if complete(tx)? {
                return Err(Error::Conflict("Setup is already finished."));
            }
            let done: Vec<_> = SetupStep::ALL.into_iter().filter(|s| done.contains(s)).map(SetupStep::word).collect();
            set(tx, STEP, step.word())?;
            set(tx, STEPS_DONE, &done.join(","))?;
            read(tx)
        });
        write.await
    }

    /// Finishes first run on this server version, which the next update is measured from. Once finished, asking
    /// again changes nothing.
    pub async fn finish_first_run(&self, version: &'static str) -> Result<FirstRun, Error> {
        let write = self.inner.db.write(move |tx| {
            let changed = !complete(tx)?;
            if changed {
                set(tx, DONE, "1")?;
                set(tx, FINISHED_ON, version)?;
                set(tx, LAST_RUN_VERSION, version)?;
                set(tx, LAST_RUN_LINE, &line_of(version).map(|l| l.to_string()).unwrap_or_default())?;
                set(tx, POST_UPDATE_FROM, "")?;
            }
            Ok::<_, Error>((changed, read(tx)?))
        });
        let (changed, state) = write.await?;
        if changed {
            tracing::info!(version, "first-run setup finished");
            self.tell(Change::Server);
        }
        Ok(state)
    }

    /// Records that the first-run notice was acknowledged.
    pub async fn acknowledge_notice(&self) -> Result<(), Error> {
        self.inner.db.write(|tx| set(tx, NOTICE, &now().to_string())).await
    }

    /// What became of each module setup step that was decided: by module and step, the outcome and the version of
    /// the step it was for.
    pub async fn module_steps(&self) -> Result<BTreeMap<(String, String), (StepOutcome, u32)>, Error> {
        let read = self.inner.db.read(|c| {
            let mut query = c.prepare("SELECT key, value FROM settings WHERE key >= ?1 AND key < ?2")?;
            // `0` is the character after `/`.
            let rows = query
                .query_map([MODULE_STEP, "moduleStep0"], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            let mut found = BTreeMap::new();
            for row in rows {
                let (key, value) = row?;
                let Some((module, step)) = key.strip_prefix(MODULE_STEP).and_then(|k| k.split_once('/')) else {
                    continue;
                };
                let outcome = match value.split_once(':') {
                    Some(("done", v)) => v.parse().ok().map(|v| (StepOutcome::Done, v)),
                    Some(("later", v)) => v.parse().ok().map(|v| (StepOutcome::Later, v)),
                    _ => None,
                };
                if let Some(outcome) = outcome {
                    found.insert((module.to_owned(), step.to_owned()), outcome);
                }
            }
            Ok::<_, Error>(found)
        });
        read.await
    }

    /// Records what became of a module's setup step. The caller has checked that the module declares it.
    pub async fn set_module_step(
        &self,
        module: &str,
        step: &str,
        version: u32,
        outcome: StepOutcome,
    ) -> Result<(), Error> {
        let key = format!("{MODULE_STEP}{module}/{step}");
        let word = match outcome {
            StepOutcome::Later => "later",
            StepOutcome::Done => "done",
        };
        let value = format!("{word}:{version}");
        self.inner.db.write(move |tx| set(tx, &key, &value)).await?;
        self.tell(Change::Server);
        Ok(())
    }
}
