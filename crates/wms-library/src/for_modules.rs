// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The library as modules read and change it: titles of any kind with what a module kept in them, the items of a
//! library a module holds, and what people watched. Whether a module may is asked before it comes here.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
};

use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter, types::Value as Sql};
use serde_json::Value;
use wms_core::Limits;

use crate::{
    ChangedItem, CollectionRule, Error, ItemChange, Library, collections as lists, items,
    items::TOLD_KIND,
    module_rating::{self, ModuleRating, Other, in_force},
    search,
};

/// The most smart playlists worked out for one question of which lists titles are in.
const MOST_SMART_LISTS: i64 = 200;

/// Where module fields are kept in an item's `extra`.
const FIELDS: &str = "fields";
/// The values of a module's field, given as `<module>.<name>`.
const FIELD_OF: &str = "json_each(i.extra, (SELECT CASE \
     WHEN json_type(i.extra, '$.fields.\"' || n || '\"') IS NOT NULL THEN '$.fields.\"' || n || '\"' \
     WHEN i.identified_by = substr(n, 1, instr(n, '.') - 1) THEN '$.facets.\"' || substr(n, instr(n, '.') + 1) || '\"' \
     END FROM (SELECT ? AS n)))";

/// Whether an item (`i`) is one a module put in a library it holds: its files are the module's to say, and no scan
/// takes it for gone, renames it or gives its files to another.
pub(crate) const HELD_ENTRY: &str = "json_extract(i.extra, '$.heldEntry') IS NOT NULL";

/// A title, as modules are told of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Told {
    /// Its number.
    pub id: i64,
    /// Its library.
    pub library: i64,
    /// What it is. A module's own library may hold kinds the server doesn't know.
    pub kind: String,
    /// What the server itself calls it, whatever a module made it: a kind it doesn't know is a `video`.
    pub own_kind: String,
    /// Its name.
    pub title: String,
    /// The name it sorts by.
    pub sort_title: String,
    /// Its year.
    pub year: Option<i64>,
    /// What holds it.
    pub parent: Option<i64>,
    /// When it came, in seconds since 1970.
    pub added_at: i64,
    /// When it last changed.
    pub updated_at: i64,
    /// Its tags.
    pub tags: Vec<String>,
    /// What modules keep in it, by `<module>.<name>`.
    pub fields: BTreeMap<String, Value>,
    /// The route it plays with, when a module set one.
    pub play_route: Option<String>,
    /// The module whose scan hook identified it, or that put it in a library it holds.
    pub identified_by: Option<String>,
    /// The module's own word for what it is, when it gave one.
    pub module_kind: Option<String>,
    /// Whether its files are gone.
    pub missing: bool,
    /// The pictures it has, by role.
    pub pictures: Vec<String>,
    /// Its files, in the order of its parts, with their sizes and when each was last changed, in nanoseconds since 1970
    /// as the scan found it.
    pub files: Vec<(String, i64, i64)>,
    /// Genres.
    pub genres: Vec<String>,
    /// The first of its studios.
    pub studio: Option<String>,
    /// The network it was on.
    pub network: Option<String>,
    /// The day it came out, as `YYYY-MM-DD`.
    pub released: Option<String>,
    /// Its certificate.
    pub certificate: Option<String>,
    /// The youngest age that may see it.
    pub min_age: Option<i64>,
    /// Out of 10.
    pub rating: Option<f64>,
    /// What it is about, in plain text.
    pub overview: Option<String>,
    /// When a photo was taken, by the camera's clock: YYYY-MM-DDTHH:MM:SS, with +HH:MM behind it where that is known.
    pub taken: Option<String>,
    /// Its length.
    pub runtime_ms: Option<i64>,
    /// Service ids.
    pub ids: BTreeMap<String, String>,
    /// Its number in its parent, and the last one when it is several.
    pub number: Option<i64>,
    /// The last number of a file of several episodes.
    pub number_end: Option<i64>,
    /// The number of its season.
    pub season: Option<i64>,
    /// The show it's of.
    pub show: Option<i64>,
}

/// The most extras told of one title.
const MOST_EXTRAS: usize = 64;

/// A trailer or another extra of a title, as a module is told of it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToldExtra {
    /// Its own item.
    pub id: i64,
    /// What kind it is: one of [`crate::links::EXTRA_TYPES`].
    pub kind: String,
    /// Its title.
    pub title: String,
    /// Its length.
    pub runtime_ms: Option<i64>,
    /// The youngest age that may see it: the higher of the title's and its own.
    pub min_age: Option<i64>,
}

/// Which titles a module asks for.
#[derive(Debug, Clone, Default)]
pub struct Asked {
    /// Only what someone with these limits may see. None: every title.
    pub limits: Option<Limits>,
    /// Only this library.
    pub library: Option<i64>,
    /// Only this kind, as modules are told it.
    pub kind: Option<String>,
    /// Only what is in libraries of this kind.
    pub library_kind: Option<String>,
    /// Only what has at least this score, out of 10.
    pub min_score: Option<f64>,
    /// What to put them in order by, instead of their numbers.
    pub sort: Option<ToldSort>,
    /// The other way round.
    pub desc: bool,
    /// Starts after this many.
    pub skip: usize,
    /// Words to search for.
    pub words: Option<String>,
    /// Only these, by number.
    pub ids: Option<Vec<i64>>,
    /// Only those after this one: the last of the page before.
    pub after: Option<i64>,
    /// At most this many.
    pub limit: usize,
    /// Only what this account (first) liked (1) or disliked (-1) (second).
    pub reaction: Option<(i64, i64)>,
    /// Only what has, for each of these, one of its values.
    pub wanted: Vec<(ToldFacet, Vec<String>)>,
    /// Only the items of this module: those it claimed, and the unclaimed ones of these libraries, which it holds.
    pub module: Option<(String, Vec<i64>)>,
    /// Only what has this word of its module.
    pub module_kind: Option<String>,
    /// The modules whoever is asked for may be told of: nothing is found or counted by another one. None: every module.
    pub told_of: Option<Vec<String>>,
}

impl Asked {
    /// Whether nothing may be said of this module.
    fn untold(&self, module: &str) -> bool {
        self.told_of.as_ref().is_some_and(|told| !told.iter().any(|m| m == module))
    }

    /// [`ToldFacet::sql`], with the server's own kind for the titles of a module nothing may be said of.
    fn sql(&self, facet: &ToldFacet) -> (Option<&'static str>, String, Option<String>) {
        match (facet, &self.told_of) {
            (ToldFacet::Kind, Some(told)) => {
                let theirs = "i.identified_by IN (SELECT value FROM json_each(?))";
                let own = items::ItemKind::ALL.map(|k| format!("'{}'", k.word())).join(", ");
                let own = format!("WHEN i.kind IN ({own}) THEN i.kind ELSE 'video'");
                let value = format!("CASE WHEN {theirs} THEN {TOLD_KIND} {own} END");
                (None, value, Some(serde_json::json!(told).to_string()))
            }
            _ => facet.sql(),
        }
    }

    /// Whether this is a field of a module nothing may be said of.
    fn untold_field(&self, facet: &ToldFacet) -> bool {
        matches!(facet, ToldFacet::Field(name) if self.untold(name.split_once('.').map_or(name.as_str(), |(m, _)| m)))
    }
}

/// The most values one facet is counted for.
const MOST_VALUES: i64 = 500;

/// Something titles have in common, that a module filters and counts by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToldFacet {
    /// A genre.
    Genre,
    /// The first of its studios.
    Studio,
    /// The network it was on, or its show was.
    Network,
    /// Its certificate.
    Certificate,
    /// Its year.
    Year,
    /// The ten years its year is in.
    Decade,
    /// What it is, as modules are told it.
    Kind,
    /// Its library.
    Library,
    /// A tag.
    Tag,
    /// How a title off a disc is kept: `dvd-iso`, `dvd-folder`, `bluray-iso`, `bluray-folder` or `cd-image`.
    Disc,
    /// What a module keeps in it, as `<module>.<name>`.
    Field(String),
}

impl ToldFacet {
    /// The facet of this name. None: there is no such facet.
    pub fn named(name: &str) -> Option<ToldFacet> {
        Some(match name {
            "genre" => ToldFacet::Genre,
            "studio" => ToldFacet::Studio,
            "network" => ToldFacet::Network,
            "certificate" => ToldFacet::Certificate,
            "year" => ToldFacet::Year,
            "decade" => ToldFacet::Decade,
            "kind" => ToldFacet::Kind,
            "library" => ToldFacet::Library,
            "tag" => ToldFacet::Tag,
            "disc" => ToldFacet::Disc,
            _ => {
                // The name goes into a JSON path, between quotes: it mustn't hold one.
                let field = name.split_once('.').is_some_and(|(m, f)| !m.is_empty() && !f.is_empty());
                return (field && !name.contains(['"', '\\'])).then(|| ToldFacet::Field(name.to_owned()));
            }
        })
    }

    /// The table of its values joined beside a title, when it has several, the value of one as text, and the argument
    /// the table takes. See [`Asked::sql`].
    fn sql(&self) -> (Option<&'static str>, String, Option<String>) {
        let one = |value: &str| (None, format!("CAST({value} AS TEXT)"), None);
        match self {
            ToldFacet::Genre => (Some("json_each(i.genres)"), "CAST(v.value AS TEXT)".into(), None),
            ToldFacet::Tag => (Some("json_each(i.tags)"), "CAST(v.value AS TEXT)".into(), None),
            ToldFacet::Studio => one("json_extract(i.studios, '$[0]')"),
            ToldFacet::Network => one("coalesce(nullif(i.extra ->> '$.network', ''), \
                 CASE WHEN p.kind = 'show' THEN p.extra ->> '$.network' \
                      WHEN g.kind = 'show' THEN g.extra ->> '$.network' END)"),
            ToldFacet::Certificate => one("i.content_rating"),
            ToldFacet::Year => one("i.year"),
            ToldFacet::Decade => one("(i.year - i.year % 10)"),
            ToldFacet::Kind => one(TOLD_KIND),
            ToldFacet::Library => one("i.library_id"),
            ToldFacet::Disc => one("CASE WHEN i.extra ->> '$.disc.format' IS NULL THEN NULL \
                 WHEN i.extra ->> '$.disc.format' LIKE 'cd%' THEN 'cd-image' \
                 ELSE CASE WHEN i.extra ->> '$.disc.format' LIKE 'dvd%' THEN 'dvd' ELSE 'bluray' END \
                      || CASE i.extra ->> '$.disc.source' WHEN 'folder' THEN '-folder' ELSE '-iso' END END"),
            // One value or a list of them; an object's members aren't values of the field. What the module said when it
            // took the title counts where it said nothing since.
            ToldFacet::Field(name) => (
                Some(FIELD_OF),
                "CASE WHEN typeof(v.key) = 'text' THEN NULL WHEN v.type IN ('true', 'false') THEN v.type \
                      WHEN v.type IN ('integer', 'real', 'text') THEN CAST(v.value AS TEXT) END"
                    .into(),
                Some(name.clone()),
            ),
        }
    }
}

/// What titles can be put in order by for a module. The same ones go by title, and one without the value comes last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToldSort {
    /// By name.
    Title,
    /// By when they came.
    Added,
    /// By year.
    Year,
    /// By score.
    Score,
}

/// Whose lists a module is told of.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ListsOf {
    /// The module asks for itself: the shared ones and those of administrators.
    #[default]
    Server,
    /// Someone's own and the shared ones, but not those kept from them. Never what another person keeps to themselves,
    /// not for an administrator either.
    Person {
        /// Their account.
        account: i64,
        /// The lists of others they may not see.
        blocked: BTreeSet<i64>,
    },
}

/// The intro of a title, from and to, and where its credits start, in milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Marks {
    /// Where the intro starts and ends.
    pub intro: Option<(i64, i64)>,
    /// Where the credits start.
    pub credits: Option<i64>,
}

/// An item a module puts in a library it holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    /// The module's own address of it, which it stays the same item by.
    pub path: String,
    /// What it is.
    pub kind: String,
    /// The module's own word for what it is.
    pub module_kind: Option<String>,
    /// Its name.
    pub title: String,
    /// Its tags.
    pub tags: Vec<String>,
    /// What the module keeps in it.
    pub fields: BTreeMap<String, Value>,
    /// Its rating: the system and the value in it. One the server doesn't know keeps the item from everyone with an age
    /// limit. None: it has no rating.
    pub rating: Option<(String, String)>,
    /// The file in the library's folder that this item is, which the module wrote there. None: it has no file.
    pub file: Option<PathBuf>,
}

/// What a module changes about an item.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Edit {
    /// Its name.
    pub title: Option<String>,
    /// Its year.
    pub year: Option<i64>,
    /// Fields to set; a null takes one away.
    pub fields: BTreeMap<String, Value>,
    /// What it is, `movie` or `show`: it's looked up again as that. A kind fixed by hand stays.
    pub kind: Option<String>,
    /// Its rating: the system and the value in it. One an administrator chose stays, and none is taken away.
    pub rating: Option<(String, String)>,
}

/// What someone watched of a title.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Watched {
    /// To the end.
    pub done: bool,
    /// Where they stopped.
    pub position_ms: i64,
    /// When, in seconds since 1970. None: never.
    pub at: Option<i64>,
}

fn json<T: for<'de> serde::Deserialize<'de> + Default>(text: &str) -> T {
    serde_json::from_str(text).unwrap_or_default()
}

/// Where an item keeps its module's own word for what it is. `moduleKind` beside it is the kind the module gave.
pub(crate) const MODULE_WORD: &str = "moduleWord";

/// What [`told`] reads. `{TOLD_KIND}` is put in by [`list`].
const COLUMNS: &str = "i.id, i.library_id, {TOLD_KIND}, i.title, i.sort_title, i.year, i.parent_id, i.added_at, \
    i.updated_at, i.tags, i.extra, i.play_route, i.identified_by, i.missing, i.genres, i.studios, i.released, \
    i.content_rating, i.min_age, i.rating, i.runtime_ms, i.ids, i.number, i.number_end, \
    CASE WHEN p.kind = 'season' THEN p.number END, \
    CASE WHEN p.kind = 'show' THEN p.id WHEN g.kind = 'show' THEN g.id END, \
    (SELECT group_concat(role) FROM item_pictures x WHERE x.item_id = i.id), i.kind, i.overview, \
    (SELECT taken_at FROM photo_facts f WHERE f.item_id = i.id)";

fn told(r: &Row<'_>) -> rusqlite::Result<Told> {
    let text = |n| r.get::<_, String>(n);
    let mut extra: serde_json::Map<String, Value> = json(&text(10)?);
    let network = extra.get("network").and_then(Value::as_str).filter(|n| !n.is_empty()).map(str::to_owned);
    let module_kind = extra.get(MODULE_WORD).and_then(Value::as_str).map(str::to_owned);
    let mut fields: BTreeMap<String, Value> =
        extra.remove(FIELDS).and_then(|f| serde_json::from_value(f).ok()).unwrap_or_default();
    let pictures: Option<String> = r.get(26)?;
    let identified_by: Option<String> = r.get(12)?;
    // What the module said when it took the title, where it said nothing since.
    if let (Some(module), Some(Value::Object(facets))) = (&identified_by, extra.remove("facets")) {
        for (name, value) in facets {
            fields.entry(format!("{module}.{name}")).or_insert(value);
        }
    }
    // A word means something only beside the module whose it is.
    let module_kind = module_kind.filter(|_| identified_by.is_some());
    Ok(Told {
        id: r.get(0)?,
        library: r.get(1)?,
        kind: r.get(2)?,
        own_kind: items::ItemKind::from_word(&text(27)?).unwrap_or(items::ItemKind::Video).word().to_owned(),
        title: r.get(3)?,
        sort_title: r.get(4)?,
        year: r.get(5)?,
        parent: r.get(6)?,
        added_at: r.get(7)?,
        updated_at: r.get(8)?,
        tags: json(&text(9)?),
        fields,
        network,
        play_route: r.get(11)?,
        identified_by,
        module_kind,
        missing: r.get(13)?,
        genres: json(&text(14)?),
        studio: json::<Vec<String>>(&text(15)?).into_iter().next(),
        released: r.get(16)?,
        certificate: r.get(17)?,
        min_age: r.get::<_, Option<i64>>(18)?.filter(|a| *a < wms_core::UNKNOWN_AGE),
        rating: r.get(19)?,
        overview: r.get::<_, Option<String>>(28)?.filter(|o| !o.trim().is_empty()),
        taken: r.get(29)?,
        runtime_ms: r.get(20)?,
        ids: json(&text(21)?),
        number: r.get(22)?,
        number_end: r.get(23)?,
        season: r.get(24)?,
        show: r.get(25)?,
        pictures: pictures.map(|p| p.split(',').map(str::to_owned).collect()).unwrap_or_default(),
        files: Vec::new(),
    })
}

/// What picks the titles asked for, over [`items::FROM`], with the values. None: nothing can fit (words with nothing
/// to search for, or a module nothing may be said of).
fn conditions(asked: &Asked) -> Option<(Vec<String>, Vec<Sql>)> {
    if asked.module.as_ref().is_some_and(|(m, _)| asked.untold(m))
        || asked.wanted.iter().any(|(f, _)| asked.untold_field(f))
    {
        return None;
    }
    let (mut filters, mut args) = (vec!["1".to_owned()], Vec::new());
    if let Some(limits) = &asked.limits {
        let (sql, values) = items::limits_of(limits);
        // A commercial is kept off the menus, not from being played: asked for by number, as a channel does for its
        // breaks, it is told, still held to the person's limits.
        let shown = if asked.ids.is_some() {
            "(i.hidden = 0 OR i.library_id IN (SELECT id FROM libraries WHERE kind = 'commercials'))"
        } else {
            "i.hidden = 0"
        };
        filters.push(format!("({sql}) AND i.missing = 0 AND {shown}"));
        args.extend(values);
    }
    if let Some(ids) = &asked.ids {
        filters.push("i.id IN (SELECT value FROM json_each(?))".into());
        args.push(Sql::Text(serde_json::json!(ids).to_string()));
    }
    if let Some(library) = asked.library {
        filters.push("i.library_id = ?".into());
        args.push(Sql::Integer(library));
    }
    if let Some(kind) = &asked.kind {
        let (_, value, told) = asked.sql(&ToldFacet::Kind);
        filters.push(format!("{value} = ?"));
        args.extend(told.map(Sql::Text));
        args.push(Sql::Text(kind.clone()));
    }
    if let Some(kind) = &asked.library_kind {
        filters.push("i.library_id IN (SELECT id FROM libraries WHERE kind = ?)".into());
        args.push(Sql::Text(kind.clone()));
    }
    if let Some(score) = asked.min_score {
        filters.push("i.rating >= ?".into());
        args.push(Sql::Real(score));
    }
    if let Some(words) = asked.words.as_deref().filter(|w| !w.trim().is_empty()) {
        let words = search::fts_query(words)?;
        filters.push("i.id IN (SELECT rowid FROM items_search WHERE items_search MATCH ?)".into());
        args.push(Sql::Text(words));
    }
    if let Some((module, held)) = &asked.module {
        filters.push(
            "(i.identified_by = ? OR (i.identified_by IS NULL AND i.library_id IN (SELECT value FROM json_each(?))))"
                .into(),
        );
        args.push(Sql::Text(module.clone()));
        args.push(Sql::Text(serde_json::json!(held).to_string()));
    }
    if let Some(word) = &asked.module_kind {
        filters.push(format!("i.identified_by IS NOT NULL AND json_extract(i.extra, '$.{MODULE_WORD}') = ?"));
        args.push(Sql::Text(word.clone()));
        if let Some(told) = &asked.told_of {
            filters.push("i.identified_by IN (SELECT value FROM json_each(?))".into());
            args.push(Sql::Text(serde_json::json!(told).to_string()));
        }
    }
    if let Some(after) = asked.after {
        filters.push("i.id > ?".into());
        args.push(Sql::Integer(after));
    }
    if let Some((account, value)) = asked.reaction {
        filters.push("i.id IN (SELECT item_id FROM item_reactions WHERE account_id = ? AND value = ?)".into());
        args.extend([Sql::Integer(account), Sql::Integer(value)]);
    }
    for (facet, values) in &asked.wanted {
        let (table, value, argument) = asked.sql(facet);
        let one_of = format!("{value} IN (SELECT value FROM json_each(?))");
        filters.push(match table {
            Some(table) => format!("EXISTS (SELECT 1 FROM {table} AS v WHERE {one_of})"),
            None => one_of,
        });
        args.extend(argument.map(Sql::Text));
        args.push(Sql::Text(serde_json::json!(values).to_string()));
    }
    Some((filters, args))
}

/// The titles asked for, in the order asked for.
fn list(c: &Connection, asked: &Asked) -> Result<Vec<Told>, Error> {
    let Some((filters, mut args)) = conditions(asked) else { return Ok(vec![]) };
    args.push(Sql::Integer(i64::try_from(asked.limit).unwrap_or(i64::MAX)));
    args.push(Sql::Integer(i64::try_from(asked.skip).unwrap_or(i64::MAX)));
    let way = if asked.desc { "DESC" } else { "ASC" };
    let order = match asked.sort {
        None => "i.id".to_owned(),
        Some(ToldSort::Title) => format!("i.sort_title {way}, i.id"),
        Some(ToldSort::Added) => format!("i.added_at {way}, i.sort_title, i.id"),
        Some(ToldSort::Year) => format!("i.year {way} NULLS LAST, i.sort_title, i.id"),
        Some(ToldSort::Score) => format!("i.rating {way} NULLS LAST, i.sort_title, i.id"),
    };
    let columns = COLUMNS.replace("{TOLD_KIND}", TOLD_KIND);
    let sql = format!(
        "SELECT {columns} FROM {} WHERE {} ORDER BY {order} LIMIT ? OFFSET ?",
        items::FROM,
        filters.join(" AND ")
    );
    let mut all: Vec<Told> =
        c.prepare_cached(&sql)?.query_map(params_from_iter(&args), told)?.collect::<Result<_, _>>()?;
    let mut files = c.prepare_cached(
        "SELECT path, size, modified FROM media_files WHERE item_id = ?1 AND missing = 0 ORDER BY part",
    )?;
    for t in &mut all {
        // A module's kind is told with the module, or not at all.
        if !t.identified_by.as_ref().is_some_and(|m| !asked.untold(m)) && asked.told_of.is_some() {
            t.kind.clone_from(&t.own_kind);
        }
        t.files = files.query_map([t.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    }
    Ok(all)
}

/// How many titles fit, and for each facet its values with how many of them have each, the most common first.
type Counted = (i64, Vec<Vec<(String, i64)>>);

fn count(c: &Connection, asked: &Asked, by: &[ToldFacet]) -> Result<Counted, Error> {
    let Some((filters, args)) = conditions(asked) else { return Ok((0, vec![Vec::new(); by.len()])) };
    let fit = filters.join(" AND ");
    let sql = format!("SELECT count(*) FROM {} WHERE {fit}", items::FROM);
    let all = c.query_row(&sql, params_from_iter(&args), |r| r.get(0))?;
    let mut facets = Vec::with_capacity(by.len());
    for facet in by {
        if asked.untold_field(facet) {
            facets.push(Vec::new());
            continue;
        }
        let (table, value, argument) = asked.sql(facet);
        let beside = table.map(|t| format!(", {t} AS v")).unwrap_or_default();
        // A title with a value twice counts once.
        let sql = format!(
            "SELECT word, count(*) AS n FROM
               (SELECT DISTINCT i.id AS id, {value} AS word FROM {}{beside} WHERE {fit})
             WHERE word IS NOT NULL AND word <> '' GROUP BY word ORDER BY n DESC, word LIMIT {MOST_VALUES}",
            items::FROM
        );
        // The argument of the value or its table comes before the conditions'.
        let values: Vec<Sql> = argument.map(Sql::Text).into_iter().chain(args.iter().cloned()).collect();
        let one = |r: &Row<'_>| -> wms_db::rusqlite::Result<(String, i64)> { Ok((r.get(0)?, r.get(1)?)) };
        facets.push(c.prepare(&sql)?.query_map(params_from_iter(&values), one)?.collect::<Result<_, _>>()?);
    }
    Ok((all, facets))
}

/// Takes items out, with what they hold, and out of the search index.
pub(crate) fn take_out(tx: &Connection, ids: &[i64]) -> Result<(), Error> {
    let ids = serde_json::json!(ids).to_string();
    tx.execute(
        "WITH RECURSIVE gone (id) AS (
           SELECT value FROM json_each(?1) UNION SELECT i.id FROM items i JOIN gone g ON i.parent_id = g.id)
         DELETE FROM items_search WHERE rowid IN (SELECT id FROM gone)",
        [&ids],
    )?;
    tx.execute("DELETE FROM items WHERE id IN (SELECT value FROM json_each(?1))", [&ids])?;
    Ok(())
}

/// The rating an item is left with when a module puts it: its certificate, the youngest age, the kind of title whose
/// limit it is held to, and the rating as the module gave it.
type Rated = (Option<String>, Option<i64>, Option<String>, Option<String>);

/// What a module's own rating of an entry is kept as, beside what something else says of it.
fn rated(rating: Option<&(String, String)>, other: Option<&Other>) -> Rated {
    let Some((system, value)) = rating else {
        let o = other.cloned().unwrap_or_default();
        return (o.value, o.age, o.kind, None);
    };
    let r = ModuleRating { system: system.clone(), value: value.clone(), own: false };
    let holds = in_force(&r, other);
    (holds.value, holds.age, holds.kind, Some(serde_json::json!(r).to_string()))
}

/// An entry that is in the library already.
struct Old {
    id: i64,
    kind: String,
    rated: Rated,
    /// An administrator chose its rating, which stays whatever is put.
    chosen: bool,
    /// The module gave the rating to the item itself: it stays while the entry has none.
    own: bool,
    /// What something else than the module says of its rating.
    other: Option<Other>,
}

fn old_items(tx: &Connection, library: i64) -> Result<HashMap<String, Old>, Error> {
    let sql = format!(
        "SELECT i.key, i.id, {TOLD_KIND}, i.sources, i.locks, i.content_rating, i.min_age, i.extra ->> '$.ratedAs',
           i.extra -> '$.moduleRating', i.extra ->> '$.moduleRating.own', i.extra
         FROM items i WHERE i.library_id = ?1 AND {HELD_ENTRY} AND i.extra ->> '$.special' IS NULL"
    );
    let row = |r: &Row<'_>| {
        let chosen = module_rating::chosen(&r.get::<_, String>(3)?, &r.get::<_, String>(4)?);
        let own = r.get::<_, Option<bool>>(9)? == Some(true);
        let other = module_rating::elsewhere(&r.get::<_, String>(10)?, &r.get::<_, String>(3)?, r.get(5)?, r.get(6)?);
        let rated = (r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?);
        Ok((r.get(0)?, Old { id: r.get(1)?, kind: r.get(2)?, rated, chosen, own, other }))
    };
    Ok(tx.prepare_cached(&sql)?.query_map([library], row)?.collect::<Result<_, _>>()?)
}

/// What putting a module's entries did: their numbers, in the same order, and what happened to the titles.
#[derive(Default)]
struct Put {
    ids: Vec<i64>,
    added: Vec<ChangedItem>,
    changed: Vec<ChangedItem>,
    removed: Vec<ChangedItem>,
}

/// What a disk says of an entry's file: its size, and when it was changed in nanoseconds.
type Stamps = HashMap<PathBuf, (i64, i64)>;

fn stamps(entries: &[Entry]) -> Stamps {
    let one = |file: &PathBuf| {
        let about = std::fs::metadata(file).ok()?;
        let changed = about.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
        let size = i64::try_from(about.len()).unwrap_or(i64::MAX);
        Some((file.clone(), (size, i64::try_from(changed.as_nanos()).unwrap_or(i64::MAX))))
    };
    entries.iter().filter_map(|e| one(e.file.as_ref()?)).collect()
}

fn holder_of(tx: &Connection, file: &str) -> Result<Option<i64>, Error> {
    let sql = "SELECT item_id FROM media_files WHERE path = ?1";
    Ok(tx.prepare_cached(sql)?.query_row([file], |r| r.get(0)).optional()?)
}

/// Notes the limit of every file that these entries take from the ones there are, for whatever item it is next.
fn let_go(tx: &Connection, library: i64, entries: &[Entry]) -> Result<(), Error> {
    let sql = format!(
        "SELECT i.key, i.id, m.path FROM media_files m JOIN items i ON i.id = m.item_id
         WHERE i.library_id = ?1 AND {HELD_ENTRY}"
    );
    let had: Vec<(String, i64, String)> = tx
        .prepare_cached(&sql)?
        .query_map([library], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    if had.is_empty() {
        return Ok(());
    }
    let keep: HashMap<&str, &Path> = entries.iter().filter_map(|e| Some((&*e.path, e.file.as_deref()?))).collect();
    for (key, id, path) in had {
        if keep.get(&*key).is_none_or(|file| *file != Path::new(&path)) {
            module_rating::let_go(tx, id, &path)?;
        }
    }
    Ok(())
}

/// Gives an entry its file, and takes out the item the file made by itself, with what held only that.
fn give_file(
    tx: &Connection,
    library: i64,
    (entry, is_rated): (i64, bool),
    file: &Path,
    stamps: &Stamps,
    now: i64,
    removed: &mut Vec<ChangedItem>,
) -> Result<bool, Error> {
    let path = file.to_string_lossy();
    let was = holder_of(tx, &path)?;
    match was {
        Some(was) if was == entry => return Ok(false),
        Some(was) => {
            let sql = "SELECT library_id FROM items WHERE id = ?1";
            if tx.query_row(sql, [was], |r| r.get::<_, i64>(0))? != library {
                return Err(Error::Conflict("That file is another library's.".into()));
            }
            tx.execute(
                "UPDATE media_files SET item_id = ?2, part = 0, missing = 0 WHERE path = ?1",
                params![path, entry],
            )?;
            // What was read from the file goes with it.
            tx.execute(
                "UPDATE items SET runtime_ms = (SELECT runtime_ms FROM items WHERE id = ?2) WHERE id = ?1",
                [entry, was],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO side_files (item_id, role, path, facts)
                 SELECT ?1, role, path, facts FROM side_files WHERE item_id = ?2",
                [entry, was],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO item_pictures (item_id, role, source, location, width, height)
                 SELECT ?1, role, source, location, width, height FROM item_pictures WHERE item_id = ?2",
                [entry, was],
            )?;
            module_rating::take_in(tx, entry, was, is_rated)?;
            drop_emptied(tx, was, removed)?;
        }
        // Not scanned yet: the scan leaves a file an entry has alone.
        None => {
            let (size, modified) = stamps.get(file).copied().ok_or(Error::NotFound)?;
            tx.execute(
                "INSERT INTO media_files (item_id, part, path, size, modified, read_at) VALUES (?1, 0, ?2, ?3, ?4, ?5)",
                params![entry, path, size, modified, now],
            )?;
            if !is_rated {
                module_rating::keep(tx, entry)?;
            }
        }
    }
    Ok(true)
}

/// Takes out an item that no longer has a file or anything in it, and then what held only that.
fn drop_emptied(tx: &Connection, mut item: i64, removed: &mut Vec<ChangedItem>) -> Result<(), Error> {
    loop {
        let sql = format!(
            "SELECT i.parent_id, {TOLD_KIND} FROM items i WHERE i.id = ?1 AND NOT ({HELD_ENTRY})
               AND NOT EXISTS (SELECT 1 FROM media_files m WHERE m.item_id = i.id)
               AND NOT EXISTS (SELECT 1 FROM items c WHERE c.parent_id = i.id)"
        );
        let found: Option<(Option<i64>, String)> =
            tx.query_row(&sql, [item], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let Some((parent, kind)) = found else { return Ok(()) };
        take_out(tx, &[item])?;
        removed.push(ChangedItem { id: item.to_string(), kind });
        let Some(parent) = parent else { return Ok(()) };
        item = parent;
    }
}

/// Puts these entries in a library as all the module holds there. What a scan made of files stays, unless an entry
/// names the file.
fn put(
    tx: &Connection,
    library: i64,
    module: &str,
    entries: &[Entry],
    stamps: &Stamps,
    now: i64,
) -> Result<Put, Error> {
    let there = tx.prepare_cached("SELECT 1 FROM libraries WHERE id = ?1")?.exists([library])?;
    if !there {
        return Err(Error::NotFound);
    }
    let mut old = old_items(tx, library)?;
    let_go(tx, library, entries)?;
    let mut add = tx.prepare_cached(
        "INSERT INTO items (library_id, kind, key, title, sort_title, tags, extra, match_state, added_at, updated_at,
           content_rating, min_age, identified_by)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6,
           json_patch(json_object('fields', json(?7)), json_object('ratedAs', ?11, 'moduleWord', ?12, 'moduleRating', json(?14), 'heldEntry', 1)),
           'manual', ?8, ?8, ?9, ?10, ?13)",
    )?;
    // Only what changed is written: a module may put the same thousands of items every hour.
    let mut change = tx.prepare_cached(
        "UPDATE items SET kind = ?2, title = ?3, sort_title = ?4, tags = ?5,
           extra = json_patch(json_set(extra, '$.fields', json(?6)),
             json_object('ratedAs', ?10, 'moduleWord', ?11, 'moduleRating', json(?13), 'otherRating', json(?14))), updated_at = ?7,
           content_rating = ?8, min_age = ?9, identified_by = ?12
         WHERE id = ?1 AND (kind, title, tags, coalesce(extra ->> '$.fields', '{}'), content_rating, min_age,
           extra ->> '$.ratedAs', extra ->> '$.moduleWord', identified_by, extra ->> '$.moduleRating', extra ->> '$.otherRating')
           IS NOT (?2, ?3, ?5, json(?6), ?8, ?9, ?10, ?11, ?12, json(?13), json(?14))",
    )?;
    let mut done = Put { ids: Vec::with_capacity(entries.len()), ..Put::default() };
    let mut said = BTreeSet::new();
    for e in entries {
        let sort = wms_scan::names::sort_title(&e.title).to_lowercase();
        let (tags, fields) = (serde_json::json!(e.tags).to_string(), serde_json::json!(e.fields).to_string());
        let before = old.remove(&e.path);
        // One with a file and no rating of its own keeps what it has, which may be the file's: a limit never falls away
        // by taking a file in.
        let other = before.as_ref().and_then(|o| o.other.as_ref());
        let keeps = before.as_ref().filter(|o| o.chosen || e.rating.is_none() && (o.own || e.file.is_some()));
        let kept = keeps.map(|o| o.rated.clone());
        let (rating, age, rated_as, given) = kept.unwrap_or_else(|| rated(e.rating.as_ref(), other));
        // Kept only beside a rating of the module's: without one it is what the item has.
        let other = given.as_ref().and(other).map(|o| serde_json::json!(o).to_string());
        let word = &e.module_kind;
        let (id, told) = match before {
            Some(Old { id, .. }) => {
                let new = params![
                    id, e.kind, e.title, sort, tags, fields, now, rating, age, rated_as, word, module, given, other
                ];
                (id, (change.execute(new)? > 0).then_some(&mut done.changed))
            }
            None => {
                add.execute(params![
                    library, e.kind, e.path, e.title, sort, tags, fields, now, rating, age, rated_as, word, module,
                    given
                ])?;
                (tx.last_insert_rowid(), Some(&mut done.added))
            }
        };
        if let Some(told) = told {
            search::index(tx, id)?;
            told.push(ChangedItem { id: id.to_string(), kind: e.kind.clone() });
            said.insert(id);
        }
        done.ids.push(id);
    }
    let mut gone: Vec<(i64, String)> = old.into_values().map(|o| (o.id, o.kind)).collect();
    gone.sort_unstable();
    take_out(tx, &gone.iter().map(|(id, _)| *id).collect::<Vec<_>>())?;
    done.removed = gone.into_iter().map(|(id, kind)| ChangedItem { id: id.to_string(), kind }).collect();
    // All that entries let go of first, so that a file can go from one to another.
    for (e, id) in entries.iter().zip(&done.ids) {
        let keep = e.file.as_ref().map(|f| f.to_string_lossy().into_owned());
        tx.execute("DELETE FROM media_files WHERE item_id = ?1 AND path IS NOT ?2", params![id, keep])?;
    }
    for (e, id) in entries.iter().zip(&done.ids) {
        if let Some(file) = &e.file {
            let new = give_file(tx, library, (*id, e.rating.is_some()), file, stamps, now, &mut done.removed)?;
            if new && !said.contains(id) {
                done.changed.push(ChangedItem { id: id.to_string(), kind: e.kind.clone() });
            }
        }
    }
    Ok(done)
}

/// Makes a film a show or a show a film, forgetting what it was matched as. False when it is that already.
///
/// # Errors
/// [`Error::Conflict`] when someone fixed what it is, and this isn't done `by_hand`.
fn rekind(tx: &Connection, id: i64, kind: &str, by_hand: bool, now: i64) -> Result<bool, Error> {
    // A module may say any kind of title; by hand only a film and a series are told apart.
    const KINDS: [&str; 9] = ["movie", "show", "season", "episode", "video", "extra", "artist", "album", "track"];
    let known = if by_hand { &KINDS[..2] } else { &KINDS[..] };
    if !known.contains(&kind) {
        return Err(Error::invalid("kind", "A title is made a movie or a show."));
    }
    let sql = "SELECT kind, locks, EXISTS (SELECT 1 FROM items c WHERE c.parent_id = i.id), parent_id IS NOT NULL
               FROM items i WHERE id = ?1";
    let row = |r: &Row<'_>| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?, r.get(3)?));
    let found: Option<(String, String, bool, bool)> = tx.prepare_cached(sql)?.query_row([id], row).optional()?;
    let (was, locks, holds, inside) = found.ok_or(Error::NotFound)?;
    // What an administrator fixed wins over a module, and over nothing they do themselves.
    if !by_hand && json::<Vec<String>>(&locks).iter().any(|l| l == "kind") {
        return Err(Error::Conflict("Someone fixed what this title is.".into()));
    }
    if was == kind {
        return Ok(false);
    }
    if by_hand && !["movie", "show"].contains(&was.as_str()) {
        return Err(Error::invalid("kind", "Only a movie or a series changes its kind."));
    }
    if holds || inside {
        return Err(Error::invalid("kind", "A title that holds others, or is part of one, keeps its kind."));
    }
    tx.execute(
        // The kind its module gave it is what modules and limits by kind are told, so it follows.
        "UPDATE items SET kind = ?2, match_state = 'auto', updated_at = ?3,
           extra = CASE WHEN extra ->> '$.moduleKind' IS NULL THEN extra ELSE json_set(extra, '$.moduleKind', ?2) END
         WHERE id = ?1",
        params![id, kind, now],
    )?;
    let mut title = crate::describe::store::load(tx, id)?;
    title.state.provider = None;
    let country = crate::describe::store::default_country(tx);
    crate::describe::store::save(tx, &mut title, &country)?;
    search::index(tx, id)?;
    Ok(true)
}

/// Changes an item, and answers its library.
fn edit(tx: &Connection, id: i64, e: &Edit, now: i64) -> Result<i64, Error> {
    let sql = "SELECT title, sort_title, year, extra, locks, library_id FROM items WHERE id = ?1";
    let row = |r: &Row<'_>| {
        let (extra, locks): (String, String) = (r.get(3)?, r.get(4)?);
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<i64>>(2)?,
            extra,
            locks,
            r.get::<_, i64>(5)?,
        ))
    };
    let found = tx.prepare_cached(sql)?.query_row([id], row).optional()?;
    let (mut title, mut sort, mut year, extra, locks, library) = found.ok_or(Error::NotFound)?;
    // A later scan must not write over what was set here.
    let mut locks: Vec<String> = json(&locks);
    let mut lock = |name: &str| {
        if !locks.iter().any(|l| l == name) {
            locks.push(name.to_owned());
        }
    };
    if let Some(t) = &e.title {
        sort = wms_scan::names::sort_title(t).to_lowercase();
        title.clone_from(t);
        lock("title");
    }
    if e.year.is_some() {
        // 0 takes the year away.
        year = e.year.filter(|y| *y != 0);
        lock("year");
    }
    let mut extra: serde_json::Map<String, Value> = json(&extra);
    let kept = extra.entry(FIELDS).or_insert_with(|| Value::Object(serde_json::Map::new()));
    if let Some(kept) = kept.as_object_mut() {
        for (name, value) in &e.fields {
            if value.is_null() {
                kept.remove(name);
            } else {
                kept.insert(name.clone(), value.clone());
            }
        }
    }
    tx.execute(
        "UPDATE items SET title = ?2, sort_title = ?3, year = ?4, extra = ?5, locks = ?6, updated_at = ?7 WHERE id = ?1",
        params![id, title, sort, year, Value::Object(extra).to_string(), serde_json::json!(locks).to_string(), now],
    )?;
    if let Some((system, value)) = &e.rating {
        module_rating::rate(tx, id, system, value)?;
    }
    if e.title.is_some() {
        search::index(tx, id)?;
    }
    Ok(library)
}

impl Library {
    /// Titles for a module, in the order of their numbers, so that a page isn't moved by what comes while it reads.
    pub async fn told(&self, asked: Asked) -> Result<Vec<Told>, Error> {
        self.db.read(move |c| list(c, &asked)).await
    }

    /// The extras of these titles, by title: trailers first, and of the rest those someone attached before those found in its folder. Each is told only
    /// within `limits`; that the titles themselves may be seen is for whoever asks to know. One without any isn't there.
    pub async fn extras_told(
        &self,
        titles: Vec<i64>,
        limits: Option<Limits>,
    ) -> Result<HashMap<i64, Vec<ToldExtra>>, Error> {
        if titles.is_empty() {
            return Ok(HashMap::new());
        }
        let read = move |c: &Connection| -> Result<_, Error> {
            let (allowed, mut held) = limits.as_ref().map_or_else(|| ("1=1".into(), vec![]), items::limits_of);
            let asked = Sql::Text(serde_json::json!(titles).to_string());
            let mut args = vec![asked.clone(), asked];
            args.append(&mut held);
            let sql = format!(
                "WITH extras (id, title_id, kind, found, at) AS (
                   SELECT item_id, main_id, extra_type, 0, created_at FROM item_links
                     WHERE link = 'extra' AND main_id IN (SELECT value FROM json_each(?))
                   UNION ALL
                   SELECT id, parent_id, json_extract(extra, '$.extraType'), 1, number FROM items
                     WHERE kind = 'extra' AND parent_id IN (SELECT value FROM json_each(?)))
                 SELECT e.title_id, i.id, coalesce(e.kind, ''), i.title, i.runtime_ms,
                   nullif(max(coalesce(i.min_age, -1), coalesce(t.min_age, -1)), -1)
                 FROM {} JOIN extras e ON e.id = i.id JOIN items t ON t.id = e.title_id
                 WHERE i.missing = 0 AND i.hidden = 0 AND ({allowed}) ORDER BY e.found, e.at, i.id",
                items::FROM
            );
            let mut found: HashMap<i64, Vec<ToldExtra>> = HashMap::new();
            let mut q = c.prepare_cached(&sql)?;
            let mut rows = q.query(params_from_iter(&args))?;
            while let Some(r) = rows.next()? {
                let kind: String = r.get(2)?;
                let kind = if crate::links::EXTRA_TYPES.contains(&kind.as_str()) { kind } else { "other".into() };
                let extra =
                    ToldExtra { id: r.get(1)?, kind, title: r.get(3)?, runtime_ms: r.get(4)?, min_age: r.get(5)? };
                let of = found.entry(r.get(0)?).or_default();
                if of.iter().all(|e| e.id != extra.id) {
                    of.push(extra);
                }
            }
            for all in found.values_mut() {
                all.sort_by_key(|e| e.kind != "trailer");
                all.truncate(MOST_EXTRAS);
            }
            Ok(found)
        };
        self.db.read(read).await
    }

    /// The intros of these titles and where their credits start, by title. One with neither isn't there.
    pub async fn intro_and_credits(&self, items: Vec<i64>) -> Result<HashMap<i64, Marks>, Error> {
        if items.is_empty() {
            return Ok(HashMap::new());
        }
        let read = move |c: &Connection| -> Result<_, Error> {
            // What someone set by hand first, then what the file says, then what was worked out.
            let sql = "SELECT item_id, kind = 'intro', start_ms, end_ms FROM markers
                       WHERE item_id IN (SELECT value FROM json_each(?1)) AND kind IN ('intro', 'credits')
                         AND end_ms > start_ms
                       ORDER BY CASE source WHEN 'manual' THEN 0 WHEN 'file' THEN 1 WHEN 'chapters' THEN 2 ELSE 3 END,
                         start_ms";
            let mut found: HashMap<i64, Marks> = HashMap::new();
            let mut q = c.prepare_cached(sql)?;
            let mut rows = q.query([serde_json::json!(items).to_string()])?;
            while let Some(r) = rows.next()? {
                let marks = found.entry(r.get(0)?).or_default();
                let (from, to) = (r.get(2)?, r.get(3)?);
                if r.get(1)? {
                    marks.intro.get_or_insert((from, to));
                } else {
                    marks.credits.get_or_insert(from);
                }
            }
            Ok(found)
        };
        self.db.read(read).await
    }

    /// The lists each of these titles was put in, by title: each its number and name, in order of name. Only the title
    /// itself counts, not what holds it. Smart lists aren't told, nor the ones the server keeps, such as Watch later.
    pub async fn lists_with(&self, items: Vec<i64>, of: ListsOf) -> Result<HashMap<i64, Vec<(i64, String)>>, Error> {
        if items.is_empty() {
            return Ok(HashMap::new());
        }
        let read = move |c: &Connection| -> Result<_, Error> {
            let whose = match &of {
                ListsOf::Server => "l.shared = 1 OR l.owner_id IN (SELECT id FROM accounts WHERE role = 'admin')",
                ListsOf::Person { .. } => {
                    "l.owner_id = ?2 OR (l.shared = 1 AND l.id NOT IN (SELECT value FROM json_each(?3)))"
                }
            };
            let sql = format!(
                "SELECT m.item_id, l.id, l.name FROM collection_items m JOIN collections l ON l.id = m.collection_id
                 WHERE m.item_id IN (SELECT value FROM json_each(?1)) AND l.kind = 'manual' AND l.system = ''
                   AND ({whose})
                 ORDER BY l.name COLLATE NOCASE, l.id"
            );
            let mut args = vec![Sql::Text(serde_json::json!(items).to_string())];
            if let ListsOf::Person { account, blocked } = &of {
                args.extend([Sql::Integer(*account), Sql::Text(serde_json::json!(blocked).to_string())]);
            }
            let mut found: HashMap<i64, Vec<(i64, String)>> = HashMap::new();
            {
                let mut q = c.prepare_cached(&sql)?;
                let mut rows = q.query(params_from_iter(&args))?;
                while let Some(r) = rows.next()? {
                    found.entry(r.get(0)?).or_default().push((r.get(1)?, r.get(2)?));
                }
            }
            // Smart playlists keep no list of their titles: each is worked out, as whoever asks would open it, or
            // for the server's own lists as its owner does.
            let sql = format!(
                "SELECT l.id, l.name, l.owner_id, l.rule FROM collections l
                 WHERE l.kind = 'smart' AND l.system = '' AND ({whose}) ORDER BY l.id LIMIT {MOST_SMART_LISTS}"
            );
            // The titles are the first argument of the query above, and not one of this one's.
            let theirs = match &of {
                ListsOf::Server => vec![],
                ListsOf::Person { .. } => args.clone(),
            };
            let row = |r: &Row<'_>| -> wms_db::rusqlite::Result<(i64, String, i64, String)> {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            };
            let mut q = c.prepare_cached(&sql)?;
            let smart = q.query_map(params_from_iter(&theirs), row)?.collect::<Result<Vec<_>, _>>()?;
            let asked = serde_json::json!(items).to_string();
            for (id, name, owner, rule) in smart {
                let Ok(rule) = serde_json::from_str::<CollectionRule>(&rule) else { continue };
                let account = match &of {
                    ListsOf::Server => owner,
                    ListsOf::Person { account, .. } => *account,
                };
                for item in lists::smart_members(c, &rule, account, &asked)? {
                    found.entry(item).or_default().push((id, name.clone()));
                }
            }
            for lists in found.values_mut() {
                lists.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()).then(a.0.cmp(&b.0)));
            }
            Ok(found)
        };
        self.db.read(read).await
    }

    /// How many titles fit, and for each facet asked for its values with how many of them have each (the most common
    /// first, the same ones by value, at most 500). The order, the page and the words of `asked` aren't looked at
    /// beyond what picks the titles.
    pub async fn told_facets(&self, asked: Asked, by: Vec<ToldFacet>) -> Result<Counted, Error> {
        self.db.read(move |c| count(c, &asked, &by)).await
    }

    /// What this account reacted to each of these titles: 1 or -1. One it didn't isn't there.
    pub async fn reactions_of(&self, account: i64, items: Vec<i64>) -> Result<HashMap<i64, i64>, Error> {
        let read = move |c: &Connection| -> Result<_, Error> {
            let sql = "SELECT item_id, value FROM item_reactions
                       WHERE account_id = ?1 AND item_id IN (SELECT value FROM json_each(?2))";
            let mut q = c.prepare_cached(sql)?;
            let asked = params![account, serde_json::json!(items).to_string()];
            Ok(q.query_map(asked, |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
        };
        self.db.read(read).await
    }

    /// Takes every item out of a library that is going.
    pub async fn empty(&self, library: i64) -> Result<(), Error> {
        let write = move |tx: &Connection| -> Result<Vec<ChangedItem>, Error> {
            let sql = format!("SELECT i.id, {TOLD_KIND} FROM items i WHERE i.library_id = ?1");
            let all: Vec<(i64, String)> = tx
                .prepare_cached(&sql)?
                .query_map([library], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            take_out(tx, &all.iter().map(|(id, _)| *id).collect::<Vec<_>>())?;
            Ok(all.into_iter().map(|(id, kind)| ChangedItem { id: id.to_string(), kind }).collect())
        };
        let gone = self.db.write(move |tx| write(tx)).await?;
        self.core.library_changed(library);
        self.emit_known(library, ItemChange::Removed, gone);
        self.removed.notify_one();
        Ok(())
    }

    /// A file a module wrote was deleted: the item it made goes, and an entry that had it stays, without it.
    pub async fn file_deleted(&self, path: String) -> Result<(), Error> {
        let write = move |tx: &Connection| -> Result<Option<(i64, i64, bool)>, Error> {
            let Some(id) = holder_of(tx, &path)? else { return Ok(None) };
            let sql = format!("SELECT i.library_id, {HELD_ENTRY} FROM items i WHERE i.id = ?1");
            let (library, entry) = tx.query_row(&sql, [id], |r| Ok((r.get(0)?, r.get::<_, bool>(1)?)))?;
            if entry {
                tx.execute("DELETE FROM media_files WHERE path = ?1", [&path])?;
            }
            Ok(Some((id, library, entry)))
        };
        match self.db.write(move |tx| write(tx)).await? {
            Some((id, library, true)) => self.items_changed(library, &[id]).await,
            Some((id, _, false)) => self.take_out(id).await?,
            None => {}
        }
        Ok(())
    }

    /// Makes these entries all that a module's library holds. Each stays the item it was, by its path, and has the file
    /// it names.
    pub async fn put_entries(&self, library: i64, module: &str, entries: Vec<Entry>) -> Result<Vec<i64>, Error> {
        let now = crate::now();
        let (module, stamped) = (module.to_owned(), stamps(&entries));
        let done = self.db.write(move |tx| put(tx, library, &module, &entries, &stamped, now)).await?;
        self.core.library_changed(library);
        self.emit_known(library, ItemChange::Removed, done.removed);
        self.emit_known(library, ItemChange::Added, done.added);
        self.emit_known(library, ItemChange::Changed, done.changed);
        // What is kept elsewhere for the items that went can go too.
        self.removed.notify_one();
        Ok(done.ids)
    }

    /// Changes an item's name, year, module fields, kind and rating. Scans keep what was set here. Gives the item's library
    /// when its kind changed, so that it is looked up again.
    pub async fn edit_for_module(&self, id: i64, change: Edit) -> Result<Option<i64>, Error> {
        let now = crate::now();
        let (library, rekinded) = self
            .db
            .write(move |tx| {
                // All of it or nothing: what fails here takes the rest back.
                let library = edit(tx, id, &change, now)?;
                let rekinded = match &change.kind {
                    Some(kind) => rekind(tx, id, kind, false, now)?,
                    None => false,
                };
                Ok::<_, Error>((library, rekinded))
            })
            .await?;
        self.items_changed(library, &[id]).await;
        Ok(rekinded.then_some(library))
    }

    /// Makes a title a film (`movie`) or a series (`show`) as an administrator says, and keeps it so: `kind` is locked,
    /// which scans and modules leave alone. Gives the title's library when the kind changed, so it is looked up again.
    pub async fn set_kind(&self, id: i64, kind: String) -> Result<Option<i64>, Error> {
        let now = crate::now();
        let (library, changed) = self
            .db
            .write(move |tx| {
                let sql = "SELECT library_id, kind FROM items WHERE id = ?1";
                let row = |r: &Row<'_>| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?));
                let found = tx.prepare_cached(sql)?.query_row([id], row).optional()?;
                let (library, was) = found.ok_or(Error::NotFound)?;
                if !["movie", "show"].contains(&was.as_str()) {
                    return Err(Error::invalid("kind", "Only a movie or a series has its kind set."));
                }
                let changed = rekind(tx, id, &kind, true, now)?;
                tx.execute(
                    "UPDATE items SET locks = json_insert(locks, '$[#]', 'kind')
                     WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM json_each(locks) WHERE value = 'kind')",
                    [id],
                )?;
                Ok::<_, Error>((library, changed))
            })
            .await?;
        self.items_changed(library, &[id]).await;
        Ok(changed.then_some(library))
    }

    /// Takes one item out of its library, with what it holds. Files stay.
    pub async fn take_out(&self, id: i64) -> Result<(), Error> {
        let write = move |tx: &Connection| -> Result<(i64, String), Error> {
            let sql = format!("SELECT i.library_id, {TOLD_KIND} FROM items i WHERE i.id = ?1");
            let it = tx.prepare_cached(&sql)?.query_row([id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
            take_out(tx, &[id])?;
            it.ok_or(Error::NotFound)
        };
        let (library, kind) = self.db.write(move |tx| write(tx)).await?;
        self.core.library_changed(library);
        self.emit_known(library, ItemChange::Removed, vec![ChangedItem { id: id.to_string(), kind }]);
        self.removed.notify_one();
        Ok(())
    }

    /// Where the picture of an item is, by its role: a path, or a name in the picture cache (`cache:`).
    pub async fn picture_at(&self, item: i64, role: String) -> Result<Option<String>, Error> {
        if let Some(given) = self.module_picture_at(item, role.clone()).await? {
            return Ok(Some(given.to_string_lossy().into_owned()));
        }
        let read = move |c: &Connection| -> Result<_, Error> {
            let sql = "SELECT location FROM item_pictures WHERE item_id = ?1 AND role = ?2";
            Ok(c.prepare_cached(sql)?.query_row(params![item, role], |r| r.get(0)).optional()?)
        };
        self.db.read(read).await
    }

    /// Sets the picture a module gives an item, or takes it away, and gives where the one before was.
    pub async fn set_module_picture(
        &self,
        item: i64,
        role: String,
        location: Option<String>,
    ) -> Result<Option<String>, Error> {
        let gives = location.is_some();
        let now = crate::now();
        let write = move |tx: &Connection| -> Result<_, Error> {
            if tx.execute("UPDATE items SET updated_at = ?2 WHERE id = ?1", [item, now])? == 0 {
                return Err(Error::NotFound);
            }
            let chosen = "SELECT 1 FROM item_pictures WHERE item_id = ?1 AND role = ?2 AND source = 'you'";
            if tx.prepare_cached(chosen)?.exists(params![item, role])? {
                return Err(Error::Fixed("Someone chose this title's picture."));
            }
            let sql = "DELETE FROM item_pictures WHERE item_id = ?1 AND role = ?2 RETURNING location";
            let before = tx.prepare_cached(sql)?.query_row(params![item, role], |r| r.get(0)).optional()?;
            if let Some(location) = &location {
                tx.execute(
                    "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, ?2, 'module', ?3)",
                    params![item, role, location],
                )?;
            }
            let library = tx.query_row("SELECT library_id FROM items WHERE id = ?1", [item], |r| r.get(0))?;
            Ok((library, before))
        };
        let (library, before) = self.db.write(move |tx| write(tx)).await?;
        // Taking away a picture that wasn't there changes nothing.
        if gives || before.is_some() {
            self.items_changed(library, &[item]).await;
        }
        Ok(before)
    }

    /// Where the pictures are that modules gave the items of a library.
    pub async fn module_pictures(&self, library: i64) -> Result<Vec<String>, Error> {
        let read = move |c: &Connection| -> Result<_, Error> {
            let sql = "SELECT p.location FROM item_pictures p JOIN items i ON i.id = p.item_id
                       WHERE i.library_id = ?1 AND p.source = 'module'";
            Ok(c.prepare_cached(sql)?.query_map([library], |r| r.get(0))?.collect::<Result<_, _>>()?)
        };
        self.db.read(read).await
    }

    /// What each of these people watched of each of these titles: for each title, one for each person, in the order
    /// asked.
    pub async fn watched(&self, titles: Vec<i64>, people: Vec<i64>) -> Result<Vec<Vec<Watched>>, Error> {
        let read = move |c: &Connection| -> Result<_, Error> {
            // A copy of a title answers with its main one's.
            let sql = "SELECT t.value, p.account_id, p.watched, p.position_ms, p.updated_at
                       FROM json_each(?1) t JOIN progress p ON p.item_id = coalesce(
                           (SELECT main_id FROM item_links WHERE item_id = t.value AND link = 'version'), t.value)
                       WHERE p.account_id IN (SELECT value FROM json_each(?2))";
            let lists = [serde_json::json!(titles).to_string(), serde_json::json!(people).to_string()];
            let row = |r: &Row<'_>| {
                let w = Watched { done: r.get(2)?, position_ms: r.get(3)?, at: Some(r.get(4)?) };
                Ok(((r.get(0)?, r.get(1)?), w))
            };
            let kept: HashMap<(i64, i64), Watched> =
                c.prepare_cached(sql)?.query_map(lists, row)?.collect::<Result<_, _>>()?;
            let of = |t: i64| people.iter().map(|p| kept.get(&(t, *p)).copied().unwrap_or_default()).collect();
            Ok(titles.iter().map(|t| of(*t)).collect())
        };
        self.db.read(read).await
    }

    /// Sets where someone got to in a title and whether they watched it to the end. What is left out stays as it was.
    pub async fn set_watched(
        &self,
        account: i64,
        item: i64,
        position_ms: Option<i64>,
        done: Option<bool>,
    ) -> Result<(), Error> {
        let now = crate::now();
        let write = move |tx: &Connection| -> Result<(), Error> {
            // Kept on the main title when this is a copy of it.
            let item = crate::progress::main_of(tx, item)?;
            let sql =
                "INSERT INTO progress (account_id, item_id, position_ms, runtime_ms, watched, play_count, updated_at)
                       SELECT ?1, id, coalesce(?3, 0), runtime_ms, coalesce(?4, 0), coalesce(?4, 0), ?5 FROM items
                       WHERE id = ?2
                       ON CONFLICT (account_id, item_id) DO UPDATE SET position_ms = coalesce(?3, position_ms),
                         watched = coalesce(?4, watched), play_count = play_count + (coalesce(?4, 0) > watched),
                         updated_at = ?5";
            match tx.execute(sql, params![account, item, position_ms, done, now])? {
                0 => Err(Error::NotFound),
                _ => Ok(()),
            }
        };
        self.db.write(move |tx| write(tx)).await
    }
}
