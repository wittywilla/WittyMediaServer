// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a library can be browsed by: every value of every filter with how many titles have it, and the shelves made
//! from them (categories, studios, networks, collections, film series and streaming services). Only what the viewer may
//! see is counted.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension as _, params_from_iter, types::Value};
use wms_pictures::logos::brand_key;

use crate::browse::{size_of, title_disc};
use crate::categories::{Arranged, Category, arrange};
use crate::items::{self, FROM};
use crate::{Error, Library};

/// One value of a filter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facet {
    /// What the filter takes.
    pub value: String,
    /// What it is called.
    pub label: String,
    /// How many titles have it. A show counts once, whatever its episodes have.
    pub count: i64,
}

/// The values of each filter.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facets {
    /// Categories, most titles first.
    pub genres: Vec<Facet>,
    /// Studios, most titles first.
    pub studios: Vec<Facet>,
    /// Networks, most titles first.
    pub networks: Vec<Facet>,
    /// First years of decades, newest first.
    pub decades: Vec<Facet>,
    /// Years, newest first.
    pub years: Vec<Facet>,
    /// Certificates, by name.
    pub contents: Vec<Facet>,
    /// 4k, 1080p, 720p, sd.
    pub resolutions: Vec<Facet>,
    /// Languages spoken, most titles first.
    pub audio: Vec<Facet>,
    /// Languages of subtitles, in the file and beside it, most titles first.
    pub subtitles: Vec<Facet>,
    /// What the sound is made as, such as AC-3 5.1.
    pub audio_formats: Vec<Facet>,
    /// Tags, most titles first.
    pub tags: Vec<Facet>,
    /// Editions, such as Director's Cut.
    pub editions: Vec<Facet>,
    /// Film series with at least two films here, by name.
    pub series: Vec<Facet>,
    /// video, dvd, bluray and show.
    pub kinds: Vec<Facet>,
    /// Streaming services that list a title, when listings are on.
    pub services: Vec<Facet>,
}

/// What a library's page is made of.
#[derive(Debug, Clone)]
pub struct Browsed {
    /// Every value of every filter. `None` where saying them takes reading every episode and nobody asked.
    pub facets: Option<Facets>,
    /// Its shelves, without the hidden categories.
    pub shelves: Shelves,
}

/// A list of titles a shelf shows as one card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfCard {
    /// The collection's number. A film series, which is made from the films' details, has none.
    pub collection: Option<i64>,
    /// Its name.
    pub name: String,
    /// How many titles of the library it holds.
    pub count: i64,
    /// A picture of one of them, for getPicture.
    pub picture: Option<String>,
}

/// What a library's page is made of.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shelves {
    /// Categories, as they are arranged.
    pub categories: Vec<Category>,
    /// Studios, most titles first.
    pub studios: Vec<Facet>,
    /// Networks, most titles first.
    pub networks: Vec<Facet>,
    /// Film series, then collections with something from the library.
    pub collections: Vec<ShelfCard>,
    /// Streaming services that list a title, when listings are on.
    pub services: Vec<Facet>,
}

/// What counting needs to know of a title.
pub(crate) struct Fact {
    pub id: i64,
    kind: String,
    pub genres: Vec<String>,
    studios: Vec<String>,
    tags: Vec<String>,
    year: Option<i64>,
    content: String,
    pub rating: f64,
    network: String,
    series: String,
    editions: Vec<String>,
    size: BTreeSet<String>,
    audio: BTreeSet<String>,
    subtitles: BTreeSet<String>,
    audio_format: String,
    disc: String,
    /// The role of a picture to show it by.
    pub art: Option<String>,
}

impl Fact {
    /// Its picture's id.
    pub(crate) fn picture(&self) -> Option<String> {
        self.art.as_ref().map(|role| format!("{}-{role}", self.id))
    }
}

/// A language as the filters name it: its short code, or the tag itself when it is no language the server knows. Nothing
/// for a track that doesn't say.
pub(crate) fn language(tag: &str) -> Option<String> {
    let tag = tag.trim().to_lowercase();
    if tag.is_empty() || tag == "und" {
        return None;
    }
    Some(wms_scan::subtitles::normalize_language(&tag).map_or(tag, str::to_owned))
}

fn list(json: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let all: Vec<String> = serde_json::from_str(json).unwrap_or_default();
    all.into_iter().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty() && seen.insert(s.to_lowercase())).collect()
}

fn languages(json: Option<String>) -> impl Iterator<Item = String> {
    list(&json.unwrap_or_default()).into_iter().filter_map(|l| language(&l))
}

/// The top-level titles of a library, or the films, shows and videos of every library. With `held`, a show also has the
/// picture sizes and languages of its episodes, and each title those of the subtitle files beside it: only the filters
/// count these, and a library of shows takes reading every episode to say them.
pub(crate) fn facts(c: &Connection, viewer: &Viewer, library: Option<i64>, held: bool) -> Result<Vec<Fact>, Error> {
    if library.is_some_and(|l| !viewer.limits.allows_library(l)) {
        return Err(Error::NotFound);
    }
    let (limits_sql, mut args) = items::limits(viewer);
    let place = match library {
        Some(l) => {
            args.push(Value::Integer(l));
            items::listed_in(c, l)?.replace('?', &format!("?{}", args.len()))
        }
        None => "1".to_owned(),
    };
    let kinds = if library.is_some() { "i.kind != 'extra'" } else { "i.kind IN ('movie', 'show', 'video')" };
    let seen = format!("i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND {place}");
    let extra = |key: &str| format!("json_extract(i.extra, '$.{key}')");
    // What only the filters count isn't read for the rest: each is another look into the title's details.
    let counted = |sql: String| if held { sql } else { "NULL".to_owned() };
    let sql = format!(
        "SELECT i.id, i.kind, i.genres, i.studios, i.tags, i.year, coalesce(i.content_rating, ''), coalesce(i.rating, 0),
           coalesce({}, ''), coalesce({}, ''), coalesce({}, ''), {}, {}, {}, coalesce({}, ''), coalesce({}, ''),
           (SELECT min(x.role) FROM item_pictures x WHERE x.item_id = i.id AND x.role IN ('backdrop', 'poster'))
         FROM {FROM} WHERE {seen} AND i.parent_id IS NULL AND i.id NOT IN (SELECT item_id FROM item_links) AND {kinds}",
        extra("network"),
        extra("series"),
        counted(extra("edition")),
        counted(size_of("i")),
        counted(extra("audioLangs")),
        counted(extra("subLangs")),
        counted(extra("audioFormat")),
        counted(title_disc("i")),
    );
    let mut found: Vec<Fact> = c
        .prepare(&sql)?
        .query_map(params_from_iter(&args), |r| {
            Ok(Fact {
                id: r.get(0)?,
                kind: r.get(1)?,
                genres: list(&r.get::<_, String>(2)?),
                studios: list(&r.get::<_, String>(3)?),
                tags: list(&r.get::<_, String>(4)?),
                year: r.get::<_, Option<i64>>(5)?.filter(|y| *y > 0),
                content: r.get(6)?,
                rating: r.get(7)?,
                network: r.get(8)?,
                series: r.get(9)?,
                editions: r
                    .get::<_, String>(10)?
                    .split('|')
                    .map(|e| e.trim().to_owned())
                    .filter(|e| !e.is_empty())
                    .collect(),
                size: r.get::<_, Option<String>>(11)?.into_iter().collect(),
                audio: languages(r.get(12)?).collect(),
                subtitles: languages(r.get(13)?).collect(),
                audio_format: r.get(14)?,
                disc: r.get(15)?,
                art: r.get(16)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    if !held {
        return Ok(found);
    }
    let at: HashMap<i64, usize> = found.iter().enumerate().map(|(n, f)| (f.id, n)).collect();
    // A show has what any of its episodes has.
    let sql = format!(
        "SELECT DISTINCT g.id, {}, {}, {} FROM {FROM} WHERE {seen} AND i.kind = 'episode' AND g.id IS NOT NULL",
        size_of("i"),
        extra("audioLangs"),
        extra("subLangs"),
    );
    let mut stmt = c.prepare(&sql)?;
    let mut rows = stmt.query(params_from_iter(&args))?;
    while let Some(r) = rows.next()? {
        if let Some(show) = at.get(&r.get(0)?).and_then(|n| found.get_mut(*n)) {
            show.size.extend(r.get::<_, Option<String>>(1)?);
            show.audio.extend(languages(r.get(2)?));
            show.subtitles.extend(languages(r.get(3)?));
        }
    }
    drop(rows);
    // Subtitle files beside a film or an episode.
    let mut stmt = c.prepare(
        "SELECT DISTINCT CASE WHEN i.kind = 'episode' THEN s.parent_id ELSE i.id END, json_extract(f.facts, '$.language')
         FROM side_files f JOIN items i ON i.id = f.item_id LEFT JOIN items s ON s.id = i.parent_id
         WHERE f.role = 'subtitle' AND i.missing = 0 AND i.hidden = 0 AND (?1 IS NULL OR i.library_id = ?1)",
    )?;
    let mut rows = stmt.query([library])?;
    while let Some(r) = rows.next()? {
        let (Some(id), Some(tag)) = (r.get::<_, Option<i64>>(0)?, r.get::<_, Option<String>>(1)?) else { continue };
        if let (Some(n), Some(l)) = (at.get(&id), language(&tag)) {
            found[*n].subtitles.insert(l);
        }
    }
    Ok(found)
}

/// Counts values that are written differently as one, under the spelling most titles use.
#[derive(Default)]
struct Tally(BTreeMap<String, BTreeMap<String, i64>>);

impl Tally {
    fn add(&mut self, key: String, name: &str) {
        if !key.is_empty() {
            *self.0.entry(key).or_default().entry(name.to_owned()).or_default() += 1;
        }
    }

    fn plain(&mut self, name: &str) {
        self.add(name.to_lowercase(), name);
    }

    /// Most titles first, then by name.
    fn popular(self) -> Vec<Facet> {
        let mut all = self.by_name();
        all.sort_by_key(|f| std::cmp::Reverse(f.count));
        all
    }

    fn by_name(self) -> Vec<Facet> {
        let mut all: Vec<Facet> = self
            .0
            .into_values()
            .filter_map(|names| {
                let count = names.values().sum();
                let (name, _) = names.into_iter().rev().max_by_key(|(_, n)| *n)?;
                Some(Facet { value: name.clone(), label: name, count })
            })
            .collect();
        all.sort_by_key(|f| f.label.to_lowercase());
        all
    }
}

fn numbers(counts: BTreeMap<i64, i64>, label: impl Fn(i64) -> String) -> Vec<Facet> {
    counts.into_iter().rev().map(|(n, count)| Facet { value: n.to_string(), label: label(n), count }).collect()
}

/// The values that are always in this order, of the ones there are.
fn fixed(counts: &HashMap<String, i64>, order: &[(&str, &str)]) -> Vec<Facet> {
    order
        .iter()
        .filter_map(|(value, label)| {
            let count = *counts.get(*value)?;
            Some(Facet { value: (*value).into(), label: (*label).into(), count })
        })
        .collect()
}

fn studios_of(facts: &[Fact]) -> Vec<Facet> {
    let mut found = Tally::default();
    for f in facts {
        let mut seen = BTreeSet::new();
        for name in &f.studios {
            let key = brand_key(name);
            if seen.insert(key.clone()) {
                found.add(key, name);
            }
        }
    }
    found.popular()
}

fn networks_of(facts: &[Fact]) -> Vec<Facet> {
    let mut found = Tally::default();
    for f in facts {
        found.add(brand_key(&f.network), &f.network);
    }
    found.popular()
}

/// The film series at least two of these films are in: collections nobody had to make.
fn series_of(facts: &[Fact]) -> Vec<Facet> {
    let mut found = Tally::default();
    for f in facts {
        found.plain(&f.series);
    }
    found.by_name().into_iter().filter(|s| s.count > 1).collect()
}

/// The streaming services that list what the viewer may see. None while listings are off.
fn services(c: &Connection, viewer: &Viewer, library: Option<i64>) -> Result<Vec<Facet>, Error> {
    if !crate::describe::listings::listings_on(c) {
        return Ok(Vec::new());
    }
    let (limits_sql, mut args) = items::limits(viewer);
    args.push(library.map_or(Value::Null, Value::Integer));
    let n = args.len();
    let sql = format!(
        "SELECT l.service, min(l.name), count(*) FROM {FROM} JOIN item_listings l ON l.item_id = i.id
         WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND (?{n} IS NULL OR i.library_id = ?{n})
         GROUP BY l.service ORDER BY 3 DESC, 2"
    );
    let rows = c
        .prepare(&sql)?
        .query_map(params_from_iter(&args), |r| Ok(Facet { value: r.get(0)?, label: r.get(1)?, count: r.get(2)? }))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

fn facets(c: &Connection, viewer: &Viewer, library: Option<i64>, facts: &[Fact]) -> Result<Facets, Error> {
    let arranged = Arranged::read(c, library)?;
    let (mut genres, mut tags, mut editions, mut formats) =
        (Tally::default(), Tally::default(), Tally::default(), Tally::default());
    let (mut contents, mut audio, mut subtitles) = (Tally::default(), Tally::default(), Tally::default());
    let (mut years, mut decades) = (BTreeMap::new(), BTreeMap::new());
    let (mut sizes, mut kinds): (HashMap<String, i64>, HashMap<String, i64>) = Default::default();
    for f in facts {
        for (key, name) in arranged.categories(&f.genres) {
            genres.add(key, &name);
        }
        f.tags.iter().for_each(|t| tags.plain(t));
        f.editions.iter().for_each(|e| editions.plain(e));
        f.audio.iter().for_each(|l| audio.plain(l));
        f.subtitles.iter().for_each(|l| subtitles.plain(l));
        formats.plain(&f.audio_format);
        contents.plain(&f.content);
        if let Some(year) = f.year {
            *years.entry(year).or_default() += 1;
            *decades.entry(year / 10 * 10).or_default() += 1;
        }
        for size in &f.size {
            *sizes.entry(size.clone()).or_default() += 1;
        }
        let kind = match (f.kind.as_str(), f.disc.as_str()) {
            ("show", _) => "show",
            ("movie" | "video", disc @ ("dvd" | "bluray")) => disc,
            ("movie" | "video", _) => "video",
            _ => continue,
        };
        *kinds.entry(kind.to_owned()).or_default() += 1;
    }
    let spoken = |mut all: Vec<Facet>| {
        for f in &mut all {
            f.label = wms_media::language_name(&f.value).map_or_else(|| f.value.clone(), str::to_owned);
        }
        all
    };
    Ok(Facets {
        genres: genres.popular(),
        studios: studios_of(facts),
        networks: networks_of(facts),
        decades: numbers(decades, |d| format!("{d}s")),
        years: numbers(years, |y| y.to_string()),
        contents: contents.by_name(),
        resolutions: fixed(&sizes, &[("4k", "4K"), ("1080p", "1080p"), ("720p", "720p"), ("sd", "SD")]),
        audio: spoken(audio.popular()),
        subtitles: spoken(subtitles.popular()),
        audio_formats: formats.popular(),
        tags: tags.popular(),
        editions: editions.popular(),
        series: series_of(facts),
        kinds: fixed(
            &kinds,
            &[("video", "Video files"), ("dvd", "DVDs"), ("bluray", "Blu-rays"), ("show", "TV shows")],
        ),
        services: services(c, viewer, library)?,
    })
}

/// The viewer's collections with something from the library in them, by name.
fn collections(c: &Connection, viewer: &Viewer, library: Option<i64>) -> Result<Vec<ShelfCard>, Error> {
    let (limits_sql, mut args) = items::limits(viewer);
    args.push(Value::Integer(viewer.account.id));
    args.push(library.map_or(Value::Null, Value::Integer));
    let (me, lib) = (args.len() - 1, args.len());
    let sql = format!(
        "SELECT l.id, l.owner_id, l.name, count(*),
           max((SELECT i.id || '-' || min(x.role) FROM item_pictures x WHERE x.item_id = i.id AND x.role IN ('backdrop', 'poster')))
         FROM {FROM} JOIN collection_items m ON m.item_id = i.id JOIN collections l ON l.id = m.collection_id
         WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND l.kind = 'manual' AND l.system = ''
           AND (l.owner_id = ?{me} OR l.shared = 1) AND (?{lib} IS NULL OR i.library_id = ?{lib})
         GROUP BY l.id ORDER BY l.name COLLATE NOCASE, l.id"
    );
    let rows: Vec<(i64, ShelfCard)> = c
        .prepare(&sql)?
        .query_map(params_from_iter(&args), |r| {
            let card = ShelfCard { collection: r.get(0)?, name: r.get(2)?, count: r.get(3)?, picture: r.get(4)? };
            Ok((r.get(1)?, card))
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows
        .into_iter()
        .filter(|(owner, card)| {
            *owner == viewer.account.id
                || !card.collection.is_some_and(|id| viewer.limits.blocked.collections.contains(&id))
        })
        .map(|(_, card)| card)
        .collect())
}

fn shelves(
    c: &Connection,
    viewer: &Viewer,
    library: Option<i64>,
    hidden: bool,
    facts: &[Fact],
) -> Result<Shelves, Error> {
    let mut cards: Vec<ShelfCard> = series_of(facts)
        .into_iter()
        .map(|s| {
            // The best film of a series stands for it.
            let best = facts
                .iter()
                .filter(|f| f.art.is_some() && f.series.to_lowercase() == s.value.to_lowercase())
                .max_by(|a, b| a.rating.total_cmp(&b.rating));
            ShelfCard { collection: None, name: s.value, count: s.count, picture: best.and_then(Fact::picture) }
        })
        .collect();
    cards.extend(collections(c, viewer, library)?);
    Ok(Shelves {
        categories: arrange(&Arranged::read(c, library)?, facts, hidden),
        studios: studios_of(facts),
        networks: networks_of(facts),
        collections: cards,
        services: services(c, viewer, library)?,
    })
}

impl Library {
    /// Every value of every filter of a library with how many titles the viewer may see have it. Without a library, those
    /// of the films, shows and videos of all of them.
    pub async fn facets(&self, viewer: &Viewer, library: Option<i64>) -> Result<Facets, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| facets(c, &viewer, library, &facts(c, &viewer, library, true)?)).await
    }

    /// What a library's page is made of. Hidden categories are for someone arranging them.
    pub async fn shelves(&self, viewer: &Viewer, library: Option<i64>, hidden: bool) -> Result<Shelves, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| shelves(c, &viewer, library, hidden, &facts(c, &viewer, library, false)?)).await
    }

    /// A library's shelves and, where they cost nothing more or `filters` asks for them, the values of its filters:
    /// both from one look at its titles.
    pub async fn browsed(&self, viewer: &Viewer, library: i64, filters: bool) -> Result<Browsed, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let kind: Option<String> =
                    c.query_row("SELECT kind FROM libraries WHERE id = ?1", [library], |r| r.get(0)).optional()?;
                let (library, all) = (Some(library), filters || kind.as_deref() != Some("shows"));
                let facts = facts(c, &viewer, library, all)?;
                Ok(Browsed {
                    facets: if all { Some(facets(c, &viewer, library, &facts)?) } else { None },
                    shelves: shelves(c, &viewer, library, false, &facts)?,
                })
            })
            .await
    }

    /// The studios (or the networks) of what the viewer may see, most titles first.
    pub async fn brands(&self, viewer: &Viewer, networks: bool, library: Option<i64>) -> Result<Vec<Facet>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let facts = facts(c, &viewer, library, false)?;
                Ok(if networks { networks_of(&facts) } else { studios_of(&facts) })
            })
            .await
    }
}
