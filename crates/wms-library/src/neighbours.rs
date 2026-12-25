// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The titles before and after one, in the order of the place it is seen, among those the viewer may see.

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, ToSql, params_from_iter, types::Value};

use crate::{
    Error, Item, ItemKind, Library, Sort, collections,
    items::{self, COLUMNS, FROM},
};

/// Where a title is seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeighbourPlace {
    /// Beside the others of its library (of what holds it, for something held by another title).
    Library,
    /// Inside this title.
    Album(i64),
    /// In this collection, in the collection's order.
    Collection(i64),
}

/// The order within a library or a title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeighbourOrder {
    /// As a list is sorted.
    By(Sort),
    /// By when the picture was taken, else its file's date.
    Taken,
}

impl NeighbourOrder {
    /// What it sorts by, over [`FROM`]. Never NULL, so that pairs compare.
    fn key(self) -> &'static str {
        match self {
            NeighbourOrder::By(Sort::Title) => "coalesce(i.sort_title, '')",
            NeighbourOrder::By(Sort::Added) => "coalesce(i.added_at, '')",
            NeighbourOrder::By(Sort::Released) => "coalesce(i.year, '')",
            NeighbourOrder::By(Sort::Rating) => "coalesce(i.rating, '')",
            NeighbourOrder::By(Sort::Runtime) => "coalesce(i.runtime_ms, '')",
            NeighbourOrder::Taken => {
                "coalesce(CAST(json_extract(i.extra, '$.fields.takenUnix') AS INTEGER), \
                 (SELECT m.modified / 1000000000 FROM media_files m WHERE m.item_id = i.id ORDER BY m.part LIMIT 1), \
                 i.added_at)"
            }
        }
    }
}

type Pair = (Option<Item>, Option<Item>);

fn beside(
    c: &Connection,
    viewer: &Viewer,
    id: i64,
    place: NeighbourPlace,
    order: Option<NeighbourOrder>,
    descending: bool,
) -> Result<Pair, Error> {
    let current = items::get(c, viewer, id)?;
    if let NeighbourPlace::Collection(collection) = place {
        let mut all = collections::all(c, viewer, collection)?;
        let at = all.iter().position(|i| i.id == id).ok_or(Error::NotFound)?;
        let next = (at + 1 < all.len()).then(|| all.remove(at + 1));
        let previous = (at > 0).then(|| all.remove(at - 1));
        return Ok((previous, next));
    }
    let (limits_sql, mut args) = items::limits(viewer);
    // Beside a commercial kept off the menus are the others that are, for whoever is shown them.
    let off_the_menus = "SELECT EXISTS (SELECT 1 FROM items i JOIN libraries l ON l.id = i.library_id
                                        WHERE i.id = ?1 AND i.hidden = 1 AND l.kind = 'commercials')";
    let hidden = viewer.is_admin() && c.query_row(off_the_menus, [id], |r| r.get(0))?;
    let shown = if hidden { "i.hidden = 1" } else { "i.hidden = 0" };
    let mut filters: Vec<String> = vec!["i.missing = 0".into(), shown.into(), format!("({limits_sql})")];
    filters.push("i.id NOT IN (SELECT item_id FROM item_links)".into());
    let holder = match place {
        NeighbourPlace::Album(album) => Some(items::get(c, viewer, album)?.id),
        _ => current.parent_id,
    };
    match holder {
        Some(holder) => {
            filters.push("i.parent_id = ?".into());
            args.push(Value::Integer(holder));
        }
        None => {
            filters.push("i.parent_id IS NULL AND i.kind != 'extra'".into());
            filters.push(items::listed_in(c, current.library_id)?.into());
            args.push(Value::Integer(current.library_id));
        }
    }
    let order = match order {
        Some(order) => order,
        None => {
            let sql = "SELECT EXISTS (SELECT 1 FROM libraries WHERE id = ?1 AND kind = 'photos')";
            let photos: bool = c.query_row(sql, [current.library_id], |r| r.get(0))?;
            if photos || current.kind == ItemKind::Photo {
                NeighbourOrder::Taken
            } else {
                NeighbourOrder::By(Sort::Title)
            }
        }
    };
    let key = order.key();
    let base = filters.join(" AND ");
    // The title's own place in the order. One that isn't among these has no neighbours here.
    let mut own = args.clone();
    own.push(Value::Integer(id));
    let sql = format!("SELECT {key} FROM {FROM} WHERE {base} AND i.id = ?");
    let value: Value = c.query_row(&sql, params_from_iter(&own), |r| r.get(0)).optional()?.ok_or(Error::NotFound)?;
    args.push(value);
    args.push(Value::Integer(id));
    let one = |compare: &str, direction: &str| -> Result<Option<Item>, Error> {
        let sql = format!(
            "SELECT {COLUMNS} FROM {FROM} WHERE {base} AND ({key}, i.id) {compare} (?, ?) \
             ORDER BY {key} {direction}, i.id {direction} LIMIT 1"
        );
        let values = args.iter().map(|v| v as &dyn ToSql);
        Ok(c.query_row(&sql, params_from_iter(values), items::item).optional()?)
    };
    let smaller = one("<", "DESC")?;
    let larger = one(">", "ASC")?;
    Ok(if descending { (larger, smaller) } else { (smaller, larger) })
}

impl Library {
    /// The titles before and after `id` in `place`, as the viewer sees them. `order` is for a library or a title:
    /// without one, photos go by the date they were taken and the rest by title. `NotFound` for a title the viewer
    /// may not see, or that isn't in the place.
    pub async fn neighbours(
        &self,
        viewer: &Viewer,
        id: i64,
        place: NeighbourPlace,
        order: Option<NeighbourOrder>,
        descending: bool,
    ) -> Result<(Option<Item>, Option<Item>), Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| beside(c, &viewer, id, place, order, descending)).await
    }
}
