// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The lyrics tables. The SQL of lyrics lives here.

use std::time::SystemTime;

use wms_db::Db;
use wms_db::rusqlite::{OptionalExtension, params};

use crate::Error;

/// This crate's steps from no tables to the newest. A released step never changes.
const STEPS: &[&str] = &[include_str!("../migrations/0001_lyrics.sql")];

/// The lyrics area of the database. It refers to the library's items, so it comes after the library's area.
pub fn area() -> wms_db::Area {
    wms_db::Area::new("lyrics", STEPS)
}

pub(crate) fn now() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Kept lyrics: a correction, or a lookup's answer.
#[derive(Debug, Clone)]
pub(crate) struct Kept {
    pub text: String,
    pub instrumental: bool,
    pub provider: Option<String>,
    pub at: i64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Table {
    Overrides,
    Cache,
}

impl Table {
    fn read(self) -> &'static str {
        match self {
            Table::Overrides => {
                "SELECT text, instrumental, provider, saved_at FROM lyrics_overrides WHERE item_id = ?1"
            }
            Table::Cache => "SELECT text, instrumental, provider, fetched_at FROM lyrics_cache WHERE item_id = ?1",
        }
    }
}

pub(crate) async fn kept(db: &Db, table: Table, item: i64) -> Result<Option<Kept>, Error> {
    db.read(move |c| {
        c.query_row(table.read(), [item], |r| {
            Ok(Kept { text: r.get(0)?, instrumental: r.get(1)?, provider: r.get(2)?, at: r.get(3)? })
        })
        .optional()
        .map_err(Error::from)
    })
    .await
}

pub(crate) async fn save_override(db: &Db, item: i64, kept: Kept, by: i64) -> Result<(), Error> {
    db.write(move |t| {
        t.execute(
            "INSERT OR REPLACE INTO lyrics_overrides (item_id, text, instrumental, provider, saved_by, saved_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![item, kept.text, kept.instrumental, kept.provider, by, kept.at],
        )?;
        Ok(())
    })
    .await
}

pub(crate) async fn save_cache(db: &Db, item: i64, kept: Kept) -> Result<(), Error> {
    db.write(move |t| {
        t.execute(
            "INSERT OR REPLACE INTO lyrics_cache (item_id, provider, text, instrumental, fetched_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![item, kept.provider, kept.text, kept.instrumental, kept.at],
        )?;
        Ok(())
    })
    .await
}

pub(crate) async fn forget(db: &Db, item: i64) -> Result<(), Error> {
    db.write(move |t| {
        t.execute("DELETE FROM lyrics_overrides WHERE item_id = ?1", [item])?;
        t.execute("DELETE FROM lyrics_cache WHERE item_id = ?1", [item])?;
        t.execute("DELETE FROM lyrics_timing WHERE item_id = ?1", [item])?;
        Ok(())
    })
    .await
}

pub(crate) async fn clear_cache(db: &Db) -> Result<(), Error> {
    db.write(|t| {
        t.execute("DELETE FROM lyrics_cache", [])?;
        Ok(())
    })
    .await
}

/// A person's own offset and the shared one.
pub(crate) async fn offsets(db: &Db, account: i64, item: i64) -> Result<(Option<i64>, Option<i64>), Error> {
    db.read(move |c| {
        let own = c
            .query_row(
                "SELECT offset_ms FROM lyrics_offsets WHERE account_id = ?1 AND item_id = ?2",
                [account, item],
                |r| r.get(0),
            )
            .optional()?;
        let shared = c
            .query_row("SELECT offset_ms FROM lyrics_shared_offsets WHERE item_id = ?1", [item], |r| r.get(0))
            .optional()?;
        Ok::<_, Error>((own, shared))
    })
    .await
}

pub(crate) async fn set_offset(db: &Db, account: i64, item: i64, offset_ms: Option<i64>) -> Result<(), Error> {
    db.write(move |t| {
        match offset_ms {
            Some(ms) => t.execute(
                "INSERT OR REPLACE INTO lyrics_offsets (account_id, item_id, offset_ms) VALUES (?1, ?2, ?3)",
                [account, item, ms],
            )?,
            None => t.execute("DELETE FROM lyrics_offsets WHERE account_id = ?1 AND item_id = ?2", [account, item])?,
        };
        Ok(())
    })
    .await
}

pub(crate) async fn set_shared_offset(db: &Db, item: i64, offset_ms: Option<i64>) -> Result<(), Error> {
    db.write(move |t| {
        match offset_ms {
            Some(ms) => t.execute(
                "INSERT OR REPLACE INTO lyrics_shared_offsets (item_id, offset_ms) VALUES (?1, ?2)",
                [item, ms],
            )?,
            None => t.execute("DELETE FROM lyrics_shared_offsets WHERE item_id = ?1", [item])?,
        };
        Ok(())
    })
    .await
}

/// The offset listening found for these lines, if it has listened to them this way.
pub(crate) async fn timing(db: &Db, item: i64, version: i64, key: String) -> Result<Option<i64>, Error> {
    db.read(move |c| {
        c.query_row(
            "SELECT offset_ms FROM lyrics_timing WHERE item_id = ?1 AND version = ?2 AND lines_key = ?3",
            params![item, version, key],
            |r| r.get(0),
        )
        .optional()
        .map_err(Error::from)
    })
    .await
}

pub(crate) async fn save_timing(
    db: &Db,
    item: i64,
    version: i64,
    key: String,
    offset_ms: i64,
    sure: f64,
) -> Result<(), Error> {
    db.write(move |t| {
        t.execute(
            "INSERT OR REPLACE INTO lyrics_timing (item_id, version, lines_key, offset_ms, sure, listened_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![item, version, key, offset_ms, sure, now()],
        )?;
        Ok::<_, Error>(())
    })
    .await
}

/// The offset listening last found for an item, whichever lines it was for.
pub(crate) async fn last_timing(db: &Db, item: i64, version: i64) -> Result<Option<i64>, Error> {
    db.read(move |c| {
        c.query_row("SELECT offset_ms FROM lyrics_timing WHERE item_id = ?1 AND version = ?2", [item, version], |r| {
            r.get(0)
        })
        .optional()
        .map_err(Error::from)
    })
    .await
}
