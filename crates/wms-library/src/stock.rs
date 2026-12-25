// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the stock pages ask about titles beyond what browsing gives: a game's platform, and the platforms of a games
//! library. Only what the viewer may see is named or counted.

use std::collections::HashMap;

use wms_core::Viewer;
use wms_db::rusqlite::{OptionalExtension, params_from_iter, types::Value};

use crate::browse::PLATFORM_OF;
use crate::items::{self, FROM};
use crate::{Error, Facet, Library};

/// What is known about a title beyond what a list reads of it, for its page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TitleExtras {
    /// The day it came out (`2001-05-30`), when that is known.
    pub released: String,
    /// How its sound is made, such as AC-3 5.1.
    pub sound: String,
    /// The bytes of its files; of a show or season, those of what the viewer may see in it.
    pub size: i64,
    /// Where its first file is: for administrators only.
    pub file: String,
    /// How many of its files aren't where they were.
    pub missing: i64,
}

impl Library {
    /// What a title's page says of it beyond its header. A title the viewer may not see is not found.
    pub async fn title_extras(&self, viewer: &Viewer, id: i64) -> Result<TitleExtras, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                items::get(c, &viewer, id)?;
                let (released, sound): (Option<String>, Option<String>) = c.query_row(
                    "SELECT released, json_extract(extra, '$.audioFormat') FROM items WHERE id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                let (limits_sql, mut args) = items::limits(&viewer);
                args.push(Value::Integer(id));
                let n = args.len();
                let sql = format!(
                    "SELECT coalesce(sum(f.size), 0) FROM media_files f WHERE f.missing = 0 AND f.item_id IN \
                     (SELECT i.id FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) \
                      AND i.id IN (SELECT ?{n} UNION ALL SELECT k.id FROM items k WHERE k.parent_id = ?{n} \
                        UNION ALL SELECT e.id FROM items k JOIN items e ON e.parent_id = k.id WHERE k.parent_id = ?{n}))"
                );
                let size = c.query_row(&sql, params_from_iter(&args), |r| r.get(0))?;
                let file: Option<String> = c
                    .query_row(
                        "SELECT path FROM media_files WHERE item_id = ?1 AND missing = 0 ORDER BY part LIMIT 1",
                        [id],
                        |r| r.get(0),
                    )
                    .optional()?;
                let missing =
                    c.query_row("SELECT count(*) FROM media_files WHERE item_id = ?1 AND missing = 1", [id], |r| {
                        r.get(0)
                    })?;
                Ok::<_, Error>(TitleExtras {
                    released: released.unwrap_or_default(),
                    sound: sound.unwrap_or_default(),
                    size,
                    file: file.unwrap_or_default(),
                    missing,
                })
            })
            .await
    }

    /// The console or system each of these titles is for, as its module said. One without any isn't in it. For titles
    /// already found within someone's limits.
    pub async fn platforms_of(&self, ids: &[i64]) -> Result<HashMap<i64, String>, Error> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids = ids.to_vec();
        self.db
            .read(move |c| {
                let marks = vec!["?"; ids.len()].join(", ");
                let sql = format!(
                    "SELECT i.id, {PLATFORM_OF} FROM items i WHERE i.id IN ({marks}) AND {PLATFORM_OF} IS NOT NULL"
                );
                let args: Vec<Value> = ids.into_iter().map(Value::Integer).collect();
                Ok::<_, Error>(
                    c.prepare(&sql)?
                        .query_map(params_from_iter(&args), |r| Ok((r.get(0)?, r.get(1)?)))?
                        .collect::<Result<_, _>>()?,
                )
            })
            .await
    }

    /// The platforms of the games of a library that the viewer may see, by name, with how many games each has.
    pub async fn platforms(&self, viewer: &Viewer, library: i64) -> Result<Vec<Facet>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let (limits_sql, mut args) = items::limits(&viewer);
                args.push(Value::Integer(library));
                let n = args.len();
                let sql = format!(
                    "SELECT min({PLATFORM_OF}), count(*) FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 \
                     AND ({limits_sql}) AND i.library_id = ?{n} AND i.parent_id IS NULL \
                     AND i.id NOT IN (SELECT item_id FROM item_links) AND {PLATFORM_OF} IS NOT NULL \
                     GROUP BY lower({PLATFORM_OF}) ORDER BY lower({PLATFORM_OF})"
                );
                Ok::<_, Error>(
                    c.prepare(&sql)?
                        .query_map(params_from_iter(&args), |r| {
                            let name: String = r.get(0)?;
                            Ok(Facet { value: name.clone(), label: name, count: r.get(1)? })
                        })?
                        .collect::<Result<_, _>>()?,
                )
            })
            .await
    }
}
