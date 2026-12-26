// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Changing the details and pictures of songs, albums and artists by hand.
//!
//! An album and an artist are made of their songs' names, so a change to one is a change to its songs: each song keeps
//! what an administrator set (its locks, and the values in `item_meta.owned`) and what it was before (`baseline`), and a
//! scan puts the administrator's words over the file's ([`overlay`]). Nothing here ever writes to a music file.
//!
//! The album and the album artist of a song are pinned together: with only one of them kept, the next scan could put the
//! song somewhere else.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use witty_format::Package;
use wms_core::Viewer;
use wms_db::rusqlite::{self, Connection, OptionalExtension, params, params_from_iter, types::Value as Sql};
use wms_scan::names::sort_title;

use crate::browse_music::{album_seen, artist_seen, song_seen};
use crate::describe::Sources;
use crate::describe::history;
use crate::scan::index::Job;
use crate::scan::music::{UNKNOWN_ALBUM, UNKNOWN_ARTIST, album_key, artist_key};
use crate::wittyinfo::InfoTarget;
use crate::{Error, Library, MAX_BULK, items, now};

/// The longest name kept.
const MAX_NAME: usize = 500;
/// The most genres one song has.
const MAX_GENRES: usize = 30;
/// The picture, among the fields.
const PICTURE: &str = "picture";
/// The lock the scan honors for a picture.
const PICTURE_LOCK: &str = "poster";

/// The fields of one song, in the order an editor shows them.
const SONG: [&str; 10] =
    ["title", "sortTitle", "artist", "albumArtist", "album", "track", "disc", "year", "genres", "composer"];
/// Those that make sense for many songs at once.
const SONGS: [&str; 8] = ["artist", "albumArtist", "album", "track", "disc", "year", "genres", "composer"];
const ALBUM: [&str; 7] = ["title", "sortTitle", "albumArtist", "artist", "year", "genres", "composer"];
const ARTIST: [&str; 2] = ["title", "sortTitle"];

/// What is edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MusicKind {
    /// One song, or several together.
    Song,
    /// An album, with every song on it.
    Album,
    /// An artist, with every song of theirs.
    Artist,
}

impl MusicKind {
    /// The kind by its word: `song`, `album` or `artist`.
    pub fn from_word(word: &str) -> Option<MusicKind> {
        Some(match word {
            "song" => MusicKind::Song,
            "album" => MusicKind::Album,
            "artist" => MusicKind::Artist,
            _ => return None,
        })
    }

    /// Its word.
    pub fn word(self) -> &'static str {
        match self {
            MusicKind::Song => "song",
            MusicKind::Album => "album",
            MusicKind::Artist => "artist",
        }
    }
}

/// One field of an editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicField {
    /// Its name.
    pub name: &'static str,
    /// What it is now; empty when the songs differ. Genres are separated by `|`.
    pub value: String,
    /// The songs don't all have the same.
    pub mixed: bool,
    /// An administrator set it, on at least one of them.
    pub yours: bool,
    /// What putting it back gives, when that is one thing.
    pub original: Option<String>,
}

/// What an editor opens with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicDetails {
    /// How many songs a change reaches.
    pub songs: usize,
    /// What it is called: a song's title, an album's or an artist's name. Empty for several songs.
    pub name: String,
    /// The album's artist, or the song's.
    pub artist: String,
    /// The library.
    pub library: i64,
    /// The item whose picture is shown, when it has one.
    pub picture: Option<i64>,
    /// An administrator chose that picture.
    pub picture_yours: bool,
    /// The fields, in the order to show them.
    pub fields: Vec<MusicField>,
}

/// Where what was edited is now: a song that was moved, or an album that was renamed, has another address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicPlace {
    /// The library.
    pub library: i64,
    /// The song, album or artist. An album that became part of another is that other one.
    pub id: i64,
    /// The artist of the album.
    pub artist: String,
    /// The album; empty for an artist.
    pub album: String,
}

/// What an edit came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicEdited {
    /// The name of the change, for undo. Empty when nothing changed.
    pub batch: String,
    /// How many songs were changed.
    pub songs: usize,
    /// Where it is now.
    pub place: MusicPlace,
}

/// The songs and albums a change touched, whose `.wittyaudio` files are brought up to date.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MusicTouched {
    /// The songs.
    pub songs: Vec<i64>,
    /// The albums.
    pub albums: Vec<i64>,
    /// What the change was about.
    fields: BTreeSet<String>,
}

type Words = BTreeMap<String, String>;

fn words(text: &str) -> Words {
    serde_json::from_str::<Map<String, Value>>(text)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(k, v)| match v {
            Value::String(s) => Some((k, s)),
            _ => None,
        })
        .collect()
}

fn to_json<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "{}".into())
}

/// A song as an edit sees it.
#[derive(Debug, Clone)]
struct Song {
    id: i64,
    library: i64,
    album_id: Option<i64>,
    artist_id: Option<i64>,
    missing: bool,
    now: Words,
    locks: BTreeSet<String>,
    owned: Words,
    baseline: Words,
}

impl Song {
    fn get(&self, field: &str) -> &str {
        self.now.get(field).map_or("", String::as_str)
    }

    fn put(&mut self, field: &str, value: &str) {
        self.now.insert(field.to_owned(), value.to_owned());
        if field == "title" && !self.locks.contains("sortTitle") {
            self.now.insert("sortTitle".into(), sort_title(value));
        }
    }

    /// The names of the artist and the album it goes under.
    fn home(&self) -> (String, String) {
        let owner = [self.get("albumArtist"), self.get("artist"), UNKNOWN_ARTIST].into_iter().find(|s| !s.is_empty());
        (owner.unwrap_or(UNKNOWN_ARTIST).to_owned(), self.get("album").to_owned())
    }

    fn set(&mut self, field: &str, value: &str) {
        let was = self.get(field).to_owned();
        self.baseline.entry(field.to_owned()).or_insert(was);
        self.locks.insert(field.to_owned());
        self.put(field, value);
        self.owned.insert(field.to_owned(), value.to_owned());
        if matches!(field, "album" | "albumArtist") {
            for name in ["album", "albumArtist"] {
                let at = self.get(name).to_owned();
                self.baseline.entry(name.to_owned()).or_insert(at);
            }
            self.pin();
        }
    }

    /// A song without an album artist is under its artist: said outright, so that a scan doesn't read it from the file.
    fn settle(&mut self) {
        if self.get("albumArtist").is_empty() {
            let (owner, _) = self.home();
            self.put("albumArtist", &owner);
            self.pin();
        }
    }

    /// Keeps the album and the album artist as they are now, while either is an administrator's.
    fn pin(&mut self) {
        let mine = self.locks.contains("album") || self.locks.contains("albumArtist");
        for name in ["album", "albumArtist"] {
            if mine {
                let at = self.get(name).to_owned();
                self.owned.insert(name.to_owned(), at);
            } else {
                self.owned.remove(name);
                // One that a renamed album or artist led here still says what its file does.
                if self.baseline.get(name).is_some_and(|was| was == self.get(name)) {
                    self.baseline.remove(name);
                }
            }
        }
    }

    fn put_back(&mut self, field: &str) {
        if !self.locks.remove(field) && !self.baseline.contains_key(field) {
            return;
        }
        if matches!(field, "album" | "albumArtist") {
            if let Some(was) = self.baseline.get(field).cloned() {
                self.put(field, &was);
            }
            self.pin();
            return;
        }
        self.owned.remove(field);
        let was = self.baseline.remove(field);
        if field == "sortTitle" {
            let title = self.get("title").to_owned();
            self.now.insert("sortTitle".into(), sort_title(&title));
        } else if let Some(was) = was {
            self.put(field, &was);
        }
    }
}

fn number(v: Option<i64>) -> String {
    v.map(|n| n.to_string()).unwrap_or_default()
}

fn list(json: &str) -> String {
    serde_json::from_str::<Vec<String>>(json).unwrap_or_default().join("|")
}

fn split(value: &str) -> Vec<String> {
    value.split('|').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

const SONG_ROW: &str =
    "SELECT i.id, i.library_id, i.parent_id, al.parent_id, i.missing, i.title, i.sort_title, i.artist,
       i.album_artist, i.album, i.number, i.disc_number, i.year, i.genres, i.locks,
       coalesce(json_extract(i.extra, '$.composer'),
         (SELECT json_extract(m.probe, '$.tags.composer') FROM media_files m WHERE m.item_id = i.id AND m.part = 0)),
       coalesce(x.owned, '{}'), coalesce(x.baseline, '{}')
     FROM items i LEFT JOIN items al ON al.id = i.parent_id LEFT JOIN item_meta x ON x.item_id = i.id";

fn song_of(r: &rusqlite::Row<'_>) -> Result<Song, rusqlite::Error> {
    let text = |n: usize| r.get::<_, Option<String>>(n).map(Option::unwrap_or_default);
    let mut now = Words::new();
    now.insert("title".into(), text(5)?);
    now.insert("sortTitle".into(), text(6)?);
    now.insert("artist".into(), text(7)?);
    now.insert("albumArtist".into(), text(8)?);
    now.insert("album".into(), text(9)?);
    now.insert("track".into(), number(r.get(10)?));
    now.insert("disc".into(), number(r.get(11)?));
    now.insert("year".into(), number(r.get(12)?));
    now.insert("genres".into(), list(&text(13)?));
    let composer = match r.get::<_, Sql>(15)? {
        Sql::Text(t) => t,
        _ => String::new(),
    };
    now.insert("composer".into(), composer);
    Ok(Song {
        id: r.get(0)?,
        library: r.get(1)?,
        album_id: r.get(2)?,
        artist_id: r.get(3)?,
        missing: r.get::<_, i64>(4)? != 0,
        now,
        locks: serde_json::from_str(&text(14)?).unwrap_or_default(),
        owned: words(&text(16)?),
        baseline: words(&text(17)?),
    })
}

fn songs_where(c: &Connection, rule: &str, id: i64) -> Result<Vec<Song>, Error> {
    let mut q = c.prepare_cached(&format!(
        "{SONG_ROW} WHERE i.kind = 'track' AND {rule} ORDER BY al.sort_title, i.disc_number, i.number, i.id"
    ))?;
    Ok(q.query_map([id], song_of)?.collect::<Result<_, _>>()?)
}

fn songs_of(c: &Connection, kind: MusicKind, ids: &[i64]) -> Result<Vec<Song>, Error> {
    let mut out = Vec::new();
    for id in ids {
        out.extend(match kind {
            MusicKind::Song => songs_where(c, "i.id = ?1", *id)?,
            MusicKind::Album => songs_where(c, "i.parent_id = ?1", *id)?,
            MusicKind::Artist => songs_where(c, "al.parent_id = ?1", *id)?,
        });
    }
    Ok(out)
}

fn write_meta(c: &Connection, id: i64, owned: &str, baseline: &str) -> Result<(), Error> {
    c.prepare_cached(
        "INSERT INTO item_meta (item_id, owned, baseline) VALUES (?1, ?2, ?3)
         ON CONFLICT (item_id) DO UPDATE SET owned = excluded.owned, baseline = excluded.baseline",
    )?
    .execute(params![id, owned, baseline])?;
    Ok(())
}

/// Writes a song's words. Its album is [`place`]'s work.
fn write_song(c: &Connection, s: &Song) -> Result<(), Error> {
    let number = |f: &str| s.get(f).parse::<i64>().ok();
    let some = |f: &str| Some(s.get(f)).filter(|v| !v.is_empty()).map(str::to_owned);
    let (owner, album) = s.home();
    c.prepare_cached(
        "UPDATE items SET title = ?2, sort_title = ?3, artist = ?4, album_artist = ?5, album = ?6, number = ?7,
           disc_number = ?8, year = ?9, genres = ?10, locks = ?11, updated_at = ?12,
           extra = CASE WHEN ?13 IS NULL THEN json_remove(extra, '$.composer') ELSE json_set(extra, '$.composer', ?13) END
         WHERE id = ?1",
    )?
    .execute(params![
        s.id,
        s.get("title"),
        s.get("sortTitle"),
        some("artist"),
        owner,
        album,
        number("track"),
        number("disc"),
        number("year"),
        to_json(&split(s.get("genres"))),
        to_json(&s.locks),
        now(),
        s.owned.get("composer"),
    ])?;
    write_meta(c, s.id, &to_json(&s.owned), &to_json(&s.baseline))
}

// ------------------------------------------------------------------------------------------------ remembering

/// A row as it was before a change.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Kept {
    id: i64,
    kind: String,
    key: String,
    parent: Option<i64>,
    title: String,
    sort: String,
    year: Option<i64>,
    number: Option<i64>,
    disc: Option<i64>,
    artist: Option<String>,
    album_artist: Option<String>,
    album: Option<String>,
    genres: String,
    composer: Option<String>,
    locks: String,
    owned: String,
    baseline: String,
    /// The cover: where from and where.
    picture: Option<(String, String)>,
}

/// A renaming as it was: its kind and key, and then its owner, album and key, or nothing when there was none.
type Name = (String, String, Option<(String, String, String)>);

/// Everything needed to put a change back.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Before {
    library: i64,
    rows: Vec<Kept>,
    /// Albums and artists the change made.
    made: Vec<i64>,
    names: Vec<Name>,
    /// The fields the change was about, as [`Yours`] names them.
    #[serde(default)]
    fields: Vec<String>,
}

impl Before {
    fn keep(&mut self, c: &Connection, id: i64) -> Result<(), Error> {
        if self.made.contains(&id) || self.rows.iter().any(|r| r.id == id) {
            return Ok(());
        }
        let row = c
            .prepare_cached(
                "SELECT i.kind, i.key, i.parent_id, i.title, i.sort_title, i.year, i.number, i.disc_number, i.artist,
                   i.album_artist, i.album, i.genres, json_extract(i.extra, '$.composer'), i.locks,
                   coalesce(x.owned, '{}'), coalesce(x.baseline, '{}'), p.source, p.location
                 FROM items i LEFT JOIN item_meta x ON x.item_id = i.id
                   LEFT JOIN item_pictures p ON p.item_id = i.id AND p.role = 'cover' WHERE i.id = ?1",
            )?
            .query_row([id], |r| {
                Ok(Kept {
                    id,
                    kind: r.get(0)?,
                    key: r.get(1)?,
                    parent: r.get(2)?,
                    title: r.get(3)?,
                    sort: r.get(4)?,
                    year: r.get(5)?,
                    number: r.get(6)?,
                    disc: r.get(7)?,
                    artist: r.get(8)?,
                    album_artist: r.get(9)?,
                    album: r.get(10)?,
                    genres: r.get(11)?,
                    composer: r.get(12)?,
                    locks: r.get(13)?,
                    owned: r.get(14)?,
                    baseline: r.get(15)?,
                    picture: r.get::<_, Option<String>>(16)?.zip(r.get::<_, Option<String>>(17)?),
                })
            })
            .optional()?;
        self.rows.extend(row);
        Ok(())
    }
}

type Names = BTreeMap<(String, String), (String, String, String)>;

fn names(c: &Connection, library: i64) -> Result<Names, Error> {
    let mut q = c.prepare_cached("SELECT kind, key, owner, album, to_key FROM music_names WHERE library_id = ?1")?;
    Ok(q.query_map([library], |r| Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?, r.get(4)?))))?
        .collect::<Result<_, _>>()?)
}

// ------------------------------------------------------------------------------------------------ names

/// The artist and album a song's own words lead to, after what was renamed.
pub(crate) fn renamed(c: &Connection, library: i64, owner: &str, album: &str) -> Result<(String, String), Error> {
    let look = |kind: &str, key: &str| -> Result<Option<(String, String)>, Error> {
        Ok(c.prepare_cached("SELECT owner, album FROM music_names WHERE library_id = ?1 AND kind = ?2 AND key = ?3")?
            .query_row(params![library, kind, key], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?)
    };
    if let Some(to) = look("album", &album_key(owner, album))? {
        return Ok(to);
    }
    let Some((owner, _)) = look("artist", &artist_key(owner))? else { return Ok((owner.into(), album.into())) };
    Ok(look("album", &album_key(&owner, album))?.unwrap_or((owner, album.to_owned())))
}

fn name_to(c: &Connection, library: i64, kind: &str, key: &str, owner: &str, album: &str) -> Result<(), Error> {
    let to = if kind == "album" { album_key(owner, album) } else { artist_key(owner) };
    c.execute(
        "INSERT INTO music_names (library_id, kind, key, owner, album, to_key) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (library_id, kind, key) DO UPDATE SET owner = ?4, album = ?5, to_key = ?6",
        params![library, kind, key, owner, album, to],
    )?;
    Ok(())
}

/// What led to `was` leads to where that went. A name that leads back to itself is forgotten.
fn follow(c: &Connection, library: i64, kind: &str, was: &str, owner: &str, album: &str) -> Result<(), Error> {
    let to = if kind == "album" { album_key(owner, album) } else { artist_key(owner) };
    c.execute(
        "UPDATE music_names SET owner = ?4, album = ?5, to_key = ?6 WHERE library_id = ?1 AND kind = ?2 AND to_key = ?3",
        params![library, kind, was, owner, album, to],
    )?;
    c.execute(
        "DELETE FROM music_names WHERE library_id = ?1 AND kind = ?2 AND key = to_key AND to_key = ?3",
        params![library, kind, to],
    )?;
    Ok(())
}

/// What [`overlay`] did.
#[derive(Debug, Default)]
pub(crate) struct Led {
    /// The song goes somewhere other than where its file says.
    pub away: bool,
    /// What the file says of the fields that are different now, to keep with the song once it is saved.
    baseline: Option<Words>,
}

impl Led {
    /// Keeps what the file says with the saved song.
    pub(crate) fn keep(&self, c: &Connection, id: i64) -> Result<(), Error> {
        let Some(baseline) = &self.baseline else { return Ok(()) };
        write_baseline(c, id, baseline)
    }
}

fn write_baseline(c: &Connection, id: i64, baseline: &Words) -> Result<(), Error> {
    c.prepare_cached(
        "INSERT INTO item_meta (item_id, baseline) VALUES (?1, ?2)
         ON CONFLICT (item_id) DO UPDATE SET baseline = excluded.baseline",
    )?
    .execute(params![id, to_json(baseline)])?;
    Ok(())
}

/// Remembers the album and artist a song had by its file, when a renamed one took it.
pub(crate) fn led_from(c: &Connection, id: i64, owner: &str, album: &str) -> Result<(), Error> {
    let mut song = songs_of(c, MusicKind::Song, &[id])?;
    let Some(song) = song.first_mut() else { return Ok(()) };
    song.baseline.insert("albumArtist".into(), owner.into());
    song.baseline.insert("album".into(), album.into());
    write_baseline(c, id, &song.baseline)
}

/// What a scan does with what an administrator said of a song: their words go over the file's, and the song goes to the
/// album they put it in.
pub(crate) fn overlay(c: &Connection, library: i64, job: &mut Job) -> Result<Led, Error> {
    let d = &mut job.draft;
    let [artist, album] = job.ancestors.as_mut_slice() else { return Ok(Led::default()) };
    if d.kind != "track" || artist.kind != "artist" || album.kind != "album" {
        return Ok(Led::default());
    }
    let row: Option<(String, String)> = c
        .prepare_cached(
            "SELECT x.owned, x.baseline FROM items i JOIN item_meta x ON x.item_id = i.id
             WHERE i.library_id = ?1 AND i.kind = 'track' AND i.key = ?2",
        )?
        .query_row(params![library, d.key], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let (owned, mut baseline) = row.map(|(o, b)| (words(&o), words(&b))).unwrap_or_default();
    let before = baseline.clone();

    let raw_owner = artist.title.clone();
    let raw_album = d.album.clone().unwrap_or_default();
    let (owner, name) = match (owned.get("albumArtist"), owned.get("album")) {
        (Some(o), Some(a)) => (if o.is_empty() { raw_owner.clone() } else { o.clone() }, a.clone()),
        _ => renamed(c, library, &raw_owner, &raw_album)?,
    };
    let away = owner != raw_owner || name != raw_album;
    if !owned.contains_key("album") {
        for (field, file) in [("albumArtist", &raw_owner), ("album", &raw_album)] {
            if away {
                baseline.insert(field.into(), file.clone());
            } else {
                baseline.remove(field);
            }
        }
    }
    if let Some(performer) = d.artist.take() {
        let now = renamed_artist(c, library, &performer)?;
        if now == performer {
            baseline.remove("artist");
        } else {
            baseline.insert("artist".into(), performer);
        }
        d.artist = Some(now);
    }

    let said = |v: Option<i64>| v.map(|n| n.to_string()).unwrap_or_default();
    for (field, mine) in &owned {
        let number = mine.parse::<i64>().ok();
        // What the file says now is what putting the field back gives.
        let file = match field.as_str() {
            "title" => std::mem::replace(&mut d.title, mine.clone()),
            "sortTitle" => {
                d.sort_title.clone_from(mine);
                continue;
            }
            "artist" => {
                let led = d.artist.replace(mine.clone()).unwrap_or_default();
                baseline.get("artist").cloned().unwrap_or(led)
            }
            "track" => said(std::mem::replace(&mut d.number, number)),
            "disc" => said(std::mem::replace(&mut d.disc_number, number)),
            "year" => said(std::mem::replace(&mut d.year, number)),
            "genres" => d.genres.replace(split(mine)).unwrap_or_default().join("|"),
            _ => continue,
        };
        baseline.insert(field.clone(), file);
    }
    if owned.contains_key("title") && !owned.contains_key("sortTitle") {
        d.sort_title = sort_title(&d.title);
    }
    let led = Led { away, baseline: (baseline != before).then_some(baseline) };
    if !away {
        return Ok(led);
    }

    artist.key = artist_key(&owner);
    artist.title.clone_from(&owner);
    artist.sort_title = sort_title(&owner);
    album.key = album_key(&owner, &name);
    album.title = if name.is_empty() { UNKNOWN_ALBUM.to_owned() } else { name.clone() };
    album.sort_title = sort_title(&album.title);
    album.artist = Some(owner.clone());
    album.album_artist = Some(owner.clone());
    d.album_artist = Some(owner);
    d.album = Some(name);
    // A song that joined an album from another folder doesn't bring that folder's cover with it.
    let cover: Option<String> = c
        .prepare_cached(
            "SELECT p.location FROM item_pictures p JOIN items i ON i.id = p.item_id
             WHERE i.library_id = ?1 AND i.kind = 'album' AND i.key = ?2 AND p.role = 'cover'",
        )?
        .query_row(params![library, album.key], |r| r.get(0))
        .optional()?;
    let folder = wms_scan::music::group::album_folder(Path::new(&d.key));
    if cover.is_some_and(|at| !Path::new(&at).starts_with(&folder)) {
        album.pictures = None;
    }
    Ok(led)
}

fn renamed_artist(c: &Connection, library: i64, name: &str) -> Result<String, Error> {
    Ok(c.prepare_cached("SELECT owner FROM music_names WHERE library_id = ?1 AND kind = 'artist' AND key = ?2")?
        .query_row(params![library, artist_key(name)], |r| r.get(0))
        .optional()?
        .unwrap_or_else(|| name.to_owned()))
}

// ------------------------------------------------------------------------------------------------ albums and artists

struct Holder {
    id: i64,
    key: String,
    title: String,
    missing: bool,
}

fn holder(c: &Connection, library: i64, kind: &str, key: &str) -> Result<Option<Holder>, Error> {
    Ok(c.prepare_cached("SELECT id, key, title, missing FROM items WHERE library_id = ?1 AND kind = ?2 AND key = ?3")?
        .query_row(params![library, kind, key], holder_of)
        .optional()?)
}

fn holder_of(r: &rusqlite::Row<'_>) -> Result<Holder, rusqlite::Error> {
    Ok(Holder { id: r.get(0)?, key: r.get(1)?, title: r.get(2)?, missing: r.get::<_, i64>(3)? != 0 })
}

/// Gives a row no scan would ask for a key of its own, so another may have the one it had.
fn set_aside(c: &Connection, before: &mut Before, id: i64) -> Result<(), Error> {
    before.keep(c, id)?;
    c.execute("UPDATE items SET key = key || char(10) || '#' || id WHERE id = ?1", [id])?;
    Ok(())
}

fn retitle(c: &Connection, id: i64, title: &str) -> Result<(), Error> {
    c.execute(
        "UPDATE items SET title = ?2, updated_at = ?4, sort_title = CASE WHEN EXISTS
           (SELECT 1 FROM json_each(locks) WHERE value = 'sortTitle') THEN sort_title ELSE ?3 END WHERE id = ?1",
        params![id, title, sort_title(title), now()],
    )?;
    Ok(())
}

/// The artist of this name, made if there is none.
fn artist_named(c: &Connection, library: i64, before: &mut Before, owner: &str) -> Result<i64, Error> {
    if let Some(found) = holder(c, library, "artist", &artist_key(owner))? {
        if found.missing {
            before.keep(c, found.id)?;
            c.execute("UPDATE items SET missing = 0 WHERE id = ?1", [found.id])?;
            retitle(c, found.id, owner)?;
        }
        return Ok(found.id);
    }
    c.execute(
        "INSERT INTO items (library_id, kind, key, title, sort_title, added_at, updated_at, describe)
         VALUES (?1, 'artist', ?2, ?3, ?4, ?5, ?5, 1)",
        params![library, artist_key(owner), owner, sort_title(owner), now()],
    )?;
    let id = c.last_insert_rowid();
    before.made.push(id);
    Ok(id)
}

/// The album of this name by this artist, made after `like` (the album its songs come from) if there is none.
fn album_named(
    c: &Connection,
    library: i64,
    before: &mut Before,
    (owner, name): (&str, &str),
    like: Option<i64>,
) -> Result<i64, Error> {
    let parent = artist_named(c, library, before, owner)?;
    let key = album_key(owner, name);
    let title = if name.is_empty() { UNKNOWN_ALBUM } else { name };
    if let Some(found) = holder(c, library, "album", &key)? {
        let at: Option<i64> = c.query_row("SELECT parent_id FROM items WHERE id = ?1", [found.id], |r| r.get(0))?;
        if found.missing || at != Some(parent) {
            before.keep(c, found.id)?;
            c.execute(
                "UPDATE items SET missing = 0, parent_id = ?2, artist = ?3, album_artist = ?3 WHERE id = ?1",
                params![found.id, parent, owner],
            )?;
            if found.missing {
                retitle(c, found.id, title)?;
            }
        }
        return Ok(found.id);
    }
    c.execute(
        "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, artist, album_artist, year, extra,
           added_at, updated_at, describe)
         SELECT ?1, ?2, 'album', ?3, ?4, ?5, ?6, ?6, l.year,
           json_patch('{}', json_object('book', json(l.extra -> '$.book'), 'podcast', json(l.extra -> '$.podcast'))),
           coalesce(l.added_at, ?7), ?7, 1
         FROM (SELECT 1) LEFT JOIN items l ON l.id = ?8",
        params![library, parent, key, title, sort_title(title), owner, now(), like],
    )?;
    let id = c.last_insert_rowid();
    before.made.push(id);
    c.execute(
        "INSERT INTO item_pictures (item_id, role, source, location)
         SELECT ?1, role, source, location FROM item_pictures
         WHERE item_id = ?2 AND role = 'cover' AND source IN ('beside', 'embedded')",
        params![id, like],
    )?;
    Ok(id)
}

/// Where every song there of a holder goes, when that is one place.
fn all_go(c: &Connection, holder: i64, artist: bool) -> Result<Option<(String, String)>, Error> {
    let rule = if artist { "al.parent_id = ?1" } else { "i.parent_id = ?1" };
    let songs = songs_where(c, rule, holder)?;
    let mut homes = songs.iter().filter(|s| !s.missing).map(Song::home);
    let Some(first) = homes.next() else { return Ok(None) };
    let same = |h: &(String, String)| h.0 == first.0 && (artist || h.1 == first.1);
    Ok(homes.all(|h| same(&h)).then_some(first))
}

fn holder_by_id(c: &Connection, id: i64) -> Result<Option<Holder>, Error> {
    Ok(c.query_row("SELECT id, key, title, missing FROM items WHERE id = ?1", [id], holder_of).optional()?)
}

/// Puts changed songs where their words say. An album (and, when `artists` says so, an artist) whose songs all go to a
/// name nobody has is renamed, so it keeps its number, its picture and its place in people's lists; otherwise its songs
/// join the one that has the name.
fn place(c: &Connection, library: i64, before: &mut Before, songs: &[Song], artists: bool) -> Result<(), Error> {
    let old_albums: BTreeSet<i64> = songs.iter().filter_map(|s| s.album_id).collect();
    let old_artists: BTreeSet<i64> = songs.iter().filter_map(|s| s.artist_id).collect();
    let mut touched_albums = old_albums.clone();
    let mut touched_artists = old_artists.clone();

    if artists {
        for id in &old_artists {
            let (Some(was), Some((owner, _))) = (holder_by_id(c, *id)?, all_go(c, *id, true)?) else { continue };
            let key = artist_key(&owner);
            if key == was.key {
                continue;
            }
            follow(c, library, "artist", &was.key, &owner, "")?;
            match holder(c, library, "artist", &key)? {
                Some(other) if !other.missing => continue,
                Some(other) => set_aside(c, before, other.id)?,
                None => {}
            }
            before.keep(c, *id)?;
            c.execute("UPDATE items SET key = ?2 WHERE id = ?1", params![id, key])?;
            retitle(c, *id, &owner)?;
        }
    }
    for id in &old_albums {
        let (Some(was), Some((owner, name))) = (holder_by_id(c, *id)?, all_go(c, *id, false)?) else { continue };
        let key = album_key(&owner, &name);
        if key == was.key {
            continue;
        }
        follow(c, library, "album", &was.key, &owner, &name)?;
        match holder(c, library, "album", &key)? {
            Some(other) if !other.missing => continue,
            Some(other) => set_aside(c, before, other.id)?,
            None => {}
        }
        before.keep(c, *id)?;
        let parent = artist_named(c, library, before, &owner)?;
        c.execute(
            "UPDATE items SET key = ?2, parent_id = ?3, artist = ?4, album_artist = ?4 WHERE id = ?1",
            params![id, key, parent, owner],
        )?;
        retitle(c, *id, if name.is_empty() { UNKNOWN_ALBUM } else { &name })?;
    }

    for s in songs {
        let (owner, name) = s.home();
        let id = album_named(c, library, before, (&owner, &name), s.album_id)?;
        c.prepare_cached("UPDATE items SET parent_id = ?2 WHERE id = ?1")?.execute(params![s.id, id])?;
        if touched_albums.insert(id) {
            before.keep(c, id)?;
        }
        if let Some(artist) = c.query_row("SELECT parent_id FROM items WHERE id = ?1", [id], |r| r.get(0))? {
            touched_artists.insert(artist);
        }
    }

    spell(c, before, &touched_artists, true)?;
    spell(c, before, &touched_albums, false)?;
    for id in touched_albums.iter().chain(&touched_artists) {
        there(c, *id)?;
    }
    // Artists after their albums, whose standing theirs depends on.
    for id in &touched_artists {
        there(c, *id)?;
    }
    for id in touched_albums.iter().chain(&touched_artists).copied().chain(songs.iter().map(|s| s.id)) {
        crate::search::index(c, id)?;
    }
    Ok(())
}

/// Capitals: an album or artist is written as all its songs write it. When they don't agree, the changed songs are
/// written as it is.
fn spell(c: &Connection, before: &mut Before, holders: &BTreeSet<i64>, artist: bool) -> Result<(), Error> {
    for id in holders {
        let Some(at) = holder_by_id(c, *id)? else { continue };
        let Some(want) = all_go(c, *id, artist)? else {
            let field = if artist { "albumArtist" } else { "album" };
            for mut s in songs_where(c, if artist { "al.parent_id = ?1" } else { "i.parent_id = ?1" }, *id)? {
                let (owner, album) = s.home();
                let has = if artist { owner } else { album };
                if !s.owned.contains_key(field) || has == at.title || has.is_empty() {
                    continue;
                }
                before.keep(c, s.id)?;
                s.put(field, &at.title);
                s.pin();
                write_song(c, &s)?;
            }
            continue;
        };
        let title = match (artist, want.1.is_empty()) {
            (true, _) => want.0,
            (false, true) => UNKNOWN_ALBUM.to_owned(),
            (false, false) => want.1,
        };
        if title != at.title {
            before.keep(c, *id)?;
            retitle(c, *id, &title)?;
        }
        if artist {
            c.execute(
                "UPDATE items SET artist = ?2, album_artist = ?2 WHERE parent_id = ?1 AND kind = 'album' AND album_artist != ?2",
                params![id, title],
            )?;
        }
    }
    Ok(())
}

/// An album or artist is there while something in it is.
fn there(c: &Connection, id: i64) -> Result<(), Error> {
    c.prepare_cached(
        "UPDATE items SET missing = NOT EXISTS (SELECT 1 FROM items k WHERE k.parent_id = items.id AND k.missing = 0)
         WHERE id = ?1 AND kind IN ('album', 'artist') AND json_extract(extra, '$.heldEntry') IS NULL
           AND NOT EXISTS (SELECT 1 FROM media_files m WHERE m.item_id = items.id AND m.missing = 0)",
    )?
    .execute([id])?;
    Ok(())
}

// ------------------------------------------------------------------------------------------------ one item's own

/// What an album or an artist, or a song's picture, keeps on its own row.
struct Own {
    id: i64,
    locks: BTreeSet<String>,
    owned: Words,
    baseline: Words,
}

impl Own {
    fn load(c: &Connection, id: i64) -> Result<Own, Error> {
        let (locks, owned, baseline): (String, String, String) = c.query_row(
            "SELECT i.locks, coalesce(x.owned, '{}'), coalesce(x.baseline, '{}') FROM items i
             LEFT JOIN item_meta x ON x.item_id = i.id WHERE i.id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        Ok(Own {
            id,
            locks: serde_json::from_str(&locks).unwrap_or_default(),
            owned: words(&owned),
            baseline: words(&baseline),
        })
    }

    fn write(&self, c: &Connection) -> Result<(), Error> {
        c.execute(
            "UPDATE items SET locks = ?2, updated_at = ?3 WHERE id = ?1",
            params![self.id, to_json(&self.locks), now()],
        )?;
        write_meta(c, self.id, &to_json(&self.owned), &to_json(&self.baseline))
    }

    fn sort(&mut self, c: &Connection, value: Option<&str>) -> Result<(), Error> {
        let sort = match value {
            Some(v) => {
                self.locks.insert("sortTitle".into());
                self.owned.insert("sortTitle".into(), v.into());
                v.to_owned()
            }
            None => {
                self.locks.remove("sortTitle");
                self.owned.remove("sortTitle");
                sort_title(&c.query_row("SELECT title FROM items WHERE id = ?1", [self.id], |r| r.get::<_, String>(0))?)
            }
        };
        c.execute("UPDATE items SET sort_title = ?2 WHERE id = ?1", params![self.id, sort])?;
        self.write(c)
    }

    /// The album's own year, beside its songs'.
    fn year(&mut self, c: &Connection, value: Option<&str>) -> Result<(), Error> {
        let year: Option<i64> = match value {
            Some(v) => {
                let was: Option<i64> = c.query_row("SELECT year FROM items WHERE id = ?1", [self.id], |r| r.get(0))?;
                self.baseline.entry("year".into()).or_insert(number(was));
                self.locks.insert("year".into());
                self.owned.insert("year".into(), v.into());
                v.parse().ok()
            }
            None => {
                if !self.locks.remove("year") {
                    return Ok(());
                }
                self.owned.remove("year");
                self.baseline.remove("year").and_then(|v| v.parse().ok())
            }
        };
        c.execute("UPDATE items SET year = ?2 WHERE id = ?1", params![self.id, year])?;
        self.write(c)
    }

    fn picture(&mut self, c: &Connection, location: Option<&str>) -> Result<(), Error> {
        let was: Option<(String, String)> = c
            .query_row(
                "SELECT source, location FROM item_pictures WHERE item_id = ?1 AND role = 'cover'",
                [self.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match location {
            Some(at) => {
                self.baseline.entry(PICTURE.into()).or_insert_with(|| to_json(&was));
                self.locks.insert(PICTURE_LOCK.into());
                put_picture(c, self.id, Some(("you", at)))?;
            }
            None => {
                if !self.locks.remove(PICTURE_LOCK) {
                    return Ok(());
                }
                let old = self.baseline.remove(PICTURE).unwrap_or_default();
                let old: Option<(String, String)> = serde_json::from_str(&old).unwrap_or_default();
                put_picture(c, self.id, old.as_ref().map(|(s, l)| (s.as_str(), l.as_str())))?;
            }
        }
        self.write(c)
    }
}

fn put_picture(c: &Connection, id: i64, picture: Option<(&str, &str)>) -> Result<(), Error> {
    c.execute("DELETE FROM item_pictures WHERE item_id = ?1 AND role = 'cover'", [id])?;
    if let Some((source, location)) = picture {
        c.execute(
            "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'cover', ?2, ?3)",
            params![id, source, location],
        )?;
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------------ checking

/// A value as it is kept, or what is wrong with it.
fn checked(field: &str, value: &str) -> Result<String, Error> {
    let bad = |message: &str| Err(Error::invalid(field, message));
    let plain: String = value.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if field == "genres" {
        let mut seen = BTreeSet::new();
        let mut list = split(&plain);
        list.retain(|g| seen.insert(g.to_lowercase()));
        if list.len() > MAX_GENRES || list.iter().any(|g| g.chars().count() > 100) {
            return bad("That's too many genres, or one that's too long.");
        }
        return Ok(list.join("|"));
    }
    if plain.chars().count() > MAX_NAME {
        return bad("That's too long.");
    }
    match field {
        "track" | "disc" if !plain.is_empty() => match plain.parse::<u32>() {
            Ok(n) if n <= 9999 => Ok(n.to_string()),
            _ => bad("Use a number from 0 to 9999."),
        },
        "year" if !plain.is_empty() => match plain.parse::<u32>() {
            Ok(n) if (1000..=2999).contains(&n) => Ok(n.to_string()),
            _ => bad("Use a year of four digits, like 1994."),
        },
        "title" if plain.is_empty() => bad("Type a name."),
        _ => Ok(plain),
    }
}

/// The fields this kind of thing has.
fn fields_of(kind: MusicKind, many: bool) -> &'static [&'static str] {
    match kind {
        MusicKind::Song if many => &SONGS,
        MusicKind::Song => &SONG,
        MusicKind::Album => &ALBUM,
        MusicKind::Artist => &ARTIST,
    }
}

/// The name a holder's field has on its songs. None for what is on its own row.
fn on_songs(kind: MusicKind, field: &str) -> Option<&str> {
    match (kind, field) {
        (MusicKind::Song, f) => Some(f),
        (MusicKind::Album, "title") => Some("album"),
        (MusicKind::Artist, "title") => Some("albumArtist"),
        (_, "sortTitle") => None,
        (_, f) => Some(f),
    }
}

/// A field as [`Yours`] names it: what is on an album's own row is told apart from its songs' field of that name.
fn field_name(kind: MusicKind, field: &str) -> String {
    match (kind, field) {
        (MusicKind::Song, f) => f.to_owned(),
        (_, "sortTitle" | PICTURE) => format!("{}.{field}", kind.word()),
        (_, f) => on_songs(kind, f).unwrap_or(f).to_owned(),
    }
}

/// That the viewer may see all of these, each of this kind and all in one library.
pub(crate) fn check(c: &Connection, viewer: &Viewer, kind: MusicKind, ids: &[i64]) -> Result<i64, Error> {
    if ids.is_empty() || ids.len() > MAX_BULK || (kind != MusicKind::Song && ids.len() != 1) {
        return Err(Error::invalid("ids", format!("Choose from 1 to {MAX_BULK} songs, or one album or artist.")));
    }
    let (from, seen, alias) = match kind {
        MusicKind::Song => (items::FROM, song_seen(viewer), "i"),
        MusicKind::Album => ("items al", album_seen(viewer), "al"),
        MusicKind::Artist => ("items ar", artist_seen(viewer), "ar"),
    };
    let sql = format!("SELECT {alias}.library_id FROM {from} WHERE {} AND {alias}.id = ?", seen.text);
    let mut q = c.prepare(&sql)?;
    let mut libraries = BTreeSet::new();
    for id in ids {
        let mut args = seen.args.clone();
        args.push(Sql::Integer(*id));
        libraries
            .insert(q.query_row(params_from_iter(&args), |r| r.get::<_, i64>(0)).optional()?.ok_or(Error::NotFound)?);
    }
    match libraries.first() {
        Some(one) if libraries.len() == 1 => Ok(*one),
        _ => Err(Error::invalid("ids", "Choose songs from one library at a time.")),
    }
}

/// One value, when they all have it.
fn one<'a>(mut values: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let first = values.next()?;
    values.all(|v| v == first).then_some(first)
}

fn details(c: &Connection, library: i64, kind: MusicKind, ids: &[i64]) -> Result<MusicDetails, Error> {
    let songs = songs_of(c, kind, ids)?;
    let songs: Vec<Song> = songs.into_iter().filter(|s| !s.missing).collect();
    let own = Own::load(c, ids[0])?;
    let (title, sort, year, artist): (String, String, Option<i64>, Option<String>) = c.query_row(
        "SELECT title, sort_title, year, coalesce(CASE kind WHEN 'track' THEN artist END, album_artist) FROM items WHERE id = ?1",
        [ids[0]],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    let mut fields = Vec::new();
    for name in fields_of(kind, ids.len() > 1) {
        let mine = own.locks.contains(*name);
        let field = match on_songs(kind, name) {
            None => {
                let original = mine.then(|| sort_title(&title));
                MusicField { name, value: sort.clone(), mixed: false, yours: mine, original }
            }
            // An album has a year of its own, which one song's year doesn't change.
            Some("year") if kind == MusicKind::Album => {
                let original = own.baseline.get("year").cloned();
                MusicField { name, value: number(year), mixed: false, yours: mine, original: original.filter(|_| mine) }
            }
            Some(f) => {
                let value = one(songs.iter().map(|s| s.get(f)));
                let yours = songs.iter().any(|s| s.locks.contains(f));
                let sorted = songs.first().map(|s| sort_title(s.get("title"))).unwrap_or_default();
                let original = match f {
                    "sortTitle" => Some(sorted.as_str()),
                    _ => one(songs.iter().map(|s| s.baseline.get(f).map_or(s.get(f), String::as_str))),
                };
                MusicField {
                    name,
                    value: value.unwrap_or_default().to_owned(),
                    mixed: value.is_none() && !songs.is_empty(),
                    yours,
                    original: original.filter(|_| yours).map(str::to_owned),
                }
            }
        };
        fields.push(field);
    }
    // One picture for all of them: the album's own, a song's own or its album's, and none for songs that differ.
    let has = |id: i64| -> Result<bool, Error> {
        Ok(c.query_row(
            "SELECT EXISTS (SELECT 1 FROM item_pictures WHERE item_id = ?1 AND role = 'cover')",
            [id],
            |r| r.get(0),
        )?)
    };
    let mut shown = BTreeSet::new();
    match kind {
        MusicKind::Song => {
            for s in &songs {
                shown.insert(if has(s.id)? { Some(s.id) } else { s.album_id });
            }
        }
        _ => drop(shown.insert(Some(ids[0]))),
    }
    let picture = shown.first().copied().flatten().filter(|_| shown.len() == 1);
    let picture = match picture {
        // An artist's picture may be one in their folder, or found online: the picture's address knows.
        Some(id) if kind == MusicKind::Artist || has(id)? => Some(id),
        _ => None,
    };
    let picture_yours = match kind {
        MusicKind::Song => songs.iter().any(|s| s.locks.contains(PICTURE_LOCK)),
        _ => own.locks.contains(PICTURE_LOCK),
    };
    Ok(MusicDetails {
        songs: songs.len(),
        name: if ids.len() > 1 { String::new() } else { title },
        artist: if ids.len() > 1 { String::new() } else { artist.unwrap_or_default() },
        library,
        picture,
        picture_yours,
        fields,
    })
}

// ------------------------------------------------------------------------------------------------ changing

struct Edit {
    kind: MusicKind,
    ids: Vec<i64>,
    set: Vec<(String, String)>,
    revert: Vec<String>,
    /// A picture that was checked.
    picture: Option<String>,
    account: Option<i64>,
    /// The larger change this is one step of: its name and its word in the history.
    part_of: Option<(String, &'static str)>,
}

/// One step of a change that is several, all under one name for undo: these fields of these songs, or of this album or
/// artist. The values are taken as they are. Gives how many songs changed and everything it touched.
pub(crate) fn step(
    c: &Connection,
    library: i64,
    (kind, ids): (MusicKind, Vec<i64>),
    set: Vec<(String, String)>,
    account: i64,
    part_of: (String, &'static str),
) -> Result<(usize, Vec<i64>), Error> {
    let revert = Vec::new();
    let e = Edit { kind, ids, set, revert, picture: None, account: Some(account), part_of: Some(part_of) };
    let (_, songs, _, touched) = edit(c, library, &e)?;
    Ok((songs, touched))
}

fn edit(c: &Connection, library: i64, e: &Edit) -> Result<(String, usize, MusicPlace, Vec<i64>), Error> {
    let mut before = Before { library, ..Before::default() };
    let old_names = names(c, library)?;
    let mut songs = songs_of(c, e.kind, &e.ids)?;
    if songs.is_empty() {
        return Err(Error::NotFound);
    }
    for id in &e.ids {
        before.keep(c, *id)?;
    }

    let artist_was = (e.kind == MusicKind::Artist).then(|| songs[0].home().0);
    let mut moved = false;
    let mut words_changed = false;
    // Where songs with the names in their files go now, before any of it changes.
    let was = holder_by_id(c, e.ids[0])?.ok_or(Error::NotFound)?;
    let mut led_here = BTreeSet::new();
    for s in &songs {
        let raw = |f: &str| s.baseline.get(f).map_or(s.get(f), String::as_str).to_owned();
        let (owner, album) = (raw("albumArtist"), raw("album"));
        match e.kind {
            MusicKind::Album => {
                let to = renamed(c, library, &owner, &album)?;
                if album_key(&to.0, &to.1) == was.key || album_key(&owner, &album) == was.key {
                    led_here.insert(album_key(&owner, &album));
                }
            }
            MusicKind::Artist => {
                if artist_key(&renamed_artist(c, library, &owner)?) == was.key || artist_key(&owner) == was.key {
                    led_here.insert(artist_key(&owner));
                }
            }
            MusicKind::Song => {}
        }
    }

    for s in &mut songs {
        before.keep(c, s.id)?;
        for (field, value) in &e.set {
            let Some(f) = on_songs(e.kind, field) else { continue };
            // The artist's name is also under the songs they perform.
            if let Some(was) = &artist_was
                && s.get("artist").to_lowercase() == was.to_lowercase()
            {
                s.set("artist", value);
            }
            s.set(f, value);
        }
        for field in &e.revert {
            let Some(f) = on_songs(e.kind, field) else { continue };
            if artist_was.is_some() && s.get("artist") == s.get("albumArtist") {
                s.put_back("artist");
            }
            s.put_back(f);
        }
        s.settle();
        let changes = e.set.iter().map(|(f, _)| f).chain(&e.revert).filter_map(|f| on_songs(e.kind, f));
        for f in changes {
            words_changed = true;
            moved |= matches!(f, "album" | "albumArtist");
        }
    }
    if words_changed {
        for s in &songs {
            write_song(c, s)?;
        }
    }
    if moved {
        place(c, library, &mut before, &songs, e.kind == MusicKind::Artist)?;
        // A new song with the old name in its file goes where these went.
        if e.set.iter().any(|(f, _)| on_songs(e.kind, f).is_some_and(|f| matches!(f, "album" | "albumArtist"))) {
            let (owner, album) = songs[0].home();
            for key in &led_here {
                match e.kind {
                    MusicKind::Album => name_to(c, library, "album", key, &owner, &album)?,
                    MusicKind::Artist => name_to(c, library, "artist", key, &owner, "")?,
                    MusicKind::Song => {}
                }
            }
        }
    }

    // What is on the row itself.
    let place_now = |id: i64| -> Result<i64, Error> {
        if e.kind == MusicKind::Song {
            return Ok(id);
        }
        let rule = "SELECT i.parent_id, al.parent_id FROM items i JOIN items al ON al.id = i.parent_id WHERE i.id = ?1";
        let (album, artist): (i64, i64) = c.query_row(rule, [songs[0].id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(if e.kind == MusicKind::Album { album } else { artist })
    };
    let at = place_now(e.ids[0])?;
    if e.kind != MusicKind::Song {
        before.keep(c, at)?;
        let set = |f: &str| e.set.iter().find(|(n, _)| n == f).map(|(_, v)| v.as_str());
        let back = |f: &str| e.revert.iter().any(|n| n == f);
        if set("sortTitle").is_some() || back("sortTitle") {
            Own::load(c, at)?.sort(c, set("sortTitle").filter(|v| !v.is_empty()))?;
        }
        if e.kind == MusicKind::Album && (set("year").is_some() || back("year")) {
            Own::load(c, at)?.year(c, set("year"))?;
        }
    }
    if e.picture.is_some() || e.revert.iter().any(|f| f == PICTURE) {
        let rows = if e.kind == MusicKind::Song { e.ids.clone() } else { vec![at] };
        for id in rows {
            Own::load(c, id)?.picture(c, e.picture.as_deref())?;
        }
    }
    for s in &songs {
        crate::search::index(c, s.id)?;
    }

    // Undo needs one step for each thing asked about; the first holds all of it.
    let after = names(c, library)?;
    let keys: BTreeSet<_> = old_names.keys().chain(after.keys()).collect();
    before.names = keys
        .into_iter()
        .filter(|k| old_names.get(*k) != after.get(*k))
        .map(|k| (k.0.clone(), k.1.clone(), old_names.get(k).cloned()))
        .collect();
    before.fields = e.set.iter().map(|(f, _)| f).chain(&e.revert).map(|f| field_name(e.kind, f)).collect();
    if e.picture.is_some() {
        before.fields.push(field_name(e.kind, PICTURE));
    }
    if e.kind == MusicKind::Artist {
        before.fields.push("artist".into());
    }
    let (batch, action) = match &e.part_of {
        Some((batch, action)) => (batch.clone(), *action),
        None => (history::new_batch(), if e.ids.len() > 1 { "bulk" } else { "edit" }),
    };
    let mut told = json!({ "music": before }).to_string();
    for id in &e.ids {
        let text = std::mem::replace(&mut told, r#"{"music":null}"#.into());
        history::write(c, *id, &batch, action, e.account, &text)?;
    }
    let (owner, album) = match e.kind {
        MusicKind::Artist => (holder_by_id(c, at)?.map(|h| h.title).unwrap_or_default(), String::new()),
        _ => c.query_row(
            "SELECT coalesce(al.album_artist, ''), al.title FROM items i JOIN items al ON al.id = i.parent_id WHERE i.id = ?1",
            [songs[0].id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?,
    };
    let touched = songs.iter().map(|s| s.id).chain(before.rows.iter().map(|r| r.id)).chain(before.made).collect();
    Ok((batch, songs.len(), MusicPlace { library, id: at, artist: owner, album }, touched))
}

/// The change a step of history holds, if it is one of these.
fn change_in(text: &str) -> Option<Option<Before>> {
    let mut v: Value = serde_json::from_str(text).ok()?;
    let music = v.as_object_mut()?.remove("music")?;
    Some(serde_json::from_value(music).unwrap_or_default())
}

/// Songs that came in after an album or artist was renamed, and joined it, go where the names lead now. Gives those that
/// go elsewhere.
fn lead_again(c: &Connection, library: i64) -> Result<Vec<Song>, Error> {
    let led = "i.library_id = ?1 AND json_extract(x.owned, '$.album') IS NULL
         AND (json_extract(x.baseline, '$.album') IS NOT NULL OR json_extract(x.baseline, '$.artist') IS NOT NULL)";
    let mut out = Vec::new();
    for mut s in songs_where(c, led, library)? {
        let raw = |f: &str| s.baseline.get(f).map_or(s.get(f), String::as_str).to_owned();
        let (file_owner, file_album, file_artist) = (raw("albumArtist"), raw("album"), raw("artist"));
        let (owner, album) = renamed(c, library, &file_owner, &file_album)?;
        let mut now = vec![("albumArtist", file_owner, owner), ("album", file_album, album)];
        if !s.owned.contains_key("artist") {
            let artist = renamed_artist(c, library, &file_artist)?;
            now.push(("artist", file_artist, artist));
        }
        if now.iter().all(|(f, _, to)| s.get(f) == to) {
            continue;
        }
        for (field, file, to) in now {
            s.put(field, &to);
            if file == to {
                s.baseline.remove(field);
            } else {
                s.baseline.insert(field.into(), file);
            }
        }
        write_song(c, &s)?;
        out.push(s);
    }
    Ok(out)
}

/// Puts a change to music back. None when this step of history isn't one; else the library and what changed.
pub(crate) fn undo(c: &Connection, text: &str) -> Result<Option<(i64, Vec<i64>)>, Error> {
    let Some(change) = change_in(text) else { return Ok(None) };
    let Some(was) = change else { return Ok(Some((0, Vec::new()))) };
    let library = was.library;
    let mut scratch = Before { library, ..Before::default() };
    let holders = || was.rows.iter().filter(|r| r.kind != "track");
    // Every album and artist lets go of its name first, so they can change places.
    for r in holders() {
        c.execute("UPDATE items SET key = char(10) || '#' || id WHERE id = ?1", [r.id])?;
    }
    for r in &was.rows {
        if c.query_row("SELECT 1 FROM items WHERE id = ?1", [r.id], |_| Ok(())).optional()?.is_none() {
            continue;
        }
        c.execute(
            "UPDATE items SET title = ?2, sort_title = ?3, year = ?4, number = ?5, disc_number = ?6, artist = ?7,
               album_artist = ?8, album = ?9, genres = ?10, locks = ?11, updated_at = ?12,
               extra = CASE WHEN ?13 IS NULL THEN json_remove(extra, '$.composer') ELSE json_set(extra, '$.composer', ?13) END
             WHERE id = ?1",
            params![
                r.id,
                r.title,
                r.sort,
                r.year,
                r.number,
                r.disc,
                r.artist,
                r.album_artist,
                r.album,
                r.genres,
                r.locks,
                now(),
                r.composer
            ],
        )?;
        write_meta(c, r.id, &r.owned, &r.baseline)?;
        put_picture(c, r.id, r.picture.as_ref().map(|(s, l)| (s.as_str(), l.as_str())))?;
    }
    for r in holders() {
        let taken = holder(c, library, &r.kind, &r.key)?;
        // Something else took the name since: its songs go there, and this one stays aside.
        if taken.is_none() {
            c.execute("UPDATE items SET key = ?2 WHERE id = ?1", params![r.id, r.key])?;
            if let Some(parent) = r.parent {
                c.execute(
                    "UPDATE items SET parent_id = ?2 WHERE id = ?1 AND EXISTS (SELECT 1 FROM items WHERE id = ?2)",
                    params![r.id, parent],
                )?;
            }
        }
    }
    for (kind, key, old) in &was.names {
        match old {
            Some((owner, album, _)) => name_to(c, library, kind, key, owner, album)?,
            None => {
                c.execute(
                    "DELETE FROM music_names WHERE library_id = ?1 AND kind = ?2 AND key = ?3",
                    params![library, kind, key],
                )?;
            }
        }
    }
    let ids: Vec<i64> = was.rows.iter().filter(|r| r.kind == "track").map(|r| r.id).collect();
    let mut songs = songs_of(c, MusicKind::Song, &ids)?;
    songs.extend(lead_again(c, library)?);
    for s in &songs {
        let (owner, name) = s.home();
        let id = album_named(c, library, &mut scratch, (&owner, &name), s.album_id)?;
        c.execute("UPDATE items SET parent_id = ?2 WHERE id = ?1", params![s.id, id])?;
    }
    let all: BTreeSet<i64> = was
        .rows
        .iter()
        .map(|r| r.id)
        .chain(was.made)
        .chain(scratch.made)
        .chain(scratch.rows.iter().map(|r| r.id))
        .chain(songs.iter().flat_map(|s| [s.album_id, s.artist_id]).flatten())
        .collect();
    // Albums, then the artists they belong to.
    for _ in 0..2 {
        for id in &all {
            there(c, *id)?;
        }
    }
    for id in &all {
        crate::search::index(c, *id)?;
    }
    Ok(Some((library, all.into_iter().collect())))
}

impl Library {
    /// What the editor of these songs, or this album or artist, opens with.
    pub async fn music_details(&self, viewer: &Viewer, kind: MusicKind, ids: &[i64]) -> Result<MusicDetails, Error> {
        let (viewer, ids) = (viewer.clone(), ids.to_vec());
        self.db
            .read(move |c| {
                let library = check(c, &viewer, kind, &ids)?;
                details(c, library, kind, &ids)
            })
            .await
    }

    /// Changes songs, an album or an artist: only the fields in `set` (`picture` takes a web address, a picture that was
    /// uploaded or a file in a library), and puts back those in `revert`. A renamed album or artist joins the one that
    /// has the name already. The change can be undone with [`Library::undo_batch`].
    pub async fn edit_music(
        &self,
        viewer: &Viewer,
        kind: MusicKind,
        ids: &[i64],
        set: Vec<(String, String)>,
        revert: Vec<String>,
        sources: &Sources,
    ) -> Result<MusicEdited, Error> {
        let mut ids = ids.to_vec();
        let mut seen = BTreeSet::new();
        ids.retain(|id| seen.insert(*id));
        let known = fields_of(kind, ids.len() > 1);
        let account = Some(viewer.account.id);
        let mut e = Edit { kind, ids, set: Vec::new(), revert, picture: None, account, part_of: None };
        for (field, value) in set {
            if field == PICTURE {
                let kept = self.check_picture(&value, sources).await?;
                if kept.is_empty() {
                    return Err(Error::invalid(PICTURE, "Choose a picture."));
                }
                e.picture = Some(kept);
            } else if known.contains(&field.as_str()) {
                let value = checked(&field, &value)?;
                e.set.push((field, value));
            } else {
                return Err(Error::invalid(&field, "That can't be changed here."));
            }
        }
        if let Some(field) = e.revert.iter().find(|f| *f != PICTURE && !known.contains(&f.as_str())) {
            return Err(Error::invalid(field, "That can't be changed here."));
        }
        if e.set.is_empty() && e.revert.is_empty() && e.picture.is_none() {
            return Err(Error::invalid("set", "Nothing was changed."));
        }
        let viewer = viewer.clone();
        let ((batch, songs, place, touched), library) = self
            .db
            .write(move |tx| {
                let library = check(tx, &viewer, e.kind, &e.ids)?;
                Ok::<_, Error>((edit(tx, library, &e)?, library))
            })
            .await?;
        self.items_changed(library, &touched).await;
        Ok(MusicEdited { batch, songs, place })
    }

    /// The songs and albums a change to music touched. Nothing for a change to anything else.
    pub async fn music_touched(&self, batch: &str) -> Result<MusicTouched, Error> {
        let batch = batch.to_owned();
        self.db
            .read(move |c| {
                let mut out = MusicTouched::default();
                let mut q = c.prepare("SELECT before FROM item_history WHERE batch = ?1 ORDER BY id")?;
                for text in q.query_map([&batch], |r| r.get::<_, String>(0))? {
                    let Some(Some(b)) = change_in(&text?) else { continue };
                    out.fields.extend(b.fields);
                    let made = b.made.iter().map(|id| (*id, "album".to_owned()));
                    for (id, kind) in b.rows.into_iter().map(|r| (r.id, r.kind)).chain(made) {
                        match kind.as_str() {
                            "track" => out.songs.push(id),
                            "album" => out.albums.push(id),
                            _ => {}
                        }
                    }
                }
                Ok::<_, Error>(out)
            })
            .await
    }

    /// Writes what administrators set to the `.wittyaudio` files beside songs, and takes out what was put back. Only
    /// where the library may be written to. A file that can't be written is
    /// left, as the server has it all. Returns how many files were written.
    pub async fn save_music_info(
        &self,
        touched: &MusicTouched,
        tool_version: &str,
        at: &str,
        s: &Sources,
    ) -> Result<usize, Error> {
        let targets = touched
            .songs
            .iter()
            .map(|id| InfoTarget::Item(*id))
            .chain(touched.albums.iter().map(|id| InfoTarget::Album(*id)));
        let mut n = 0;
        for t in targets {
            match self.save_one_info(t, &touched.fields, (tool_version, at), s).await {
                Ok(wrote) => n += usize::from(wrote),
                Err(Error::NotFound) => {}
                Err(error) => tracing::warn!(%error, "couldn't save a song's details beside it"),
            }
        }
        Ok(n)
    }

    async fn save_one_info(
        &self,
        t: InfoTarget,
        about: &BTreeSet<String>,
        (tool_version, at): (&str, &str),
        s: &Sources,
    ) -> Result<bool, Error> {
        let loaded = self.info_load(t).await?;
        if loaded.read_only || loaded.path.is_none() || (loaded.file_found && loaded.archive.is_none()) {
            return Ok(false);
        }
        let Some(mine) = self.db.read(move |c| yours(c, t)).await? else { return Ok(false) };
        let mut file = match loaded.archive {
            Some(a) => a,
            None if mine.nothing() => return Ok(false),
            None => {
                let mut a = self.info_blank(t).await?;
                if let InfoTarget::Item(id) = t
                    && let Some(cut) = self.info_cut(id).await?
                {
                    a.change(|m| {
                        m.insert("cuts".into(), json!([cut]));
                    })
                    .map_err(refused)?;
                }
                a
            }
        };
        let was = file.doc.manifest.clone();
        write_details(&mut file, &mine, about)?;
        let mut picture = false;
        if let Some(location) = mine.picture.clone() {
            let images = s.images.clone();
            let bytes = tokio::task::spawn_blocking(move || match location.strip_prefix("cache:") {
                Some(name) => images.read(name).ok(),
                None => std::fs::read(PathBuf::from(location)).ok(),
            })
            .await
            .ok()
            .flatten()
            .filter(|b| witty_format::edit::picture_ext(b).is_some());
            // As it would be in the file, so that one that is there already is not written again.
            let name = |b: &[u8]| format!("images/a{}", witty_format::edit::picture_ext(b).unwrap_or_default());
            let bytes =
                bytes.map(|b| witty_format::archive::cleaned_member(&name(&b), b)).transpose().map_err(refused)?;
            if let Some(bytes) = bytes {
                let have = file.pictures_of("poster").first().and_then(|n| file.files.get(n)).cloned();
                if have.as_ref() != Some(&bytes) {
                    file.put_picture("poster", bytes, false).map_err(refused)?;
                    picture = true;
                }
            }
        }
        if !picture && was == file.doc.manifest {
            return Ok(false);
        }
        Ok(self.info_save(t, file, tool_version, at, true).await?.beside)
    }
}

fn refused(e: witty_format::Error) -> Error {
    Error::invalid("info", e.to_string())
}

/// One detail: its name in a `.wittyaudio`, the field it is here, and its value when it is an administrator's.
type Detail = (&'static str, &'static str, Option<Value>);

/// What an administrator set, for a `.wittyaudio`.
struct Yours {
    details: Vec<Detail>,
    composer: Option<String>,
    picture: Option<String>,
    /// The name of the picture's field.
    picture_field: &'static str,
}

impl Yours {
    fn nothing(&self) -> bool {
        self.details.iter().all(|(_, _, v)| v.is_none())
            && self.composer.as_deref().unwrap_or("").is_empty()
            && self.picture.is_none()
    }
}

/// Puts an administrator's details in, and takes out those the change was about that aren't theirs any more. What
/// someone else wrote in the file about anything else stays.
fn write_details(file: &mut Package, mine: &Yours, about: &BTreeSet<String>) -> Result<(), Error> {
    if mine.picture.is_none() && about.contains(mine.picture_field) && !file.pictures_of("poster").is_empty() {
        file.remove_pictures("poster", None).map_err(refused)?;
    }
    let composers = about.contains("composer").then(|| mine.composer.clone().unwrap_or_default());
    let mut ids = Vec::new();
    for name in composers.iter().flat_map(|c| c.split(';')).map(str::trim).filter(|n| !n.is_empty()) {
        let known = file
            .doc
            .manifest
            .get("people")
            .and_then(Value::as_array)
            .and_then(|p| p.iter().find(|p| p["name"] == name).and_then(|p| p["id"].as_str().map(str::to_owned)));
        ids.push(match known {
            Some(id) => id,
            None => {
                let entry = [("name".to_owned(), Value::from(name))].into_iter().collect();
                file.add(&["people"], entry).map_err(refused)?
            }
        });
    }
    file.change(|m| {
        let mut details = m.get("details").and_then(Value::as_object).cloned().unwrap_or_default();
        for (name, field, value) in &mine.details {
            match value {
                Some(v) => drop(details.insert((*name).to_owned(), v.clone())),
                None if about.contains(*field) => drop(details.shift_remove(*name)),
                None => {}
            }
        }
        if details.is_empty() {
            m.shift_remove("details");
        } else {
            m.insert("details".into(), details.into());
        }
        if composers.is_some() {
            let mut credits = m.get("credits").and_then(Value::as_array).cloned().unwrap_or_default();
            credits.retain(|c| c["role"] != "composer");
            credits.extend(ids.iter().map(|id| json!({"person": id, "role": "composer"})));
            if credits.is_empty() {
                m.shift_remove("credits");
            } else {
                m.insert("credits".into(), credits.into());
            }
        }
    })
    .map_err(refused)
}

/// What is the administrator's of a song or an album. None for an album that shares its folder: `album.wittyaudio` is
/// for the folder.
fn yours(c: &Connection, t: InfoTarget) -> Result<Option<Yours>, Error> {
    let id = t.id();
    let own = Own::load(c, id)?;
    let picture = match own.locks.contains(PICTURE_LOCK) {
        true => c
            .query_row(
                "SELECT location FROM item_pictures WHERE item_id = ?1 AND role = 'cover' AND source = 'you'",
                [id],
                |r| r.get(0),
            )
            .optional()?,
        false => None,
    };
    let text = |v: &str| (!v.is_empty()).then(|| Value::from(v));
    let whole = |v: &str| v.parse::<i64>().ok().map(Value::from);
    let several = |v: Vec<String>| (!v.is_empty()).then(|| Value::from(v));
    let performers =
        |v: &str| several(v.split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect());
    if let InfoTarget::Album(_) = t {
        let songs: Vec<Song> = songs_where(c, "i.parent_id = ?1", id)?.into_iter().filter(|s| !s.missing).collect();
        let Some(first) = songs.first() else { return Ok(None) };
        let key: String = c.query_row("SELECT key FROM items WHERE id = ?1", [first.id], |r| r.get(0))?;
        let folder = Path::new(&key).parent().unwrap_or(Path::new("")).join("");
        let others: bool = c.query_row(
            "SELECT EXISTS (SELECT 1 FROM items WHERE library_id = ?1 AND kind = 'track' AND missing = 0
               AND parent_id != ?2 AND substr(key, 1, length(?3)) = ?3)",
            params![first.library, id, folder.to_string_lossy()],
            |r| r.get(0),
        )?;
        if others {
            return Ok(None);
        }
        let all = |f: &str| {
            let mine = songs.iter().all(|s| s.locks.contains(f));
            mine.then(|| one(songs.iter().map(|s| s.get(f)))).flatten().unwrap_or_default()
        };
        let year = own.owned.get("year").map_or("", String::as_str);
        return Ok(Some(Yours {
            details: vec![
                ("title", "album", text(all("album"))),
                ("album", "album", text(all("album"))),
                ("sortTitle", "album.sortTitle", own.owned.get("sortTitle").and_then(|v| text(v))),
                ("albumArtist", "albumArtist", text(all("albumArtist"))),
                ("year", "year", whole(year)),
                ("genres", "genres", several(split(all("genres")))),
            ],
            composer: None,
            picture,
            picture_field: "album.picture",
        }));
    }
    let Some(song) = songs_of(c, MusicKind::Song, &[id])?.into_iter().next() else { return Ok(None) };
    let mine = |f: &str| if song.locks.contains(f) { song.get(f) } else { "" };
    Ok(Some(Yours {
        details: vec![
            ("title", "title", text(mine("title"))),
            ("sortTitle", "sortTitle", text(mine("sortTitle"))),
            ("artists", "artist", performers(mine("artist"))),
            ("album", "album", text(mine("album"))),
            ("albumArtist", "albumArtist", text(mine("albumArtist"))),
            ("track", "track", whole(mine("track"))),
            ("disc", "disc", whole(mine("disc"))),
            ("year", "year", whole(mine("year"))),
            ("genres", "genres", several(split(mine("genres")))),
        ],
        composer: song.locks.contains("composer").then(|| song.get("composer").to_owned()),
        picture,
        picture_field: PICTURE,
    }))
}
