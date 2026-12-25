// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What happened to a title's details, for undo (LIB-047). Each change keeps the title as it was; undo puts the last
//! one back, one step at a time.

use wms_db::rusqlite::{Connection, OptionalExtension, params};

use super::credits;
use super::store::{self, Snapshot, Title};
use crate::{Error, now};

/// How many steps of history a title keeps.
pub(crate) const KEEP: i64 = 30;

/// A batch name, one per action that touches many titles at once.
pub(crate) fn new_batch() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    format!("{:x}-{:x}", now(), N.fetch_add(1, Ordering::Relaxed))
}

/// The title as it is now, to remember before changing it.
pub(crate) fn snapshot(c: &Connection, t: &Title) -> Result<Snapshot, Error> {
    Ok(Snapshot {
        state: t.state.clone(),
        runtime_ms: t.runtime_ms,
        ids: t.ids.clone(),
        credits: credits::credits_of(c, t.id)?,
    })
}

/// Remembers a title as it was.
pub(crate) fn remember(
    c: &Connection,
    t: &Title,
    batch: &str,
    action: &str,
    account: Option<i64>,
) -> Result<(), Error> {
    let snap = snapshot(c, t)?;
    write(c, t.id, batch, action, account, &serde_json::to_string(&snap).unwrap_or_default())
}

/// Adds a step to a title's history, and lets go of the oldest.
pub(crate) fn write(
    c: &Connection,
    item: i64,
    batch: &str,
    action: &str,
    account: Option<i64>,
    before: &str,
) -> Result<(), Error> {
    c.execute(
        "INSERT INTO item_history (item_id, batch, action, account_id, before, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![item, batch, action, account, before, now()],
    )?;
    c.execute(
        "DELETE FROM item_history WHERE item_id = ?1 AND id NOT IN
           (SELECT id FROM item_history WHERE item_id = ?1 ORDER BY id DESC LIMIT ?2)",
        params![item, KEEP],
    )?;
    Ok(())
}

/// Puts a snapshot back on a title.
pub(crate) fn restore(c: &Connection, t: &mut Title, snap: Snapshot, country: &str) -> Result<(), Error> {
    t.state = snap.state;
    t.runtime_ms = snap.runtime_ms;
    t.ids = snap.ids;
    store::save(c, t, country)?;
    credits::restore(c, t.id, &snap.credits)?;
    crate::search::index(c, t.id)?;
    Ok(())
}

/// Undoes the last change to a title that was not undone. Returns what it was (`None` when there is nothing to undo).
pub(crate) fn undo_last(c: &Connection, id: i64, country: &str) -> Result<Option<String>, Error> {
    let row: Option<(i64, String, String)> = c
        .query_row(
            "SELECT id, action, before FROM item_history WHERE item_id = ?1 AND undone = 0 ORDER BY id DESC LIMIT 1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((hid, action, before)) = row else { return Ok(None) };
    let snap: Snapshot =
        serde_json::from_str(&before).map_err(|_| Error::invalid("history", "That step can't be read any more."))?;
    let mut t = store::load(c, id)?;
    restore(c, &mut t, snap, country)?;
    c.execute("UPDATE item_history SET undone = 1 WHERE id = ?1", [hid])?;
    Ok(Some(action))
}
