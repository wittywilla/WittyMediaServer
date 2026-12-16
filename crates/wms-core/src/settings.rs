// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Core, Error, clean_name, events::Change};

const SERVER_NAME: &str = "server-name";
const ADULTS_MANAGE_KIDS: &str = "adults-manage-kids";

/// The server's settings. What it must know before it opens the database is in its config file instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The name its owner gave it.
    pub server_name: String,
    /// Whether adults without limits look after kids' accounts, or only administrators do.
    pub adults_manage_kids: bool,
}

/// Settings to change. What's `None` stays.
#[derive(Debug, Clone, Default)]
pub struct SettingsChange {
    /// See [`Settings::server_name`].
    pub server_name: Option<String>,
    /// See [`Settings::adults_manage_kids`].
    pub adults_manage_kids: Option<bool>,
}

fn get(c: &Connection, key: &str) -> Result<Option<String>, Error> {
    let mut query = c.prepare_cached("SELECT value FROM settings WHERE key = ?1")?;
    Ok(query.query_row([key], |r| r.get(0)).optional()?)
}

fn set(c: &Connection, key: &str, value: &str) -> Result<(), Error> {
    let sql = "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
    c.execute(sql, params![key, value])?;
    Ok(())
}

impl Settings {
    pub(crate) fn read(c: &Connection) -> Result<Settings, Error> {
        Ok(Settings {
            server_name: get(c, SERVER_NAME)?.unwrap_or_else(|| "WittyMediaServer".into()),
            adults_manage_kids: get(c, ADULTS_MANAGE_KIDS)?.is_none_or(|v| v == "true"),
        })
    }
}

impl Core {
    /// Every setting.
    pub async fn settings(&self) -> Result<Settings, Error> {
        self.inner.db.read(Settings::read).await
    }

    /// Changes all of these settings, or none when one can't be used.
    pub async fn change_settings(&self, change: SettingsChange) -> Result<Settings, Error> {
        let write = self.inner.db.write(move |tx| {
            if let Some(name) = change.server_name {
                set(tx, SERVER_NAME, &clean_name(&name, "/serverName")?)?;
            }
            if let Some(yes) = change.adults_manage_kids {
                set(tx, ADULTS_MANAGE_KIDS, if yes { "true" } else { "false" })?;
            }
            Settings::read(tx)
        });
        let settings = write.await?;
        self.tell(Change::Server);
        Ok(settings)
    }
}
