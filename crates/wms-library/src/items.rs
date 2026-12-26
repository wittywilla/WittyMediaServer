// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Titles: reading them as a person may see them. What a person may not see doesn't exist: it isn't listed, and asking
//! for it by id finds nothing.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use wms_core::{Columns, Limits, Refused, Viewer};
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
    /// A picture in a photos library.
    Photo,
    /// A book.
    Book,
    /// A comic.
    Comic,
}

impl ItemKind {
    /// Every kind.
    pub const ALL: [ItemKind; 12] = [
        ItemKind::Movie,
        ItemKind::Show,
        ItemKind::Season,
        ItemKind::Episode,
        ItemKind::Artist,
        ItemKind::Album,
        ItemKind::Track,
        ItemKind::Video,
        ItemKind::Extra,
        ItemKind::Photo,
        ItemKind::Book,
        ItemKind::Comic,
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
            ItemKind::Photo => "photo",
            ItemKind::Book => "book",
            ItemKind::Comic => "comic",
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

    /// Whether it is read, a page or a chapter at a time, and so keeps a place as what is played does.
    pub fn readable(self) -> bool {
        matches!(self, ItemKind::Book | ItemKind::Comic)
    }

    /// Whether it has a file of its own to play.
    pub fn playable(self) -> bool {
        matches!(
            self,
            ItemKind::Movie
                | ItemKind::Episode
                | ItemKind::Track
                | ItemKind::Video
                | ItemKind::Extra
                | ItemKind::Photo
                | ItemKind::Book
                | ItemKind::Comic
        )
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
    /// Which pictures those are: another word when one is exchanged or a photo is turned. None with no picture.
    pub pictures_mark: Option<String>,
    /// Whether the poster shown for it has its name painted into it by this server.
    pub poster_titled: bool,
    /// A line under its name.
    pub tagline: Option<String>,
    /// A song's or album's artist.
    pub artist: Option<String>,
    /// The artist an album is filed under; a book's author.
    pub album_artist: Option<String>,
    /// The album a song is on; a comic's series.
    pub album: Option<String>,
    /// Studios.
    pub studios: Vec<String>,
    /// A song's disc.
    pub disc_number: Option<i64>,
    /// The picture's width, as the file said.
    pub width: Option<i64>,
    /// The picture's height, as the file said.
    pub height: Option<i64>,
    /// A show's network.
    pub network: Option<String>,
    /// A book's file format.
    pub format: Option<String>,
    /// The module that said what it is, or described it. None: the server did.
    pub module: Option<String>,
    /// That module's own word for what it is, such as `game` or `cd`. The kind stays the server's word.
    pub module_kind: Option<String>,
    /// The kind of library it is in, in the core's word: what tells an audiobook (an album) from music.
    pub library_kind: String,
    /// The canvas it has: its own, or (a song) its album's.
    pub canvas: Option<crate::CanvasMark>,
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
    /// Only what this module said what it is, or described.
    pub module: Option<String>,
    /// Only what a module calls this, such as `game`.
    pub module_kind: Option<String>,
    /// The modules the viewer may be told of: the two above find nothing by another one. None: every module.
    pub told_of: Option<Vec<String>>,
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

/// The canvas of the title `i`, as one column: its own, else (a song) its album's, else what lies in its folder. One
/// look in the table's own index for each title of a list.
macro_rules! canvas_column {
    () => {
        "(SELECT c.item_id || ' ' || CASE WHEN c.item_id <> i.id THEN 1 ELSE c.place END \
         || ' ' || c.key || ' ' || (coalesce(c.ready, '') <> '') FROM canvases c \
         WHERE c.item_id IN (i.id, CASE WHEN i.kind = 'track' THEN coalesce(i.parent_id, i.id) ELSE i.id END) \
         ORDER BY CASE WHEN c.item_id <> i.id THEN 1 WHEN c.place = 0 THEN 0 ELSE 2 END LIMIT 1)"
    };
}
/// [`canvas_column`], for a list with columns of its own.
pub(crate) const CANVAS: &str = canvas_column!();

pub(crate) const COLUMNS: &str = concat!(
    "i.id, i.library_id, i.parent_id, i.kind, i.title, i.sort_title, i.number, i.number_end, \
    i.year, i.overview, i.genres, i.rating, i.content_rating, i.min_age, i.runtime_ms, i.ids, i.added_at, \
    concat_ws(char(31), json_extract(i.extra, '$.rotation'), \
      (SELECT group_concat(role || ':' || location, char(31)) FROM item_pictures p WHERE p.item_id = i.id)), \
    i.tagline, i.artist, i.album_artist, i.album, i.studios, i.disc_number, \
    CAST(json_extract(i.extra, '$.width') AS INTEGER), CAST(json_extract(i.extra, '$.height') AS INTEGER), json_extract(i.extra, '$.network'), \
    json_extract(i.extra, '$.format'), i.identified_by, json_extract(i.extra, '$.moduleKind'), \
    (SELECT l.kind FROM libraries l WHERE l.id = i.library_id) AS library_kind, ",
    canvas_column!(),
    " AS canvas"
);

fn json<T: for<'de> Deserialize<'de> + Default>(text: Option<String>) -> T {
    text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Whether the picture served as the poster, the poster or else the cover, has the title painted into it.
fn poster_titled(kept: &str) -> bool {
    let of = |role: &str| kept.split('\u{1f}').find_map(|p| p.strip_prefix(role)?.strip_prefix(':'));
    of("poster").or_else(|| of("cover")).is_some_and(wms_pictures::has_painted_title)
}

/// The roles of a title's pictures and the mark of which they are, from what [`COLUMNS`] reads of them: how far a photo
/// is turned, then each role with where its picture is.
fn pictures(kept: &str) -> (Vec<String>, Option<String>) {
    let mut parts: Vec<&str> = kept.split('\u{1f}').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return (Vec::new(), None);
    }
    let roles = parts.iter().filter_map(|p| Some(p.split_once(':')?.0.to_owned())).collect();
    parts.sort_unstable();
    let mut sum: u32 = 0x811c_9dc5;
    for b in parts.iter().flat_map(|p| p.bytes().chain([0x1f])) {
        sum = (sum ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    (roles, Some(format!("{sum:08x}")))
}

pub(crate) fn item(r: &Row<'_>) -> wms_db::rusqlite::Result<Item> {
    let kind: String = r.get(3)?;
    let kept: String = r.get(17)?;
    let poster_titled = poster_titled(&kept);
    let (pictures, pictures_mark) = pictures(&kept);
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
        min_age: r.get::<_, Option<i64>>(13)?.filter(|a| *a < wms_core::UNKNOWN_AGE),
        runtime_ms: r.get(14)?,
        ids: json(r.get(15)?),
        added_at: r.get(16)?,
        pictures,
        pictures_mark,
        poster_titled,
        tagline: r.get(18)?,
        artist: r.get(19)?,
        album_artist: r.get(20)?,
        album: r.get(21)?,
        studios: json(r.get(22)?),
        disc_number: r.get(23)?,
        width: r.get(24)?,
        height: r.get(25)?,
        network: r.get(26)?,
        format: r.get(27)?,
        module: r.get(28)?,
        module_kind: r.get(29)?,
        library_kind: r.get("library_kind")?,
        canvas: crate::canvases::mark(r.get("canvas")?),
    })
}

/// The rows a list reads: a title, what holds it and what holds that. A tree is at most three deep (show, season,
/// episode; artist, album, track).
pub(crate) const FROM: &str = "items i LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items g ON g.id = p.parent_id";

/// That the title `i` is directly in the title bound to the first `?`, or in something that one holds: a show's
/// episodes, in seasons or not. Both marks are the same title. Said on `i.parent_id` alone, so its index finds them:
/// `i.parent_id = ? OR p.parent_id = ?` reads every episode there is.
pub(crate) const WITHIN: &str = "i.parent_id IN (SELECT ? UNION ALL SELECT k.id FROM items k WHERE k.parent_id = ?)";

/// Where the viewer's limits find what they look at, over [`FROM`]. A title is limited by what holds it too: an
/// episode of a show rated 15 is rated 15 whatever the episode says, and it has its show's genres.
pub(crate) const LIMIT_COLUMNS: Columns<'static> = Columns {
    item: "CASE WHEN i.kind = 'show' THEN NULL ELSE i.id END",
    show: "CASE WHEN i.kind = 'show' THEN i.id WHEN p.kind = 'show' THEN p.id WHEN g.kind = 'show' THEN g.id END",
    library: "i.library_id",
    // As MediaKind::of has it; an extra is of the kind of what holds it. A game is what a module calls one, and
    // everything in a games library, so that what is left there when its module is off or gone stays a game. What a
    // module put in its library with a rating is of the kind the rating is for.
    kind: "CASE WHEN json_extract(i.extra, '$.moduleKind') = 'game' \
             OR i.library_id IN (SELECT id FROM libraries WHERE kind = 'games') THEN 'game' \
           WHEN json_extract(i.extra, '$.ratedAs') IN ('film', 'tv', 'game') THEN json_extract(i.extra, '$.ratedAs') \
           WHEN i.kind IN ('show', 'season', 'episode') \
             OR (i.kind = 'extra' AND p.kind IN ('show', 'season', 'episode')) THEN 'tv' \
           WHEN i.kind IN ('artist', 'album', 'track') \
             OR (i.kind = 'extra' AND p.kind IN ('artist', 'album', 'track')) THEN 'music' \
           WHEN i.kind IN ('book', 'comic') THEN 'book' WHEN i.kind = 'photo' THEN 'other' ELSE 'film' END",
    age: "nullif(max(coalesce(i.min_age, -1), coalesce(p.min_age, -1), coalesce(g.min_age, -1)), -1)",
    genres: "concat_ws('|', (SELECT group_concat(value, '|') FROM json_each(i.genres)), \
             (SELECT group_concat(value, '|') FROM json_each(p.genres)), \
             (SELECT group_concat(value, '|') FROM json_each(g.genres)))",
    tags: "(SELECT group_concat(value, '|') FROM json_each(i.tags))",
    // A collection lists a title, or the show or season or album it is in.
    in_collections: "EXISTS (SELECT 1 FROM collection_items l WHERE l.collection_id IN ({ids}) \
                     AND l.item_id IN (i.id, p.id, g.id))",
};

/// [`limits_of`] the limits of the account looking.
pub(crate) fn limits(viewer: &Viewer) -> (String, Vec<Value>) {
    limits_of(&viewer.limits)
}

/// An item's kind as modules are told it, over an `items` called `i`: the one the module that identified it gave, so that
/// a module meets its own kinds, and else the server's.
pub(crate) const TOLD_KIND: &str = "coalesce(nullif(json_extract(i.extra, '$.moduleKind'), ''), i.kind)";

/// Someone's limits as SQL over [`FROM`], with its values.
pub(crate) fn limits_of(limits: &Limits) -> (String, Vec<Value>) {
    let clause = limits.clause(&LIMIT_COLUMNS);
    let mut args: Vec<Value> = clause.args.into_iter().map(Value::Text).collect();
    if clause.sql == "1=1" {
        return (clause.sql, args);
    }
    // What is attached to a title, a trailer or another copy, is only for whoever may see that title, and the copies
    // of one title are one title: whoever may not see the main one or any copy of it gets none of them, nor the extras.
    // The inner names are each title's own.
    let seen = |id: &str| format!("EXISTS (SELECT 1 FROM {FROM} WHERE i.id = {id} AND ({}))", clause.sql);
    let held = format!(
        "({}) AND NOT EXISTS (SELECT 1 FROM item_links attached WHERE attached.item_id = i.id AND (NOT {}
           OR EXISTS (SELECT 1 FROM item_links other WHERE other.main_id = attached.main_id AND other.link = 'version'
             AND NOT {})))
         AND NOT EXISTS (SELECT 1 FROM item_links copy WHERE copy.main_id = i.id AND copy.link = 'version' AND NOT {})
         AND NOT EXISTS (SELECT 1 FROM items held WHERE held.id = i.id AND held.kind = 'extra'
           AND held.parent_id IS NOT NULL AND NOT {})",
        clause.sql,
        seen("attached.main_id"),
        seen("other.item_id"),
        seen("copy.item_id"),
        // An extra found in a title's folder is never seen by someone who may not see the title.
        seen("held.parent_id")
    );
    let one = args.clone();
    for _ in 0..4 {
        args.extend(one.clone());
    }
    (held, args)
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

/// The titles a library lists, as a condition with its number as the one argument. An anime library also lists the anime
/// of the libraries of shows. Those leave it out when the owner wants anime in the anime library only, and there is one.
pub(crate) fn listed_in(c: &Connection, library: i64) -> Result<&'static str, Error> {
    let kind: Option<String> =
        c.prepare_cached("SELECT kind FROM libraries WHERE id = ?1")?.query_row([library], |r| r.get(0)).optional()?;
    let only_there = || -> Result<bool, Error> {
        let sql = "SELECT EXISTS (SELECT 1 FROM settings WHERE key = 'animeIn' AND value = 'anime')
                      AND EXISTS (SELECT 1 FROM libraries WHERE kind = 'anime')";
        Ok(c.prepare_cached(sql)?.query_row([], |r| r.get(0))?)
    };
    Ok(match kind.as_deref() {
        Some("anime") => {
            "(i.library_id = ? OR (i.kind = 'show' AND i.library_id IN (SELECT id FROM libraries WHERE kind = 'shows')
              AND EXISTS (SELECT 1 FROM json_each(i.genres) g WHERE g.value = 'Anime')))"
        }
        Some("shows") if only_there()? => {
            "i.library_id = ? AND NOT EXISTS (SELECT 1 FROM json_each(i.genres) g WHERE g.value = 'Anime')"
        }
        _ => "i.library_id = ?",
    })
}

/// A list, limited to what the viewer may see, in SQL, so a child with limits still gets full pages and a true total.
pub(crate) fn list(c: &Connection, viewer: &Viewer, query: &Query) -> Result<Page, Error> {
    let limit = query.limit.unwrap_or(50).clamp(1, 200) as usize;
    let (limits_sql, limits_args) = limits_of(&viewer.limits);
    let mut filters: Vec<String> = vec!["i.missing = 0".into(), "i.hidden = 0".into(), format!("({limits_sql})")];
    let mut args: Vec<Value> = limits_args;
    if let Some(library) = query.library {
        if !viewer.limits.allows_library(library) {
            return Err(Error::NotFound);
        }
        // What is inside a title is where the title is; a list of titles follows where anime is listed.
        let listed = if query.parent.is_none() { listed_in(c, library)? } else { "i.library_id = ?" };
        filters.push(listed.into());
        args.push(Value::Integer(library));
    }
    match (query.parent, &query.search) {
        (Some(parent), _) => {
            let parent = get(c, viewer, parent)?;
            filters.push("i.parent_id = ?".into());
            args.push(Value::Integer(parent.id));
        }
        (None, Some(_)) => {}
        (None, None) if query.kinds.is_empty() => filters.push("i.parent_id IS NULL AND i.kind != 'extra'".into()),
        // A kind asked for by name is found wherever it is: songs are inside albums.
        (None, None) => {}
    }
    // What is attached to a title (an extra, another copy) is listed under it, not beside it.
    filters.push("i.id NOT IN (SELECT item_id FROM item_links)".into());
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
    if let Some(module) = &query.module {
        filters.push("i.identified_by = ?".into());
        args.push(Value::Text(module.clone()));
    }
    if let Some(word) = &query.module_kind {
        filters.push("json_extract(i.extra, '$.moduleKind') = ?".into());
        args.push(Value::Text(word.clone()));
    }
    if let Some(told) = query.told_of.as_ref().filter(|_| query.module.is_some() || query.module_kind.is_some()) {
        filters.push("i.identified_by IN (SELECT value FROM json_each(?))".into());
        args.push(Value::Text(serde_json::json!(told).to_string()));
    }
    let base = filters.join(" AND ");
    let total: i64 =
        c.query_row(&format!("SELECT count(*) FROM {FROM} WHERE {base}"), params_from_iter(&args), |r| r.get(0))?;
    let column = query.sort.column();
    let (order, compare) = if query.descending { ("DESC", "<") } else { ("ASC", ">") };
    // NULLs are compared as '' so paging stays well defined.
    let key = format!("coalesce({column}, '')");
    let mut sql = format!("SELECT {COLUMNS} FROM {FROM} WHERE {base}");
    if let Some(cursor) = &query.cursor {
        let (value, id) = read_cursor(cursor)?;
        sql.push_str(&format!(" AND ({key}, i.id) {compare} (coalesce(?, ''), ?)"));
        args.push(value);
        args.push(Value::Integer(id));
    }
    sql.push_str(&format!(" ORDER BY {key} {order}, i.id {order} LIMIT ?"));
    args.push(Value::Integer(limit as i64 + 1));
    let mut items: Vec<Item> = c
        .prepare(&sql)?
        .query_map(params_from_iter(args.iter().map(|v| v as &dyn ToSql)), item)?
        .collect::<Result<_, _>>()?;
    let more = items.len() > limit;
    items.truncate(limit);
    let next_cursor = if more { items.last().map(|last| cursor_of(query.sort, last)) } else { None };
    Ok(Page { items, total, next_cursor })
}

/// One title, if the viewer may see it.
pub(crate) fn get(c: &Connection, viewer: &Viewer, id: i64) -> Result<Item, Error> {
    within(c, &viewer.limits, id)
}

/// One title, if these limits let it be seen.
fn within(c: &Connection, may_see: &Limits, id: i64) -> Result<Item, Error> {
    let (limits_sql, mut args) = limits_of(may_see);
    args.push(Value::Integer(id));
    let sql = format!("SELECT {COLUMNS} FROM {FROM} WHERE ({limits_sql}) AND i.id = ? AND i.missing = 0");
    c.prepare_cached(&sql)?.query_row(params_from_iter(&args), item).optional()?.ok_or(Error::NotFound)
}

/// The studios and networks of the titles the viewer may see, as (kind, name).
pub(crate) fn brands(c: &Connection, viewer: &Viewer) -> Result<Vec<(String, String)>, Error> {
    let (limits_sql, args) = limits(viewer);
    let seen = "i.missing = 0 AND i.hidden = 0";
    let sql = format!(
        "SELECT 'studio', s.value FROM {FROM}, json_each(i.studios) s WHERE {seen} AND ({limits_sql})
         UNION
         SELECT 'network', json_extract(i.extra, '$.network') FROM {FROM}
           WHERE {seen} AND ({limits_sql}) AND json_extract(i.extra, '$.network') IS NOT NULL"
    );
    let both: Vec<Value> = args.iter().chain(args.iter()).cloned().collect();
    let mut stmt = c.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(&both), |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The name of the show an episode is from.
pub(crate) fn show_title(c: &Connection, id: i64) -> Result<Option<String>, Error> {
    let sql = format!(
        "SELECT CASE WHEN p.kind = 'show' THEN p.title WHEN g.kind = 'show' THEN g.title END FROM {FROM} WHERE i.id = ?1"
    );
    Ok(c.prepare_cached(&sql)?.query_row([id], |r| r.get(0)).optional()?.flatten())
}

impl Library {
    /// The studios and networks of what the viewer may see, as (kind, brand key): what a logo credit list is
    /// narrowed to for an account with limits.
    pub async fn visible_brands(&self, viewer: &Viewer) -> Result<std::collections::HashSet<(String, String)>, Error> {
        let viewer = viewer.clone();
        let found = self.db.read(move |c| brands(c, &viewer)).await?;
        Ok(found.into_iter().map(|(kind, name)| (kind, wms_pictures::logos::brand_key(&name))).collect())
    }

    /// How many titles the viewer finds in each library, counted as [`Library::items`] lists them: a series once, and
    /// what is attached to a title not at all. An administrator is told of commercials that are kept off the menus too. A
    /// library with none isn't there.
    pub async fn title_counts(&self, viewer: &Viewer) -> Result<std::collections::HashMap<i64, i64>, Error> {
        let (limits_sql, args) = limits(viewer);
        let shown = if viewer.is_admin() { "1" } else { "i.hidden = 0" };
        let read = self.db.read(move |c| {
            let sql = format!(
                "SELECT i.library_id, count(*) FROM {FROM} WHERE i.missing = 0 AND {shown} AND ({limits_sql})
                 AND i.parent_id IS NULL AND i.kind != 'extra' AND i.id NOT IN (SELECT item_id FROM item_links)
                 GROUP BY i.library_id"
            );
            let mut query = c.prepare_cached(&sql)?;
            Ok(query.query_map(params_from_iter(args), |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)
        });
        read.await
    }

    /// A page of titles the viewer may see.
    pub async fn items(&self, viewer: &Viewer, query: Query) -> Result<Page, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| list(c, &viewer, &query)).await
    }

    /// The titles among these that the viewer may see, in the order given.
    pub async fn items_by_ids(&self, viewer: &Viewer, ids: Vec<i64>) -> Result<Vec<Item>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let mut found = Vec::with_capacity(ids.len());
                for id in ids {
                    match get(c, &viewer, id) {
                        Ok(item) => found.push(item),
                        Err(Error::NotFound) => {}
                        Err(error) => return Err(error),
                    }
                }
                Ok(found)
            })
            .await
    }

    /// One title the viewer may see.
    pub async fn item(&self, viewer: &Viewer, id: i64) -> Result<Item, Error> {
        let person = viewer.clone();
        let found = self.db.read(move |c| match get(c, &person, id) {
            // Hidden by their limits: whoever looks after them can see it was asked for. The answer says nothing.
            Err(Error::NotFound) if !person.limits.is_none() => {
                let sql = "SELECT title FROM items WHERE id = ?1 AND missing = 0";
                Ok(Err(c.prepare_cached(sql)?.query_row([id], |r| r.get::<_, String>(0)).optional()?))
            }
            other => other.map(Ok),
        });
        found.await?.map_err(|hidden| {
            if let Some(title) = hidden {
                viewer.was_refused(Refused::Title { item: id, title });
            }
            Error::NotFound
        })
    }

    /// Whether the viewer may see a title. Unlike [`Library::item`], nothing is written down when they may not: it is
    /// for what the server asks by itself, such as whom to tell of new episodes.
    pub async fn may_open(&self, viewer: &Viewer, id: i64) -> Result<bool, Error> {
        let viewer = viewer.clone();
        let found = self.db.read(move |c| match get(c, &viewer, id) {
            Ok(_) => Ok(true),
            Err(Error::NotFound) => Ok(false),
            Err(error) => Err(error),
        });
        found.await
    }

    /// One title as an account would be shown it, asked on this thread: for a watch party or a remote control, which
    /// ask about others than the caller and can't wait. A missing title, a hidden one and no such account look the
    /// same.
    pub fn item_for(&self, account: i64, id: i64) -> Option<Item> {
        let found = self.db.read_now(|c| match wms_core::limits_of(c, account)? {
            Some(may_see) => within(c, &may_see, id),
            None => Err(Error::NotFound),
        });
        match found {
            Ok(item) => Some(item),
            Err(Error::NotFound) => None,
            Err(error) => {
                tracing::warn!(%error, "a title couldn't be looked up");
                None
            }
        }
    }
}

/// The episodes a scan added to one show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEpisodes {
    /// The show.
    pub show: i64,
    /// What it's called.
    pub title: String,
    /// How many there are.
    pub count: i64,
    /// The newest of them, and its season's number, its own number and its name.
    pub last: i64,
    /// The season it is in, when it has a number.
    pub season: Option<i64>,
    /// Its number, when it has one.
    pub episode: Option<i64>,
    /// Its name.
    pub name: String,
}

impl Library {
    /// Every account, with its role.
    pub async fn everyone(&self) -> Result<Vec<(i64, String)>, Error> {
        self.db
            .read(|c| {
                let mut q = c.prepare("SELECT id, role FROM accounts")?;
                let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// What a title is called, for the server's own words about it.
    pub async fn title_of(&self, id: i64) -> Result<String, Error> {
        let read = move |c: &Connection| Ok(c.query_row("SELECT title FROM items WHERE id = ?1", [id], |r| r.get(0))?);
        self.db.read(read).await
    }

    /// What a library is called.
    pub async fn name_of(&self, library: i64) -> Result<String, Error> {
        self.db
            .read(move |c| Ok(c.query_row("SELECT name FROM libraries WHERE id = ?1", [library], |r| r.get(0))?))
            .await
    }

    /// The films, albums, books and videos a library got with ids past `after`, the newest first. At most 5,000.
    pub async fn new_titles(&self, library: i64, after: i64) -> Result<Vec<(i64, ItemKind, String)>, Error> {
        self.db
            .read(move |c| {
                let mut q = c.prepare(
                    "SELECT id, kind, title FROM items
                     WHERE library_id = ?1 AND id > ?2 AND kind IN ('movie', 'album', 'video', 'book', 'comic')
                       AND missing = 0 AND hidden = 0 ORDER BY id DESC LIMIT 5000",
                )?;
                let rows = q.query_map([library, after], |r| {
                    Ok((r.get(0)?, ItemKind::from_word(&r.get::<_, String>(1)?).unwrap_or(ItemKind::Video), r.get(2)?))
                })?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// The shows of a library that got episodes with ids past `after`, those that got the newest one last. At most 50.
    pub async fn new_episodes(&self, library: i64, after: i64) -> Result<Vec<NewEpisodes>, Error> {
        self.db
            .read(move |c| {
                // With max() alone, SQLite takes the other columns from the row that has it.
                let mut q = c.prepare(
                    "SELECT g.id, g.title, count(*), max(i.id), CASE WHEN p.kind = 'season' THEN p.number END, i.number, i.title
                     FROM items i JOIN items p ON p.id = i.parent_id
                     JOIN items g ON g.id = CASE WHEN p.kind = 'season' THEN p.parent_id ELSE p.id END
                     WHERE i.library_id = ?1 AND i.id > ?2 AND i.kind = 'episode' AND g.kind = 'show'
                       AND i.missing = 0 AND i.hidden = 0
                     GROUP BY g.id ORDER BY max(i.id) LIMIT 50",
                )?;
                let rows = q.query_map([library, after], |r| {
                    Ok(NewEpisodes {
                        show: r.get(0)?,
                        title: r.get(1)?,
                        count: r.get(2)?,
                        last: r.get(3)?,
                        season: r.get(4)?,
                        episode: r.get(5)?,
                        name: r.get(6)?,
                    })
                })?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
    }
}

impl Library {
    /// Which of these titles someone with these limits may see, in the order asked: for the server's own work on that
    /// person's behalf. One that isn't there isn't allowed.
    pub async fn allowed(&self, may: &Limits, ids: Vec<i64>) -> Result<Vec<bool>, Error> {
        let (sql, mut args) = limits_of(may);
        args.push(Value::Text(serde_json::json!(ids).to_string()));
        let read = move |c: &Connection| -> Result<Vec<bool>, Error> {
            let sql = format!(
                "SELECT i.id FROM {FROM} WHERE ({sql}) AND i.missing = 0 AND i.id IN (SELECT value FROM json_each(?))"
            );
            let mut q = c.prepare_cached(&sql)?;
            let seen: std::collections::HashSet<i64> =
                q.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?;
            Ok(ids.iter().map(|id| seen.contains(id)).collect())
        };
        self.db.read(read).await
    }

    /// How much each library holds, by its number. One with nothing in it isn't there.
    pub async fn sizes(&self) -> Result<std::collections::HashMap<i64, Size>, Error> {
        let read = |c: &Connection| -> Result<_, Error> {
            let sql = "SELECT i.library_id, count(DISTINCT i.id) FILTER (WHERE i.missing = 0),
                       coalesce(sum(f.size) FILTER (WHERE i.missing = 0 AND f.missing = 0), 0),
                       count(DISTINCT i.id) FILTER (WHERE i.missing = 1)
                       FROM items i JOIN media_files f ON f.item_id = i.id GROUP BY i.library_id";
            let mut q = c.prepare_cached(sql)?;
            let one = |r: &Row<'_>| Ok((r.get(0)?, Size { titles: r.get(1)?, bytes: r.get(2)?, missing: r.get(3)? }));
            Ok(q.query_map([], one)?.collect::<Result<_, _>>()?)
        };
        self.db.read(read).await
    }
}

/// How much a library holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Size {
    /// Titles that play from a file.
    pub titles: i64,
    /// The bytes of their files.
    pub bytes: i64,
    /// Titles whose files are gone.
    pub missing: i64,
}

/// Where a title's file comes from: a plain file, a disc image, or a disc's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemSource {
    /// `file`, `disc-image` or `disc-folder`.
    pub source: &'static str,
    /// For a title off a disc: `dvd` or `bluray`. Also set for a file ripped from one.
    pub disc_kind: Option<String>,
    /// For a disc folder, the folder that holds VIDEO_TS or BDMV.
    pub disc_root: Option<String>,
}

impl Library {
    /// Where a title's file comes from, as the scan saw it. Nothing for a title that has no such facts.
    pub async fn item_source(&self, id: i64) -> Result<ItemSource, Error> {
        self.db
            .read(move |c| {
                let (extra, path): (Option<String>, Option<String>) = c
                    .query_row(
                        "SELECT i.extra, (SELECT f.path FROM media_files f WHERE f.item_id = i.id AND f.part = 0)
                         FROM items i WHERE i.id = ?1",
                        [id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?
                    .ok_or(Error::NotFound)?;
                let extra: serde_json::Value =
                    extra.and_then(|e| serde_json::from_str(&e).ok()).unwrap_or(serde_json::Value::Null);
                let text = |v: &serde_json::Value| v.as_str().map(str::to_owned);
                let disc = &extra["disc"];
                let (format, how) = (text(&disc["format"]), text(&disc["source"]));
                let kind_of = |f: &str| match f {
                    f if f.starts_with("dvd") => "dvd",
                    f if f.starts_with("cd") => "cd",
                    _ => "bluray",
                };
                Ok(match (how.as_deref(), format) {
                    (Some("folder"), Some(f)) => {
                        ItemSource { source: "disc-folder", disc_kind: Some(kind_of(&f).to_owned()), disc_root: path }
                    }
                    (Some("image"), Some(f)) => {
                        ItemSource { source: "disc-image", disc_kind: Some(kind_of(&f).to_owned()), disc_root: None }
                    }
                    _ => ItemSource { source: "file", disc_kind: text(&extra["discSource"]), disc_root: None },
                })
            })
            .await
    }
}

/// A title that is a whole disc, kept as a folder or an image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WholeDisc {
    /// Its number.
    pub id: i64,
    /// The library it is in.
    pub library_id: i64,
    /// Its name.
    pub title: String,
    /// `dvd`, `bluray` or `cd`.
    pub kind: &'static str,
    /// The disc folder, or the image.
    pub path: String,
}

impl Library {
    /// Every disc the libraries hold, by title. For administrators: it says where files are.
    pub async fn whole_discs(&self) -> Result<Vec<WholeDisc>, Error> {
        self.db
            .read(move |c| {
                let mut found = c.prepare(
                    "SELECT i.id, i.library_id, i.title, i.extra ->> '$.disc.format', f.path
                     FROM items i JOIN media_files f ON f.item_id = i.id AND f.part = 0
                     WHERE i.missing = 0 AND i.extra ->> '$.disc.source' IN ('folder', 'image')
                       AND i.extra ->> '$.disc.format' IS NOT NULL
                     ORDER BY i.title COLLATE NOCASE, i.id LIMIT 5000",
                )?;
                let rows = found.query_map([], |r| {
                    let format: String = r.get(3)?;
                    let kind = match format.as_str() {
                        f if f.starts_with("dvd") => "dvd",
                        f if f.starts_with("cd") => "cd",
                        _ => "bluray",
                    };
                    Ok(WholeDisc { id: r.get(0)?, library_id: r.get(1)?, title: r.get(2)?, kind, path: r.get(4)? })
                })?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
    }
}

/// A picture of a title, as it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemPicture {
    /// `cache:NAME` for one in the image cache, else a path inside one of the library's folders.
    pub location: String,
    /// The role it was kept as (a backdrop that falls back to the poster says `poster`).
    pub role: String,
    /// Whether it is inside the file at `location`, a song, and has to be taken out of it ([`crate::song_cover`]).
    pub embedded: bool,
}

/// The file a title is played from, for taking a frame of it.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemFile {
    /// Where it is.
    pub path: String,
    /// Its size.
    pub size: u64,
    /// The title's length in seconds.
    pub runtime_sec: f64,
    /// What the title is.
    pub kind: ItemKind,
    /// What the probe found in the file, when it has been read.
    pub info: Option<wms_media::MediaInfo>,
}

impl Library {
    /// Which of these titles are still in the library.
    pub async fn items_that_exist(&self, ids: Vec<i64>) -> Result<Vec<i64>, Error> {
        self.db
            .read(move |c| {
                let mut found = Vec::new();
                let mut q = c.prepare_cached("SELECT 1 FROM items WHERE id = ?1")?;
                for id in ids {
                    if q.exists([id])? {
                        found.push(id);
                    }
                }
                Ok(found)
            })
            .await
    }

    /// The clip of a live photo the viewer may see: the file paired with the picture, when it is inside the library's
    /// folders as the disk has them now.
    pub async fn item_motion(&self, viewer: &Viewer, id: i64) -> Result<Option<String>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let item = get(c, &viewer, id)?;
                let extra: Option<String> = c.query_row("SELECT extra FROM items WHERE id = ?1", [id], |r| r.get(0))?;
                let extra: serde_json::Value =
                    extra.and_then(|e| serde_json::from_str(&e).ok()).unwrap_or(serde_json::Value::Null);
                if extra["pair"].as_str() != Some("motion") {
                    return Ok(None);
                }
                let Some(part) = extra["parts"].as_array().and_then(|p| p.iter().position(|r| r == "clip")) else {
                    return Ok(None);
                };
                let path: Option<String> = c
                    .query_row(
                        "SELECT path FROM media_files WHERE item_id = ?1 AND part = ?2 AND missing = 0",
                        wms_db::rusqlite::params![id, part as i64],
                        |r| r.get(0),
                    )
                    .optional()?;
                let Some(path) = path else { return Ok(None) };
                let mut roots: Vec<String> = Vec::new();
                let mut q = c.prepare("SELECT path FROM library_folders WHERE library_id = ?1")?;
                for r in q.query_map([item.library_id], |r| r.get::<_, String>(0))? {
                    roots.push(r?);
                }
                let inside = std::fs::canonicalize(&path).is_ok_and(|real| {
                    roots.iter().any(|root| std::fs::canonicalize(root).is_ok_and(|r| real.starts_with(r)))
                });
                Ok(inside.then_some(path))
            })
            .await
    }

    /// A picture of a title the viewer may see, by role (`poster`, `backdrop`, `logo` or `thumbnail`). A backdrop
    /// falls back to the poster, as the first server did. One beside the media is given only when it lies inside the
    /// library's own folders, and one a module gave only from the folder those are kept in. Nothing for a title the viewer may not see, as for one with no such picture.
    pub async fn item_picture(&self, viewer: &Viewer, id: i64, role: &str) -> Result<Option<ItemPicture>, Error> {
        let viewer = viewer.clone();
        let role = role.to_owned();
        let given = self.module_pictures_folder();
        self.db
            .read(move |c| {
                let item = get(c, &viewer, id)?;
                let wanted: &[&str] = match role.as_str() {
                    "poster" => &["poster", "cover"],
                    "backdrop" => &["backdrop", "poster", "cover"],
                    "logo" => &["logo"],
                    "thumbnail" => &["thumbnail"],
                    _ => return Ok(None),
                };
                let mut roots: Vec<String> = Vec::new();
                let mut q = c.prepare("SELECT path FROM library_folders WHERE library_id = ?1")?;
                for r in q.query_map([item.library_id], |r| r.get::<_, String>(0))? {
                    roots.push(r?);
                }
                for want in wanted {
                    let found: Option<(String, String)> = c
                        .query_row(
                            "SELECT location, source FROM item_pictures WHERE item_id = ?1 AND role = ?2",
                            wms_db::rusqlite::params![id, want],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()?;
                    let Some((location, source)) = found else { continue };
                    if source == "module" {
                        let Some(at) = crate::module_covers::picture_in(given.as_deref(), &location) else { continue };
                        let location = at.to_string_lossy().into_owned();
                        return Ok(Some(ItemPicture { location, role: (*want).to_owned(), embedded: false }));
                    }
                    // Inside the library's folders as the disk has them now: a link out of them leads nowhere.
                    let inside = location.starts_with("cache:")
                        || std::fs::canonicalize(&location).is_ok_and(|real| {
                            roots.iter().any(|root| std::fs::canonicalize(root).is_ok_and(|r| real.starts_with(r)))
                        });
                    if inside {
                        let embedded = source == "embedded" && !location.starts_with("cache:");
                        return Ok(Some(ItemPicture { location, role: (*want).to_owned(), embedded }));
                    }
                }
                Ok(None)
            })
            .await
    }

    /// The mark of which pictures each of these titles has, for the addresses of its pictures ([`Item::pictures_mark`]).
    /// One without pictures isn't there. It tells nothing of a title, so nobody's limits are asked.
    pub async fn picture_marks(&self, ids: Vec<i64>) -> Result<std::collections::HashMap<i64, String>, Error> {
        let read = self.db.read(move |c| {
            let sql = "SELECT i.id, concat_ws(char(31), json_extract(i.extra, '$.rotation'),
                         (SELECT group_concat(role || ':' || location, char(31)) FROM item_pictures p
                          WHERE p.item_id = i.id))
                       FROM items i WHERE i.id IN (SELECT value FROM json_each(?1))";
            let mut query = c.prepare_cached(sql)?;
            let rows = query.query_map([serde_json::json!(ids).to_string()], |r| {
                Ok((r.get::<_, i64>(0)?, pictures(&r.get::<_, String>(1)?).1))
            })?;
            Ok(rows.filter_map(|r| r.map(|(id, mark)| Some((id, mark?))).transpose()).collect::<Result<_, _>>()?)
        });
        read.await
    }

    /// The first file of a title the viewer may see, when it has one.
    pub async fn item_file(&self, viewer: &Viewer, id: i64) -> Result<Option<ItemFile>, Error> {
        self.item_file_at(viewer, id, 0).await
    }

    /// The file at an index of a title the viewer may see (the first is 0; a claim's other files follow it, in the
    /// order the module named them), when it has one.
    pub async fn item_file_at(&self, viewer: &Viewer, id: i64, index: u32) -> Result<Option<ItemFile>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let item = get(c, &viewer, id)?;
                let found: Option<(String, i64, Option<String>)> = c
                    .query_row(
                        "SELECT path, size, probe FROM media_files WHERE item_id = ?1 AND missing = 0
                         ORDER BY part LIMIT 1 OFFSET ?2",
                        wms_db::rusqlite::params![id, index],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()?;
                Ok(found.map(|(path, size, probe)| ItemFile {
                    path,
                    size: size.max(0) as u64,
                    runtime_sec: item.runtime_ms.unwrap_or(0) as f64 / 1000.0,
                    kind: item.kind,
                    info: probe.and_then(|json| serde_json::from_str(&json).ok()),
                }))
            })
            .await
    }
}

impl Item {
    /// Leaves out what would give an episode away to someone who hasn't started it: its picture and summary, and its name
    /// when they chose that too.
    pub fn keep_secret(&mut self, how: wms_core::Spoilers) {
        if self.kind != ItemKind::Episode || how == wms_core::Spoilers::Shown {
            return;
        }
        self.pictures.clear();
        self.pictures_mark = None;
        self.poster_titled = false;
        self.overview = None;
        self.tagline = None;
        if how == wms_core::Spoilers::NamesToo {
            self.title = self.number.map_or_else(|| "Episode".to_owned(), |n| format!("Episode {n}"));
            self.sort_title.clone_from(&self.title);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wms_core::MediaKind;

    /// The kind a list's limits look at is the one the core checks a single title by, for every kind of title; an
    /// extra takes the kind of what holds it.
    #[test]
    fn the_kind_a_limit_looks_at_is_the_cores() {
        let c = Connection::open_in_memory().expect("a database");
        c.execute_batch(
            "CREATE TABLE libraries (id INTEGER PRIMARY KEY, kind TEXT NOT NULL);
             INSERT INTO libraries VALUES (1, 'movies'), (2, 'games');
             CREATE TABLE items (id INTEGER PRIMARY KEY, library_id INTEGER NOT NULL DEFAULT 1, parent_id INTEGER,
               kind TEXT NOT NULL, extra TEXT);",
        )
        .expect("tables");
        let kind_of = |id: i64| -> String {
            let sql = format!("SELECT {} FROM {FROM} WHERE i.id = ?1", LIMIT_COLUMNS.kind);
            c.query_row(&sql, [id], |r| r.get(0)).expect("a kind")
        };
        for kind in ItemKind::ALL {
            c.execute("INSERT INTO items (parent_id, kind) VALUES (NULL, ?1)", [kind.word()]).expect("a row");
            let id = c.last_insert_rowid();
            assert_eq!(kind_of(id), MediaKind::of(kind.word()).as_str(), "{}", kind.word());
            // An extra held by it.
            c.execute("INSERT INTO items (parent_id, kind) VALUES (?1, 'extra')", [id]).expect("a row");
            let held = match MediaKind::of(kind.word()) {
                MediaKind::Tv => MediaKind::Tv,
                MediaKind::Music => MediaKind::Music,
                _ => MediaKind::Film,
            };
            assert_eq!(kind_of(c.last_insert_rowid()), held.as_str(), "an extra of a {}", kind.word());
        }
        // A game is what a module calls one, wherever it is, and whatever is in a games library.
        for (library, extra, kind) in [
            (1, r#"{"moduleKind":"game"}"#, MediaKind::Game),
            (1, r#"{"moduleKind":"dvd-iso"}"#, MediaKind::Film),
            (1, r#"{"moduleKind":"game","moduleWord":"rom"}"#, MediaKind::Game),
            (2, r#"{"moduleKind":"rom"}"#, MediaKind::Game),
            (2, "{}", MediaKind::Game),
        ] {
            c.execute("INSERT INTO items (library_id, kind, extra) VALUES (?1, 'video', ?2)", (library, extra))
                .expect("a row");
            assert_eq!(kind_of(c.last_insert_rowid()), kind.as_str(), "{extra} in library {library}");
        }
    }
}
