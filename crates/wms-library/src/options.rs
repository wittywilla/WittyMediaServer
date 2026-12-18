// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A library's switches (read-only, NFO files of others), and taking a title whose file has gone out of the library.

use wms_db::rusqlite::{OptionalExtension, params};

use crate::{Error, Library};

/// The switches the settings page changes, read from the library's options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LibrarySwitches {
    /// Nothing is ever written into its folders.
    pub read_only: bool,
    /// NFO files this server did not write are used (on unless turned off).
    pub read_nfo: bool,
}

impl Library {
    /// A library's switches. `NotFound` for a library that isn't there.
    pub async fn switches(&self, library: i64) -> Result<LibrarySwitches, Error> {
        self.db
            .read(move |c| {
                c.query_row("SELECT 1 FROM libraries WHERE id = ?1", [library], |_| Ok(()))
                    .optional()?
                    .ok_or(Error::NotFound)?;
                let text: Option<String> = c
                    .query_row("SELECT options FROM library_options WHERE library_id = ?1", [library], |r| r.get(0))
                    .optional()?;
                let json: serde_json::Value =
                    text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(serde_json::Value::Null);
                let flag = |k: &str, default: bool| json.get(k).and_then(serde_json::Value::as_bool).unwrap_or(default);
                Ok(LibrarySwitches { read_only: flag("readOnly", false), read_nfo: flag("readNfo", true) })
            })
            .await
    }

    /// Turns one switch of a library on or off (`"readOnly"` or `"readNfo"`).
    pub async fn set_switch(&self, library: i64, key: &'static str, on: bool) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                tx.query_row("SELECT 1 FROM libraries WHERE id = ?1", [library], |_| Ok(()))
                    .optional()?
                    .ok_or(Error::NotFound)?;
                tx.execute("INSERT OR IGNORE INTO library_options (library_id) VALUES (?1)", [library])?;
                let text: String =
                    tx.query_row("SELECT options FROM library_options WHERE library_id = ?1", [library], |r| r.get(0))?;
                let mut json: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|_| serde_json::json!({}));
                if !json.is_object() {
                    json = serde_json::json!({});
                }
                json[key] = serde_json::Value::Bool(on);
                tx.execute(
                    "UPDATE library_options SET options = ?2 WHERE library_id = ?1",
                    params![library, json.to_string()],
                )?;
                Ok(())
            })
            .await
    }

    /// Takes a title whose file has gone out of the library, with its history (a show with its seasons and episodes).
    /// False when its file is still there, which leaves it alone; `NotFound` for one that is not there at all.
    pub async fn forget_title(&self, id: i64) -> Result<bool, Error> {
        let removed = self
            .db
            .write(move |tx| {
                let (kind, missing, library): (String, i64, i64) = tx
                    .query_row("SELECT kind, missing, library_id FROM items WHERE id = ?1", [id], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })
                    .optional()?
                    .ok_or(Error::NotFound)?;
                // A show is gone when it and all its episodes are.
                let still_there: bool = if kind == "show" {
                    missing == 0
                        || tx.query_row(
                            "SELECT EXISTS (SELECT 1 FROM items e WHERE e.missing = 0 AND e.kind = 'episode'
                               AND e.parent_id IN (SELECT id FROM items WHERE parent_id = ?1))",
                            [id],
                            |r| r.get(0),
                        )?
                } else {
                    missing == 0
                };
                if still_there {
                    return Ok::<_, Error>(None);
                }
                tx.execute(
                    "DELETE FROM items_search WHERE rowid IN (SELECT id FROM items WHERE id = ?1 OR parent_id = ?1
                              OR parent_id IN (SELECT id FROM items WHERE parent_id = ?1))",
                    [id],
                )?;
                tx.execute("DELETE FROM items WHERE id = ?1", [id])?;
                Ok(Some(library))
            })
            .await?;
        if let Some(library) = removed {
            self.core.tell(wms_core::Change::Items { library });
        }
        Ok(removed.is_some())
    }

    /// Shows every problem the health page was told to leave alone.
    pub async fn health_bring_back_all(&self) -> Result<(), Error> {
        self.db
            .write(|tx| {
                tx.execute("DELETE FROM health_aside", [])?;
                Ok(())
            })
            .await
    }
}
