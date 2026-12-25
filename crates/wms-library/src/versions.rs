// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an administrator sees when joining and parting the copies of a title: what is joined, and what looks like two
//! copies of one movie. Nothing is joined here; that takes a yes ([`Library::make_versions`]).

use std::collections::{BTreeMap, HashMap};

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, params_from_iter};

use crate::items::{FROM, limits};
use crate::{Error, Library};

/// The most titles of each list, and the most copies offered to join at once.
const SHOWN: usize = 100;
const AT_ONCE: usize = 20;

/// One copy of a title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionCopy {
    /// Its item.
    pub id: i64,
    /// Its library.
    pub library: i64,
    /// Its name.
    pub title: String,
    /// Its year.
    pub year: Option<i64>,
    /// What tells it from the main one. May be empty.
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

/// The joined titles and the likely copies.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VersionsOverview {
    /// Each a title with copies: the main one first. By name.
    pub joined: Vec<Vec<VersionCopy>>,
    /// Each a set of titles that look like one movie, the best one to keep as the main one first.
    pub likely: Vec<Vec<VersionCopy>>,
}

struct Found {
    copy: VersionCopy,
    /// The main title it is a copy of.
    main: Option<i64>,
    /// Whether it has copies.
    holds: bool,
    tmdb: String,
    video: bool,
}

fn read(c: &Connection, viewer: &Viewer) -> Result<Vec<Found>, Error> {
    let (limits, args) = limits(viewer);
    let sql = format!(
        "SELECT i.id, i.library_id, i.title, i.year, coalesce(l.label, ''), i.runtime_ms,
            json_extract(i.extra, '$.width'), json_extract(i.extra, '$.height'),
            coalesce((SELECT sum(m.size) FROM media_files m WHERE m.item_id = i.id AND m.missing = 0), 0),
            l.main_id, EXISTS (SELECT 1 FROM item_links h WHERE h.main_id = i.id AND h.link = 'version'),
            coalesce(json_extract(i.ids, '$.tmdb'), ''), i.kind = 'video'
         FROM {FROM} LEFT JOIN item_links l ON l.item_id = i.id
         WHERE i.kind IN ('movie', 'video') AND i.missing = 0 AND i.hidden = 0
           AND (l.link IS NULL OR l.link = 'version') AND ({limits})
         ORDER BY lower(i.title), i.year, i.id"
    );
    let mut query = c.prepare(&sql)?;
    let rows = query.query_map(params_from_iter(&args), |r| {
        Ok(Found {
            copy: VersionCopy {
                id: r.get(0)?,
                library: r.get(1)?,
                title: r.get(2)?,
                year: r.get(3)?,
                label: r.get(4)?,
                runtime_ms: r.get(5)?,
                width: r.get(6)?,
                height: r.get(7)?,
                size: r.get(8)?,
            },
            main: r.get(9)?,
            holds: r.get(10)?,
            tmdb: r.get(11)?,
            video: r.get(12)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Titles in one library with the same name and year, or matched to the same movie. A video (a home recording, say) is
/// often named like another, so it takes a year or a match.
fn alike(found: &[&Found]) -> Vec<Vec<usize>> {
    fn root(up: &mut [usize], mut at: usize) -> usize {
        while up[at] != at {
            up[at] = up[up[at]];
            at = up[at];
        }
        at
    }
    let mut up: Vec<usize> = (0..found.len()).collect();
    let mut first: HashMap<(i64, u8, String), usize> = HashMap::new();
    for (at, f) in found.iter().enumerate() {
        let name = (!f.video || f.copy.year.is_some())
            .then(|| (f.copy.library, 0, format!("{}|{:?}", f.copy.title.to_lowercase(), f.copy.year)));
        let matched = (!f.tmdb.is_empty()).then(|| (f.copy.library, 1, f.tmdb.clone()));
        for key in [name, matched].into_iter().flatten() {
            let other = *first.entry(key).or_insert(at);
            let (a, b) = (root(&mut up, at), root(&mut up, other));
            up[a.max(b)] = a.min(b);
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for at in 0..found.len() {
        groups.entry(root(&mut up, at)).or_default().push(at);
    }
    groups.into_values().filter(|g| g.len() > 1).collect()
}

fn overview(c: &Connection, viewer: &Viewer) -> Result<VersionsOverview, Error> {
    let found = read(c, viewer)?;
    let mut copies: HashMap<i64, Vec<&Found>> = HashMap::new();
    for f in &found {
        if let Some(main) = f.main {
            copies.entry(main).or_default().push(f);
        }
    }
    let joined = found
        .iter()
        .filter_map(|f| {
            let others = copies.get(&f.copy.id)?;
            Some(std::iter::once(f).chain(others.iter().copied()).map(|f| f.copy.clone()).collect())
        })
        .take(SHOWN)
        .collect();
    // What is joined already stands for its copies here.
    let apart: Vec<&Found> = found.iter().filter(|f| f.main.is_none()).collect();
    let likely = alike(&apart)
        .into_iter()
        .take(SHOWN)
        .map(|group| {
            let mut group: Vec<&Found> = group.into_iter().map(|at| apart[at]).collect();
            // The main one first: one with copies already, then a matched one, then the tallest picture.
            group.sort_by_key(|f| {
                std::cmp::Reverse((f.holds, !f.tmdb.is_empty(), f.copy.height.unwrap_or(0), f.copy.size))
            });
            group.into_iter().take(AT_ONCE).map(|f| f.copy.clone()).collect()
        })
        .collect();
    Ok(VersionsOverview { joined, likely })
}

impl Library {
    /// The width and height a title's file was read to have. The id is not checked against anyone's limits: it comes
    /// from a title that was.
    pub async fn picture_size(&self, item: i64) -> Result<(Option<i64>, Option<i64>), Error> {
        self.db
            .read(move |c| {
                let sql = "SELECT json_extract(extra, '$.width'), json_extract(extra, '$.height') FROM items
                           WHERE id = ?1";
                Ok::<_, Error>(c.query_row(sql, [item], |r| Ok((r.get(0)?, r.get(1)?)))?)
            })
            .await
    }

    /// What is joined and what looks like it could be. For an administrator.
    pub async fn versions_overview(&self, viewer: &Viewer) -> Result<VersionsOverview, Error> {
        if !viewer.is_admin() {
            return Err(Error::NotFound);
        }
        let viewer = viewer.clone();
        self.db.read(move |c| overview(c, &viewer)).await
    }
}
