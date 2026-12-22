// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How much there is of everything: what the statistics screen adds up over the libraries.

use std::collections::HashMap;

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, params_from_iter};

use crate::items::{self, FROM};
use crate::{Error, Library};

/// How many of something, and how big they are together.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Amount {
    /// What it counts: a kind of title, a codec, a picture size.
    pub name: String,
    /// How many titles.
    pub items: i64,
    /// The size of their files.
    pub bytes: i64,
}

/// One library's size.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryFigures {
    /// The library.
    pub id: i64,
    /// Titles with a file.
    pub items: i64,
    /// The size of their files.
    pub bytes: i64,
    /// Titles whose file is gone.
    pub missing: i64,
    /// When it was last scanned, in seconds since 1970.
    pub last_scan_at: Option<i64>,
}

/// A title that is there more than once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Duplicate {
    /// Its name.
    pub title: String,
    /// Its year.
    pub year: Option<i64>,
    /// How many there are.
    pub copies: i64,
    /// The size of all of them.
    pub bytes: i64,
    /// What would be left over if only the largest stayed.
    pub wasted: i64,
}

/// Titles that are there more than once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Duplicates {
    /// How many titles.
    pub groups: i64,
    /// What would be left over if only the largest of each stayed.
    pub wasted_bytes: i64,
    /// The ones that waste the most, up to fifty.
    pub top: Vec<Duplicate>,
}

/// What there is in the libraries a viewer may open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Figures {
    /// By library.
    pub libraries: Vec<LibraryFigures>,
    /// By kind of title, largest first.
    pub kinds: Vec<Amount>,
    /// Videos by codec, largest first.
    pub codecs: Vec<Amount>,
    /// Videos by how tall the picture is, largest first.
    pub resolutions: Vec<Amount>,
    /// Videos in an older format that a newer one would make smaller.
    pub older: Amount,
}

/// Formats that newer ones manage the same picture as in much less.
const OLDER: &[&str] = &["h264", "mpeg1video", "mpeg2video", "mpeg4", "msmpeg4v2", "msmpeg4v3", "vc1", "wmv2", "wmv3"];

/// The name people use for a picture this tall.
fn size_name(height: i64) -> &'static str {
    match height {
        ..=0 => "unknown",
        1..700 => "SD",
        700..1000 => "720p",
        1000..2000 => "1080p",
        _ => "4K",
    }
}

fn largest_first(map: HashMap<String, Amount>) -> Vec<Amount> {
    let mut list: Vec<Amount> = map.into_values().collect();
    list.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    list
}

fn add(map: &mut HashMap<String, Amount>, name: &str, first: bool, bytes: i64) {
    if !map.contains_key(name) {
        map.insert(name.to_owned(), Amount { name: name.to_owned(), ..Amount::default() });
    }
    if let Some(a) = map.get_mut(name) {
        a.items += i64::from(first);
        a.bytes += bytes;
    }
}

fn figures(c: &Connection, viewer: &Viewer) -> Result<Figures, Error> {
    let (limits, args) = items::limits(viewer);
    // A row for each file. Only what is added up is kept, so a large library takes no memory for it.
    let sql = format!(
        "SELECT i.library_id, i.kind, f.part, f.size, i.missing OR f.missing, v.codec, v.height
         FROM {FROM} JOIN media_files f ON f.item_id = i.id LEFT JOIN (
           SELECT m.id AS file, s.value ->> '$.codec' AS codec, s.value ->> '$.video.height' AS height,
             min(s.key) AS first
           FROM media_files m, json_each(m.probe, '$.streams') s WHERE s.value ->> '$.kind' = 'video' GROUP BY m.id
         ) v ON v.file = f.id
         WHERE i.hidden = 0 AND ({limits})"
    );
    let mut out = Figures::default();
    let mut libraries: HashMap<i64, LibraryFigures> = HashMap::new();
    let (mut kinds, mut codecs, mut sizes) = (HashMap::new(), HashMap::new(), HashMap::new());
    let mut query = c.prepare(&sql)?;
    let mut rows = query.query(params_from_iter(&args))?;
    while let Some(r) = rows.next()? {
        let (library, first, bytes): (i64, bool, i64) = (r.get(0)?, r.get::<_, i64>(2)? == 0, r.get(3)?);
        let l = libraries.entry(library).or_insert_with(|| LibraryFigures { id: library, ..Default::default() });
        if r.get::<_, bool>(4)? {
            l.missing += i64::from(first);
            continue;
        }
        l.items += i64::from(first);
        l.bytes += bytes;
        let kind = r.get_ref(1)?.as_str().unwrap_or_default();
        add(&mut kinds, kind, first, bytes);
        if !matches!(kind, "movie" | "episode" | "video" | "extra") {
            continue;
        }
        let codec = r.get_ref(5)?.as_str().unwrap_or("unknown");
        let height: i64 = r.get::<_, Option<i64>>(6)?.unwrap_or(0);
        add(&mut codecs, codec, first, bytes);
        add(&mut sizes, size_name(height), first, bytes);
        if height >= 480 && OLDER.contains(&codec) {
            out.older.items += i64::from(first);
            out.older.bytes += bytes;
        }
    }
    let mut scans = c.prepare_cached("SELECT library_id, last_scan_at FROM library_options")?;
    for row in scans.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?)))? {
        let (library, at) = row?;
        libraries.entry(library).or_insert_with(|| LibraryFigures { id: library, ..Default::default() }).last_scan_at =
            at;
    }
    out.libraries = libraries.into_values().collect();
    out.libraries.sort_by_key(|l| l.id);
    (out.kinds, out.codecs, out.resolutions) = (largest_first(kinds), largest_first(codecs), largest_first(sizes));
    Ok(out)
}

/// How many duplicates are named.
const NAMED: usize = 50;

fn duplicates(c: &Connection) -> Result<Duplicates, Error> {
    let mut query = c.prepare(
        "SELECT min(title), year, count(*), sum(bytes), sum(bytes) - max(bytes) FROM (
           SELECT i.title, i.year, (SELECT sum(size) FROM media_files f WHERE f.item_id = i.id AND f.missing = 0) AS bytes
           FROM items i WHERE i.kind IN ('movie', 'video') AND i.missing = 0 AND i.hidden = 0
         ) WHERE bytes > 0 GROUP BY lower(title), year HAVING count(*) > 1 ORDER BY 5 DESC, 1",
    )?;
    let mut rows = query.query([])?;
    let mut out = Duplicates::default();
    while let Some(r) = rows.next()? {
        let wasted: i64 = r.get(4)?;
        out.groups += 1;
        out.wasted_bytes += wasted;
        if out.top.len() < NAMED {
            out.top.push(Duplicate { title: r.get(0)?, year: r.get(1)?, copies: r.get(2)?, bytes: r.get(3)?, wasted });
        }
    }
    Ok(out)
}

impl Library {
    /// How much there is in the libraries the viewer may open, of what they may see.
    pub async fn figures(&self, viewer: &Viewer) -> Result<Figures, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| figures(c, &viewer)).await
    }

    /// Films and videos that are there more than once. For an administrator.
    pub async fn duplicates(&self, viewer: &Viewer) -> Result<Duplicates, Error> {
        if !viewer.is_admin() {
            return Err(Error::NotFound);
        }
        self.db.read(duplicates).await
    }
}
