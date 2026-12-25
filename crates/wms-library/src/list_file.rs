// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A collection in an order of its own, such as the order a story is told in across films and shows, and the small file
//! it travels in. In the file titles are told by their numbers in the open catalogues and by their names, as in a
//! history that is taken along; nothing in it says who watched what.

use std::collections::HashMap;

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, params};

use crate::collections::{self, MAX_BATCH, own};
use crate::history_file::{Kept, TakenIn, found, seen_by, told};
use crate::{Collection, CollectionKind, Error, Library, NewCollection, now};

/// How many titles are named in one question to the database.
const AT_ONCE: usize = 500;

/// These titles as a file tells them, in this order. One the viewer may not see is left out.
fn as_told(c: &Connection, viewer: &Viewer, ids: &[i64]) -> Result<Vec<Kept>, Error> {
    let mut by_id: HashMap<i64, Kept> = HashMap::new();
    for some in ids.chunks(AT_ONCE) {
        let (seen, args) = seen_by(viewer);
        let list = some.iter().map(i64::to_string).collect::<Vec<_>>().join(", ");
        told(c, &format!("{seen} AND i.id IN ({list})"), &args, |id, kept| {
            by_id.insert(id, kept);
        })?;
    }
    Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
}

impl Library {
    /// Puts a collection of the viewer's own in this order. What it holds and isn't named comes after, as it stood, so
    /// a title the viewer's limits hide isn't lost. A smart playlist has its order in its rule.
    pub async fn order_collection(&self, viewer: &Viewer, id: i64, items: &[i64]) -> Result<(), Error> {
        if items.is_empty() || items.len() > MAX_BATCH {
            return Err(Error::invalid("items", "Name 1 to 2000 titles."));
        }
        let (viewer, items) = (viewer.clone(), items.to_vec());
        self.db
            .write(move |tx| {
                if own(tx, &viewer, id)?.kind == CollectionKind::Smart {
                    return Err(Error::invalid("collection", "A smart playlist's order is part of its rule."));
                }
                let mut held: Vec<i64> = tx
                    .prepare("SELECT item_id FROM collection_items WHERE collection_id = ?1 ORDER BY place IS NULL, place, rowid")?
                    .query_map([id], |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                let named: HashMap<i64, usize> = items.iter().enumerate().map(|(at, item)| (*item, at)).collect();
                held.sort_by_key(|item| named.get(item).copied().unwrap_or(usize::MAX));
                let mut put =
                    tx.prepare("UPDATE collection_items SET place = ?3 WHERE collection_id = ?1 AND item_id = ?2")?;
                for (at, item) in held.iter().enumerate() {
                    put.execute(params![id, item, i64::try_from(at).unwrap_or(i64::MAX)])?;
                }
                tx.execute("UPDATE collections SET updated_at = ?2 WHERE id = ?1", params![id, now()])?;
                Ok(())
            })
            .await
    }

    /// A collection the viewer may see, and its titles in their order, for a file.
    pub async fn list_to_take(&self, viewer: &Viewer, id: i64) -> Result<(Collection, Vec<Kept>), Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let list = collections::visible(c, &viewer, id)?;
                let ids: Vec<i64> = collections::all(c, &viewer, id)?.iter().map(|i| i.id).collect();
                Ok((list, as_told(c, &viewer, &ids[..ids.len().min(MAX_BATCH)])?))
            })
            .await
    }

    /// Makes a collection of the viewer's own from a file's titles, in the file's order: those that are here and that
    /// they may see. With none, no collection is made. A title that is here twice is put in once.
    pub async fn take_list_in(
        &self,
        viewer: &Viewer,
        name: &str,
        description: &str,
        list: Vec<Kept>,
    ) -> Result<(Option<Collection>, TakenIn), Error> {
        let asking = viewer.clone();
        let (total, looked) = (list.len(), self.db.read(move |c| found(c, &asking, &list)));
        let (mut ids, mut came) = (Vec::with_capacity(total), TakenIn::default());
        for (at, here) in looked.await?.into_iter().enumerate() {
            match here.1.first() {
                Some(id) => {
                    came.found += 1;
                    if !ids.contains(id) {
                        ids.push(*id);
                    }
                }
                None => came.missing.push(at),
            }
        }
        if ids.is_empty() {
            return Ok((None, came));
        }
        let new = NewCollection {
            name: name.into(),
            description: description.into(),
            kind: CollectionKind::Manual,
            shared: false,
            rule: None,
        };
        let made = self.create_collection(viewer, new).await?;
        self.add_to_collection(viewer, made.id, &ids).await?;
        Ok((Some(self.collection(viewer, made.id).await?), came))
    }
}
