// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Versions of one film: another copy of a title, kept as an item of its own and listed under the main one.
//!
//! A version has its own files and is played from its own item, but lists show only the main item. There is one level:
//! a version has no versions of its own, and a film that has versions can't become one.

use wms_core::Viewer;
use wms_db::rusqlite::types::Value;
use wms_db::rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use crate::items::limits;
use crate::{Error, Library, now};

/// The longest label a version has.
const MAX_LABEL: usize = 80;
/// The most copies made versions of one film at once.
const MAX_AT_ONCE: usize = 20;

/// Another copy of a title, as the main title lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Version {
    /// Its item.
    pub id: i64,
    /// What tells it from the main one ("4K", "Director's cut"). May be empty.
    pub label: String,
    /// Its length.
    pub runtime_ms: Option<i64>,
    /// Its picture's width, when its file has been read.
    pub width: Option<i64>,
    /// Its picture's height, when its file has been read.
    pub height: Option<i64>,
    /// The bytes its files take.
    pub size: i64,
}

fn clean_label(label: &str) -> String {
    label.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_LABEL).collect()
}

/// What a title is: its kind, its library, and whether it holds versions or is one.
fn facts(c: &Connection, id: i64) -> Result<(String, i64, bool, bool), Error> {
    c.query_row(
        "SELECT i.kind, i.library_id,
            EXISTS (SELECT 1 FROM item_versions v WHERE v.main_id = i.id),
            EXISTS (SELECT 1 FROM item_versions v WHERE v.item_id = i.id)
         FROM items i WHERE i.id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .optional()?
    .ok_or(Error::NotFound)
}

/// Makes `item` a version of `main`, with the rules of the item editor.
pub(crate) fn attach(c: &Connection, item: i64, main: i64, label: &str) -> Result<(), Error> {
    if item == main {
        return Err(Error::invalid("main", "A title can't be a version of itself."));
    }
    let (kind, _, has_versions, _) = facts(c, item)?;
    if !matches!(kind.as_str(), "movie" | "video") {
        return Err(Error::invalid("item", "Only a film or a video can be a version of another."));
    }
    let (main_kind, _, _, main_is_version) = facts(c, main).map_err(|e| match e {
        Error::NotFound => Error::invalid("main", "There is no such title to attach it to."),
        other => other,
    })?;
    if !matches!(main_kind.as_str(), "movie" | "video") {
        return Err(Error::invalid("main", "A version belongs to a film or a video."));
    }
    if main_is_version {
        return Err(Error::invalid("main", "That title is a version of something itself."));
    }
    if has_versions {
        return Err(Error::invalid("item", "This title has versions of its own. Move those first."));
    }
    c.execute(
        "INSERT INTO item_versions (item_id, main_id, label, created_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (item_id) DO UPDATE SET main_id = excluded.main_id, label = excluded.label",
        params![item, main, clean_label(label), now()],
    )?;
    Ok(())
}

impl Library {
    /// Makes `item` a version of `main`: a title of its own no more, but listed under the main one. A title can't be
    /// a version of itself, of a version, or while it has versions itself, and only films and videos are versions.
    pub async fn attach_version(&self, item: i64, main: i64, label: &str) -> Result<(), Error> {
        let label = label.to_owned();
        let library = self
            .db
            .write(move |tx| {
                attach(tx, item, main, &label)?;
                Ok::<_, Error>(facts(tx, item)?.1)
            })
            .await?;
        self.core.tell(wms_core::Change::Items { library });
        Ok(())
    }

    /// Makes a version a title of its own again.
    pub async fn detach_version(&self, item: i64) -> Result<(), Error> {
        let library = self
            .db
            .write(move |tx| {
                let library = facts(tx, item)?.1;
                tx.execute("DELETE FROM item_versions WHERE item_id = ?1", [item])?;
                Ok::<_, Error>(library)
            })
            .await?;
        self.core.tell(wms_core::Change::Items { library });
        Ok(())
    }

    /// Makes every other title a version of the first one (the health page's fix for copies of one film). They must
    /// still be what the page showed: two to twenty titles, all in one library, none a version already.
    pub async fn make_versions(&self, ids: &[i64]) -> Result<(), Error> {
        if ids.len() < 2 || ids.len() > MAX_AT_ONCE {
            return Err(Error::invalid("ids", "Choose two or more copies."));
        }
        let ids = ids.to_vec();
        let library = self
            .db
            .write(move |tx| {
                let main = ids[0];
                let library = facts(tx, main)?.1;
                for id in &ids[1..] {
                    if facts(tx, *id)?.1 != library {
                        return Err(Error::invalid("ids", "Those copies are in different libraries."));
                    }
                }
                for id in &ids[1..] {
                    attach(tx, *id, main, "")?;
                }
                Ok::<_, Error>(library)
            })
            .await?;
        self.core.tell(wms_core::Change::Items { library });
        Ok(())
    }

    /// The copies of a title that the viewer may see, oldest link first.
    pub async fn versions_of(&self, viewer: &Viewer, main: i64) -> Result<Vec<Version>, Error> {
        let (limits_sql, mut args) = limits(viewer);
        args.push(Value::Integer(main));
        self.db
            .read(move |c| {
                let sql = format!(
                    "SELECT i.id, v.label, i.runtime_ms, json_extract(i.extra, '$.width'),
                        json_extract(i.extra, '$.height'),
                        coalesce((SELECT sum(m.size) FROM media_files m WHERE m.item_id = i.id AND m.missing = 0), 0)
                     FROM item_versions v JOIN items i ON i.id = v.item_id
                       LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items g ON g.id = p.parent_id
                     WHERE ({limits_sql}) AND v.main_id = ? AND i.missing = 0 AND i.hidden = 0
                     ORDER BY v.created_at, i.id"
                );
                let rows = c.prepare(&sql)?.query_map(params_from_iter(&args), |r| {
                    Ok(Version {
                        id: r.get(0)?,
                        label: r.get(1)?,
                        runtime_ms: r.get(2)?,
                        width: r.get(3)?,
                        height: r.get(4)?,
                        size: r.get(5)?,
                    })
                })?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
    }

    /// The title a version belongs to, and its label, when it is one and the viewer may see the main title.
    pub async fn version_of(&self, viewer: &Viewer, item: i64) -> Result<Option<(i64, String)>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let found: Option<(i64, String)> = c
                    .query_row("SELECT main_id, label FROM item_versions WHERE item_id = ?1", [item], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })
                    .optional()?;
                Ok(found.filter(|(main, _)| crate::items::get(c, &viewer, *main).is_ok()))
            })
            .await
    }
}
