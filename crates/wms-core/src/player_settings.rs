// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A profile's player and music settings. What they hold is WittyScreens' business, as JSON the caller checked.

use wms_db::rusqlite::{OptionalExtension, params};

use crate::{Core, Error, Role, Viewer, events::Change};

/// A guest's account is whoever is visiting, so it keeps nothing.
fn may_keep(viewer: &Viewer) -> Result<(), Error> {
    if viewer.account.role == Role::Guest {
        return Err(Error::NotAllowed("A guest can't keep player settings."));
    }
    Ok(())
}

impl Core {
    /// This person's settings as they're kept, or `None` when nothing is changed.
    pub async fn player_settings(&self, viewer: &Viewer) -> Result<Option<String>, Error> {
        let account = viewer.account.id;
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT value FROM player_settings WHERE account_id = ?1";
            c.query_row(sql, [account], |r| r.get::<_, String>(0)).optional().map_err(Error::from)
        });
        read.await
    }

    /// Keeps settings the caller checked in place of this person's, or with `None` goes back to the defaults.
    pub async fn keep_player_settings(&self, viewer: &Viewer, value: Option<String>) -> Result<(), Error> {
        may_keep(viewer)?;
        let account = viewer.account.id;
        let write = self.inner.db.write(move |tx| {
            match value {
                Some(value) => tx.execute(
                    "INSERT INTO player_settings (account_id, value) VALUES (?1, ?2)
                     ON CONFLICT (account_id) DO UPDATE SET value = ?2",
                    params![account, value],
                )?,
                None => tx.execute("DELETE FROM player_settings WHERE account_id = ?1", [account])?,
            };
            Ok::<_, Error>(())
        });
        write.await?;
        self.tell(Change::Me(account));
        Ok(())
    }
}
