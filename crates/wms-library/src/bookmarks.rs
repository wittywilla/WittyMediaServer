// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The places each account marked in its books, comics, audiobooks and videos. Everything is by account and by a title
//! the viewer may see: another's bookmark is as good as none.

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, params};

use crate::{Error, ItemKind, Library, items};

/// The most bookmarks one account keeps in one title.
const MOST: i64 = 500;
/// The longest name of one.
const MOST_NAME: usize = 200;

/// Where a bookmark is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// In a book or comic: the reader's own number, as progress has it.
    Locator(i64),
    /// In an audiobook or a video.
    Time {
        /// Seconds from the start of the video, or of the chapter.
        seconds: i64,
        /// Which chapter of an audiobook, counted from 0.
        track: Option<i64>,
    },
}

/// A marked place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    /// Its number.
    pub id: i64,
    /// What the person called it.
    pub name: String,
    /// The place.
    pub place: Place,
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

/// What a title's bookmarks are kept under, and how its places are told.
struct Marked {
    /// The title they are kept under: an audiobook's chapters are kept under the book.
    item: i64,
    /// Whether a place is a time.
    timed: bool,
    /// How many chapters an audiobook has.
    chapters: Option<i64>,
    /// Which chapter was asked about.
    chapter: Option<i64>,
}

fn chapters(c: &Connection, book: i64) -> Result<Vec<i64>, Error> {
    let sql = "SELECT id FROM items WHERE parent_id = ?1 AND kind = 'track' AND missing = 0
               ORDER BY coalesce(disc_number, 1), number, id";
    let mut q = c.prepare_cached(sql)?;
    let ids = q.query_map([book], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(ids)
}

fn marked(c: &Connection, viewer: &Viewer, item: i64) -> Result<Marked, Error> {
    let found = items::get(c, viewer, item)?;
    let audiobook = found.library_kind == "audiobooks";
    let mut marked = Marked { item, timed: true, chapters: None, chapter: None };
    match found.kind {
        kind if kind.readable() => marked.timed = false,
        ItemKind::Movie | ItemKind::Episode | ItemKind::Video => {}
        ItemKind::Album if audiobook => marked.chapters = Some(chapters(c, item)?.len() as i64),
        ItemKind::Track if audiobook => {
            if let Some(book) = found.parent_id {
                // The book has its own limits.
                items::get(c, viewer, book)?;
                let all = chapters(c, book)?;
                marked.chapter = all.iter().position(|id| *id == item).map(|at| at as i64);
                marked.chapters = Some(all.len() as i64);
                marked.item = book;
            }
        }
        _ => return Err(Error::NotFound),
    }
    Ok(marked)
}

fn place(marked: &Marked, position_ms: Option<i64>, seconds: Option<i64>, track: Option<i64>) -> Result<Place, Error> {
    if !marked.timed {
        let at = position_ms.ok_or_else(|| Error::invalid("/positionMs", "A book's bookmark needs its place."))?;
        return Ok(Place::Locator(at.max(0)));
    }
    let seconds = seconds.ok_or_else(|| Error::invalid("/seconds", "A bookmark here needs the time."))?.max(0);
    let track = match marked.chapters {
        None => None,
        Some(count) => match marked.chapter.or(track) {
            Some(track) if (0..count).contains(&track) => Some(track),
            _ => return Err(Error::invalid("/track", "A bookmark in an audiobook needs one of its chapters.")),
        },
    };
    Ok(Place::Time { seconds, track })
}

impl Library {
    /// The viewer's bookmarks in a title, in the order of their places. Those of an audiobook's chapter are the
    /// whole book's.
    pub async fn bookmarks(&self, viewer: &Viewer, item: i64) -> Result<Vec<Bookmark>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let marked = marked(c, &viewer, item)?;
                let sql = "SELECT id, name, position_ms, created_at, track FROM bookmarks
                           WHERE account_id = ?1 AND item_id = ?2 ORDER BY track, position_ms, id";
                let mut q = c.prepare_cached(sql)?;
                let rows = q.query_map([viewer.account.id, marked.item], |r| {
                    let at: i64 = r.get(2)?;
                    let place = if marked.timed {
                        Place::Time { seconds: at / 1000, track: r.get(4)? }
                    } else {
                        Place::Locator(at)
                    };
                    Ok(Bookmark { id: r.get(0)?, name: r.get(1)?, place, created_at: r.get(3)? })
                })?;
                Ok::<_, Error>(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
    }

    /// Marks a place: a book's by `position_ms`, an audiobook's or a video's by `seconds`, and `track` for the chapter
    /// when the whole audiobook is named.
    pub async fn add_bookmark(
        &self,
        viewer: &Viewer,
        item: i64,
        name: &str,
        position_ms: Option<i64>,
        seconds: Option<i64>,
        track: Option<i64>,
    ) -> Result<Bookmark, Error> {
        let (viewer, name) = (viewer.clone(), named(name)?);
        let now = crate::now();
        self.db
            .write(move |tx| {
                let marked = marked(tx, &viewer, item)?;
                let place = place(&marked, position_ms, seconds, track)?;
                let sql = "SELECT count(*) FROM bookmarks WHERE account_id = ?1 AND item_id = ?2";
                let kept: i64 = tx.query_row(sql, [viewer.account.id, marked.item], |r| r.get(0))?;
                if kept >= MOST {
                    return Err(Error::Conflict("This title has as many bookmarks as it can hold.".into()));
                }
                let (at, track) = match place {
                    Place::Locator(at) => (at, None),
                    Place::Time { seconds, track } => (seconds.saturating_mul(1000), track),
                };
                tx.execute(
                    "INSERT INTO bookmarks (account_id, item_id, name, position_ms, created_at, track)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![viewer.account.id, marked.item, name, at, now, track],
                )?;
                Ok(Bookmark { id: tx.last_insert_rowid(), name, place, created_at: now })
            })
            .await
    }

    /// Renames one of the viewer's bookmarks in a title.
    pub async fn rename_bookmark(&self, viewer: &Viewer, item: i64, id: i64, name: &str) -> Result<(), Error> {
        let (viewer, name) = (viewer.clone(), named(name)?);
        self.db
            .write(move |tx| {
                let item = marked(tx, &viewer, item)?.item;
                let sql = "UPDATE bookmarks SET name = ?1 WHERE id = ?2 AND account_id = ?3 AND item_id = ?4";
                match tx.execute(sql, params![name, id, viewer.account.id, item])? {
                    0 => Err(Error::NotFound),
                    _ => Ok(()),
                }
            })
            .await
    }

    /// Deletes one of the viewer's bookmarks in a title.
    pub async fn delete_bookmark(&self, viewer: &Viewer, item: i64, id: i64) -> Result<(), Error> {
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                let item = marked(tx, &viewer, item)?.item;
                let sql = "DELETE FROM bookmarks WHERE id = ?1 AND account_id = ?2 AND item_id = ?3";
                match tx.execute(sql, [id, viewer.account.id, item])? {
                    0 => Err(Error::NotFound),
                    _ => Ok(()),
                }
            })
            .await
    }
}
