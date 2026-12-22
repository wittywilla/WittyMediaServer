// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The library as modules read and change it: titles of any kind with what a module kept in them, the items of a
//! library a module holds, and what people watched. Whether a module may is asked before it comes here.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter, types::Value as Sql};
use serde_json::Value;
use wms_core::Limits;

use crate::{ChangedItem, Error, ItemChange, Library, items, items::TOLD_KIND, search};

/// Where module fields are kept in an item's `extra`.
const FIELDS: &str = "fields";

/// A title, as modules are told of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Told {
    /// Its number.
    pub id: i64,
    /// Its library.
    pub library: i64,
    /// What it is. A module's own library may hold kinds the server doesn't know.
    pub kind: String,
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
    /// The module whose scan hook identified it.
    pub identified_by: Option<String>,
    /// Whether its files are gone.
    pub missing: bool,
    /// The pictures it has, by role.
    pub pictures: Vec<String>,
    /// Its files, in the order of its parts, with their sizes.
    pub files: Vec<(String, i64)>,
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

/// Which titles a module asks for.
#[derive(Debug, Clone, Default)]
pub struct Asked {
    /// Only what someone with these limits may see. None: every title.
    pub limits: Option<Limits>,
    /// Only this library.
    pub library: Option<i64>,
    /// Only this kind.
    pub kind: Option<String>,
    /// Words to search for.
    pub words: Option<String>,
    /// Only these, by number.
    pub ids: Option<Vec<i64>>,
    /// Only those after this one: the last of the page before.
    pub after: Option<i64>,
    /// At most this many.
    pub limit: usize,
}

/// An item a module puts in a library it holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entry {
    /// The module's own address of it, which it stays the same item by.
    pub path: String,
    /// What it is.
    pub kind: String,
    /// Its name.
    pub title: String,
    /// Its tags.
    pub tags: Vec<String>,
    /// What the module keeps in it.
    pub fields: BTreeMap<String, Value>,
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

/// What [`told`] reads. `{TOLD_KIND}` is put in by [`list`].
const COLUMNS: &str = "i.id, i.library_id, {TOLD_KIND}, i.title, i.sort_title, i.year, i.parent_id, i.added_at, \
    i.updated_at, i.tags, i.extra, i.play_route, i.identified_by, i.missing, i.genres, i.studios, i.released, \
    i.content_rating, i.min_age, i.rating, i.runtime_ms, i.ids, i.number, i.number_end, \
    CASE WHEN p.kind = 'season' THEN p.number END, \
    CASE WHEN p.kind = 'show' THEN p.id WHEN g.kind = 'show' THEN g.id END, \
    (SELECT group_concat(role) FROM item_pictures x WHERE x.item_id = i.id)";

fn told(r: &Row<'_>) -> rusqlite::Result<Told> {
    let text = |n| r.get::<_, String>(n);
    let mut extra: serde_json::Map<String, Value> = json(&text(10)?);
    let network = extra.get("network").and_then(Value::as_str).filter(|n| !n.is_empty()).map(str::to_owned);
    let fields = extra.remove(FIELDS).and_then(|f| serde_json::from_value(f).ok()).unwrap_or_default();
    let pictures: Option<String> = r.get(26)?;
    Ok(Told {
        id: r.get(0)?,
        library: r.get(1)?,
        kind: r.get(2)?,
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
        identified_by: r.get(12)?,
        missing: r.get(13)?,
        genres: json(&text(14)?),
        studio: json::<Vec<String>>(&text(15)?).into_iter().next(),
        released: r.get(16)?,
        certificate: r.get(17)?,
        min_age: r.get(18)?,
        rating: r.get(19)?,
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

/// The titles asked for, in the order of their numbers.
fn list(c: &Connection, asked: &Asked) -> Result<Vec<Told>, Error> {
    let (mut filters, mut args) = (vec!["1".to_owned()], Vec::new());
    if let Some(limits) = &asked.limits {
        let (sql, values) = items::limits_of(limits);
        filters.push(format!("({sql}) AND i.missing = 0 AND i.hidden = 0"));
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
        filters.push(format!("{TOLD_KIND} = ?"));
        args.push(Sql::Text(kind.clone()));
    }
    if let Some(words) = asked.words.as_deref().filter(|w| !w.trim().is_empty()) {
        let Some(words) = search::fts_query(words) else { return Ok(vec![]) };
        filters.push("i.id IN (SELECT rowid FROM items_search WHERE items_search MATCH ?)".into());
        args.push(Sql::Text(words));
    }
    if let Some(after) = asked.after {
        filters.push("i.id > ?".into());
        args.push(Sql::Integer(after));
    }
    args.push(Sql::Integer(i64::try_from(asked.limit).unwrap_or(i64::MAX)));
    let columns = COLUMNS.replace("{TOLD_KIND}", TOLD_KIND);
    let sql = format!("SELECT {columns} FROM {} WHERE {} ORDER BY i.id LIMIT ?", items::FROM, filters.join(" AND "));
    let mut all: Vec<Told> =
        c.prepare_cached(&sql)?.query_map(params_from_iter(&args), told)?.collect::<Result<_, _>>()?;
    let mut files =
        c.prepare_cached("SELECT path, size FROM media_files WHERE item_id = ?1 AND missing = 0 ORDER BY part")?;
    for t in &mut all {
        t.files = files.query_map([t.id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    }
    Ok(all)
}

/// Takes items out, with what they hold, and out of the search index.
fn take_out(tx: &Connection, ids: &[i64]) -> Result<(), Error> {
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

/// Puts these entries in a library as all it holds, and gives their numbers, in the same order.
fn put(tx: &Connection, library: i64, entries: &[Entry], now: i64) -> Result<Vec<i64>, Error> {
    let there = tx.prepare_cached("SELECT 1 FROM libraries WHERE id = ?1")?.exists([library])?;
    if !there {
        return Err(Error::NotFound);
    }
    let mut old: HashMap<String, i64> = tx
        .prepare_cached("SELECT key, id FROM items WHERE library_id = ?1")?
        .query_map([library], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut add = tx.prepare_cached(
        "INSERT INTO items (library_id, kind, key, title, sort_title, tags, extra, match_state, added_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, json_object('fields', json(?7)), 'manual', ?8, ?8)",
    )?;
    // Only what changed is written: a module may put the same thousands of items every hour.
    let mut change = tx.prepare_cached(
        "UPDATE items SET kind = ?2, title = ?3, sort_title = ?4, tags = ?5,
           extra = json_set(extra, '$.fields', json(?6)), updated_at = ?7
         WHERE id = ?1 AND (kind, title, tags, coalesce(extra ->> '$.fields', '{}')) IS NOT (?2, ?3, ?5, json(?6))",
    )?;
    let mut ids = Vec::with_capacity(entries.len());
    for e in entries {
        let sort = wms_scan::names::sort_title(&e.title).to_lowercase();
        let (tags, fields) = (serde_json::json!(e.tags).to_string(), serde_json::json!(e.fields).to_string());
        let (id, new) = match old.remove(&e.path) {
            Some(id) => (id, change.execute(params![id, e.kind, e.title, sort, tags, fields, now])? > 0),
            None => {
                add.execute(params![library, e.kind, e.path, e.title, sort, tags, fields, now])?;
                (tx.last_insert_rowid(), true)
            }
        };
        if new {
            search::index(tx, id)?;
        }
        ids.push(id);
    }
    take_out(tx, &old.into_values().collect::<Vec<_>>())?;
    Ok(ids)
}

/// Makes a film a show or a show a film, forgetting what it was matched as. False when nothing changed: it is that
/// already, or someone fixed what it is.
fn rekind(tx: &Connection, id: i64, kind: &str, now: i64) -> Result<bool, Error> {
    if !["movie", "show"].contains(&kind) {
        return Err(Error::invalid("kind", "A title is made a movie or a show."));
    }
    let sql = "SELECT kind, locks, EXISTS (SELECT 1 FROM items c WHERE c.parent_id = i.id), parent_id IS NOT NULL
               FROM items i WHERE id = ?1";
    let row = |r: &Row<'_>| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?, r.get(3)?));
    let found: Option<(String, String, bool, bool)> = tx.prepare_cached(sql)?.query_row([id], row).optional()?;
    let (was, locks, holds, inside) = found.ok_or(Error::NotFound)?;
    if was == kind || json::<Vec<String>>(&locks).iter().any(|l| l == "kind") {
        return Ok(false);
    }
    if holds || inside {
        return Err(Error::invalid("kind", "A title that holds others, or is part of one, keeps its kind."));
    }
    tx.execute(
        "UPDATE items SET kind = ?2, match_state = 'auto', updated_at = ?3 WHERE id = ?1",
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
        year = e.year;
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

    /// The intro of a title and where its credits start, in milliseconds.
    pub async fn intro_and_credits(&self, item: i64) -> Result<(Option<(i64, i64)>, Option<i64>), Error> {
        let read = move |c: &Connection| -> Result<_, Error> {
            // What someone set by hand first, then what the file says, then what was worked out.
            let sql = "SELECT start_ms, end_ms FROM markers WHERE item_id = ?1 AND kind = ?2 AND end_ms > start_ms
                       ORDER BY CASE source WHEN 'manual' THEN 0 WHEN 'file' THEN 1 WHEN 'chapters' THEN 2 ELSE 3 END,
                         start_ms LIMIT 1";
            let mut q = c.prepare_cached(sql)?;
            let mut one = |kind: &str| {
                q.query_row(params![item, kind], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).optional()
            };
            Ok((one("intro")?, one("credits")?.map(|(from, _)| from)))
        };
        self.db.read(read).await
    }

    /// Makes these entries all that a module's library holds. Each stays the item it was, by its path.
    pub async fn put_entries(&self, library: i64, entries: Vec<Entry>) -> Result<Vec<i64>, Error> {
        let now = crate::now();
        let ids = self.db.write(move |tx| put(tx, library, &entries, now)).await?;
        self.core.library_changed(library);
        // What is kept elsewhere for the items that went can go too.
        self.removed.notify_one();
        Ok(ids)
    }

    /// Changes an item's name, year, module fields and kind. Scans keep what was set here. Gives the item's library
    /// when its kind changed, so that it is looked up again.
    pub async fn edit_for_module(&self, id: i64, change: Edit) -> Result<Option<i64>, Error> {
        let now = crate::now();
        let (library, rekinded) = self
            .db
            .write(move |tx| {
                let library = edit(tx, id, &change, now)?;
                let rekinded = match &change.kind {
                    Some(kind) => rekind(tx, id, kind, now)?,
                    None => false,
                };
                Ok::<_, Error>((library, rekinded))
            })
            .await?;
        self.items_changed(library, &[id]).await;
        Ok(rekinded.then_some(library))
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
            let sql = "SELECT item_id, account_id, watched, position_ms, updated_at FROM progress
                       WHERE item_id IN (SELECT value FROM json_each(?1))
                         AND account_id IN (SELECT value FROM json_each(?2))";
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
