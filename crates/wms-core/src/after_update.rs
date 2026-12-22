// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server remembers for the setup after an update: whether it waits, the version updated from, and the
//! modules kept turned off.

use std::collections::BTreeSet;

use wms_update::post_update::{LAST_RUN_VERSION, POST_UPDATE_FROM, POST_UPDATE_KEPT_OFF, needs_post_update};

use crate::{
    Change, Core, Error,
    first_run::{complete, get, set},
};

impl Core {
    /// The version updated from while the setup after an update waits, noticing an update that just happened. Only a
    /// new minor version waits (0.9 to 0.10); a patch, a step back and a server still in first run don't. A server
    /// with no record of the version it last ran has nothing to compare, so it records this one.
    pub async fn post_update_from(&self, version: &'static str) -> Result<Option<String>, Error> {
        let look = |c: &wms_db::rusqlite::Connection| {
            let from = get(c, POST_UPDATE_FROM)?.filter(|v| !v.is_empty());
            Ok::<_, Error>((complete(c)?, from, get(c, LAST_RUN_VERSION)?))
        };
        let (done, from, last) = self.inner.db.read(look).await?;
        if !done || from.is_some() || last.as_deref() == Some(version) {
            return Ok(from);
        }
        let write = self.inner.db.write(move |tx| {
            // Looked at again inside the write: two may have got this far at once.
            if let Some(from) = get(tx, POST_UPDATE_FROM)?.filter(|v| !v.is_empty()) {
                return Ok(Some(from));
            }
            let last = get(tx, LAST_RUN_VERSION)?;
            if needs_post_update(last.as_deref(), version) {
                set(tx, POST_UPDATE_FROM, last.as_deref().unwrap_or_default())?;
                return Ok::<_, Error>(last);
            }
            set(tx, LAST_RUN_VERSION, version)?;
            Ok(None)
        });
        let from = write.await?;
        if let Some(from) = &from {
            tracing::info!(from, to = version, "the setup after an update waits for an administrator");
        }
        Ok(from)
    }

    /// Ends the setup after an update when `left` modules still need a choice is none. `false` when it can't end.
    /// With nothing waiting there is nothing to do.
    pub async fn finish_post_update(&self, version: &'static str, left: usize) -> Result<bool, Error> {
        if self.post_update_from(version).await?.is_none() {
            return Ok(true);
        }
        if left > 0 {
            return Ok(false);
        }
        let write = self.inner.db.write(move |tx| {
            set(tx, LAST_RUN_VERSION, version)?;
            set(tx, POST_UPDATE_FROM, "")
        });
        write.await?;
        self.tell(Change::Server);
        Ok(true)
    }

    /// The modules an administrator chose to keep turned off.
    pub async fn kept_off(&self) -> Result<BTreeSet<String>, Error> {
        self.inner.db.read(read_kept_off).await
    }

    /// Adds a module to those kept turned off, or takes it away.
    pub async fn keep_off(&self, module: &str, kept: bool) -> Result<(), Error> {
        let module = module.to_owned();
        let write = self.inner.db.write(move |tx| {
            let mut all = read_kept_off(tx)?;
            if kept {
                all.insert(module);
            } else {
                all.remove(&module);
            }
            let json = serde_json::to_string(&all).map_err(|e| Error::Kept(e.to_string()))?;
            set(tx, POST_UPDATE_KEPT_OFF, &json)
        });
        write.await?;
        self.tell(Change::Server);
        Ok(())
    }
}

fn read_kept_off(c: &wms_db::rusqlite::Connection) -> Result<BTreeSet<String>, Error> {
    Ok(get(c, POST_UPDATE_KEPT_OFF)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
}
