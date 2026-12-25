// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! "Get special features for new titles by itself", a choice of each library, off until an administrator turns it on:
//! which titles are still to be searched, what has been searched, and how much may be queued. The searching is the
//! server's (`wms-http`).
//!
//! Kept among the library's options as `{"by": account, "after": title}`: only titles added after it was turned on are
//! new, and they are searched in the name of the administrator who turned it on.

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::specials::only_admins;
use crate::{Error, Library, now};

pub(crate) const KEY: &str = "autoSpecials";
/// The kinds of library that hold movies or series.
const KINDS: [&str; 4] = ["movies", "shows", "anime", "discs"];
/// The most downloads the server asked for by itself that are unfinished at once.
const MOST_WAITING: i64 = 10;
/// Beyond this many entries in the queue it adds none, so that there is always room for a person's own.
const MOST_IN_QUEUE: i64 = 100;
/// How many finished ones of its own stay in the queue.
const KEPT_DONE: i64 = 20;
/// A title whose details are still being looked up is waited for, but not longer than this.
const WAITED_FOR: i64 = 24 * 60 * 60;

/// A title to search special features for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoTitle {
    /// The movie or series.
    pub id: i64,
    /// The administrator in whose name it is done.
    pub by: i64,
    /// Its name.
    pub title: String,
    /// Its year. A match is only sure with one.
    pub year: i64,
}

fn options(c: &Connection, library: i64) -> Result<serde_json::Value, Error> {
    let text: Option<String> =
        c.query_row("SELECT options FROM library_options WHERE library_id = ?1", [library], |r| r.get(0)).optional()?;
    let json = text.and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    Ok(json.filter(serde_json::Value::is_object).unwrap_or_else(|| serde_json::json!({})))
}

/// Whether a library has it turned on.
pub(crate) fn is_on(c: &Connection, library: i64) -> Result<bool, Error> {
    Ok(options(c, library)?.get(KEY).is_some_and(serde_json::Value::is_object))
}

impl Library {
    /// Turns it on or off for a library. Turning it off also takes out what it had queued and not begun; the numbers
    /// of those are answered, so that what had arrived of them can be removed.
    pub async fn set_auto_specials(&self, viewer: &Viewer, library: i64, on: bool) -> Result<Vec<i64>, Error> {
        only_admins(viewer)?;
        let by = viewer.account.id;
        self.db
            .write(move |tx| {
                let kind: String = tx
                    .query_row("SELECT kind FROM libraries WHERE id = ?1", [library], |r| r.get(0))
                    .optional()?
                    .ok_or(Error::NotFound)?;
                if on && !KINDS.contains(&kind.as_str()) {
                    return Err(Error::Conflict("Only a library of movies or series can do this.".into()));
                }
                let mut json = options(tx, library)?;
                if on {
                    // Turned on again while on, it stays as it was.
                    if !json.get(KEY).is_some_and(serde_json::Value::is_object) {
                        let after: i64 = tx.query_row("SELECT coalesce(max(id), 0) FROM items", [], |r| r.get(0))?;
                        json[KEY] = serde_json::json!({ "by": by, "after": after });
                    }
                } else if let Some(map) = json.as_object_mut() {
                    map.remove(KEY);
                }
                tx.execute("INSERT OR IGNORE INTO library_options (library_id) VALUES (?1)", [library])?;
                tx.execute(
                    "UPDATE library_options SET options = ?2 WHERE library_id = ?1",
                    params![library, json.to_string()],
                )?;
                if on {
                    return Ok(Vec::new());
                }
                let mut q = tx.prepare(
                    "DELETE FROM special_downloads WHERE automatic = 1 AND state = 'waiting'
                       AND item_id IN (SELECT id FROM items WHERE library_id = ?1) RETURNING id",
                )?;
                let gone = q.query_map([library], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
                Ok(gone)
            })
            .await
    }

    /// The next title after `after` that is still to be searched: a movie or series added since its library turned this
    /// on, with a year, no special features yet, nothing of it in the queue, and never searched before.
    pub async fn next_auto_special(&self, after: i64) -> Result<Option<AutoTitle>, Error> {
        let waited = now() - WAITED_FOR;
        self.db
            .read(move |c| {
                let sql = "
                    SELECT i.id, json_extract(o.options, '$.autoSpecials.by'), i.title, i.year
                    FROM items i JOIN library_options o ON o.library_id = i.library_id
                    WHERE i.id > ?1 AND i.id > json_extract(o.options, '$.autoSpecials.after')
                      AND i.kind IN ('movie', 'show') AND i.parent_id IS NULL AND i.missing = 0 AND i.hidden = 0
                      AND i.year IS NOT NULL AND (i.describe = 0 OR i.added_at <= ?2)
                      AND NOT EXISTS (SELECT 1 FROM item_links l WHERE l.item_id = i.id)
                      AND NOT EXISTS (SELECT 1 FROM special_searches s WHERE s.item_id = i.id)
                      AND NOT EXISTS (
                        WITH tree (id) AS (
                          SELECT i.id
                          UNION ALL SELECT s.id FROM items s WHERE s.parent_id = i.id
                          UNION ALL SELECT e.id FROM items s JOIN items e ON e.parent_id = s.id WHERE s.parent_id = i.id)
                        SELECT 1 FROM tree WHERE
                          EXISTS (SELECT 1 FROM item_links l WHERE l.main_id = tree.id AND l.link = 'extra')
                          OR EXISTS (SELECT 1 FROM items x WHERE x.parent_id = tree.id AND x.kind = 'extra')
                          OR EXISTS (SELECT 1 FROM special_downloads d WHERE d.item_id = tree.id))
                    ORDER BY i.id LIMIT 1";
                let found = c.query_row(sql, params![after, waited], |r| {
                    Ok(AutoTitle { id: r.get(0)?, by: r.get(1)?, title: r.get(2)?, year: r.get(3)? })
                });
                Ok::<_, Error>(found.optional()?)
            })
            .await
    }

    /// Remembers that a title was searched, so that it isn't again.
    pub async fn note_special_search(&self, item: i64) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                tx.execute(
                    "INSERT OR IGNORE INTO special_searches (item_id, searched_at) VALUES (?1, ?2)",
                    params![item, now()],
                )?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// How many more downloads may be queued without anybody asking. Its older finished ones leave the queue here.
    pub async fn auto_special_room(&self) -> Result<usize, Error> {
        self.db
            .write(|tx| {
                tx.execute(
                    "DELETE FROM special_downloads WHERE automatic = 1 AND state = 'done' AND id NOT IN (
                       SELECT id FROM special_downloads WHERE automatic = 1 AND state = 'done'
                       ORDER BY id DESC LIMIT ?1)",
                    [KEPT_DONE],
                )?;
                let sql =
                    "SELECT count(*), coalesce(sum(automatic = 1 AND state IN ('waiting', 'running', 'paused')), 0)
                    FROM special_downloads";
                let (all, waiting): (i64, i64) = tx.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?)))?;
                let room = (MOST_WAITING - waiting).min(MOST_IN_QUEUE - all).max(0);
                Ok::<_, Error>(usize::try_from(room).unwrap_or(0))
            })
            .await
    }
}
