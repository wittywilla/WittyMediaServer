// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What people would like to have here: anyone but a guest asks, an administrator says yes or no, and a title that comes
//! ends the wish by itself.

use wms_core::{Role, Viewer};
use wms_db::rusqlite::{Connection, OptionalExtension, Row, params};

use crate::items;
use crate::{Error, Library};

/// The most wishes one person has open at a time.
pub const MOST_OPEN: i64 = 50;
const MOST_LISTED: i64 = 500;
const MAX_TITLE: usize = 200;
const MAX_WORDS: usize = 500;
/// What can be wished for.
pub const KINDS: [&str; 6] = ["film", "show", "album", "book", "game", "other"];

/// A wish as someone makes it.
#[derive(Debug, Clone, Default)]
pub struct NewWish {
    /// One of [`KINDS`].
    pub kind: String,
    /// What it is called.
    pub title: String,
    /// Its year, when they know it.
    pub year: Option<i64>,
    /// Anything else about it.
    pub note: String,
}

/// A wish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wish {
    /// Its number.
    pub id: i64,
    /// Who asked.
    pub account: i64,
    /// What they are called.
    pub who: String,
    /// One of [`KINDS`].
    pub kind: String,
    /// What it is called.
    pub title: String,
    /// Its year, when they gave it.
    pub year: Option<i64>,
    /// What they said about it.
    pub note: String,
    /// `asked`, `yes`, `no` or `here`.
    pub state: String,
    /// What the administrator said.
    pub reply: String,
    /// The title that came for it. To the person it is only given once they may see it.
    pub item: Option<i64>,
    /// When it was made, in Unix seconds.
    pub created_at: i64,
}

/// A name with only its letters and numbers, without the article it starts with.
fn key(title: &str) -> String {
    let lower = title.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let from = usize::from(words.len() > 1 && matches!(words[0], "the" | "a" | "an"));
    words[from..].join(" ")
}

fn read(r: &Row<'_>) -> wms_db::rusqlite::Result<Wish> {
    Ok(Wish {
        id: r.get(0)?,
        account: r.get(1)?,
        who: r.get(2)?,
        kind: r.get(3)?,
        title: r.get(4)?,
        year: r.get(5)?,
        note: r.get(6)?,
        state: r.get(7)?,
        reply: r.get(8)?,
        item: r.get(9)?,
        created_at: r.get(10)?,
    })
}

const FIELDS: &str = "SELECT w.id, w.account_id, coalesce(a.display_name, a.name), w.kind, w.title, w.year, w.note, w.state, \
     w.reply, w.item_id, w.created_at FROM wishes w JOIN accounts a ON a.id = w.account_id";

/// The titles here that could be this one, the newest first.
fn matches(c: &Connection, kind: &str, title: &str, year: Option<i64>) -> Result<Vec<i64>, Error> {
    let kinds = match kind {
        "film" => "'movie', 'video'",
        "show" => "'show'",
        "album" => "'album'",
        "book" => "'book', 'comic', 'album'",
        _ => return Ok(Vec::new()),
    };
    let wanted = key(title);
    // The search finds the few that share its words, but for an article the title here may lack; the names decide.
    let Some(words) = crate::search::fts_query(&wanted) else { return Ok(Vec::new()) };
    let sql = format!(
        "SELECT i.id, i.title, i.year FROM items i WHERE i.id IN (SELECT rowid FROM items_search WHERE items_search MATCH ?1)
         AND i.kind IN ({kinds}) AND i.missing = 0 AND i.hidden = 0 ORDER BY i.added_at DESC, i.id DESC LIMIT 500"
    );
    let found: Vec<(i64, String, Option<i64>)> = c
        .prepare_cached(&sql)?
        .query_map([words], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let near = |has: Option<i64>| match (year, has) {
        (Some(a), Some(b)) => (a - b).abs() <= 1,
        _ => true,
    };
    Ok(found.into_iter().filter(|(_, t, y)| key(t) == wanted && near(*y)).map(|(id, _, _)| id).collect())
}

fn first_open(c: &Connection, viewer: &Viewer, ids: &[i64]) -> Result<Option<i64>, Error> {
    for id in ids {
        match items::get(c, viewer, *id) {
            Ok(_) => return Ok(Some(*id)),
            Err(Error::NotFound) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

fn cut(text: &str, field: &str, most: usize) -> Result<String, Error> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > most {
        return Err(Error::invalid(field, format!("Use at most {most} characters.")));
    }
    Ok(text)
}

fn only_admins(viewer: &Viewer) -> Result<(), Error> {
    if viewer.is_admin() { Ok(()) } else { Err(Error::NotFound) }
}

/// What came of asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wished {
    /// It is on the list, by this number.
    Listed(i64),
    /// It is here already, and they may see it.
    Here(i64),
}

impl Library {
    /// Puts a wish on the list, or says where the title is when it is here and this person may see it. A title that is
    /// here but kept from them is taken like any other wish, so that asking tells nothing.
    pub async fn wish(&self, viewer: &Viewer, new: NewWish) -> Result<Wished, Error> {
        if viewer.account.role == Role::Guest {
            return Err(Error::NotFound);
        }
        let title = cut(&new.title, "title", MAX_TITLE)?;
        let note = cut(&new.note, "note", MAX_WORDS)?;
        let title_key = key(&title);
        if title_key.is_empty() {
            return Err(Error::invalid("title", "Write what it is called."));
        }
        if !KINDS.contains(&new.kind.as_str()) {
            return Err(Error::invalid("kind", "Choose what it is."));
        }
        if new.year.is_some_and(|y| !(1000..=2200).contains(&y)) {
            return Err(Error::invalid("year", "Give a year, such as 1999, or leave it empty."));
        }
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                let found = matches(tx, &new.kind, &title, new.year)?;
                if let Some(id) = first_open(tx, &viewer, &found)? {
                    return Ok(Wished::Here(id));
                }
                let mine = viewer.account.id;
                let same: Option<i64> = tx
                    .query_row(
                        "SELECT id FROM wishes WHERE account_id = ?1 AND kind = ?2 AND title_key = ?3 AND year IS ?4
                         AND state IN ('asked', 'yes')",
                        params![mine, new.kind, title_key, new.year],
                        |r| r.get(0),
                    )
                    .optional()?;
                if same.is_some() {
                    return Err(Error::invalid("title", "You have asked for this already."));
                }
                let open: i64 = tx.query_row(
                    "SELECT count(*) FROM wishes WHERE account_id = ?1 AND state IN ('asked', 'yes')",
                    [mine],
                    |r| r.get(0),
                )?;
                if open >= MOST_OPEN {
                    return Err(Error::invalid("title", format!("You have {MOST_OPEN} wishes open. Take one back first.")));
                }
                tx.execute(
                    "INSERT INTO wishes (account_id, kind, title, title_key, year, note) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![mine, new.kind, title, title_key, new.year, note],
                )?;
                Ok(Wished::Listed(tx.last_insert_rowid()))
            })
            .await
    }

    /// The person's own wishes, the newest first. A title that came but is kept from them isn't given.
    pub async fn my_wishes(&self, viewer: &Viewer) -> Result<Vec<Wish>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let sql = format!(
                    "{FIELDS} WHERE w.account_id = ?1 ORDER BY w.created_at DESC, w.id DESC LIMIT {MOST_LISTED}"
                );
                let mut list: Vec<Wish> =
                    c.prepare_cached(&sql)?.query_map([viewer.account.id], read)?.collect::<Result<_, _>>()?;
                for wish in &mut list {
                    wish.item = match wish.item {
                        Some(id) => first_open(c, &viewer, &[id])?,
                        None => None,
                    };
                    // Limits made narrower since: the title is as if it had never come.
                    if wish.item.is_none() && wish.state == "here" {
                        wish.state = "yes".into();
                    }
                }
                Ok(list)
            })
            .await
    }

    /// Everyone's wishes, for an administrator: those waiting for an answer first.
    pub async fn all_wishes(&self, viewer: &Viewer) -> Result<Vec<Wish>, Error> {
        only_admins(viewer)?;
        self.db
            .read(|c| {
                let sql = format!(
                    "{FIELDS} ORDER BY CASE w.state WHEN 'asked' THEN 0 WHEN 'yes' THEN 1 ELSE 2 END, w.created_at DESC, w.id DESC
                     LIMIT {MOST_LISTED}"
                );
                Ok(c.prepare_cached(&sql)?.query_map([], read)?.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// An administrator's answer, with a word why. Gives the wish as it is now.
    pub async fn answer_wish(&self, viewer: &Viewer, id: i64, yes: bool, reply: &str) -> Result<Wish, Error> {
        only_admins(viewer)?;
        let reply = cut(reply, "reply", MAX_WORDS)?;
        let state = if yes { "yes" } else { "no" };
        self.db
            .write(move |tx| {
                let changed = tx.execute(
                    "UPDATE wishes SET state = ?2, reply = ?3, changed_at = unixepoch() WHERE id = ?1 AND state <> 'here'",
                    params![id, state, reply],
                )?;
                if changed == 0 {
                    return Err(Error::NotFound);
                }
                Ok(tx.query_row(&format!("{FIELDS} WHERE w.id = ?1"), [id], read)?)
            })
            .await
    }

    /// Takes a wish off the list: the person's own, or for an administrator anybody's.
    pub async fn drop_wish(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        let (admin, account) = (viewer.is_admin(), viewer.account.id);
        self.db
            .write(move |tx| {
                let gone = tx.execute(
                    "DELETE FROM wishes WHERE id = ?1 AND (?2 OR account_id = ?3)",
                    params![id, admin, account],
                )?;
                if gone == 0 { Err(Error::NotFound) } else { Ok(()) }
            })
            .await
    }

    /// Looks for the titles that open wishes are about, after a scan. A wish whose title is here for the person who
    /// asked is done; those are given, to tell them.
    pub async fn grant_wishes(&self, viewers: Vec<Viewer>) -> Result<Vec<Wish>, Error> {
        self.db
            .write(move |tx| {
                let sql = format!("{FIELDS} WHERE w.state IN ('asked', 'yes', 'no') ORDER BY w.id");
                let open: Vec<Wish> = tx.prepare(&sql)?.query_map([], read)?.collect::<Result<_, _>>()?;
                let mut done = Vec::new();
                for mut wish in open {
                    let Some(viewer) = viewers.iter().find(|v| v.account.id == wish.account) else { continue };
                    let found = matches(tx, &wish.kind, &wish.title, wish.year)?;
                    let theirs = first_open(tx, viewer, &found)?;
                    let item = theirs.or(found.first().copied());
                    if item == wish.item && theirs.is_none() {
                        continue;
                    }
                    if theirs.is_some() {
                        wish.state = "here".into();
                    }
                    wish.item = item;
                    tx.execute(
                        "UPDATE wishes SET state = ?2, item_id = ?3, changed_at = unixepoch() WHERE id = ?1",
                        params![wish.id, wish.state, wish.item],
                    )?;
                    if theirs.is_some() {
                        done.push(wish);
                    }
                }
                Ok(done)
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::key;

    #[test]
    fn a_name_is_the_same_whatever_its_article_and_marks() {
        assert_eq!(key("The Long, Long Road!"), "long long road");
        assert_eq!(key("long long road"), "long long road");
        assert_eq!(key("A"), "a");
        assert_eq!(key("?!"), "");
    }
}
