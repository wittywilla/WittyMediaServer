// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a viewer said of titles: liked, disliked or neither. Only ever their own, and only of titles they may see.

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Error, Library, items};

/// The most titles asked about at once.
pub const MAX_REACTIONS: usize = 1000;

fn said(c: &Connection, account: i64, item: i64) -> Result<Option<i64>, Error> {
    Ok(c.prepare_cached("SELECT value FROM item_reactions WHERE account_id = ?1 AND item_id = ?2")?
        .query_row(params![account, item], |r| r.get(0))
        .optional()?)
}

impl Library {
    /// The titles among these the viewer liked (1) or disliked (-1), in the order given, each once. One with neither is
    /// left out, and so is one they may not see: the two look the same.
    pub async fn reactions(&self, viewer: &Viewer, ids: Vec<i64>) -> Result<Vec<(i64, i64)>, Error> {
        if ids.len() > MAX_REACTIONS {
            return Err(Error::invalid("ids", "Ask about up to 1000 titles at once."));
        }
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let mut asked = std::collections::HashSet::new();
                let mut found = Vec::new();
                for id in ids.into_iter().filter(|id| asked.insert(*id)) {
                    let Some(value) = said(c, viewer.account.id, id)? else { continue };
                    match items::get(c, &viewer, id) {
                        Ok(_) => found.push((id, value)),
                        Err(Error::NotFound) => {}
                        Err(error) => return Err(error),
                    }
                }
                Ok(found)
            })
            .await
    }
}
