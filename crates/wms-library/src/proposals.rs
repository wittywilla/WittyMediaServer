// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Collections the server suggests: a movie series, a director with several movies here, a season the tags name.
//! Nothing is made without a yes, and an answered suggestion isn't made again. Only an administrator asks, and only
//! what they may see counts. What is made is a shared smart playlist, so each person sees it within their own limits.

use std::collections::{BTreeMap, HashMap, HashSet};

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, params, params_from_iter};

use crate::collections::{MAX_PER_ACCOUNT, visible};
use crate::items::{FROM, limits};
use crate::{Collection, CollectionRule, Error, Library, now};

/// The fewest movies of a series or a season, and of a director.
const FEWEST: usize = 2;
const FEWEST_DIRECTED: usize = 3;
/// The most suggestions at once, and the most movies each one names.
const MOST: usize = 100;
const NAMED: usize = 8;
/// The kinds of library a season's movies are taken from: not home videos.
const MOVIE_LIBRARIES: [&str; 3] = ["movies", "discs", "anime"];

/// The seasons: a key, the collection's name and the tags that say it.
const SEASONS: [(&str, &str, &[&str]); 5] = [
    ("new-year", "New Year's movies", &["new year", "new year's", "new year's eve"]),
    ("valentines", "Valentine's Day movies", &["valentine's day", "valentines day", "valentine"]),
    ("halloween", "Halloween movies", &["halloween"]),
    ("thanksgiving", "Thanksgiving movies", &["thanksgiving"]),
    ("christmas", "Christmas movies", &["christmas", "xmas"]),
];

/// What a suggestion is made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalKind {
    /// A movie series.
    Series,
    /// A director.
    Director,
    /// A season of the year.
    Season,
}

/// A movie a suggestion names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedMovie {
    /// Its item.
    pub id: i64,
    /// Its name.
    pub title: String,
    /// Its year.
    pub year: Option<i64>,
    /// Whether it has a poster.
    pub poster: bool,
}

/// A collection that could be made.
#[derive(Debug, Clone, PartialEq)]
pub struct CollectionProposal {
    /// What to answer with.
    pub key: String,
    /// What it is made from.
    pub kind: ProposalKind,
    /// The name the collection gets.
    pub name: String,
    /// How many movies it holds now.
    pub count: i64,
    /// The first of them, oldest first.
    pub movies: Vec<ProposedMovie>,
    rule: CollectionRule,
}

struct Movie {
    shown: ProposedMovie,
    series: String,
    tags: Vec<String>,
    seasonal: bool,
}

fn movies(c: &Connection, viewer: &Viewer) -> Result<Vec<Movie>, Error> {
    let (limits, args) = limits(viewer);
    let libraries = MOVIE_LIBRARIES.map(|k| format!("'{k}'")).join(", ");
    let sql = format!(
        "SELECT i.id, i.title, i.year,
            EXISTS (SELECT 1 FROM item_pictures x WHERE x.item_id = i.id AND x.role = 'poster'),
            coalesce(json_extract(i.extra, '$.series'), ''), i.tags,
            i.library_id IN (SELECT id FROM libraries WHERE kind IN ({libraries}))
         FROM {FROM}
         WHERE i.kind = 'movie' AND i.missing = 0 AND i.hidden = 0 AND i.id NOT IN (SELECT item_id FROM item_links)
           AND ({limits})
         ORDER BY coalesce(i.year, 0), i.sort_title COLLATE NOCASE, i.id"
    );
    let mut query = c.prepare(&sql)?;
    let rows = query.query_map(params_from_iter(&args), |r| {
        let tags: String = r.get(5)?;
        Ok(Movie {
            shown: ProposedMovie { id: r.get(0)?, title: r.get(1)?, year: r.get(2)?, poster: r.get(3)? },
            series: r.get(4)?,
            tags: serde_json::from_str(&tags).unwrap_or_default(),
            seasonal: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Movies gathered under one name, however it is capitalized.
type Groups<'a> = BTreeMap<String, (String, Vec<&'a Movie>)>;

fn gather<'a>(groups: &mut Groups<'a>, name: &str, movie: &'a Movie) {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return;
    }
    let (_, held) = groups.entry(name.to_lowercase()).or_insert_with(|| (name.to_owned(), Vec::new()));
    if held.last().is_none_or(|last| last.shown.id != movie.shown.id) {
        held.push(movie);
    }
}

fn proposal(
    key: String,
    kind: ProposalKind,
    name: String,
    held: &[&Movie],
    mut rule: CollectionRule,
) -> CollectionProposal {
    "year".clone_into(&mut rule.sort);
    CollectionProposal {
        key,
        kind,
        name,
        count: held.len() as i64,
        movies: held.iter().take(NAMED).map(|m| m.shown.clone()).collect(),
        rule,
    }
}

/// What could be made now and hasn't been answered, and isn't a collection already.
fn proposals(c: &Connection, viewer: &Viewer) -> Result<Vec<CollectionProposal>, Error> {
    let movies = movies(c, viewer)?;
    let mut all = Vec::new();

    let mut series = Groups::new();
    for m in &movies {
        gather(&mut series, &m.series, m);
    }
    for (folded, (name, held)) in &series {
        if held.len() >= FEWEST {
            let rule = CollectionRule { series: name.clone(), ..CollectionRule::default() };
            all.push(proposal(format!("series:{folded}"), ProposalKind::Series, name.clone(), held, rule));
        }
    }

    let mut directed: HashMap<i64, Vec<String>> = HashMap::new();
    let mut query = c.prepare(
        "SELECT cr.item_id, p.name FROM credits cr JOIN people p ON p.id = cr.person_id
         WHERE cr.job = 'Director' COLLATE NOCASE",
    )?;
    for row in query.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
        let (item, name) = row?;
        directed.entry(item).or_default().push(name);
    }
    let mut directors = Groups::new();
    for m in &movies {
        for name in directed.get(&m.shown.id).into_iter().flatten() {
            gather(&mut directors, name, m);
        }
    }
    for (folded, (name, held)) in &directors {
        if held.len() >= FEWEST_DIRECTED {
            let rule = CollectionRule { director: name.clone(), ..CollectionRule::default() };
            let title = format!("Movies directed by {name}");
            all.push(proposal(format!("director:{folded}"), ProposalKind::Director, title, held, rule));
        }
    }

    for (slug, title, words) in SEASONS {
        let held: Vec<&Movie> = movies
            .iter()
            .filter(|m| m.seasonal && m.tags.iter().any(|t| words.iter().any(|w| t.eq_ignore_ascii_case(w))))
            .collect();
        if held.len() >= FEWEST {
            let rule = CollectionRule {
                tags: words.iter().map(|w| (*w).to_owned()).collect(),
                library_types: MOVIE_LIBRARIES.map(str::to_owned).to_vec(),
                ..CollectionRule::default()
            };
            all.push(proposal(format!("season:{slug}"), ProposalKind::Season, title.to_owned(), &held, rule));
        }
    }

    let answered: HashSet<String> =
        c.prepare("SELECT key FROM collection_proposals")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    // What a person made by hand, under the same name or with the same rule, isn't suggested on top.
    let mut names = HashSet::new();
    let mut ruled = HashSet::new();
    let mut query = c.prepare("SELECT name, rule FROM collections WHERE shared = 1 OR owner_id = ?1")?;
    for row in query.query_map([viewer.account.id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (name, rule) = row?;
        names.insert(name.to_lowercase());
        if let Ok(rule) = serde_json::from_str::<CollectionRule>(&rule) {
            if !rule.series.is_empty() {
                ruled.insert(format!("series:{}", rule.series.to_lowercase()));
            }
            if !rule.director.is_empty() {
                ruled.insert(format!("director:{}", rule.director.to_lowercase()));
            }
        }
    }
    all.retain(|p| !answered.contains(&p.key) && !ruled.contains(&p.key) && !names.contains(&p.name.to_lowercase()));
    all.truncate(MOST);
    Ok(all)
}

fn answer(c: &Connection, key: &str, made: bool) -> Result<(), Error> {
    c.execute(
        "INSERT OR IGNORE INTO collection_proposals (key, made, answered_at) VALUES (?1, ?2, ?3)",
        params![key, made, now()],
    )?;
    Ok(())
}

fn admin(viewer: &Viewer) -> Result<(), Error> {
    if viewer.is_admin() { Ok(()) } else { Err(Error::NotFound) }
}

impl Library {
    /// The collections that could be made. For an administrator.
    pub async fn collection_proposals(&self, viewer: &Viewer) -> Result<Vec<CollectionProposal>, Error> {
        admin(viewer)?;
        let viewer = viewer.clone();
        self.db.read(move |c| proposals(c, &viewer)).await
    }

    /// Makes a suggested collection, shared, owned by the administrator who said yes. One that isn't suggested
    /// (any more) isn't found.
    pub async fn make_proposed_collection(&self, viewer: &Viewer, key: &str) -> Result<Collection, Error> {
        admin(viewer)?;
        let (viewer, key) = (viewer.clone(), key.to_owned());
        self.db
            .write(move |tx| {
                let found = proposals(tx, &viewer)?.into_iter().find(|p| p.key == key).ok_or(Error::NotFound)?;
                let held: i64 =
                    tx.query_row("SELECT count(*) FROM collections WHERE owner_id = ?1", [viewer.account.id], |r| {
                        r.get(0)
                    })?;
                if held >= MAX_PER_ACCOUNT {
                    return Err(Error::Conflict(format!("An account can have {MAX_PER_ACCOUNT} collections.")));
                }
                let mut rule = found.rule;
                rule.clean()?;
                let rule =
                    serde_json::to_string(&rule).map_err(|_| Error::invalid("rule", "That rule can't be kept."))?;
                let now = now();
                tx.execute(
                    "INSERT INTO collections (owner_id, name, kind, rule, shared, created_at, updated_at)
                     VALUES (?1, ?2, 'smart', ?3, 1, ?4, ?4)",
                    params![viewer.account.id, found.name, rule, now],
                )?;
                let id = tx.last_insert_rowid();
                answer(tx, &key, true)?;
                let mut made = visible(tx, &viewer, id)?;
                made.count = found.count;
                made.cover_id = found.movies.iter().find(|m| m.poster).map(|m| m.id);
                Ok(made)
            })
            .await
    }

    /// Turns a suggestion down for good. For an administrator.
    pub async fn dismiss_collection_proposal(&self, viewer: &Viewer, key: &str) -> Result<(), Error> {
        admin(viewer)?;
        let key = key.to_owned();
        self.db.write(move |tx| answer(tx, &key, false)).await
    }
}
