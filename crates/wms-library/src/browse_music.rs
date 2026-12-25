// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Browsing music: albums, artists, songs, the front page, liked songs, an artist's page and a radio.
//!
//! An album or an artist is there for someone when at least one of its songs is, and a song is there when the viewer's
//! limits allow it (the same rule every list of titles uses). Lists are filtered and paged by SQLite, along indexes, and
//! carry on from a cursor, so titles added during a scan don't shift the pages.

use std::collections::{BTreeSet, HashMap};

use wms_core::{Columns, Limits, Viewer};
use wms_db::rusqlite::{Connection, OptionalExtension, params_from_iter, types::Value};

use crate::{Error, Library, canvases, items, loudness};

mod daily;
mod front;
pub use daily::DailyMix;
pub(crate) use daily::heard;
pub use front::FrontMix;

/// The most songs, albums or artists one page holds.
const MAX_PAGE: u32 = 500;
/// The page when nothing says.
const PAGE: u32 = 100;
/// The most liked songs listed at once.
const MAX_LIKES: i64 = 20_000;

/// A song, as a person sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    /// Its number.
    pub id: i64,
    /// Its library.
    pub library_id: i64,
    /// Its album.
    pub album_id: Option<i64>,
    /// Its album's artist.
    pub artist_id: Option<i64>,
    /// Its name.
    pub title: String,
    /// Who performs it.
    pub artist: Option<String>,
    /// The album's name.
    pub album: Option<String>,
    /// Who the album is by.
    pub album_artist: Option<String>,
    /// Its track number.
    pub number: Option<i64>,
    /// Its disc.
    pub disc: Option<i64>,
    /// Its year.
    pub year: Option<i64>,
    /// Genres.
    pub genres: Vec<String>,
    /// Length.
    pub runtime_ms: Option<i64>,
    /// When it came.
    pub added_at: i64,
    /// The title whose picture stands for it: itself, or its album.
    pub picture_of: Option<i64>,
    /// Whether this account likes it.
    pub liked: bool,
    /// How many times this account heard it through.
    pub play_count: i64,
    /// Where this account stopped, when it did.
    pub position_ms: Option<i64>,
    /// How to play it, and its album, at the same level as others.
    pub loudness: crate::Loudness,
    /// The canvas it has: its own or its album's.
    pub canvas: Option<crate::CanvasMark>,
    /// What a podcast's or an audiobook's episode is about, as plain text.
    pub synopsis: Option<String>,
    /// The day it came out, as it is written down, such as 2024-05-31.
    pub release_date: Option<String>,
}

/// An album (or a book in an audiobook library).
#[derive(Debug, Clone, PartialEq)]
pub struct Album {
    /// Its number.
    pub id: i64,
    /// Its library.
    pub library_id: i64,
    /// Its artist.
    pub artist_id: Option<i64>,
    /// Its name.
    pub title: String,
    /// Who it is by.
    pub artist: Option<String>,
    /// Its year.
    pub year: Option<i64>,
    /// How many of its songs the viewer may see.
    pub songs: i64,
    /// Their length together.
    pub runtime_ms: i64,
    /// Whether it has a picture.
    pub has_picture: bool,
    /// When it came.
    pub added_at: i64,
    /// How to play all of it at the same level as other albums.
    pub loudness: crate::Loudness,
}

/// An artist (or an author).
#[derive(Debug, Clone, PartialEq)]
pub struct Artist {
    /// Its number.
    pub id: i64,
    /// Its library.
    pub library_id: i64,
    /// The name.
    pub name: String,
    /// How many albums the viewer may see.
    pub albums: i64,
    /// How many songs.
    pub songs: i64,
    /// The title whose picture shows them: themself, or their newest album with a cover.
    pub picture_of: Option<i64>,
}

/// One page of a list.
#[derive(Debug, Clone, PartialEq)]
pub struct Listing<T> {
    /// What's on it.
    pub rows: Vec<T>,
    /// How many there are in all: only on the first page, as counting them again for each one costs.
    pub total: Option<i64>,
    /// For the next page. None on the last one.
    pub next_cursor: Option<String>,
}

/// The order of a list of albums.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AlbumSort {
    /// By name.
    #[default]
    Title,
    /// By artist, then year.
    Artist,
    /// Newest release first.
    Year,
    /// Newest in the library first.
    Added,
    /// The albums this account plays most first.
    Played,
}

/// Which albums to list.
#[derive(Debug, Clone, Default)]
pub struct AlbumQuery {
    /// Only this library; without it, every music library.
    pub library: Option<i64>,
    /// Only this artist's.
    pub artist: Option<i64>,
    /// Words in the album's, a song's or an artist's name.
    pub search: Option<String>,
    /// Only this genre.
    pub genre: Option<String>,
    /// The order.
    pub sort: AlbumSort,
    /// At most this many.
    pub limit: Option<u32>,
    /// From the last page.
    pub cursor: Option<String>,
}

/// Which songs, before any sort.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SongView {
    /// Every song.
    #[default]
    All,
    /// The ones this account likes, newest liked first.
    Liked,
    /// Heard through most often first.
    MostPlayed,
    /// Played most lately first.
    Recent,
    /// Newest in the library first.
    Added,
}

/// The order of a list of songs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SongSort {
    /// By name.
    Title,
    /// By performer, then album, then track.
    Artist,
    /// By album, then disc and track.
    Album,
    /// By year.
    Year,
    /// By when it came.
    Added,
    /// By length.
    Runtime,
    /// By when it was released (a podcast's episodes).
    Released,
    /// Shuffled, the same way on every page.
    Random,
}

/// Which songs to list.
#[derive(Debug, Clone, Default)]
pub struct SongQuery {
    /// Only this library; without it, every music library.
    pub library: Option<i64>,
    /// Only this album's.
    pub album: Option<i64>,
    /// Only this artist's: on their albums, or performed by them.
    pub artist: Option<i64>,
    /// Only this genre.
    pub genre: Option<String>,
    /// Words in the song's, its album's or artist's name.
    pub search: Option<String>,
    /// Which songs.
    pub view: SongView,
    /// The order. Without one: the view's own, track order for one album or artist, newest first for a podcast
    /// library, and by name otherwise.
    pub sort: Option<SongSort>,
    /// The first part of the order reversed (songs of one album stay in album order).
    pub descending: bool,
    /// At most this many.
    pub limit: Option<u32>,
    /// From the last page.
    pub cursor: Option<String>,
}

/// The music front page: what each of its rows holds. A row with nothing is empty, and is left out.
#[derive(Debug, Clone, PartialEq)]
pub struct MusicHome {
    /// Albums this account played lately or often, for quick tiles.
    pub quick: Vec<Album>,
    /// Mixes made from what this account plays.
    pub mixes: Vec<Mix>,
    /// The newest albums.
    pub newest: Vec<Album>,
    /// The songs played most.
    pub most_played: Vec<Song>,
    /// The songs played lately.
    pub recent: Vec<Song>,
    /// The liked songs, the last liked first.
    pub liked: Vec<Song>,
    /// The artists this account plays, the most played first.
    pub your_artists: Vec<Artist>,
    /// How many albums.
    pub album_count: i64,
    /// How many artists.
    pub artist_count: i64,
    /// How many songs.
    pub song_count: i64,
    /// How many of them are liked.
    pub liked_count: i64,
}

/// A mix made from this account's own plays: the station of its most played song by an artist (see [`Library::radio`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mix {
    /// The song the station starts from.
    pub seed: i64,
    /// The artist it is named after.
    pub artist_id: i64,
    /// Their name.
    pub name: String,
    /// The title whose picture stands for it.
    pub picture_of: Option<i64>,
}

/// The most quick tiles.
const QUICK: usize = 8;
/// How many of them are what was played last; the rest are what is played most.
const QUICK_LATELY: u32 = 6;
/// The most mixes.
const MIXES: usize = 6;
/// How many of the most played songs the mixes are chosen from.
const MIXED_FROM: u32 = 200;
/// The songs in a row of the front page.
const ROW_SONGS: u32 = 24;
/// The artists in a row of the front page.
const ROW_ARTISTS: u32 = 20;

/// An artist's page.
#[derive(Debug, Clone, PartialEq)]
pub struct ArtistPage {
    /// The artist.
    pub artist: Artist,
    /// Their albums, oldest first.
    pub albums: Vec<Album>,
    /// The songs this account played most.
    pub top: Vec<Song>,
    /// Their songs in album order, the first 500.
    pub songs: Vec<Song>,
    /// The genres of those songs.
    pub genres: Vec<String>,
}

// ------------------------------------------------------------------------------------------------ the rules

/// An SQL condition and what its `?`s stand for.
#[derive(Debug, Clone, Default)]
pub(crate) struct Sql {
    pub text: String,
    pub args: Vec<Value>,
}

impl Sql {
    fn push(&mut self, text: impl AsRef<str>, args: impl IntoIterator<Item = Value>) {
        if !self.text.is_empty() {
            self.text.push_str(" AND ");
        }
        self.text.push_str(text.as_ref());
        self.args.extend(args);
    }
}

/// That the viewer may see the title `i` of [`items::FROM`]: their limits, nothing that is gone or hidden (nor anything
/// held by something hidden), and nothing held by a title blocked by name.
pub(crate) fn seen(viewer: &Viewer) -> Sql {
    let (limits, args) = items::limits(viewer);
    let mut sql = Sql::default();
    sql.push("i.missing = 0 AND i.hidden = 0 AND coalesce(p.hidden, 0) = 0 AND coalesce(g.hidden, 0) = 0", []);
    sql.push(format!("({limits})"), args);
    if !viewer.limits.blocked.is_empty() {
        let only = Limits { blocked: viewer.limits.blocked.clone(), ..Limits::default() };
        for holder in ["p.id", "g.id"] {
            let columns = Columns { item: holder, kind: "'music'", show: "NULL", ..items::LIMIT_COLUMNS };
            let clause = only.clause(&columns);
            sql.push(format!("({})", clause.sql), clause.args.into_iter().map(Value::Text));
        }
    }
    sql
}

/// [`seen`], for songs.
pub(crate) fn song_seen(viewer: &Viewer) -> Sql {
    let mut sql = seen(viewer);
    sql.text = format!("i.kind = 'track' AND {}", sql.text);
    sql
}

/// That the album `al` has a song the viewer may see.
pub(crate) fn album_seen(viewer: &Viewer) -> Sql {
    let song = song_seen(viewer);
    Sql {
        text: format!(
            "al.kind = 'album' AND al.missing = 0 AND al.hidden = 0 AND EXISTS (SELECT 1 FROM {} \
             WHERE i.parent_id = al.id AND {})",
            items::FROM,
            song.text
        ),
        args: song.args,
    }
}

/// An album's songs, from the artist down: `p` the album, `i` the song, `g` the artist.
const BY_ALBUM: &str = "items p CROSS JOIN items i ON i.parent_id = p.id LEFT JOIN items g ON g.id = p.parent_id";

/// That the artist `ar` has a song the viewer may see.
pub(crate) fn artist_seen(viewer: &Viewer) -> Sql {
    let song = song_seen(viewer);
    Sql {
        text: format!(
            "ar.kind = 'artist' AND ar.missing = 0 AND ar.hidden = 0 AND EXISTS (SELECT 1 FROM {BY_ALBUM} \
             WHERE p.parent_id = ar.id AND {})",
            song.text
        ),
        args: song.args,
    }
}

/// That a name says whose music it is: records by several people are filed under a word for "several", which is nobody
/// to look up.
pub(crate) fn names_somebody(of: &str) -> String {
    format!("lower(trim({of}.title)) NOT IN ('various artists', 'various artist', 'various', 'va', 'v.a.', 'v/a')")
}

/// The libraries a list is over: the one asked for, or every music library the viewer may open. The `+` keeps SQLite
/// walking the index that is in the list's order rather than the library's.
fn libraries(c: &Connection, viewer: &Viewer, asked: Option<i64>, alias: &str) -> Result<String, Error> {
    let ids: Vec<i64> = match asked {
        Some(id) => {
            let found = c.query_row("SELECT 1 FROM libraries WHERE id = ?1", [id], |_| Ok(())).optional()?;
            if found.is_none() || !viewer.limits.allows_library(id) {
                return Err(Error::NotFound);
            }
            vec![id]
        }
        None => c
            .prepare_cached("SELECT id FROM libraries WHERE kind = 'music'")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?,
    };
    let ids: Vec<String> =
        ids.into_iter().filter(|i| viewer.limits.allows_library(*i)).map(|i| i.to_string()).collect();
    Ok(if ids.is_empty() { "0".into() } else { format!("+{alias}.library_id IN ({})", ids.join(",")) })
}

fn marks(n: usize) -> String {
    vec!["?"; n].join(",")
}

fn ints(ids: &[i64]) -> Vec<Value> {
    ids.iter().map(|i| Value::Integer(*i)).collect()
}

fn list_of(text: Option<String>) -> Vec<String> {
    text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

// ------------------------------------------------------------------------------------------------ paging

/// One part of an order.
#[derive(Debug, Clone)]
struct Key {
    expr: String,
    descending: bool,
}

fn up(expr: impl Into<String>) -> Key {
    Key { expr: expr.into(), descending: false }
}

fn down(expr: impl Into<String>) -> Key {
    Key { expr: expr.into(), descending: true }
}

/// A list: what it reads, what it keeps and the order, whose last key is unique.
#[derive(Debug)]
struct Plan {
    with: Sql,
    from: String,
    filter: Sql,
    keys: Vec<Key>,
}

fn bad_cursor() -> Error {
    Error::invalid("cursor", "That cursor isn't from this list.")
}

fn read_cursor(cursor: &str, keys: usize) -> Result<Vec<Value>, Error> {
    let parsed: Vec<serde_json::Value> = serde_json::from_str(cursor).map_err(|_| bad_cursor())?;
    if parsed.len() != keys {
        return Err(bad_cursor());
    }
    parsed
        .into_iter()
        .map(|v| match v {
            serde_json::Value::String(s) => Ok(Value::Text(s)),
            serde_json::Value::Number(n) => match n.as_i64() {
                Some(i) => Ok(Value::Integer(i)),
                None => n.as_f64().map(Value::Real).ok_or_else(bad_cursor),
            },
            _ => Err(bad_cursor()),
        })
        .collect()
}

/// Rows after the ones the cursor ends on. The first key is also said on its own, so SQLite can start the index there.
fn after(keys: &[Key], values: &[Value]) -> Sql {
    let mut args = Vec::new();
    let mut any = Vec::new();
    for (n, key) in keys.iter().enumerate() {
        let mut all: Vec<String> = keys[..n].iter().map(|k| format!("{} = ?", k.expr)).collect();
        args.extend(values[..n].iter().cloned());
        all.push(format!("{} {} ?", key.expr, if key.descending { "<" } else { ">" }));
        args.push(values[n].clone());
        any.push(format!("({})", all.join(" AND ")));
    }
    let first = &keys[0];
    let mut text = format!("{} {} ?", first.expr, if first.descending { "<=" } else { ">=" });
    text.push_str(&format!(" AND ({})", any.join(" OR ")));
    args.insert(0, values[0].clone());
    Sql { text, args }
}

impl Plan {
    /// The SQL of one page: the key of each row, the last one its id.
    fn sql(&self, cursor: Option<&str>, limit: usize) -> Result<(String, Vec<Value>), Error> {
        let mut args = self.with.args.clone();
        args.extend(self.filter.args.iter().cloned());
        let columns: Vec<&str> = self.keys.iter().map(|k| k.expr.as_str()).collect();
        let mut sql =
            format!("{}SELECT {} FROM {} WHERE {}", self.with.text, columns.join(", "), self.from, self.filter.text);
        if let Some(cursor) = cursor {
            let next = after(&self.keys, &read_cursor(cursor, self.keys.len())?);
            sql.push_str(&format!(" AND {}", next.text));
            args.extend(next.args);
        }
        let order: Vec<String> =
            self.keys.iter().map(|k| format!("{} {}", k.expr, if k.descending { "DESC" } else { "ASC" })).collect();
        sql.push_str(&format!(" ORDER BY {} LIMIT ?", order.join(", ")));
        args.push(Value::Integer(limit as i64));
        Ok((sql, args))
    }

    /// The ids of the first rows, without counting how many there are in all.
    fn ids(&self, c: &Connection, limit: usize) -> Result<Vec<i64>, Error> {
        let (sql, args) = self.sql(None, limit)?;
        let id = self.keys.len() - 1;
        let mut q = c.prepare(&sql)?;
        let rows = q.query_map(params_from_iter(&args), |r| r.get(id))?.collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// The ids of one page, how many there are in all (on the first page) and the cursor for the next.
    fn page(&self, c: &Connection, limit: Option<u32>, cursor: Option<&str>) -> Result<Listing<i64>, Error> {
        let limit = limit.unwrap_or(PAGE).clamp(1, MAX_PAGE) as usize;
        let total = match cursor {
            Some(_) => None,
            None => {
                let mut args = self.with.args.clone();
                args.extend(self.filter.args.iter().cloned());
                let sql = format!("{}SELECT count(*) FROM {} WHERE {}", self.with.text, self.from, self.filter.text);
                Some(c.query_row(&sql, params_from_iter(&args), |r| r.get(0))?)
            }
        };
        let (sql, args) = self.sql(cursor, limit + 1)?;
        let mut q = c.prepare(&sql)?;
        let mut found: Vec<Vec<Value>> = q
            .query_map(params_from_iter(&args), |r| (0..self.keys.len()).map(|n| r.get(n)).collect())?
            .collect::<Result<_, _>>()?;
        let more = found.len() > limit;
        found.truncate(limit);
        let next_cursor = if more { found.last().map(|row| cursor_of(row)) } else { None };
        let rows = found
            .iter()
            .filter_map(|row| match row.last() {
                Some(Value::Integer(id)) => Some(*id),
                _ => None,
            })
            .collect();
        Ok(Listing { rows, total, next_cursor })
    }
}

fn cursor_of(row: &[Value]) -> String {
    let values: Vec<serde_json::Value> = row
        .iter()
        .map(|v| match v {
            Value::Integer(n) => (*n).into(),
            Value::Real(f) => serde_json::Number::from_f64(*f).map_or(serde_json::Value::Null, Into::into),
            Value::Text(t) => t.clone().into(),
            _ => serde_json::Value::Null,
        })
        .collect();
    serde_json::Value::Array(values).to_string()
}

// ------------------------------------------------------------------------------------------------ reading rows

/// The rows of these songs, in this order.
pub(crate) fn songs(c: &Connection, viewer: &Viewer, ids: &[i64]) -> Result<Vec<Song>, Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let has = |id: &str| {
        format!("EXISTS (SELECT 1 FROM item_pictures x WHERE x.item_id = {id} AND x.role IN ('cover', 'poster'))")
    };
    let sql = format!(
        "SELECT i.id, i.library_id, p.id, g.id, i.title, i.artist, i.album, i.album_artist, i.number, i.disc_number,
           i.year, i.genres, i.runtime_ms, i.added_at,
           CASE WHEN {own} THEN i.id WHEN {album} THEN p.id END,
           EXISTS (SELECT 1 FROM item_reactions f WHERE f.account_id = ?1 AND f.item_id = i.id AND f.value > 0),
           coalesce(pr.play_count, 0), nullif(pr.position_ms, 0), {canvas},
           CASE WHEN (SELECT kind FROM libraries WHERE id = i.library_id) IN ('podcasts', 'audiobooks')
             THEN nullif(i.overview, '') END, nullif(i.released, '')
         FROM {from} LEFT JOIN progress pr ON pr.account_id = ?1 AND pr.item_id = i.id
         WHERE i.id IN ({marks})",
        own = has("i.id"),
        album = has("p.id"),
        from = items::FROM,
        marks = marks(ids.len()),
        canvas = items::CANVAS,
    );
    let mut args = vec![Value::Integer(viewer.account.id)];
    args.extend(ints(ids));
    let mut found: HashMap<i64, Song> = c
        .prepare(&sql)?
        .query_map(params_from_iter(&args), |r| {
            Ok(Song {
                id: r.get(0)?,
                library_id: r.get(1)?,
                album_id: r.get(2)?,
                artist_id: r.get(3)?,
                title: r.get(4)?,
                artist: r.get(5)?,
                album: r.get::<_, Option<String>>(6)?.filter(|a| !a.is_empty()),
                album_artist: r.get(7)?,
                number: r.get(8)?,
                disc: r.get(9)?,
                year: r.get(10)?,
                genres: list_of(r.get(11)?),
                runtime_ms: r.get(12)?,
                added_at: r.get(13)?,
                picture_of: r.get(14)?,
                liked: r.get(15)?,
                play_count: r.get(16)?,
                position_ms: r.get(17)?,
                loudness: crate::Loudness::default(),
                canvas: canvases::mark(r.get(18)?),
                synopsis: r.get(19)?,
                release_date: r.get(20)?,
            })
        })?
        .map(|s| s.map(|s| (s.id, s)))
        .collect::<Result<_, _>>()?;
    let kept = loudness::of_songs(c, ids)?;
    let mut held: Vec<i64> = found.values().filter_map(|s| s.album_id).collect();
    held.sort_unstable();
    held.dedup();
    let albums = loudness::of_albums(c, &held)?;
    for song in found.values_mut() {
        let album = song.album_id.and_then(|id| albums.get(&id)).copied().unwrap_or_default();
        song.loudness = kept.get(&song.id).copied().unwrap_or_default().or(album);
    }
    Ok(ids.iter().filter_map(|id| found.remove(id)).collect())
}

fn albums(c: &Connection, viewer: &Viewer, ids: &[i64]) -> Result<Vec<Album>, Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let song = song_seen(viewer);
    let sql = format!(
        "SELECT i.parent_id, count(*), coalesce(sum(i.runtime_ms), 0) FROM {} WHERE i.parent_id IN ({}) AND {}
         GROUP BY i.parent_id",
        items::FROM,
        marks(ids.len()),
        song.text
    );
    let mut args = ints(ids);
    args.extend(song.args);
    let counts: HashMap<i64, (i64, i64)> = c
        .prepare(&sql)?
        .query_map(params_from_iter(&args), |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
        .collect::<Result<_, _>>()?;
    let sql = format!(
        "SELECT id, library_id, parent_id, title, album_artist, year, added_at,
           EXISTS (SELECT 1 FROM item_pictures x WHERE x.item_id = items.id AND x.role IN ('cover', 'poster'))
         FROM items WHERE id IN ({})",
        marks(ids.len())
    );
    let levels = loudness::of_albums(c, ids)?;
    let mut found: HashMap<i64, Album> = c
        .prepare(&sql)?
        .query_map(params_from_iter(ints(ids)), |r| {
            let id = r.get(0)?;
            let (songs, runtime_ms) = counts.get(&id).copied().unwrap_or_default();
            Ok(Album {
                id,
                library_id: r.get(1)?,
                artist_id: r.get(2)?,
                title: r.get(3)?,
                artist: r.get(4)?,
                year: r.get(5)?,
                added_at: r.get(6)?,
                has_picture: r.get(7)?,
                songs,
                runtime_ms,
                loudness: levels.get(&id).copied().unwrap_or_default(),
            })
        })?
        .map(|a| a.map(|a| (a.id, a)))
        .collect::<Result<_, _>>()?;
    Ok(ids.iter().filter_map(|id| found.remove(id)).collect())
}

/// Whose picture shows each of these artists: their own, or that of their newest album with a cover, of those the
/// viewer may see.
fn artist_pictures(c: &Connection, viewer: &Viewer, ids: &[i64]) -> Result<HashMap<i64, i64>, Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    const HAS: &str = "SELECT 1 FROM item_pictures x WHERE x.role IN ('cover', 'poster') AND x.item_id =";
    let sql = format!("SELECT ar.id FROM items ar WHERE ar.id IN ({}) AND EXISTS ({HAS} ar.id)", marks(ids.len()));
    let mut found: HashMap<i64, i64> = c
        .prepare(&sql)?
        .query_map(params_from_iter(ints(ids)), |r| Ok((r.get(0)?, r.get(0)?)))?
        .collect::<Result<_, _>>()?;
    let seen = album_seen(viewer);
    let sql = format!(
        "SELECT al.parent_id, al.id FROM items al WHERE al.parent_id IN ({}) AND {} AND EXISTS ({HAS} al.id)
         ORDER BY coalesce(al.year, 0) DESC, al.id DESC",
        marks(ids.len()),
        seen.text
    );
    let mut args = ints(ids);
    args.extend(seen.args);
    let mut q = c.prepare(&sql)?;
    for row in q.query_map(params_from_iter(&args), |r| Ok((r.get(0)?, r.get(1)?)))? {
        let (artist, album): (i64, i64) = row?;
        found.entry(artist).or_insert(album);
    }
    Ok(found)
}

fn artists(c: &Connection, viewer: &Viewer, ids: &[i64]) -> Result<Vec<Artist>, Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let song = song_seen(viewer);
    let sql = format!(
        "SELECT p.parent_id, count(DISTINCT p.id), count(*) FROM {BY_ALBUM} WHERE p.parent_id IN ({}) AND {}
         GROUP BY p.parent_id",
        marks(ids.len()),
        song.text
    );
    let mut args = ints(ids);
    args.extend(song.args);
    let counts: HashMap<i64, (i64, i64)> = c
        .prepare(&sql)?
        .query_map(params_from_iter(&args), |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
        .collect::<Result<_, _>>()?;
    let pictures = artist_pictures(c, viewer, ids)?;
    let sql = format!("SELECT id, library_id, title FROM items WHERE id IN ({})", marks(ids.len()));
    let mut found: HashMap<i64, Artist> = c
        .prepare(&sql)?
        .query_map(params_from_iter(ints(ids)), |r| {
            let id = r.get(0)?;
            let (albums, songs) = counts.get(&id).copied().unwrap_or_default();
            Ok(Artist {
                id,
                library_id: r.get(1)?,
                name: r.get(2)?,
                albums,
                songs,
                picture_of: pictures.get(&id).copied(),
            })
        })?
        .map(|a| a.map(|a| (a.id, a)))
        .collect::<Result<_, _>>()?;
    Ok(ids.iter().filter_map(|id| found.remove(id)).collect())
}

fn hydrate<T>(page: Listing<i64>, rows: impl FnOnce(&[i64]) -> Result<Vec<T>, Error>) -> Result<Listing<T>, Error> {
    Ok(Listing { rows: rows(&page.rows)?, total: page.total, next_cursor: page.next_cursor })
}

// ------------------------------------------------------------------------------------------------ the lists

fn genre_word(genre: &str) -> Value {
    Value::Text(genre.to_owned())
}

/// The albums this account has played, how often and when last.
fn played_albums(account: i64) -> Sql {
    Sql {
        text: "WITH mine (album, plays, last) AS MATERIALIZED (SELECT t.parent_id, sum(pr.play_count), \
               max(pr.updated_at) FROM progress pr CROSS JOIN items t ON t.id = pr.item_id \
               WHERE pr.account_id = ? AND t.kind = 'track' AND (pr.play_count > 0 OR pr.position_ms > 0) \
               GROUP BY t.parent_id) "
            .into(),
        args: vec![Value::Integer(account)],
    }
}

fn album_plan(c: &Connection, viewer: &Viewer, query: &AlbumQuery) -> Result<Option<Plan>, Error> {
    let mut filter = album_seen(viewer);
    let scope = libraries(c, viewer, query.library, "al")?;
    filter.push(scope, []);
    if let Some(artist) = query.artist {
        filter.push("al.parent_id = ?", [Value::Integer(artist)]);
    }
    if let Some(genre) = &query.genre {
        filter.push(
            "(EXISTS (SELECT 1 FROM json_each(al.genres) WHERE value = ? COLLATE NOCASE) OR EXISTS (SELECT 1 FROM \
             items t, json_each(t.genres) x WHERE t.parent_id = al.id AND t.missing = 0 AND x.value = ? COLLATE NOCASE))",
            [genre_word(genre), genre_word(genre)],
        );
    }
    if let Some(words) = query.search.as_deref().filter(|w| !w.trim().is_empty()) {
        let Some(fts) = crate::search::fts_query(words) else { return Ok(None) };
        filter.push(
            "(al.id IN (SELECT rowid FROM items_search WHERE items_search MATCH ?) OR al.id IN (SELECT parent_id \
             FROM items WHERE kind = 'track' AND id IN (SELECT rowid FROM items_search WHERE items_search MATCH ?)))",
            [Value::Text(fts.clone()), Value::Text(fts)],
        );
    }
    let mut from = "items al".to_owned();
    let mut with = Sql::default();
    let keys = match query.sort {
        AlbumSort::Title => vec![up("al.sort_title"), up("al.id")],
        AlbumSort::Artist => {
            vec![up("lower(coalesce(al.album_artist, ''))"), up("coalesce(al.year, 0)"), up("al.id")]
        }
        AlbumSort::Year => vec![down("coalesce(al.year, 0)"), down("al.id")],
        AlbumSort::Added => vec![down("al.added_at"), down("al.id")],
        AlbumSort::Played => {
            with = played_albums(viewer.account.id);
            from.push_str(" LEFT JOIN mine ON mine.album = al.id");
            vec![down("coalesce(mine.plays, 0)"), down("al.added_at"), down("al.id")]
        }
    };
    Ok(Some(Plan { with, from, filter, keys }))
}

/// The songs of an artist: on their albums, or performed by them on someone else's.
fn artists_songs(artist: i64, name: &str) -> (String, [Value; 2]) {
    (
        "i.id IN (SELECT t.id FROM items al JOIN items t ON t.parent_id = al.id WHERE al.parent_id = ? \
         UNION SELECT id FROM items WHERE kind = 'track' AND lower(coalesce(artist, '')) = lower(?))"
            .into(),
        [Value::Integer(artist), Value::Text(name.to_owned())],
    )
}

/// The name of an artist the viewer may see.
fn artist_name(c: &Connection, viewer: &Viewer, artist: i64) -> Result<String, Error> {
    let seen = artist_seen(viewer);
    let mut args = seen.args.clone();
    args.push(Value::Integer(artist));
    let sql = format!("SELECT ar.title FROM items ar WHERE {} AND ar.id = ?", seen.text);
    c.query_row(&sql, params_from_iter(&args), |r| r.get(0)).optional()?.ok_or(Error::NotFound)
}

fn random_seed() -> i64 {
    use std::hash::{BuildHasher, Hasher};
    let hasher = std::collections::hash_map::RandomState::new().build_hasher();
    i64::try_from(hasher.finish() % 1_000_000_000).unwrap_or(1)
}

/// The default order when none is asked for.
fn default_sort(c: &Connection, query: &SongQuery) -> Result<SongSort, Error> {
    if query.album.is_some() || query.artist.is_some() {
        return Ok(SongSort::Album);
    }
    let podcasts = match query.library {
        Some(id) => c
            .query_row("SELECT kind = 'podcasts' FROM libraries WHERE id = ?1", [id], |r| r.get(0))
            .optional()?
            .unwrap_or(false),
        None => false,
    };
    Ok(if podcasts { SongSort::Released } else { SongSort::Title })
}

fn song_plan(c: &Connection, viewer: &Viewer, query: &SongQuery) -> Result<Option<Plan>, Error> {
    let account = Value::Integer(viewer.account.id);
    let mut filter = Sql::default();
    // A view walks what this account did, and finds each song from there.
    let songs = "items i ON i.id = v.item_id LEFT JOIN items p ON p.id = i.parent_id \
                 LEFT JOIN items g ON g.id = p.parent_id";
    let (from, own_order) = match query.view {
        SongView::All => (items::FROM.to_owned(), None),
        SongView::Added => (items::FROM.to_owned(), Some(vec![down("i.added_at"), down("i.id")])),
        SongView::Liked => {
            filter.push("v.account_id = ? AND v.value > 0", [account]);
            let order = vec![down("v.created_at"), down("v.item_id")];
            (format!("item_reactions v CROSS JOIN {songs}"), Some(order))
        }
        SongView::MostPlayed => {
            filter.push("v.account_id = ? AND v.play_count > 0", [account]);
            let order = vec![down("v.play_count"), down("v.updated_at"), down("v.item_id")];
            (format!("progress v CROSS JOIN {songs}"), Some(order))
        }
        SongView::Recent => {
            filter.push("v.account_id = ? AND (v.play_count > 0 OR v.position_ms > 0)", [account]);
            (format!("progress v CROSS JOIN {songs}"), Some(vec![down("v.updated_at"), down("v.item_id")]))
        }
    };
    let seen = song_seen(viewer);
    filter.push(seen.text, seen.args);
    filter.push(libraries(c, viewer, query.library, "i")?, []);
    if let Some(album) = query.album {
        filter.push("i.parent_id = ?", [Value::Integer(album)]);
    }
    if let Some(artist) = query.artist {
        let (text, args) = artists_songs(artist, &artist_name(c, viewer, artist)?);
        filter.push(text, args);
    }
    if let Some(genre) = &query.genre {
        filter.push("EXISTS (SELECT 1 FROM json_each(i.genres) WHERE value = ? COLLATE NOCASE)", [genre_word(genre)]);
    }
    if let Some(words) = query.search.as_deref().filter(|w| !w.trim().is_empty()) {
        let Some(fts) = crate::search::fts_query(words) else { return Ok(None) };
        filter.push(
            "(i.id IN (SELECT rowid FROM items_search WHERE items_search MATCH ?) \
             OR i.parent_id IN (SELECT rowid FROM items_search WHERE items_search MATCH ?))",
            [Value::Text(fts.clone()), Value::Text(fts)],
        );
    }
    let sort = match (query.sort, &own_order) {
        (Some(sort), _) => Some(sort),
        (None, Some(_)) => None,
        (None, None) => Some(default_sort(c, query)?),
    };
    let Some(sort) = sort else {
        let keys = own_order.unwrap_or_default();
        return Ok(Some(Plan { with: Sql::default(), from, filter, keys }));
    };
    let album = "lower(coalesce(i.album, ''))";
    let track = [up("coalesce(i.disc_number, 1)"), up("coalesce(i.number, 9999)")];
    let mut keys = match sort {
        SongSort::Title => vec![up("i.sort_title")],
        SongSort::Artist => vec![up("lower(coalesce(i.artist, ''))"), up(album), track[0].clone(), track[1].clone()],
        // One album's songs need no album name in their order.
        SongSort::Album if query.album.is_some() => track.to_vec(),
        SongSort::Album => vec![up(album), track[0].clone(), track[1].clone()],
        SongSort::Year => vec![up("coalesce(i.year, 0)")],
        SongSort::Added => vec![up("i.added_at")],
        SongSort::Runtime => vec![up("coalesce(i.runtime_ms, 0)")],
        // Newest first unless turned round: that is how episodes are listened to.
        SongSort::Released => vec![down("coalesce(i.released, '')")],
        SongSort::Random => vec![up("0")],
    };
    if sort == SongSort::Random {
        // The seed rides in the cursor, so every page is of the same shuffle.
        let seed = match &query.cursor {
            Some(cursor) => cursor_seed(cursor)?,
            None => random_seed(),
        };
        // A bare number in ORDER BY would name a column.
        keys = vec![up(format!("({seed} + 0)")), up(format!("((i.id + {seed}) * 2654435761) % 4294967291"))];
    } else if query.descending {
        keys[0].descending = !keys[0].descending;
    }
    // The id last, going the way the first key goes, so an index can give the whole order.
    let descending = keys.first().is_some_and(|k| k.descending) && keys.len() == 1;
    keys.push(Key { expr: "i.id".into(), descending });
    Ok(Some(Plan { with: Sql::default(), from, filter, keys }))
}

/// The seed a shuffled list's cursor starts with.
fn cursor_seed(cursor: &str) -> Result<i64, Error> {
    let parsed: Vec<serde_json::Value> = serde_json::from_str(cursor).map_err(|_| bad_cursor())?;
    parsed.first().and_then(serde_json::Value::as_i64).filter(|s| *s >= 0).ok_or_else(bad_cursor)
}

fn nothing<T>() -> Listing<T> {
    Listing { rows: Vec::new(), total: Some(0), next_cursor: None }
}

pub(crate) fn song_list(c: &Connection, viewer: &Viewer, query: &SongQuery) -> Result<Listing<Song>, Error> {
    let Some(plan) = song_plan(c, viewer, query)? else { return Ok(nothing()) };
    hydrate(plan.page(c, query.limit, query.cursor.as_deref())?, |ids| songs(c, viewer, ids))
}

pub(crate) fn album_list(c: &Connection, viewer: &Viewer, query: &AlbumQuery) -> Result<Listing<Album>, Error> {
    let Some(plan) = album_plan(c, viewer, query)? else { return Ok(nothing()) };
    hydrate(plan.page(c, query.limit, query.cursor.as_deref())?, |ids| albums(c, viewer, ids))
}

fn artist_list(
    c: &Connection,
    viewer: &Viewer,
    library: Option<i64>,
    limit: Option<u32>,
    cursor: Option<&str>,
) -> Result<Listing<Artist>, Error> {
    let mut filter = artist_seen(viewer);
    filter.push(libraries(c, viewer, library, "ar")?, []);
    filter.push(names_somebody("ar"), []);
    let keys = vec![up("ar.sort_title"), up("ar.id")];
    let plan = Plan { with: Sql::default(), from: "items ar".into(), filter, keys };
    hydrate(plan.page(c, limit, cursor)?, |ids| artists(c, viewer, ids))
}

/// The ids of the albums for the quick tiles: the ones played last, then the ones played most.
fn quick(c: &Connection, viewer: &Viewer, library: Option<i64>) -> Result<Vec<i64>, Error> {
    let Some(mut plan) = album_plan(c, viewer, &AlbumQuery { library, ..AlbumQuery::default() })? else {
        return Ok(Vec::new());
    };
    plan.with = played_albums(viewer.account.id);
    plan.from = "mine CROSS JOIN items al ON al.id = mine.album".into();
    plan.keys = vec![down("mine.last"), down("al.id")];
    let mut ids = plan.page(c, Some(QUICK_LATELY), None)?.rows;
    plan.keys = vec![down("mine.plays"), down("al.id")];
    for id in plan.page(c, Some(QUICK as u32), None)?.rows {
        if ids.len() < QUICK && !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

/// Mixes from the most played songs: one for each of the artists played most.
fn mixes_of(c: &Connection, viewer: &Viewer, most_played: &[Song]) -> Result<Vec<Mix>, Error> {
    let disliked: BTreeSet<i64> = c
        .prepare_cached("SELECT item_id FROM item_reactions WHERE account_id = ?1 AND value < 0")?
        .query_map([viewer.account.id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    // In the order the songs come, so the first song of an artist is their most played one.
    let mut found: Vec<(Mix, i64)> = Vec::new();
    for song in most_played.iter().filter(|s| !disliked.contains(&s.id)) {
        let name = song.album_artist.as_ref().or(song.artist.as_ref());
        let (Some(artist_id), Some(name)) = (song.artist_id, name) else { continue };
        match found.iter_mut().find(|(m, _)| m.artist_id == artist_id) {
            Some((_, plays)) => *plays += song.play_count,
            None => {
                let mix = Mix { seed: song.id, artist_id, name: name.clone(), picture_of: song.picture_of };
                found.push((mix, song.play_count));
            }
        }
    }
    // Stable: artists played as often keep the order of their first song.
    found.sort_by_key(|(_, plays)| std::cmp::Reverse(*plays));
    Ok(found.into_iter().take(MIXES).map(|(mix, _)| mix).collect())
}

fn mixes(c: &Connection, viewer: &Viewer, library: Option<i64>) -> Result<Vec<Mix>, Error> {
    let query = SongQuery { library, view: SongView::MostPlayed, limit: Some(MIXED_FROM), ..SongQuery::default() };
    let most_played = song_list(c, viewer, &query)?.rows;
    mixes_of(c, viewer, &most_played)
}

/// The artists this account plays, the most played first.
fn your_artists(c: &Connection, viewer: &Viewer, library: Option<i64>) -> Result<Vec<i64>, Error> {
    let mut filter = artist_seen(viewer);
    filter.push(libraries(c, viewer, library, "ar")?, []);
    filter.push(names_somebody("ar"), []);
    let with = Sql {
        text: "WITH mine (artist, plays, last) AS MATERIALIZED (SELECT al.parent_id, sum(pr.play_count), \
               max(pr.updated_at) FROM progress pr CROSS JOIN items t ON t.id = pr.item_id \
               CROSS JOIN items al ON al.id = t.parent_id \
               WHERE pr.account_id = ? AND t.kind = 'track' AND (pr.play_count > 0 OR pr.position_ms > 0) \
               AND al.parent_id IS NOT NULL GROUP BY al.parent_id) "
            .into(),
        args: vec![Value::Integer(viewer.account.id)],
    };
    let from = "mine CROSS JOIN items ar ON ar.id = mine.artist".into();
    let keys = vec![down("mine.plays"), down("mine.last"), down("ar.id")];
    Ok(Plan { with, from, filter, keys }.page(c, Some(ROW_ARTISTS), None)?.rows)
}

fn home(c: &Connection, viewer: &Viewer, library: Option<i64>) -> Result<MusicHome, Error> {
    let by_added = AlbumQuery { library, sort: AlbumSort::Added, limit: Some(30), ..AlbumQuery::default() };
    let newest = album_list(c, viewer, &by_added)?;
    let view = |view, limit| SongQuery { library, view, limit: Some(limit), ..SongQuery::default() };
    let mut most_played = song_list(c, viewer, &view(SongView::MostPlayed, MIXED_FROM))?.rows;
    let mixes = mixes_of(c, viewer, &most_played)?;
    most_played.truncate(ROW_SONGS as usize);
    let recent = song_list(c, viewer, &view(SongView::Recent, ROW_SONGS))?.rows;
    let liked = song_list(c, viewer, &view(SongView::Liked, ROW_SONGS))?;
    let all = song_list(c, viewer, &view(SongView::All, 1))?;
    let artist_count = artist_list(c, viewer, library, Some(1), None)?.total.unwrap_or(0);
    let your_artists = artists(c, viewer, &your_artists(c, viewer, library)?)?;
    Ok(MusicHome {
        quick: albums(c, viewer, &quick(c, viewer, library)?)?,
        mixes,
        album_count: newest.total.unwrap_or(0),
        newest: newest.rows,
        most_played,
        recent,
        liked_count: liked.total.unwrap_or(0),
        liked: liked.rows,
        your_artists,
        artist_count,
        song_count: all.total.unwrap_or(0),
    })
}

fn artist_page(c: &Connection, viewer: &Viewer, artist: i64) -> Result<ArtistPage, Error> {
    artist_name(c, viewer, artist)?;
    let found = artists(c, viewer, &[artist])?.pop().ok_or(Error::NotFound)?;
    // The artist's own library, whatever kind it is: an author has a page too.
    let library = Some(found.library_id);
    let by_year = AlbumQuery {
        library,
        artist: Some(artist),
        sort: AlbumSort::Artist,
        limit: Some(MAX_PAGE),
        ..AlbumQuery::default()
    };
    let albums = album_list(c, viewer, &by_year)?.rows;
    let top = SongQuery {
        library,
        artist: Some(artist),
        view: SongView::MostPlayed,
        limit: Some(10),
        ..SongQuery::default()
    };
    let top = song_list(c, viewer, &top)?.rows;
    let all = SongQuery { library, artist: Some(artist), limit: Some(MAX_PAGE), ..SongQuery::default() };
    let songs = song_list(c, viewer, &all)?.rows;
    let genres: BTreeSet<String> = songs.iter().flat_map(|s| s.genres.iter().cloned()).collect();
    Ok(ArtistPage { artist: found, albums, top, songs, genres: genres.into_iter().collect() })
}

/// The song, if the viewer may see it.
pub(crate) fn song(c: &Connection, viewer: &Viewer, id: i64) -> Result<Song, Error> {
    let seen = song_seen(viewer);
    let mut args = seen.args.clone();
    args.push(Value::Integer(id));
    let sql = format!("SELECT i.id FROM {} WHERE {} AND i.id = ?", items::FROM, seen.text);
    let id: i64 = c.query_row(&sql, params_from_iter(&args), |r| r.get(0)).optional()?.ok_or(Error::NotFound)?;
    songs(c, viewer, &[id])?.pop().ok_or(Error::NotFound)
}

/// The song, then others of its library by how close they are (same performer, album artist, genre and years, and heard
/// on the same days by this account), with enough chance in it that two of them differ.
fn radio(c: &Connection, viewer: &Viewer, id: i64, limit: u32) -> Result<Vec<Song>, Error> {
    let seed = song(c, viewer, id)?;
    let seen = song_seen(viewer);
    let genre = seed.genres.first().cloned().unwrap_or_default();
    let year = seed.year.unwrap_or(0);
    let sql = format!(
        "WITH together AS (SELECT b.item_id AS item, count(*) AS days FROM play_log a
             JOIN play_log b ON b.account_id = a.account_id AND b.day = a.day AND b.item_id <> a.item_id
             WHERE a.account_id = ? AND a.item_id = ? GROUP BY b.item_id)
         SELECT i.id FROM {} LEFT JOIN together t ON t.item = i.id WHERE {} AND +i.library_id = ? AND i.id != ?
           AND NOT EXISTS (SELECT 1 FROM item_reactions r WHERE r.account_id = ? AND r.item_id = i.id AND r.value < 0)
         ORDER BY (coalesce(i.artist, '') = ? COLLATE NOCASE) * 4 + (coalesce(i.album_artist, '') = ? COLLATE NOCASE) * 2
           + EXISTS (SELECT 1 FROM json_each(i.genres) WHERE value = ? COLLATE NOCASE) * 3
           + (? > 0 AND abs(coalesce(i.year, -99) - ?) <= 5) * 2 + min(coalesce(t.days, 0), 3) * 1.5
           + (abs(random()) % 500) / 100.0 DESC
         LIMIT ?",
        items::FROM,
        seen.text
    );
    let mut args = vec![Value::Integer(viewer.account.id), Value::Integer(seed.id)];
    args.extend(seen.args);
    args.extend([
        Value::Integer(seed.library_id),
        Value::Integer(seed.id),
        Value::Integer(viewer.account.id),
        Value::Text(seed.artist.clone().unwrap_or_default()),
        Value::Text(seed.album_artist.clone().unwrap_or_default()),
        Value::Text(genre),
        Value::Integer(year),
        Value::Integer(year),
        Value::Integer(i64::from(limit.clamp(2, 200)) - 1),
    ]);
    let ids: Vec<i64> = c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?;
    let mut station = vec![seed];
    station.extend(songs(c, viewer, &ids)?);
    Ok(station)
}

fn likes(c: &Connection, viewer: &Viewer, library: Option<i64>) -> Result<Vec<i64>, Error> {
    let query = SongQuery { library, view: SongView::Liked, ..SongQuery::default() };
    let Some(mut plan) = song_plan(c, viewer, &query)? else { return Ok(Vec::new()) };
    plan.keys.truncate(2);
    let (sql, args) = plan.sql(None, MAX_LIKES as usize)?;
    let ids = c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get(1))?.collect::<Result<_, _>>()?;
    Ok(ids)
}

/// The first songs of a view, for the queue.
pub(crate) fn song_ids(
    c: &Connection,
    viewer: &Viewer,
    library: i64,
    view: SongView,
    most: usize,
) -> Result<Vec<i64>, Error> {
    let query = SongQuery { library: Some(library), view, ..SongQuery::default() };
    song_plan(c, viewer, &query)?.map_or_else(|| Ok(Vec::new()), |plan| plan.ids(c, most))
}

impl Library {
    /// A page of albums.
    pub async fn albums(&self, viewer: &Viewer, query: AlbumQuery) -> Result<Listing<Album>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| album_list(c, &viewer, &query)).await
    }

    /// Whose picture shows each of these artists: their own, or that of their newest album with a cover.
    pub async fn artist_pictures(&self, viewer: &Viewer, ids: &[i64]) -> Result<HashMap<i64, i64>, Error> {
        let (viewer, ids) = (viewer.clone(), ids.to_vec());
        self.db.read(move |c| artist_pictures(c, &viewer, &ids)).await
    }

    /// The length of an album's songs together, as far as this person may see them; nothing when it isn't known.
    pub async fn album_runtime(&self, viewer: &Viewer, album: i64) -> Result<Option<i64>, Error> {
        let viewer = viewer.clone();
        let found = self.db.read(move |c| albums(c, &viewer, &[album]));
        Ok(found.await?.first().map(|a| a.runtime_ms).filter(|ms| *ms > 0))
    }

    /// A page of artists, by name.
    pub async fn artists(
        &self,
        viewer: &Viewer,
        library: Option<i64>,
        limit: Option<u32>,
        cursor: Option<String>,
    ) -> Result<Listing<Artist>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| artist_list(c, &viewer, library, limit, cursor.as_deref())).await
    }

    /// A page of songs.
    pub async fn songs(&self, viewer: &Viewer, query: SongQuery) -> Result<Listing<Song>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| song_list(c, &viewer, &query)).await
    }

    /// The music front page.
    pub async fn music_home(&self, viewer: &Viewer, library: Option<i64>) -> Result<MusicHome, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| home(c, &viewer, library)).await
    }

    /// An artist's page.
    pub async fn artist_page(&self, viewer: &Viewer, artist: i64) -> Result<ArtistPage, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| artist_page(c, &viewer, artist)).await
    }

    /// A song and, after it, songs like it: at most `limit` (2 to 200) in all.
    pub async fn radio(&self, viewer: &Viewer, song: i64, limit: u32) -> Result<Vec<Song>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| radio(c, &viewer, song, limit)).await
    }

    /// The ids of the songs this account likes, newest liked first.
    pub async fn liked_songs(&self, viewer: &Viewer, library: Option<i64>) -> Result<Vec<i64>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| likes(c, &viewer, library)).await
    }

    /// How SQLite would read a first page of songs, albums or artists, for the test that keeps lists along indexes.
    #[doc(hidden)]
    pub async fn explain_music_lists(&self, viewer: &Viewer) -> Result<Vec<(String, String)>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let mut out = Vec::new();
                let mut explain = |name: String, plan: Option<Plan>| -> Result<(), Error> {
                    let Some(plan) = plan else { return Ok(()) };
                    for cursor in [false, true] {
                        let next = cursor.then(|| {
                            let zeros: Vec<Value> = plan.keys.iter().map(|_| Value::Integer(1)).collect();
                            cursor_of(&zeros)
                        });
                        let (sql, args) = plan.sql(next.as_deref(), 100)?;
                        let lines: Vec<String> = c
                            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
                            .query_map(params_from_iter(&args), |r| r.get(3))?
                            .collect::<Result<_, _>>()?;
                        out.push((format!("{name} cursor={cursor}"), lines.join("\n")));
                    }
                    Ok(())
                };
                for sort in [
                    SongSort::Title,
                    SongSort::Artist,
                    SongSort::Album,
                    SongSort::Year,
                    SongSort::Added,
                    SongSort::Runtime,
                    SongSort::Released,
                ] {
                    let query = SongQuery { sort: Some(sort), ..SongQuery::default() };
                    explain(format!("songs {sort:?}"), song_plan(c, &viewer, &query)?)?;
                }
                for view in [SongView::Liked, SongView::MostPlayed, SongView::Recent, SongView::Added] {
                    let query = SongQuery { view, ..SongQuery::default() };
                    explain(format!("songs view {view:?}"), song_plan(c, &viewer, &query)?)?;
                }
                for sort in [AlbumSort::Title, AlbumSort::Artist, AlbumSort::Year, AlbumSort::Added] {
                    let query = AlbumQuery { sort, ..AlbumQuery::default() };
                    explain(format!("albums {sort:?}"), album_plan(c, &viewer, &query)?)?;
                }
                let mut filter = artist_seen(&viewer);
                filter.push(libraries(c, &viewer, None, "ar")?, []);
                let keys = vec![up("ar.sort_title"), up("ar.id")];
                explain("artists".into(), Some(Plan { with: Sql::default(), from: "items ar".into(), filter, keys }))?;
                Ok(out)
            })
            .await
    }
}
