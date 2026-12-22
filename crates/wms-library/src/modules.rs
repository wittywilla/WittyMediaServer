// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
//! What modules have to do with an item: which module's scan hook identified it, and the play route a module set.

use rusqlite::{OptionalExtension, params};

use crate::{Error, Library};

/// The module side of one item.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ItemModules {
    /// The module whose scan hook identified the item; `None` when the library or a provider did.
    pub identified_by: Option<String>,
    /// The play route a module set on the item; `None` when the server plays it.
    pub play_route: Option<String>,
}

/// A stretch of an item that has a meaning, such as its intro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    /// `intro`, `recap`, `credits` or `preview` (others are kept but not named).
    pub kind: String,
    /// Where it starts, milliseconds.
    pub start_ms: i64,
    /// Where it ends.
    pub end_ms: i64,
    /// Where it came from: `file`, `chapters`, `detected` or `manual`.
    pub source: String,
    /// Its name, when it has one.
    pub label: String,
    /// What the player does with it: `button`, `auto`, `mark`, or nothing for the way of its kind.
    pub action: String,
}

impl Library {
    /// The stored markers of an item, in order of time.
    pub async fn markers(&self, item: i64) -> Result<Vec<Marker>, Error> {
        self.db
            .read(move |c| {
                let mut q = c.prepare(
                    "SELECT kind, start_ms, end_ms, source, label, action FROM markers WHERE item_id = ? AND end_ms > start_ms
                     ORDER BY start_ms, kind",
                )?;
                let rows = q.query_map([item], |r| {
                    Ok(Marker {
                        kind: r.get(0)?,
                        start_ms: r.get(1)?,
                        end_ms: r.get(2)?,
                        source: r.get(3)?,
                        label: r.get(4)?,
                        action: r.get(5)?,
                    })
                })?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
    }

    /// Which module identified the item and its play route. `NotFound` when there is no such item.
    pub async fn item_modules(&self, item: i64) -> Result<ItemModules, Error> {
        self.db
            .read(move |c| {
                c.query_row("SELECT identified_by, play_route FROM items WHERE id = ?", [item], |r| {
                    Ok(ItemModules { identified_by: r.get(0)?, play_route: r.get(1)? })
                })
                .optional()?
                .ok_or(Error::NotFound)
            })
            .await
    }

    /// Records who identified the item: `Some(module)` when a scan hook's identification is used, `None` when the
    /// item is identified again by anything else. A new identifier also drops the play route the old one set.
    pub async fn set_identified_by(&self, item: i64, module: Option<String>) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                let n = tx.execute(
                    "UPDATE items SET play_route = CASE WHEN identified_by IS ?1 THEN play_route END, identified_by = ?1
                     WHERE id = ?2",
                    params![module, item],
                )?;
                if n == 0 { Err(Error::NotFound) } else { Ok(()) }
            })
            .await
    }

    /// Sets or clears the item's play route. Whether the module may set it is the caller's check.
    pub async fn set_play_route(&self, item: i64, route: Option<String>) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                let n = tx.execute("UPDATE items SET play_route = ?1 WHERE id = ?2", params![route, item])?;
                if n == 0 { Err(Error::NotFound) } else { Ok(()) }
            })
            .await
    }
}
