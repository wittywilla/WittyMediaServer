// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Comments on titles. They stay on this server and belong to one account; deleting the account keeps the comment under
//! "Former profile". Whether an account may see and write comments at all is for the caller to ask of its limits.

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Error, Library, items, now};

/// The longest comment accepted, in characters.
pub const MAX_COMMENT_CHARS: usize = 2000;
/// The most comments one account may write.
const MAX_PER_ACCOUNT: i64 = 5000;

/// One comment on a title. One that came with an archive shows the name it had there and can't be changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Comment {
    /// Its number.
    pub id: i64,
    /// What it is about.
    pub item_id: i64,
    /// The comment it answers.
    pub parent_id: Option<i64>,
    /// Who wrote it, if their account is still there.
    pub account_id: Option<i64>,
    /// The name to show.
    pub author: String,
    /// What it says.
    pub body: String,
    /// Whether it came with an archive.
    pub imported: bool,
    /// How many liked it where it came from.
    pub likes: i64,
    /// When it was written.
    pub created_at: i64,
    /// When it was last changed.
    pub edited_at: Option<i64>,
}

/// The most comments kept from one archive.
const MAX_IMPORTED: usize = 500;

/// A comment that came with an archive (a saved video page), as the scan reads it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImportedComment {
    /// The name it was written under.
    pub author: String,
    /// What it says.
    pub text: String,
    /// When it was written, in seconds since 1970, if the archive says.
    pub written_at: Option<i64>,
    /// How many liked it there.
    pub likes: Option<i64>,
}

/// Trims a comment, drops control characters except line breaks, and refuses an empty one or one that is too long.
fn clean(body: &str) -> Result<String, Error> {
    let mut text = String::with_capacity(body.len());
    for c in body.replace("\r\n", "\n").chars() {
        if c == '\n' || !c.is_control() {
            text.push(c);
        }
    }
    let text = text.trim().to_owned();
    if text.is_empty() || text.chars().count() > MAX_COMMENT_CHARS {
        return Err(Error::invalid("body", "A comment needs text, up to 2000 characters."));
    }
    Ok(text)
}

const COLUMNS: &str = "c.id, c.item_id, c.parent_id, c.account_id, \
    CASE WHEN c.imported = 1 THEN c.author ELSE coalesce(a.display_name, a.name, 'Former profile') END, \
    c.body, c.imported, c.likes, c.created_at, c.edited_at";

fn comment(r: &wms_db::rusqlite::Row<'_>) -> wms_db::rusqlite::Result<Comment> {
    Ok(Comment {
        id: r.get(0)?,
        item_id: r.get(1)?,
        parent_id: r.get(2)?,
        account_id: r.get(3)?,
        author: r.get(4)?,
        body: r.get(5)?,
        imported: r.get(6)?,
        likes: r.get(7)?,
        created_at: r.get(8)?,
        edited_at: r.get(9)?,
    })
}

fn one(c: &Connection, id: i64) -> Result<Comment, Error> {
    let sql =
        format!("SELECT {COLUMNS} FROM item_comments c LEFT JOIN accounts a ON a.id = c.account_id WHERE c.id = ?1");
    c.query_row(&sql, [id], comment).optional()?.ok_or(Error::NotFound)
}

/// A comment the viewer may change: their own, or any for an administrator, on a title they may still see.
fn changeable(c: &Connection, viewer: &Viewer, id: i64) -> Result<Comment, Error> {
    let found = one(c, id)?;
    if !viewer.is_admin() && found.account_id != Some(viewer.account.id) {
        return Err(Error::NotFound);
    }
    if !viewer.is_admin() {
        items::get(c, viewer, found.item_id)?;
    }
    Ok(found)
}

/// Replaces the comments that came with a title's archive with these: the most liked that have any text.
pub(crate) fn replace_imported(c: &Connection, item: i64, mut found: Vec<ImportedComment>) -> Result<usize, Error> {
    found.sort_by_key(|c| std::cmp::Reverse(c.likes.unwrap_or(0)));
    c.execute("DELETE FROM item_comments WHERE item_id = ?1 AND imported = 1", [item])?;
    let mut kept = 0;
    for one in found {
        let text: String = one.text.chars().take(MAX_COMMENT_CHARS).collect();
        let Ok(body) = clean(&text) else { continue };
        let author: String = one.author.trim().chars().take(120).collect();
        c.execute(
            "INSERT INTO item_comments (item_id, author, body, imported, likes, created_at)
             VALUES (?1, ?2, ?3, 1, ?4, ?5)",
            params![item, author, body, one.likes.unwrap_or(0).max(0), one.written_at.unwrap_or(0).max(0)],
        )?;
        kept += 1;
        if kept >= MAX_IMPORTED {
            break;
        }
    }
    Ok(kept)
}

impl Library {
    /// Replaces the comments that came with a title's archive with these: the most liked 500 that have any text. What
    /// people wrote on this server stays.
    pub async fn import_comments(&self, item: i64, found: Vec<ImportedComment>) -> Result<usize, Error> {
        self.db.write(move |tx| replace_imported(tx, item, found)).await
    }

    /// The comments on a title the viewer may see: those of accounts on this server, newest first, then those that
    /// came with an archive, by likes. `limit` 0 gives 50 and at most 200 are given.
    pub async fn comments(
        &self,
        viewer: &Viewer,
        item: i64,
        limit: u32,
        offset: u32,
    ) -> Result<(Vec<Comment>, i64), Error> {
        let viewer = viewer.clone();
        let limit = if limit == 0 || limit > 200 { 50 } else { limit };
        self.db
            .read(move |c| {
                items::get(c, &viewer, item)?;
                let total: i64 =
                    c.query_row("SELECT count(*) FROM item_comments WHERE item_id = ?1", [item], |r| r.get(0))?;
                let sql = format!(
                    "SELECT {COLUMNS} FROM item_comments c LEFT JOIN accounts a ON a.id = c.account_id
                     WHERE c.item_id = ?1
                     ORDER BY c.imported, CASE WHEN c.imported = 1 THEN -c.likes ELSE -c.id END, c.id
                     LIMIT ?2 OFFSET ?3"
                );
                let found =
                    c.prepare(&sql)?.query_map(params![item, limit, offset], comment)?.collect::<Result<_, _>>()?;
                Ok((found, total))
            })
            .await
    }

    /// Writes a comment on a title the viewer may see. A reply must answer a comment on the same title. An account
    /// may write 5000.
    pub async fn add_comment(
        &self,
        viewer: &Viewer,
        item: i64,
        parent: Option<i64>,
        body: &str,
    ) -> Result<Comment, Error> {
        let body = clean(body)?;
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                items::get(tx, &viewer, item)?;
                if let Some(parent) = parent {
                    let on: Option<i64> = tx
                        .query_row("SELECT item_id FROM item_comments WHERE id = ?1", [parent], |r| r.get(0))
                        .optional()?;
                    if on != Some(item) {
                        return Err(Error::invalid("parentId", "That comment isn't on this title."));
                    }
                }
                let written: i64 = tx.query_row(
                    "SELECT count(*) FROM item_comments WHERE account_id = ?1",
                    [viewer.account.id],
                    |r| r.get(0),
                )?;
                if written >= MAX_PER_ACCOUNT {
                    return Err(Error::Conflict(format!("An account can write {MAX_PER_ACCOUNT} comments.")));
                }
                tx.execute(
                    "INSERT INTO item_comments (item_id, account_id, parent_id, body, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![item, viewer.account.id, parent, body, now()],
                )?;
                one(tx, tx.last_insert_rowid())
            })
            .await
    }

    /// Changes the words of a comment: its writer's own, or any for an administrator. A comment that came with an
    /// archive can't be changed.
    pub async fn edit_comment(&self, viewer: &Viewer, id: i64, body: &str) -> Result<Comment, Error> {
        let body = clean(body)?;
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                let found = changeable(tx, &viewer, id)?;
                if found.imported {
                    return Err(Error::invalid("comment", "A comment that came with an archive can't be changed."));
                }
                tx.execute(
                    "UPDATE item_comments SET body = ?2, edited_at = ?3 WHERE id = ?1",
                    params![id, body, now()],
                )?;
                one(tx, id)
            })
            .await
    }

    /// Deletes a comment and the replies to it: its writer's own, or any for an administrator.
    pub async fn delete_comment(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                changeable(tx, &viewer, id)?;
                tx.execute("DELETE FROM item_comments WHERE id = ?1", [id])?;
                Ok(())
            })
            .await
    }
}
