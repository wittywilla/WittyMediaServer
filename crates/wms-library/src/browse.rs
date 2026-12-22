// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Browsing for the pages: titles by what they are about (a genre, a studio, a year), by how they sort, and by what the
//! viewer did with them (liked, watched), with the choices a filter bar offers, a show's seasons and episodes, the
//! people in a title and the titles of a person. Every list is read with the viewer's limits in the query, so a child
//! still gets full pages and a true total, and what they may not see is not there.

use std::collections::{BTreeMap, HashMap, HashSet};

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, ToSql, params_from_iter, types::Value};

use crate::items::{self, COLUMNS, FROM, Item, ItemKind};
use crate::{Error, Library};

/// The most a list gives at once.
pub const MAX_BROWSE: usize = 500;

/// How a browse is ordered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BrowseSort {
    /// By name.
    #[default]
    Title,
    /// Newest to the library first.
    Added,
    /// Newest release first.
    Newest,
    /// Oldest release first.
    Oldest,
    /// Best scored first.
    Rating,
    /// In an order that follows the seed, so a page and the next one agree.
    Shuffle,
    /// By its number in what holds it (a season's episodes, an album's songs).
    Number,
    /// By the artist or author, then the name.
    Artist,
    /// By series (a comic's, a book's), then its number.
    Series,
    /// The biggest picture first.
    Quality,
}

/// What to find. Everything left out is no restriction.
#[derive(Debug, Clone, Default)]
pub struct Browse {
    /// Only this library.
    pub library: Option<i64>,
    /// Only these libraries, when there is more than one (the viewer's own libraries of one kind).
    pub libraries: Vec<i64>,
    /// Only what this title holds.
    pub parent: Option<i64>,
    /// Only these kinds. Without them, only the top level (films, shows, artists, books) is found.
    pub kinds: Vec<ItemKind>,
    /// Only this genre.
    pub genre: Option<String>,
    /// Only this studio.
    pub studio: Option<String>,
    /// Only this network.
    pub network: Option<String>,
    /// Only what this streaming service has in the server's region, by its key.
    pub service: Option<String>,
    /// Only this tag.
    pub tag: Option<String>,
    /// Only this year.
    pub year: Option<i64>,
    /// Only this decade, by its first year (1990).
    pub decade: Option<i64>,
    /// Only this certificate, as the title says it.
    pub content: Option<String>,
    /// At least this score out of 10.
    pub min_rating: Option<f64>,
    /// Only this size of picture: 4k, 1080p, 720p or sd.
    pub resolution: Option<String>,
    /// Only what the viewer finished (true) or didn't (false).
    pub watched: Option<bool>,
    /// Only what the viewer liked.
    pub liked: bool,
    /// Only what the viewer is part way through, finished, or hasn't started: reading, finished or unread.
    pub reading: Option<String>,
    /// Only this file format (epub, pdf, cbz).
    pub format: Option<String>,
    /// Only what this artist, author or series is of: the name it holds.
    pub artist: Option<String>,
    /// Only this series (a comic's, a book's).
    pub series: Option<String>,
    /// Words to search for.
    pub search: Option<String>,
    /// Only titles with a backdrop.
    pub with_backdrop: bool,
    /// Without this title.
    pub exclude: Option<i64>,
    /// The order.
    pub sort: BrowseSort,
    /// The other way round.
    pub descending: bool,
    /// What a shuffle follows.
    pub seed: i64,
    /// How many to pass over.
    pub offset: usize,
    /// How many to give, 1 to 500.
    pub limit: usize,
}

/// What a browse found.
#[derive(Debug, Clone, Default)]
pub struct Found {
    /// The page.
    pub items: Vec<Item>,
    /// How many there are in all.
    pub total: usize,
}

/// The choices of each filter in a library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facets {
    /// Genres, most titles first.
    pub genres: Vec<String>,
    /// First years of decades, newest first.
    pub decades: Vec<i64>,
    /// Years, newest first.
    pub years: Vec<i64>,
    /// Certificates.
    pub contents: Vec<String>,
    /// 4k, 1080p, 720p, sd.
    pub resolutions: Vec<String>,
    /// Studios, most titles first.
    pub studios: Vec<String>,
    /// Networks, most titles first.
    pub networks: Vec<String>,
    /// Tags, most titles first.
    pub tags: Vec<String>,
}

/// A season of a show and what is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeasonRow {
    /// Its number.
    pub id: i64,
    /// Its season number: 0 for the specials.
    pub number: i64,
    /// Its name, when it has one of its own.
    pub title: String,
    /// How many episodes.
    pub episodes: i64,
    /// How many the viewer hasn't finished.
    pub unwatched: i64,
}

/// How many a show, season or album holds, and how many of those the viewer hasn't finished.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Episodes, or songs.
    pub total: i64,
    /// Those not finished.
    pub unwatched: i64,
}

/// A person in a title's credits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credit {
    /// The person's number.
    pub person: i64,
    /// Their name.
    pub name: String,
    /// cast, guest or crew.
    pub role: String,
    /// Crew: the department.
    pub department: String,
    /// Crew: the job.
    pub job: String,
    /// Who they played.
    pub character: String,
    /// Whether they have a photo (`person-{id}` for getPicture).
    pub photo: bool,
}

/// A person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// Their number.
    pub id: i64,
    /// Their name.
    pub name: String,
    /// When and where they were born, when it is known.
    pub born: String,
    /// When they died, when it is known.
    pub died: String,
    /// What they are known for.
    pub known_for: String,
    /// How many titles of the viewer's they are in.
    pub titles: i64,
    /// Whether they have a photo (`person-{id}` for getPicture).
    pub photo: bool,
}

/// Placeholders as the number of the value they stand for, so a clause can say where its values are.
struct Args(Vec<Value>);

impl Args {
    fn push(&mut self, v: impl Into<Value>) -> String {
        self.0.push(v.into());
        format!("?{}", self.0.len())
    }
}

/// The department words a crew filter takes, and the departments each holds.
pub(crate) const DEPARTMENTS: [(&str, &[&str]); 9] = [
    ("directing", &["directing"]),
    ("writing", &["writing"]),
    ("production", &["production"]),
    ("camera", &["camera"]),
    ("lighting", &["lighting"]),
    ("editing", &["editing"]),
    ("sound", &["sound"]),
    ("art", &["art", "visual effects"]),
    ("costume", &["costume & make-up", "costume"]),
];

/// The picture size words of a title's width and height.
const SIZE: &str = "CASE WHEN coalesce(json_extract(i.extra, '$.width'), 0) >= 3800 OR coalesce(json_extract(i.extra, '$.height'), 0) >= 2100 THEN '4k' \
    WHEN coalesce(json_extract(i.extra, '$.width'), 0) >= 1900 OR coalesce(json_extract(i.extra, '$.height'), 0) >= 1000 THEN '1080p' \
    WHEN coalesce(json_extract(i.extra, '$.width'), 0) >= 1200 OR coalesce(json_extract(i.extra, '$.height'), 0) >= 700 THEN '720p' \
    WHEN coalesce(json_extract(i.extra, '$.width'), 0) > 0 THEN 'sd' END";

/// Episodes of a show as (episode) rows, for what a show counts.
const EPISODES_OF_SHOW: &str = "SELECT e.id FROM items e JOIN items s ON s.id = e.parent_id \
    WHERE s.parent_id = i.id AND e.kind = 'episode' AND e.missing = 0 AND e.hidden = 0";

/// Whether the account (the value at `account`) finished a title; a show when it finished every episode it has.
fn watched_sql(account: &str) -> String {
    format!(
        "CASE WHEN i.kind = 'show' THEN (EXISTS ({EPISODES_OF_SHOW}) AND NOT EXISTS (SELECT 1 FROM ({EPISODES_OF_SHOW}) w \
            WHERE NOT EXISTS (SELECT 1 FROM progress q WHERE q.account_id = {account} AND q.item_id = w.id AND q.watched = 1))) \
         ELSE EXISTS (SELECT 1 FROM progress q WHERE q.account_id = {account} AND q.item_id = i.id AND q.watched = 1) END"
    )
}

fn clauses(viewer: &Viewer, b: &Browse, c: &Connection) -> Result<(String, Vec<Value>), Error> {
    let (limits_sql, limit_args) = items::limits(viewer);
    let mut a = Args(limit_args);
    let mut filters: Vec<String> = vec![
        "i.missing = 0".into(),
        "i.hidden = 0".into(),
        format!("({limits_sql})"),
        "i.id NOT IN (SELECT item_id FROM item_links)".into(),
    ];
    let account = viewer.account.id;
    if let Some(library) = b.library {
        if !viewer.limits.allows_library(library) {
            return Err(Error::NotFound);
        }
        let n = a.push(library);
        filters.push(format!("i.library_id = {n}"));
    }
    if !b.libraries.is_empty() {
        let marks: Vec<String> =
            b.libraries.iter().filter(|l| viewer.limits.allows_library(**l)).map(|l| a.push(*l)).collect();
        filters.push(if marks.is_empty() { "0".into() } else { format!("i.library_id IN ({})", marks.join(", ")) });
    }
    match (b.parent, b.kinds.is_empty()) {
        (Some(parent), _) => {
            let parent = items::get(c, viewer, parent)?;
            let n = a.push(parent.id);
            filters.push(format!("i.parent_id = {n}"));
        }
        (None, true) => filters.push("i.parent_id IS NULL AND i.kind != 'extra'".into()),
        (None, false) => {}
    }
    if !b.kinds.is_empty() {
        let marks: Vec<String> = b.kinds.iter().map(|k| a.push(k.word().to_owned())).collect();
        filters.push(format!("i.kind IN ({})", marks.join(", ")));
    }
    // What holds a title shares its genres and studios: an episode has its show's. Only the title's own are matched.
    if let Some(genre) = &b.genre {
        let n = a.push(genre.clone());
        filters.push(format!("EXISTS (SELECT 1 FROM json_each(i.genres) g WHERE g.value = {n} COLLATE NOCASE)"));
    }
    if let Some(studio) = &b.studio {
        let n = a.push(studio.clone());
        filters.push(format!("EXISTS (SELECT 1 FROM json_each(i.studios) g WHERE g.value = {n} COLLATE NOCASE)"));
    }
    if let Some(network) = &b.network {
        let n = a.push(network.clone());
        filters.push(format!("json_extract(i.extra, '$.network') = {n} COLLATE NOCASE"));
    }
    if let Some(tag) = &b.tag {
        let n = a.push(tag.clone());
        filters.push(format!("EXISTS (SELECT 1 FROM json_each(i.tags) g WHERE g.value = {n} COLLATE NOCASE)"));
    }
    if let Some(service) = &b.service {
        let n = a.push(service.clone());
        filters.push(format!("EXISTS (SELECT 1 FROM item_listings l WHERE l.item_id = i.id AND l.service = {n})"));
    }
    if let Some(year) = b.year {
        let n = a.push(year);
        filters.push(format!("i.year = {n}"));
    }
    if let Some(decade) = b.decade {
        let (from, to) = (a.push(decade), a.push(decade + 9));
        filters.push(format!("i.year BETWEEN {from} AND {to}"));
    }
    if let Some(content) = &b.content {
        let n = a.push(content.clone());
        filters.push(format!("i.content_rating = {n} COLLATE NOCASE"));
    }
    if let Some(min) = b.min_rating {
        let n = a.push(min);
        filters.push(format!("i.rating >= {n}"));
    }
    if let Some(size) = &b.resolution {
        let n = a.push(size.to_ascii_lowercase());
        filters.push(format!("({SIZE}) = {n}"));
    }
    if let Some(watched) = b.watched {
        let n = a.push(account);
        let sql = watched_sql(&n);
        filters.push(if watched { format!("({sql})") } else { format!("NOT ({sql})") });
    }
    if b.liked {
        let n = a.push(account);
        filters.push(format!(
            "EXISTS (SELECT 1 FROM item_reactions r WHERE r.account_id = {n} AND r.item_id = i.id AND r.value = 1)"
        ));
    }
    if let Some(state) = &b.reading {
        let n = a.push(account);
        let started = format!(
            "EXISTS (SELECT 1 FROM progress q WHERE q.account_id = {n} AND q.item_id = i.id AND q.watched = 0 AND q.position_ms > 0)"
        );
        let finished = format!(
            "EXISTS (SELECT 1 FROM progress q WHERE q.account_id = {n} AND q.item_id = i.id AND q.watched = 1)"
        );
        filters.push(match state.as_str() {
            "reading" => started,
            "finished" => finished,
            _ => format!("NOT {started} AND NOT {finished}"),
        });
    }
    if let Some(format) = &b.format {
        let wanted: Vec<&str> = match format.as_str() {
            "cbz" => vec!["cbz", "cbr", "cb7", "cbt"],
            other => vec![other],
        };
        let marks: Vec<String> = wanted.iter().map(|f| a.push((*f).to_owned())).collect();
        filters.push(format!("json_extract(i.extra, '$.format') IN ({})", marks.join(", ")));
    }
    if let Some(artist) = &b.artist {
        let n = a.push(artist.clone());
        filters.push(format!("(i.album_artist = {n} COLLATE NOCASE OR i.artist = {n} COLLATE NOCASE)"));
    }
    if let Some(series) = &b.series {
        let n = a.push(series.clone());
        filters.push(format!("i.album = {n} COLLATE NOCASE"));
    }
    if let Some(words) = &b.search {
        let Some(fts) = crate::search::fts_query(words) else {
            filters.push("0".into());
            return Ok((filters.join(" AND "), a.0));
        };
        let n = a.push(fts);
        filters.push(format!("i.id IN (SELECT rowid FROM items_search WHERE items_search MATCH {n})"));
    }
    if b.with_backdrop {
        filters.push("EXISTS (SELECT 1 FROM item_pictures bp WHERE bp.item_id = i.id AND bp.role = 'backdrop')".into());
    }
    if let Some(id) = b.exclude {
        let n = a.push(id);
        filters.push(format!("i.id != {n}"));
    }
    Ok((filters.join(" AND "), a.0))
}

fn order_of(b: &Browse, a: &mut Vec<Value>) -> String {
    let (key, natural_desc) = match b.sort {
        BrowseSort::Title => ("i.sort_title", false),
        BrowseSort::Added => ("i.added_at", true),
        BrowseSort::Newest => ("coalesce(i.year, 0)", true),
        BrowseSort::Oldest => ("coalesce(i.year, 9999)", false),
        BrowseSort::Rating => ("coalesce(i.rating, 0)", true),
        BrowseSort::Quality => {
            ("coalesce(json_extract(i.extra, '$.width'), 0) * coalesce(json_extract(i.extra, '$.height'), 0)", true)
        }
        BrowseSort::Number => ("coalesce(i.disc_number, 0) * 100000 + coalesce(i.number, 0)", false),
        BrowseSort::Artist => ("lower(coalesce(i.album_artist, i.artist, ''))", false),
        BrowseSort::Series => ("lower(coalesce(i.album, '')) || printf('%08d', coalesce(i.number, 0))", false),
        BrowseSort::Shuffle => {
            a.push(Value::Integer(b.seed.rem_euclid(1 << 31)));
            return format!("((i.id + ?{}) * 2654435761) % 4294967296, i.id", a.len());
        }
    };
    let desc = natural_desc != b.descending;
    let dir = if desc { "DESC" } else { "ASC" };
    format!("{key} {dir}, i.sort_title {dir}, i.id {dir}")
}

fn browse(c: &Connection, viewer: &Viewer, b: &Browse) -> Result<Found, Error> {
    let (base, mut args) = clauses(viewer, b, c)?;
    let total: i64 =
        c.query_row(&format!("SELECT count(*) FROM {FROM} WHERE {base}"), params_from_iter(&args), |r| r.get(0))?;
    let order = order_of(b, &mut args);
    let limit = b.limit.clamp(1, MAX_BROWSE) as i64;
    args.push(Value::Integer(limit));
    let n = args.len();
    args.push(Value::Integer(b.offset as i64));
    let sql = format!("SELECT {COLUMNS} FROM {FROM} WHERE {base} ORDER BY {order} LIMIT ?{n} OFFSET ?{}", n + 1);
    let found = c
        .prepare(&sql)?
        .query_map(params_from_iter(args.iter().map(|v| v as &dyn ToSql)), items::item)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Found { items: found, total: usize::try_from(total).unwrap_or(0) })
}

/// The values a column holds in a library's visible titles, most titles first.
fn popular(c: &Connection, viewer: &Viewer, library: i64, values: &str, limit: usize) -> Result<Vec<String>, Error> {
    let (limits_sql, mut args) = items::limits(viewer);
    args.push(Value::Integer(library));
    let n = args.len();
    let sql = format!(
        "SELECT v.value FROM {FROM}, json_each({values}) v WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) \
         AND i.library_id = ?{n} AND i.parent_id IS NULL AND v.value != '' GROUP BY v.value COLLATE NOCASE \
         ORDER BY count(*) DESC, v.value LIMIT {limit}"
    );
    Ok(c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?)
}

fn facets(c: &Connection, viewer: &Viewer, library: i64) -> Result<Facets, Error> {
    if !viewer.limits.allows_library(library) {
        return Err(Error::NotFound);
    }
    let (limits_sql, mut args) = items::limits(viewer);
    args.push(Value::Integer(library));
    let n = args.len();
    let base = format!(
        "FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND i.library_id = ?{n} AND i.parent_id IS NULL"
    );
    let years: Vec<i64> = c
        .prepare(&format!("SELECT DISTINCT i.year {base} AND i.year > 0 ORDER BY i.year DESC LIMIT 200"))?
        .query_map(params_from_iter(&args), |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut decades: Vec<i64> = years.iter().map(|y| y / 10 * 10).collect();
    decades.dedup();
    let contents: Vec<String> = c
        .prepare(&format!(
            "SELECT i.content_rating {base} AND coalesce(i.content_rating, '') != '' GROUP BY i.content_rating \
             ORDER BY count(*) DESC, i.content_rating LIMIT 30"
        ))?
        .query_map(params_from_iter(&args), |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let sizes: HashSet<String> = c
        .prepare(&format!("SELECT DISTINCT {SIZE} {base}"))?
        .query_map(params_from_iter(&args), |r| r.get::<_, Option<String>>(0))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .collect();
    let networks: Vec<String> = c
        .prepare(&format!(
            "SELECT json_extract(i.extra, '$.network') {base} AND coalesce(json_extract(i.extra, '$.network'), '') != '' \
             GROUP BY json_extract(i.extra, '$.network') COLLATE NOCASE ORDER BY count(*) DESC LIMIT 60"
        ))?
        .query_map(params_from_iter(&args), |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(Facets {
        genres: popular(c, viewer, library, "i.genres", 60)?,
        decades,
        years,
        contents,
        resolutions: ["4k", "1080p", "720p", "sd"]
            .into_iter()
            .filter(|s| sizes.contains(*s))
            .map(str::to_owned)
            .collect(),
        studios: popular(c, viewer, library, "i.studios", 60)?,
        networks,
        tags: popular(c, viewer, library, "i.tags", 60)?,
    })
}

/// How many episodes each show, season or album holds and how many of those the viewer hasn't finished.
fn counts(c: &Connection, viewer: &Viewer, ids: &[i64]) -> Result<HashMap<i64, Counts>, Error> {
    let mut found = HashMap::new();
    for id in ids {
        let (total, unwatched): (i64, i64) = c.query_row(
            "SELECT count(*), coalesce(sum(NOT EXISTS (SELECT 1 FROM progress q WHERE q.account_id = ?2 AND q.item_id = x.id AND q.watched = 1)), 0)
             FROM items x
             WHERE x.missing = 0 AND x.hidden = 0 AND x.kind IN ('episode', 'track')
               AND (x.parent_id = ?1 OR x.parent_id IN (SELECT s.id FROM items s WHERE s.parent_id = ?1))",
            [id, &viewer.account.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        found.insert(*id, Counts { total, unwatched });
    }
    Ok(found)
}

fn seasons(c: &Connection, viewer: &Viewer, show: i64) -> Result<Vec<SeasonRow>, Error> {
    let show = items::get(c, viewer, show)?;
    if show.kind != ItemKind::Show {
        return Err(Error::NotFound);
    }
    let (limits_sql, mut args) = items::limits(viewer);
    args.push(Value::Integer(show.id));
    let n = args.len();
    let sql = format!(
        "SELECT {COLUMNS} FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND i.parent_id = ?{n} AND i.kind = 'season' \
         ORDER BY coalesce(i.number, 0), i.id"
    );
    let found: Vec<Item> =
        c.prepare(&sql)?.query_map(params_from_iter(&args), items::item)?.collect::<Result<_, _>>()?;
    let ids: Vec<i64> = found.iter().map(|s| s.id).collect();
    let held = counts(c, viewer, &ids)?;
    Ok(found
        .into_iter()
        .map(|s| {
            let k = held.get(&s.id).copied().unwrap_or_default();
            // A season's own name, unless it is only "Season 2" again.
            let number = s.number.unwrap_or(0);
            let plain = format!("Season {number}");
            let title = if s.title.eq_ignore_ascii_case(&plain) { String::new() } else { s.title };
            SeasonRow { id: s.id, number, title, episodes: k.total, unwatched: k.unwatched }
        })
        .filter(|s| s.episodes > 0)
        .collect())
}

/// The season to show when none was asked for: the first with something left to watch, else the first that isn't the
/// specials.
fn default_season(rows: &[SeasonRow]) -> Option<i64> {
    let next = rows.iter().find(|s| s.number > 0 && s.unwatched > 0);
    let first = rows.iter().find(|s| s.number > 0).or(rows.first());
    next.or(first).map(|s| s.number)
}

fn credits(c: &Connection, viewer: &Viewer, item: i64) -> Result<Vec<Credit>, Error> {
    let found = items::get(c, viewer, item)?;
    let sql = "SELECT p.id, p.name, cr.role, cr.department, cr.job, cr.character, coalesce(p.photo, '') != '' FROM credits cr
               JOIN people p ON p.id = cr.person_id WHERE cr.item_id = ?1 ORDER BY cr.role = 'crew', cr.position, p.name";
    Ok(c.prepare(sql)?
        .query_map([found.id], |r| {
            Ok(Credit {
                person: r.get(0)?,
                name: r.get(1)?,
                role: r.get(2)?,
                department: r.get(3)?,
                job: r.get(4)?,
                character: r.get(5)?,
                photo: r.get(6)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

/// Whether a credit belongs to a part of the credits: all, cast, guests, a department, or crew (everyone behind the
/// camera).
pub fn credit_in_part(credit: &Credit, part: &str) -> bool {
    match part {
        "" | "all" => true,
        "cast" => credit.role == "cast",
        "guests" | "guest" => credit.role == "guest",
        "crew" => credit.role == "crew",
        other => {
            let departments = DEPARTMENTS.iter().find(|(word, _)| *word == other).map(|(_, d)| *d);
            credit.role == "crew"
                && departments.is_some_and(|d| d.iter().any(|d| credit.department.eq_ignore_ascii_case(d)))
        }
    }
}

fn person(c: &Connection, viewer: &Viewer, id: i64) -> Result<Person, Error> {
    let (limits_sql, mut args) = items::limits(viewer);
    args.push(Value::Integer(id));
    let n = args.len();
    let titles: i64 = c.query_row(
        &format!(
            "SELECT count(DISTINCT i.id) FROM credits cr JOIN items i ON i.id = cr.item_id
               LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items g ON g.id = p.parent_id
             WHERE cr.person_id = ?{n} AND i.missing = 0 AND i.hidden = 0 AND ({limits_sql})"
        ),
        params_from_iter(&args),
        |r| r.get(0),
    )?;
    let (name, details, photo): (String, String, bool) = c
        .query_row("SELECT name, details, coalesce(photo, '') != '' FROM people WHERE id = ?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?
        .ok_or(Error::NotFound)?;
    if titles == 0 {
        // Someone who is only in what the viewer may not see isn't there for them.
        return Err(Error::NotFound);
    }
    let d: serde_json::Value = serde_json::from_str(&details).unwrap_or_default();
    let text = |k: &str| d[k].as_str().unwrap_or_default().to_owned();
    let place = |when: String, place: String| match (when.is_empty(), place.is_empty()) {
        (false, false) => format!("{when}, {place}"),
        (false, true) => when,
        _ => place,
    };
    Ok(Person {
        id,
        name,
        born: place(text("born"), text("birthplace")),
        died: text("died"),
        known_for: text("knownFor"),
        titles,
        photo,
    })
}

/// The films and shows of a person (not their episodes, which the show stands for), newest first. A part keeps the
/// credits of that part.
fn filmography(
    c: &Connection,
    viewer: &Viewer,
    person: i64,
    part: &str,
    offset: usize,
    limit: usize,
) -> Result<Found, Error> {
    let (limits_sql, mut args) = items::limits(viewer);
    args.push(Value::Integer(person));
    let n = args.len();
    let mut kept: Vec<String> = Vec::new();
    match part {
        "" | "all" => {}
        "cast" | "guests" | "guest" | "crew" => {
            kept.push(format!("cr.role = '{}'", if part == "guests" { "guest" } else { part }));
        }
        other => {
            let Some((_, departments)) = DEPARTMENTS.iter().find(|(word, _)| *word == other) else {
                return Ok(Found::default());
            };
            let list: Vec<String> = departments.iter().map(|d| format!("'{d}'")).collect();
            kept.push(format!("cr.role = 'crew' AND lower(cr.department) IN ({})", list.join(", ")));
        }
    }
    let filter = if kept.is_empty() { String::new() } else { format!("AND {}", kept.join(" AND ")) };
    let base = format!(
        "FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND i.kind IN ('movie', 'show', 'video') \
         AND i.id IN (SELECT cr.item_id FROM credits cr WHERE cr.person_id = ?{n} {filter})"
    );
    let total: i64 = c.query_row(&format!("SELECT count(*) {base}"), params_from_iter(&args), |r| r.get(0))?;
    args.push(Value::Integer(limit.clamp(1, MAX_BROWSE) as i64));
    args.push(Value::Integer(offset as i64));
    let (l, o) = (args.len() - 1, args.len());
    let sql =
        format!("SELECT {COLUMNS} {base} ORDER BY coalesce(i.year, 0) DESC, i.sort_title, i.id LIMIT ?{l} OFFSET ?{o}");
    let items = c.prepare(&sql)?.query_map(params_from_iter(&args), items::item)?.collect::<Result<Vec<_>, _>>()?;
    Ok(Found { items, total: usize::try_from(total).unwrap_or(0) })
}

/// The title with this name and artist, such as an album.
fn named(
    c: &Connection,
    viewer: &Viewer,
    library: i64,
    kind: ItemKind,
    title: &str,
    artist: Option<&str>,
) -> Result<Item, Error> {
    if !viewer.limits.allows_library(library) {
        return Err(Error::NotFound);
    }
    let (limits_sql, mut args) = items::limits(viewer);
    let mut filters = vec!["i.missing = 0".to_owned(), "i.hidden = 0".to_owned(), format!("({limits_sql})")];
    for (sql, value) in [
        ("i.library_id = ?", Value::Integer(library)),
        ("i.kind = ?", Value::Text(kind.word().to_owned())),
        ("i.title = ? COLLATE NOCASE", Value::Text(title.to_owned())),
    ] {
        args.push(value);
        filters.push(sql.replace('?', &format!("?{}", args.len())));
    }
    if let Some(artist) = artist.filter(|a| !a.is_empty()) {
        args.push(Value::Text(artist.to_owned()));
        let n = args.len();
        filters.push(format!("(i.album_artist = ?{n} COLLATE NOCASE OR i.artist = ?{n} COLLATE NOCASE)"));
    }
    let sql = format!("SELECT {COLUMNS} FROM {FROM} WHERE {} ORDER BY i.id LIMIT 1", filters.join(" AND "));
    c.prepare(&sql)?.query_row(params_from_iter(&args), items::item).optional()?.ok_or(Error::NotFound)
}

/// The formats of a title's files, with their sizes.
fn formats_of(c: &Connection, viewer: &Viewer, item: i64) -> Result<Vec<(String, i64)>, Error> {
    let found = items::get(c, viewer, item)?;
    let mut stmt = c.prepare("SELECT path, size FROM media_files WHERE item_id = ?1 AND missing = 0 ORDER BY part")?;
    let rows: Vec<(String, i64)> =
        stmt.query_map([found.id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    Ok(rows
        .into_iter()
        .map(|(path, size)| (path.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase()), size))
        .collect())
}

impl Library {
    /// Titles by what they are about and how they sort, a page at a time.
    pub async fn browse(&self, viewer: &Viewer, query: Browse) -> Result<Found, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| browse(c, &viewer, &query)).await
    }

    /// The choices of each filter in a library, from the titles the viewer may see.
    pub async fn facets(&self, viewer: &Viewer, library: i64) -> Result<Facets, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| facets(c, &viewer, library)).await
    }

    /// The genres of a library, most titles first.
    pub async fn genres(&self, viewer: &Viewer, library: i64) -> Result<Vec<String>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                if !viewer.limits.allows_library(library) {
                    return Err(Error::NotFound);
                }
                popular(c, &viewer, library, "i.genres", 200)
            })
            .await
    }

    /// A show's seasons, with how many episodes each holds and how many the viewer hasn't finished.
    pub async fn seasons(&self, viewer: &Viewer, show: i64) -> Result<Vec<SeasonRow>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| seasons(c, &viewer, show)).await
    }

    /// A season of a show, in order: the one asked for, else the one of the next episode to watch, else the first that
    /// isn't the specials. Gives the episodes and the season's number.
    pub async fn season_episodes(
        &self,
        viewer: &Viewer,
        show: i64,
        season: Option<i64>,
        offset: usize,
        limit: usize,
    ) -> Result<(Found, Option<i64>), Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let rows = seasons(c, &viewer, show)?;
                let number = match season {
                    Some(n) => Some(n),
                    None => default_season(&rows),
                };
                let Some(row) = number.and_then(|n| rows.iter().find(|s| s.number == n)) else {
                    return Ok((Found::default(), number));
                };
                let query = Browse {
                    parent: Some(row.id),
                    kinds: vec![ItemKind::Episode],
                    sort: BrowseSort::Number,
                    offset,
                    limit,
                    ..Browse::default()
                };
                Ok((browse(c, &viewer, &query)?, number))
            })
            .await
    }

    /// How many episodes (or songs) each of these shows, seasons or albums holds, and how many the viewer hasn't
    /// finished.
    pub async fn counts(&self, viewer: &Viewer, ids: &[i64]) -> Result<HashMap<i64, Counts>, Error> {
        let (viewer, ids) = (viewer.clone(), ids.to_vec());
        self.db.read(move |c| counts(c, &viewer, &ids)).await
    }

    /// Which of these titles are on the viewer's Watch later list.
    pub async fn on_watch_later(&self, viewer: &Viewer, ids: &[i64]) -> Result<HashSet<i64>, Error> {
        if ids.is_empty() {
            return Ok(HashSet::new());
        }
        let (account, ids) = (viewer.account.id, ids.to_vec());
        self.db
            .read(move |c| {
                let marks = vec!["?"; ids.len()].join(", ");
                let sql = format!(
                    "SELECT x.item_id FROM collection_items x JOIN collections l ON l.id = x.collection_id
                     WHERE l.owner_id = ? AND l.system = 'watchlater' AND x.item_id IN ({marks})"
                );
                let mut args = vec![Value::Integer(account)];
                args.extend(ids.into_iter().map(Value::Integer));
                Ok(c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// The people in a title, in billing order and then the crew.
    pub async fn credits(&self, viewer: &Viewer, item: i64) -> Result<Vec<Credit>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| credits(c, &viewer, item)).await
    }

    /// A person, when they are in something the viewer may see.
    pub async fn person(&self, viewer: &Viewer, id: i64) -> Result<Person, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| person(c, &viewer, id)).await
    }

    /// The films and shows a person is in, newest first, narrowed to a part of their work.
    pub async fn filmography(
        &self,
        viewer: &Viewer,
        person: i64,
        part: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Found, Error> {
        let (viewer, part) = (viewer.clone(), part.to_owned());
        self.db.read(move |c| filmography(c, &viewer, person, &part, offset, limit)).await
    }

    /// The album or artist with this name in a library.
    pub async fn named(
        &self,
        viewer: &Viewer,
        library: i64,
        kind: ItemKind,
        title: &str,
        artist: Option<&str>,
    ) -> Result<Item, Error> {
        let (viewer, title, artist) = (viewer.clone(), title.to_owned(), artist.map(str::to_owned));
        self.db.read(move |c| named(c, &viewer, library, kind, &title, artist.as_deref())).await
    }

    /// The formats of a title's files (`epub`, `pdf`) with their sizes in bytes.
    pub async fn formats_of(&self, viewer: &Viewer, item: i64) -> Result<Vec<(String, i64)>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| formats_of(c, &viewer, item)).await
    }

    /// Where each of these titles' files come from, for a list: a plain file, a disc image or a disc's folder.
    pub async fn item_sources(&self, ids: &[i64]) -> Result<BTreeMap<i64, items::ItemSource>, Error> {
        let mut found = BTreeMap::new();
        for id in ids {
            if let Ok(s) = self.item_source(*id).await {
                found.insert(*id, s);
            }
        }
        Ok(found)
    }
}

/// What holds an episode: its show and season.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    /// The show's number.
    pub show: i64,
    /// The show's name.
    pub show_title: String,
    /// The season's number.
    pub season: i64,
}

impl Library {
    /// The show and season each of these episodes is in, for a list.
    pub async fn homes_of(&self, ids: &[i64]) -> Result<HashMap<i64, Home>, Error> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids = ids.to_vec();
        self.db
            .read(move |c| {
                let marks = vec!["?"; ids.len()].join(", ");
                let sql = format!(
                    "SELECT e.id, sh.id, sh.title, coalesce(s.number, 0) FROM items e JOIN items s ON s.id = e.parent_id
                     JOIN items sh ON sh.id = s.parent_id WHERE e.kind = 'episode' AND e.id IN ({marks})"
                );
                let args: Vec<Value> = ids.into_iter().map(Value::Integer).collect();
                Ok(c.prepare(&sql)?
                    .query_map(params_from_iter(&args), |r| {
                        Ok((r.get(0)?, Home { show: r.get(1)?, show_title: r.get(2)?, season: r.get(3)? }))
                    })?
                    .collect::<Result<_, _>>()?)
            })
            .await
    }
}

/// A section of a title: where it starts and ends, and what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    /// intro, credits, recap and the like.
    pub kind: String,
    /// Where it came from: file, chapters, detected or manual.
    pub source: String,
    /// Where it starts.
    pub start_ms: i64,
    /// Where it ends.
    pub end_ms: i64,
    /// What it is called.
    pub label: String,
}

impl Library {
    /// The sections of a title the viewer may see, in order.
    pub async fn markers_of(&self, viewer: &Viewer, item: i64) -> Result<Vec<Marker>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let found = items::get(c, &viewer, item)?;
                let mut stmt = c.prepare(
                    "SELECT kind, source, start_ms, end_ms, label FROM markers WHERE item_id = ?1 ORDER BY start_ms, kind",
                )?;
                let rows = stmt.query_map([found.id], |r| {
                    Ok(Marker { kind: r.get(0)?, source: r.get(1)?, start_ms: r.get(2)?, end_ms: r.get(3)?, label: r.get(4)? })
                })?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// People in what the viewer may see whose names hold these words, the best known first.
    pub async fn find_people(
        &self,
        viewer: &Viewer,
        words: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<Person>, Error> {
        if crate::search::fts_query(words).is_none() {
            return Ok(Vec::new());
        }
        let like = format!("%{}%", words.trim().replace(['%', '_'], ""));
        let (viewer, limit) = (viewer.clone(), limit.clamp(1, MAX_BROWSE) as i64);
        self.db
            .read(move |c| {
                let ids: Vec<i64> = c
                    .prepare(
                        "SELECT p.id FROM people p WHERE p.name LIKE ?1 ORDER BY (SELECT count(*) FROM credits x WHERE x.person_id = p.id) DESC, p.sort_name, p.id LIMIT ?2 OFFSET ?3",
                    )?
                    .query_map(params_from_iter([Value::Text(like), Value::Integer(limit * 4), Value::Integer(offset as i64)]), |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                // Someone only in what the viewer may not see isn't there for them.
                let mut found = Vec::new();
                for id in ids {
                    if let Ok(p) = person(c, &viewer, id) {
                        found.push(p);
                    }
                    if found.len() as i64 >= limit {
                        break;
                    }
                }
                Ok(found)
            })
            .await
    }
}

impl Library {
    /// The parts of a person's work that have titles the viewer may see, in the order a page lists them: cast, guest
    /// appearances, the departments, and the rest of the crew.
    pub async fn person_parts(&self, viewer: &Viewer, person: i64) -> Result<Vec<String>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let (limits_sql, mut args) = items::limits(&viewer);
                args.push(Value::Integer(person));
                let n = args.len();
                let sql = format!(
                    "SELECT DISTINCT cr.role, lower(cr.department) FROM {FROM} JOIN credits cr ON cr.item_id = i.id
                     WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND i.kind IN ('movie', 'show', 'video')
                       AND cr.person_id = ?{n}"
                );
                let found: Vec<(String, String)> = c
                    .prepare(&sql)?
                    .query_map(params_from_iter(&args), |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<_, _>>()?;
                let mut parts: HashSet<&'static str> = HashSet::new();
                for (role, department) in found {
                    parts.insert(match role.as_str() {
                        "cast" => "cast",
                        "guest" => "guests",
                        _ => DEPARTMENTS
                            .iter()
                            .find(|(_, held)| held.contains(&department.as_str()))
                            .map_or("crew", |(word, _)| *word),
                    });
                }
                let order = [
                    "cast",
                    "guests",
                    "directing",
                    "writing",
                    "production",
                    "camera",
                    "lighting",
                    "editing",
                    "sound",
                    "art",
                    "costume",
                    "crew",
                ];
                Ok(order.into_iter().filter(|p| parts.contains(p)).map(str::to_owned).collect())
            })
            .await
    }

    /// The series, or the authors, of the books and comics in a library the viewer may see, by name.
    pub async fn book_groups(&self, viewer: &Viewer, library: i64, authors: bool) -> Result<Vec<String>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                if !viewer.limits.allows_library(library) {
                    return Err(Error::NotFound);
                }
                let column = if authors { "i.album_artist" } else { "i.album" };
                let (limits_sql, mut args) = items::limits(&viewer);
                args.push(Value::Integer(library));
                let n = args.len();
                let sql = format!(
                    "SELECT {column} FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND i.library_id = ?{n}
                       AND i.kind IN ('book', 'comic') AND coalesce({column}, '') != ''
                     GROUP BY {column} COLLATE NOCASE ORDER BY {column} COLLATE NOCASE"
                );
                Ok(c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await
    }
}

impl Library {
    /// Where a person's photo is: a web address, `cache:NAME`, or a file inside one of the libraries' folders. Nothing for
    /// someone the viewer may not see (they are only in titles it may not), or with no photo.
    pub async fn person_photo(&self, viewer: &Viewer, id: i64) -> Result<Option<String>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                person(c, &viewer, id)?;
                let photo: Option<String> =
                    c.query_row("SELECT photo FROM people WHERE id = ?1", [id], |r| r.get(0))?;
                let Some(photo) = photo.filter(|p| !p.is_empty()) else { return Ok(None) };
                if photo.starts_with("http://") || photo.starts_with("https://") || photo.starts_with("cache:") {
                    return Ok(Some(photo));
                }
                let roots: Vec<String> = c
                    .prepare("SELECT path FROM library_folders")?
                    .query_map([], |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                let inside = std::fs::canonicalize(&photo).is_ok_and(|real| {
                    roots.iter().any(|root| std::fs::canonicalize(root).is_ok_and(|r| real.starts_with(r)))
                });
                Ok(inside.then_some(photo))
            })
            .await
    }

    /// Keeps a person's photo as the cached picture it was fetched into, so it is not fetched again.
    pub async fn set_person_photo(&self, id: i64, reference: &str) -> Result<(), Error> {
        let reference = reference.to_owned();
        self.db
            .write(move |c| {
                c.execute("UPDATE people SET photo = ?2 WHERE id = ?1", wms_db::rusqlite::params![id, reference])?;
                Ok(())
            })
            .await
    }
}

/// The group of credits a credit is in, by the words a page lists them under.
pub fn credit_group(credit: &Credit) -> &'static str {
    match credit.role.as_str() {
        "cast" => "cast",
        "guest" => "guests",
        _ => {
            let department = credit.department.to_lowercase();
            DEPARTMENTS.iter().find(|(_, held)| held.contains(&department.as_str())).map_or("crew", |(word, _)| *word)
        }
    }
}
