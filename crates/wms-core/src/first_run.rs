// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What became of the setup steps modules declare.

use std::collections::BTreeMap;

use wms_db::rusqlite::{Connection, params};

use crate::{Change, Core, Error};

/// Before a module's setup step: `moduleStep/<module>/<step>`.
const MODULE_STEP: &str = "moduleStep/";

fn set(c: &Connection, key: &str, value: &str) -> Result<(), Error> {
    let sql = "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
    c.execute(sql, params![key, value])?;
    Ok(())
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
