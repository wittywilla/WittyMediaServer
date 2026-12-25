// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Books somebody read aloud: the sound, and when each page turned. Whoever read it keeps it to themselves or lets
//! everyone hear it who may open the book. Everything here goes through the viewer's own look at the book first.

use std::collections::HashSet;

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension as _, Row, params};

use crate::{Error, Library, items};

/// The most one account keeps of one book, and the most page turns in one.
const MOST: i64 = 50;
const MOST_TURNS: usize = 5_000;
/// The longest name of one.
const MOST_NAME: usize = 100;
/// One whose sound never came is forgotten after a day.
const UNSENT: i64 = 24 * 60 * 60;

/// A page turning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turn {
    /// When, in the sound.
    pub at_ms: i64,
    /// Where the book is then: the reader's own number, as progress has it.
    pub position_ms: i64,
}

/// A book read aloud.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadAloud {
    /// Its number.
    pub id: i64,
    /// What it is called, such as who reads.
    pub name: String,
    /// Whether the viewer made it.
    pub mine: bool,
    /// Whether everyone who may open the book hears it.
    pub for_everyone: bool,
    /// The sound's file name. Empty until it was sent.
    pub file: String,
    /// How long it is.
    pub duration_ms: i64,
    /// When the pages turn, in order.
    pub turns: Vec<Turn>,
    /// When it was made.
    pub created_at: i64,
}

/// What can be said of one. What isn't given stays.
#[derive(Debug, Clone, Default)]
pub struct ReadAloudChange {
    /// What it is called.
    pub name: Option<String>,
    /// Whether everyone who may open the book hears it.
    pub for_everyone: Option<bool>,
    /// When the pages turn.
    pub turns: Option<Vec<Turn>>,
}

impl ReadAloudChange {
    fn checked(mut self) -> Result<ReadAloudChange, Error> {
        if let Some(name) = &mut self.name {
            *name = name.trim().to_owned();
            if name.is_empty() || name.chars().count() > MOST_NAME || name.chars().any(char::is_control) {
                return Err(Error::invalid("/name", "A name is 1 to 100 characters."));
            }
        }
        if let Some(turns) = &self.turns {
            if turns.len() > MOST_TURNS {
                return Err(Error::invalid("/turns", "That is more page turns than one can hold."));
            }
            let sound = turns.iter().all(|t| t.at_ms >= 0 && t.position_ms >= 0);
            if !sound || turns.windows(2).any(|t| t[0].at_ms > t[1].at_ms) {
                return Err(Error::invalid("/turns", "Page turns go in the order they are heard."));
            }
        }
        Ok(self)
    }
}

const COLUMNS: &str = "id, name, account_id, for_everyone, file, duration_ms, turns, created_at";

fn read(r: &Row<'_>, me: i64) -> wms_db::rusqlite::Result<ReadAloud> {
    let turns: Vec<(i64, i64)> = serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default();
    Ok(ReadAloud {
        id: r.get(0)?,
        name: r.get(1)?,
        mine: r.get::<_, Option<i64>>(2)? == Some(me),
        for_everyone: r.get(3)?,
        file: r.get(4)?,
        duration_ms: r.get(5)?,
        turns: turns.into_iter().map(|(at_ms, position_ms)| Turn { at_ms, position_ms }).collect(),
        created_at: r.get(7)?,
    })
}

fn written(turns: &[Turn]) -> String {
    let pairs: Vec<(i64, i64)> = turns.iter().map(|t| (t.at_ms, t.position_ms)).collect();
    serde_json::to_string(&pairs).unwrap_or_else(|_| "[]".into())
}

/// The book, when the viewer may open it.
fn book(c: &Connection, viewer: &Viewer, item: i64) -> Result<(), Error> {
    if items::get(c, viewer, item)?.kind.readable() { Ok(()) } else { Err(Error::NotFound) }
}

/// One the viewer may hear. Another's own is as good as none, and one without its sound is only its maker's.
fn one(c: &Connection, viewer: &Viewer, item: i64, id: i64) -> Result<ReadAloud, Error> {
    book(c, viewer, item)?;
    let me = viewer.account.id;
    let sql = format!("SELECT {COLUMNS} FROM read_alouds WHERE id = ?1 AND item_id = ?2");
    let found = c.query_row(&sql, [id, item], |r| read(r, me)).optional()?;
    found.filter(|a| a.mine || (a.for_everyone && !a.file.is_empty())).ok_or(Error::NotFound)
}

impl Library {
    /// What the viewer can hear of a book, their own first, then the newest.
    pub async fn read_alouds(&self, viewer: &Viewer, item: i64) -> Result<Vec<ReadAloud>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                book(c, &viewer, item)?;
                let me = viewer.account.id;
                let sql = format!(
                    "SELECT {COLUMNS} FROM read_alouds
                     WHERE item_id = ?1 AND (account_id IS ?2 OR (for_everyone = 1 AND file != ''))
                     ORDER BY account_id IS ?2 DESC, created_at DESC, id DESC"
                );
                let mut stmt = c.prepare_cached(&sql)?;
                let found = stmt.query_map([item, me], |r| read(r, me))?.collect::<Result<_, _>>()?;
                Ok::<_, Error>(found)
            })
            .await
    }

    /// One the viewer may hear.
    pub async fn read_aloud(&self, viewer: &Viewer, item: i64, id: i64) -> Result<ReadAloud, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| one(c, &viewer, item, id)).await
    }

    /// Begins one, whose sound is sent next.
    pub async fn begin_read_aloud(
        &self,
        viewer: &Viewer,
        item: i64,
        said: ReadAloudChange,
    ) -> Result<ReadAloud, Error> {
        let (viewer, said) = (viewer.clone(), said.checked()?);
        let now = crate::now();
        self.db
            .write(move |tx| {
                book(tx, &viewer, item)?;
                let me = viewer.account.id;
                let sql = "SELECT count(*) FROM read_alouds WHERE account_id = ?1 AND item_id = ?2";
                if tx.query_row(sql, [me, item], |r| r.get::<_, i64>(0))? >= MOST {
                    return Err(Error::Conflict("You have read this book aloud as often as it can keep.".into()));
                }
                tx.execute(
                    "INSERT INTO read_alouds (item_id, account_id, name, for_everyone, turns, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        item,
                        me,
                        said.name.unwrap_or_else(|| viewer.account.name.chars().take(MOST_NAME).collect()),
                        said.for_everyone.unwrap_or(false),
                        written(&said.turns.unwrap_or_default()),
                        now
                    ],
                )?;
                one(tx, &viewer, item, tx.last_insert_rowid())
            })
            .await
    }

    /// Changes one of the viewer's own.
    pub async fn change_read_aloud(
        &self,
        viewer: &Viewer,
        item: i64,
        id: i64,
        said: ReadAloudChange,
    ) -> Result<ReadAloud, Error> {
        let (viewer, said) = (viewer.clone(), said.checked()?);
        self.db
            .write(move |tx| {
                if !one(tx, &viewer, item, id)?.mine {
                    return Err(Error::NotFound);
                }
                tx.execute(
                    "UPDATE read_alouds SET name = coalesce(?2, name), for_everyone = coalesce(?3, for_everyone),
                       turns = coalesce(?4, turns) WHERE id = ?1",
                    params![id, said.name, said.for_everyone, said.turns.as_deref().map(written)],
                )?;
                one(tx, &viewer, item, id)
            })
            .await
    }

    /// Gives one of the viewer's own its sound. One that has it keeps it.
    pub async fn keep_read_aloud(
        &self,
        viewer: &Viewer,
        item: i64,
        id: i64,
        file: String,
        duration_ms: i64,
    ) -> Result<ReadAloud, Error> {
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                let found = one(tx, &viewer, item, id)?;
                if !found.mine {
                    return Err(Error::NotFound);
                }
                if !found.file.is_empty() {
                    return Err(Error::Conflict("Its sound is here already.".into()));
                }
                tx.execute(
                    "UPDATE read_alouds SET file = ?2, duration_ms = ?3 WHERE id = ?1",
                    params![id, file, duration_ms.max(0)],
                )?;
                one(tx, &viewer, item, id)
            })
            .await
    }

    /// Forgets one: the viewer's own, or any that everyone hears for an administrator. The name of its file.
    pub async fn forget_read_aloud(&self, viewer: &Viewer, item: i64, id: i64) -> Result<String, Error> {
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                let found = one(tx, &viewer, item, id)?;
                if !found.mine && !viewer.is_admin() {
                    return Err(Error::NotFound);
                }
                tx.execute("DELETE FROM read_alouds WHERE id = ?1", [id])?;
                Ok(found.file)
            })
            .await
    }

    /// The files that are still wanted, after forgetting what nobody can hear any more: those begun and never sent, and
    /// those somebody kept to themselves whose account is gone.
    pub async fn read_aloud_files(&self) -> Result<HashSet<String>, Error> {
        let before = crate::now() - UNSENT;
        self.db
            .write(move |tx| {
                tx.execute(
                    "DELETE FROM read_alouds
                     WHERE (file = '' AND created_at < ?1) OR (account_id IS NULL AND for_everyone = 0)",
                    [before],
                )?;
                let mut stmt = tx.prepare("SELECT file FROM read_alouds WHERE file != ''")?;
                let files = stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
                Ok::<_, Error>(files)
            })
            .await
    }
}
