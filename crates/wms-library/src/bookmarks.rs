// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The places each account marked in its books and comics. Everything is by account and by a book the viewer may see:
//! another's bookmark is as good as none.

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, params};

use crate::{Error, Library, items};

/// The most bookmarks one account keeps in one book.
const MOST: i64 = 500;
/// The longest name of one.
const MOST_NAME: usize = 200;

/// A marked place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    /// Its number.
    pub id: i64,
    /// What the person called it.
    pub name: String,
    /// The place, counted as progress is.
    pub position_ms: i64,
    /// When it was made.
    pub created_at: i64,
}

fn named(name: &str) -> Result<String, Error> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MOST_NAME || name.chars().any(char::is_control) {
        return Err(Error::invalid("/name", "A name is 1 to 200 characters."));
    }
    Ok(name.to_owned())
}

fn book(c: &Connection, viewer: &Viewer, item: i64) -> Result<(), Error> {
    if !items::get(c, viewer, item)?.kind.readable() {
        return Err(Error::NotFound);
    }
    Ok(())
}

impl Library {
    /// The viewer's bookmarks in a book, in the order of their places.
    pub async fn bookmarks(&self, viewer: &Viewer, item: i64) -> Result<Vec<Bookmark>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                book(c, &viewer, item)?;
                let sql = "SELECT id, name, position_ms, created_at FROM bookmarks
                           WHERE account_id = ?1 AND item_id = ?2 ORDER BY position_ms, id";
                let mut q = c.prepare_cached(sql)?;
                let rows = q.query_map([viewer.account.id, item], |r| {
                    Ok(Bookmark { id: r.get(0)?, name: r.get(1)?, position_ms: r.get(2)?, created_at: r.get(3)? })
                })?;
                Ok::<_, Error>(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
    }

    /// Marks a place in a book.
    pub async fn add_bookmark(
        &self,
        viewer: &Viewer,
        item: i64,
        name: &str,
        position_ms: i64,
    ) -> Result<Bookmark, Error> {
        let (viewer, name, position_ms) = (viewer.clone(), named(name)?, position_ms.max(0));
        let now = crate::now();
        self.db
            .write(move |tx| {
                book(tx, &viewer, item)?;
                let sql = "SELECT count(*) FROM bookmarks WHERE account_id = ?1 AND item_id = ?2";
                let kept: i64 = tx.query_row(sql, [viewer.account.id, item], |r| r.get(0))?;
                if kept >= MOST {
                    return Err(Error::Conflict("This book has as many bookmarks as it can hold.".into()));
                }
                tx.execute(
                    "INSERT INTO bookmarks (account_id, item_id, name, position_ms, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![viewer.account.id, item, name, position_ms, now],
                )?;
                Ok(Bookmark { id: tx.last_insert_rowid(), name, position_ms, created_at: now })
            })
            .await
    }

    /// Renames one of the viewer's bookmarks in a book.
    pub async fn rename_bookmark(&self, viewer: &Viewer, item: i64, id: i64, name: &str) -> Result<(), Error> {
        let (viewer, name) = (viewer.clone(), named(name)?);
        self.db
            .write(move |tx| {
                book(tx, &viewer, item)?;
                let sql = "UPDATE bookmarks SET name = ?1 WHERE id = ?2 AND account_id = ?3 AND item_id = ?4";
                match tx.execute(sql, params![name, id, viewer.account.id, item])? {
                    0 => Err(Error::NotFound),
                    _ => Ok(()),
                }
            })
            .await
    }

    /// Deletes one of the viewer's bookmarks in a book.
    pub async fn delete_bookmark(&self, viewer: &Viewer, item: i64, id: i64) -> Result<(), Error> {
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                book(tx, &viewer, item)?;
                let sql = "DELETE FROM bookmarks WHERE id = ?1 AND account_id = ?2 AND item_id = ?3";
                match tx.execute(sql, [id, viewer.account.id, item])? {
                    0 => Err(Error::NotFound),
                    _ => Ok(()),
                }
            })
            .await
    }
}
