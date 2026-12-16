// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Titles: reading them as a person may see them. What a person may not see doesn't exist: it isn't listed, and asking
//! for it by id finds nothing.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use wms_core::{Facts, Viewer};
use wms_db::rusqlite::{Connection, OptionalExtension, Row, ToSql, params_from_iter, types::Value};

use crate::{Error, Library};

/// What an item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    /// A film.
    Movie,
    /// A series.
    Show,
    /// A season of a show.
    Season,
    /// An episode of a season.
    Episode,
    /// An album artist.
    Artist,
    /// An album.
    Album,
    /// A song or an audiobook chapter.
    Track,
    /// Any other video.
    Video,
    /// A bonus feature of a title.
    Extra,
}

impl ItemKind {
    /// Every kind.
    pub const ALL: [ItemKind; 9] = [
        ItemKind::Movie,
        ItemKind::Show,
        ItemKind::Season,
        ItemKind::Episode,
        ItemKind::Artist,
        ItemKind::Album,
        ItemKind::Track,
        ItemKind::Video,
        ItemKind::Extra,
    ];

    /// The word kept in the database.
    pub fn word(self) -> &'static str {
        match self {
            ItemKind::Movie => "movie",
            ItemKind::Show => "show",
            ItemKind::Season => "season",
            ItemKind::Episode => "episode",
            ItemKind::Artist => "artist",
            ItemKind::Album => "album",
            ItemKind::Track => "track",
            ItemKind::Video => "video",
            ItemKind::Extra => "extra",
        }
    }

    /// The kind for a word from the database.
    pub fn from_word(word: &str) -> Option<ItemKind> {
        ItemKind::ALL.into_iter().find(|k| k.word() == word)
    }

    /// Whether it is sound, so the music age limit applies.
    pub fn is_music(self) -> bool {
        matches!(self, ItemKind::Artist | ItemKind::Album | ItemKind::Track)
    }

    /// Whether it has a file of its own to play.
    pub fn playable(self) -> bool {
        matches!(self, ItemKind::Movie | ItemKind::Episode | ItemKind::Track | ItemKind::Video | ItemKind::Extra)
    }
}

/// A title, as a person sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// Its number.
    pub id: i64,
    /// Its library.
    pub library_id: i64,
    /// What holds it: a show for a season, a season for an episode.
    pub parent_id: Option<i64>,
    /// What it is.
    pub kind: ItemKind,
    /// Its name.
    pub title: String,
    /// The name it sorts by.
    pub sort_title: String,
    /// Its number in its parent.
    pub number: Option<i64>,
    /// The last episode a file of several episodes holds.
    pub number_end: Option<i64>,
    /// Its year.
    pub year: Option<i64>,
    /// What it's about.
    pub overview: Option<String>,
    /// Genres.
    pub genres: Vec<String>,
    /// Out of 10.
    pub rating: Option<f64>,
    /// The certificate as the source gave it.
    pub content_rating: Option<String>,
    /// The youngest age that may see it. None: unrated.
    pub min_age: Option<i64>,
    /// Length.
    pub runtime_ms: Option<i64>,
    /// Service ids.
    pub ids: BTreeMap<String, String>,
    /// When it came.
    pub added_at: i64,
    /// Pictures that exist, by role.
    pub pictures: Vec<String>,
}

/// How a list is sorted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sort {
    /// By sort title.
    #[default]
    Title,
    /// Newest first when descending.
    Added,
    /// By year.
    Released,
    /// By rating.
    Rating,
    /// By length.
    Runtime,
}

impl Sort {
    fn column(self) -> &'static str {
        match self {
            Sort::Title => "i.sort_title",
            Sort::Added => "i.added_at",
            Sort::Released => "i.year",
            Sort::Rating => "i.rating",
            Sort::Runtime => "i.runtime_ms",
        }
    }
}

/// What to list.
#[derive(Debug, Clone, Default)]
pub struct Query {
    /// Only this library.
    pub library: Option<i64>,
    /// Only what this item holds. Without it (and without search), only top-level titles are listed.
    pub parent: Option<i64>,
    /// Words to search for in titles and people.
    pub search: Option<String>,
    /// Only these kinds.
    pub kinds: Vec<ItemKind>,
    /// The order.
    pub sort: Sort,
    /// Reversed.
    pub descending: bool,
    /// At most this many, 1 to 200. 50 when left out.
    pub limit: Option<u32>,
    /// From the last page.
    pub cursor: Option<String>,
}

/// One page of titles.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// The titles.
    pub items: Vec<Item>,
    /// How many there are in all.
    pub total: i64,
    /// For the next page. None on the last one.
    pub next_cursor: Option<String>,
}

const COLUMNS: &str = "i.id, i.library_id, i.parent_id, i.kind, i.title, i.sort_title, i.number, i.number_end, \
    i.year, i.overview, i.genres, i.rating, i.content_rating, i.min_age, i.runtime_ms, i.ids, i.added_at, \
    (SELECT group_concat(role) FROM item_pictures p WHERE p.item_id = i.id)";

fn json<T: for<'de> Deserialize<'de> + Default>(text: Option<String>) -> T {
    text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn item(r: &Row<'_>) -> wms_db::rusqlite::Result<Item> {
    let kind: String = r.get(3)?;
    let pictures: Option<String> = r.get(17)?;
    Ok(Item {
        id: r.get(0)?,
        library_id: r.get(1)?,
        parent_id: r.get(2)?,
        kind: ItemKind::from_word(&kind).unwrap_or(ItemKind::Video),
        title: r.get(4)?,
        sort_title: r.get(5)?,
        number: r.get(6)?,
        number_end: r.get(7)?,
        year: r.get(8)?,
        overview: r.get(9)?,
        genres: json(r.get(10)?),
        rating: r.get(11)?,
        content_rating: r.get(12)?,
        min_age: r.get(13)?,
        runtime_ms: r.get(14)?,
        ids: json(r.get(15)?),
        added_at: r.get(16)?,
        pictures: pictures.map(|p| p.split(',').map(str::to_owned).collect()).unwrap_or_default(),
    })
}

/// Whether the viewer may see a title. A child title is limited by what holds it too: an episode of a show rated 15 is
/// rated 15, whatever the episode says.
pub(crate) fn allowed(c: &Connection, viewer: &Viewer, item: &Item) -> Result<bool, Error> {
    if viewer.limits.is_none() {
        return Ok(true);
    }
    let mut age = item.min_age;
    let mut genres = item.genres.clone();
    let mut parent = item.parent_id;
    // A tree is at most three deep (show, season, episode); the bound stops a loop in a broken database.
    for _ in 0..4 {
        let Some(id) = parent else { break };
        let row = c
            .prepare_cached("SELECT parent_id, min_age, genres FROM items WHERE id = ?1")?
            .query_row([id], |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?, r.get(2)?)))
            .optional()?;
        let Some((next, parent_age, parent_genres)) = row else { break };
        age = match (age, parent_age) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        genres.extend(json::<Vec<String>>(parent_genres));
        parent = next;
    }
    let genres: Vec<&str> = genres.iter().map(String::as_str).collect();
    let facts = Facts {
        library: item.library_id,
        music: item.kind.is_music(),
        age: age.map(|a| a.clamp(0, u8::MAX.into()) as u8),
        genres: &genres,
    };
    Ok(viewer.limits.allows(&facts))
}

/// The cursor: the sort value and id of the last row, so new titles added during a scan don't shift the pages.
fn cursor_of(sort: Sort, item: &Item) -> String {
    let value = match sort {
        Sort::Title => Value::Text(item.sort_title.clone()),
        Sort::Added => Value::Integer(item.added_at),
        Sort::Released => item.year.map_or(Value::Null, Value::Integer),
        Sort::Rating => item.rating.map_or(Value::Null, Value::Real),
        Sort::Runtime => item.runtime_ms.map_or(Value::Null, Value::Integer),
    };
    let value = match value {
        Value::Text(t) => serde_json::Value::String(t),
        Value::Integer(n) => n.into(),
        Value::Real(f) => serde_json::Number::from_f64(f).map_or(serde_json::Value::Null, Into::into),
        _ => serde_json::Value::Null,
    };
    serde_json::json!([value, item.id]).to_string()
}

fn read_cursor(cursor: &str) -> Result<(Value, i64), Error> {
    let bad = || Error::invalid("cursor", "That cursor isn't from this list.");
    let parsed: (serde_json::Value, i64) = serde_json::from_str(cursor).map_err(|_| bad())?;
    let value = match parsed.0 {
        serde_json::Value::String(s) => Value::Text(s),
        serde_json::Value::Number(n) => match n.as_i64() {
            Some(i) => Value::Integer(i),
            None => Value::Real(n.as_f64().ok_or_else(bad)?),
        },
        serde_json::Value::Null => Value::Null,
        _ => return Err(bad()),
    };
    Ok((value, parsed.1))
}

/// A list, limited to what the viewer may see. Titles are filtered after reading, in batches, so a child with limits
/// still gets full pages.
pub(crate) fn list(c: &Connection, viewer: &Viewer, query: &Query) -> Result<Page, Error> {
    let limit = query.limit.unwrap_or(50).clamp(1, 200) as usize;
    let mut filters: Vec<String> = vec!["i.missing = 0".into(), "i.hidden = 0".into()];
    let mut args: Vec<Value> = Vec::new();
    if let Some(library) = query.library {
        if !viewer.limits.allows_library(library) {
            return Err(Error::NotFound);
        }
        filters.push("i.library_id = ?".into());
        args.push(Value::Integer(library));
    }
    match (query.parent, &query.search) {
        (Some(parent), _) => {
            let parent = get(c, viewer, parent)?;
            filters.push("i.parent_id = ?".into());
            args.push(Value::Integer(parent.id));
        }
        (None, Some(_)) => {}
        (None, None) => filters.push("i.parent_id IS NULL AND i.kind != 'extra'".into()),
    }
    if let Some(words) = &query.search {
        let Some(fts) = crate::search::fts_query(words) else {
            return Ok(Page { items: vec![], total: 0, next_cursor: None });
        };
        filters.push("i.id IN (SELECT rowid FROM items_search WHERE items_search MATCH ?)".into());
        args.push(Value::Text(fts));
    }
    if !query.kinds.is_empty() {
        let marks = vec!["?"; query.kinds.len()].join(", ");
        filters.push(format!("i.kind IN ({marks})"));
        args.extend(query.kinds.iter().map(|k| Value::Text(k.word().to_owned())));
    }
    let base = filters.join(" AND ");
    let column = query.sort.column();
    let (order, compare) = if query.descending { ("DESC", "<") } else { ("ASC", ">") };
    // NULLs sort first ascending in SQLite; coalesce keeps paging well defined.
    let key = format!("coalesce({column}, '')");
    let total: i64 = if viewer.limits.is_none() {
        c.query_row(&format!("SELECT count(*) FROM items i WHERE {base}"), params_from_iter(&args), |r| r.get(0))?
    } else {
        // Counting through the limits means reading every candidate; for a limited account the total is of what it
        // may see, which is what it would page through.
        let sql = format!("SELECT {COLUMNS} FROM items i WHERE {base}");
        let mut statement = c.prepare(&sql)?;
        let rows = statement.query_map(params_from_iter(&args), item)?;
        let mut n = 0;
        for row in rows {
            if allowed(c, viewer, &row?)? {
                n += 1;
            }
        }
        n
    };
    let mut after = query.cursor.as_deref().map(read_cursor).transpose()?;
    let mut items = Vec::with_capacity(limit);
    let mut more = false;
    'pages: loop {
        let mut page_args = args.clone();
        let mut sql = format!("SELECT {COLUMNS} FROM items i WHERE {base}");
        if let Some((value, id)) = &after {
            sql.push_str(&format!(" AND ({key}, i.id) {compare} (coalesce(?, ''), ?)"));
            page_args.push(value.clone());
            page_args.push(Value::Integer(*id));
        }
        sql.push_str(&format!(" ORDER BY {key} {order}, i.id {order} LIMIT ?"));
        let batch = (limit + 1) as i64;
        page_args.push(Value::Integer(batch));
        let mut statement = c.prepare(&sql)?;
        let rows: Vec<Item> =
            statement.query_map(params_from_iter(page_args.iter().map(|v| v as &dyn ToSql)), item)?.collect::<Result<_, _>>()?;
        let got = rows.len();
        for row in rows {
            after = Some((
                read_cursor(&cursor_of(query.sort, &row)).map(|(v, _)| v)?,
                row.id,
            ));
            if !allowed(c, viewer, &row)? {
                continue;
            }
            if items.len() == limit {
                more = true;
                break 'pages;
            }
            items.push(row);
        }
        if (got as i64) < batch {
            break;
        }
    }
    let next_cursor = if more { items.last().map(|last| cursor_of(query.sort, last)) } else { None };
    Ok(Page { items, total, next_cursor })
}

/// One title, if the viewer may see it.
pub(crate) fn get(c: &Connection, viewer: &Viewer, id: i64) -> Result<Item, Error> {
    let sql = format!("SELECT {COLUMNS} FROM items i WHERE i.id = ?1 AND i.missing = 0");
    let found = c.prepare_cached(&sql)?.query_row([id], item).optional()?.ok_or(Error::NotFound)?;
    if !allowed(c, viewer, &found)? {
        return Err(Error::NotFound);
    }
    Ok(found)
}

impl Library {
    /// A page of titles the viewer may see.
    pub async fn items(&self, viewer: &Viewer, query: Query) -> Result<Page, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| list(c, &viewer, &query)).await
    }

    /// One title the viewer may see.
    pub async fn item(&self, viewer: &Viewer, id: i64) -> Result<Item, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| get(c, &viewer, id)).await
    }
}
