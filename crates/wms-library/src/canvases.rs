// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which titles have a canvas, and the ready-to-loop copy of each. The server writes a row when it finds or is given a
//! clip; lists read it with the title, so no list asks once per song.

use std::{collections::HashSet, path::PathBuf};

use wms_db::rusqlite::{OptionalExtension, params};

use crate::{Error, ItemKind, Library};

/// Whose clip a title's canvas is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasFrom {
    /// The title's own.
    Own,
    /// Its album's.
    Album,
    /// Its show's or season's.
    Show,
}

impl CanvasFrom {
    fn number(self) -> i64 {
        match self {
            CanvasFrom::Own => 0,
            CanvasFrom::Album => 1,
            CanvasFrom::Show => 2,
        }
    }

    fn of(n: i64) -> CanvasFrom {
        match n {
            1 => CanvasFrom::Album,
            2 => CanvasFrom::Show,
            _ => CanvasFrom::Own,
        }
    }
}

/// The canvas a title has, as lists tell it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanvasMark {
    /// The title whose address serves it: itself, or its album.
    pub owner: i64,
    /// Whose clip it is.
    pub from: CanvasFrom,
    /// Which clip and part: the same for two titles that show the same thing.
    pub key: String,
    /// Whether the ready-to-loop copy is there.
    pub ready: bool,
}

/// What is kept of one title's canvas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanvasRow {
    /// Whose clip it is.
    pub from: CanvasFrom,
    /// Which clip and part.
    pub key: String,
    /// The copy's file name; None until it is made, empty when it couldn't be.
    pub ready: Option<String>,
}

/// A title's file, where a clip may lie beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanvasPlace {
    /// The title.
    pub item: i64,
    /// What it is.
    pub kind: ItemKind,
    /// Its first file.
    pub path: PathBuf,
}

/// Reads the canvas column of a title (see [`crate::items::COLUMNS`]).
pub(crate) fn mark(text: Option<String>) -> Option<CanvasMark> {
    let text = text?;
    let mut parts = text.split(' ');
    let owner = parts.next()?.parse().ok()?;
    let from = CanvasFrom::of(parts.next()?.parse().ok()?);
    let key = parts.next()?.to_owned();
    let ready = parts.next()? == "1";
    Some(CanvasMark { owner, from, key, ready })
}

impl Library {
    /// What a title is, for its canvas. None when it is gone.
    pub async fn canvas_kind(&self, item: i64) -> Result<Option<ItemKind>, Error> {
        self.db
            .read(move |c| {
                let word: Option<String> = c
                    .query_row("SELECT kind FROM items WHERE id = ?1 AND missing = 0", [item], |r| r.get(0))
                    .optional()?;
                Ok::<_, Error>(word.and_then(|w| ItemKind::from_word(&w)))
            })
            .await
    }

    /// What is kept of a title's canvas.
    pub async fn canvas_row(&self, item: i64) -> Result<Option<CanvasRow>, Error> {
        self.db
            .read(move |c| {
                Ok::<_, Error>(
                    c.query_row("SELECT place, key, ready FROM canvases WHERE item_id = ?1", [item], |r| {
                        Ok(CanvasRow { from: CanvasFrom::of(r.get(0)?), key: r.get(1)?, ready: r.get(2)? })
                    })
                    .optional()?,
                )
            })
            .await
    }

    /// Keeps what a title's canvas is now; None when it has none.
    pub async fn set_canvas_row(&self, item: i64, row: Option<CanvasRow>) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                match row {
                    // A title that went meanwhile gets no row.
                    Some(row) => tx.execute(
                        "INSERT OR REPLACE INTO canvases (item_id, place, key, ready)
                         SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM items WHERE id = ?1)",
                        params![item, row.from.number(), row.key, row.ready],
                    )?,
                    None => tx.execute("DELETE FROM canvases WHERE item_id = ?1", [item])?,
                };
                Ok::<_, Error>(())
            })
            .await
    }

    /// Says how making the copy of a clip went, for every title that shows it: its file name, or empty.
    pub async fn set_canvas_ready(&self, key: String, ready: String) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                tx.execute("UPDATE canvases SET ready = ?2 WHERE key = ?1", params![key, ready])?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// Titles with a canvas whose copy is still to be made.
    pub async fn canvas_pending(&self, limit: u32) -> Result<Vec<i64>, Error> {
        self.db
            .read(move |c| {
                let mut q = c.prepare("SELECT item_id FROM canvases WHERE ready IS NULL ORDER BY item_id LIMIT ?1")?;
                Ok::<_, Error>(q.query_map([limit], |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// Every title that has a row.
    pub async fn canvas_items(&self) -> Result<Vec<i64>, Error> {
        self.db
            .read(|c| {
                let mut q = c.prepare("SELECT item_id FROM canvases")?;
                Ok::<_, Error>(q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// The names of the copies some title still shows.
    pub async fn canvas_ready_names(&self) -> Result<HashSet<String>, Error> {
        self.db
            .read(|c| {
                let mut q = c.prepare("SELECT DISTINCT ready FROM canvases WHERE ready <> ''")?;
                Ok::<_, Error>(q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// The files of titles that can have a clip beside them, after `after`, in the order of their ids.
    pub async fn canvas_places(&self, after: i64, limit: u32) -> Result<Vec<CanvasPlace>, Error> {
        self.db
            .read(move |c| {
                let mut q = c.prepare(
                    "SELECT m.item_id, i.kind, m.path, min(m.part) FROM media_files m CROSS JOIN items i ON i.id = m.item_id
                     WHERE m.item_id > ?1 AND m.missing = 0 AND i.missing = 0
                       AND i.kind IN ('track', 'movie', 'episode', 'video', 'extra')
                     GROUP BY m.item_id ORDER BY m.item_id LIMIT ?2",
                )?;
                let rows = q.query_map(params![after, limit], |r| {
                    let kind: String = r.get(1)?;
                    let kind = ItemKind::from_word(&kind).unwrap_or(ItemKind::Video);
                    Ok(CanvasPlace { item: r.get(0)?, kind, path: r.get::<_, String>(2)?.into() })
                })?;
                Ok::<_, Error>(rows.collect::<Result<_, _>>()?)
            })
            .await
    }
}
