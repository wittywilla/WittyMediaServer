// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The genres titles have, for whoever sets limits by genre.

use std::collections::{BTreeMap, BTreeSet};

use wms_core::{MediaKind, Viewer};
use wms_db::rusqlite::{Connection, params_from_iter, types::Value};

use crate::items::{self, FROM, LIMIT_COLUMNS};
use crate::{Error, Library};

/// A genre, as titles write it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Genre {
    /// Its name.
    pub name: String,
    /// The kinds of title that have it.
    pub kinds: BTreeSet<MediaKind>,
}

/// The genres of what the viewer may see. They are told apart as limits do: capitals don't count, spelling does. The
/// spelling most titles use is the one named.
fn genres(c: &Connection, viewer: &Viewer, library: Option<i64>) -> Result<Vec<Genre>, Error> {
    let (limits_sql, mut args) = items::limits(viewer);
    args.push(library.map_or(Value::Null, Value::Integer));
    let sql = format!(
        "SELECT v.value, {}, count(*) FROM {FROM} JOIN json_each(i.genres) v
         WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql})
           AND i.library_id = ifnull(?, i.library_id) AND v.type = 'text' AND trim(v.value) <> ''
         GROUP BY 1, 2",
        LIMIT_COLUMNS.kind
    );
    let mut found: BTreeMap<String, (BTreeMap<String, i64>, BTreeSet<MediaKind>)> = BTreeMap::new();
    let mut query = c.prepare_cached(&sql)?;
    let mut rows = query.query(params_from_iter(&args))?;
    while let Some(r) = rows.next()? {
        let (name, kind, count): (String, String, i64) = (r.get(0)?, r.get(1)?, r.get(2)?);
        let (names, kinds) = found.entry(name.to_ascii_lowercase()).or_default();
        *names.entry(name).or_default() += count;
        kinds.insert(MediaKind::LIMITED.into_iter().find(|k| k.as_str() == kind).unwrap_or(MediaKind::Other));
    }
    let mut all: Vec<Genre> = found
        .into_values()
        .filter_map(|(names, kinds)| {
            let (name, _) = names.into_iter().max_by_key(|(_, count)| *count)?;
            Some(Genre { name, kinds })
        })
        .collect();
    all.sort_by_cached_key(|g| g.name.to_lowercase());
    Ok(all)
}

impl Library {
    /// The genres of the titles the viewer may see, by name: a library's, or all of them.
    pub async fn genres(&self, viewer: &Viewer, library: Option<i64>) -> Result<Vec<Genre>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| genres(c, &viewer, library)).await
    }
}
