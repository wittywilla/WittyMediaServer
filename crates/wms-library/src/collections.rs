// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Collections and smart playlists. A collection is a list someone made; a smart one is a saved rule, worked out each
//! time it is opened, so it stays current on its own. Each belongs to one account unless it is shared, and either way
//! each account sees only the titles its own limits allow. Watch later is each account's own system list.

use serde::{Deserialize, Serialize};
use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, Row, params_from_iter, types::Value};

use crate::items::{self, COLUMNS, FROM, Item};
use crate::{Error, Library, now};

/// The most titles a smart playlist holds, whatever its rule asks.
const MAX_SMART_ITEMS: i64 = 500;
/// The most collections one account may have.
pub(crate) const MAX_PER_ACCOUNT: i64 = 200;
/// The most titles one request adds or takes away.
pub const MAX_BATCH: usize = 2000;

/// What a smart playlist asks for. Each field is turned into SQL with arguments; nothing in it reaches a statement as
/// text.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CollectionRule {
    /// Only these libraries.
    pub libraries: Vec<i64>,
    /// Only libraries of these kinds (movies, music...).
    pub library_types: Vec<String>,
    /// Titles with any of these genres.
    pub genres: Vec<String>,
    /// Titles with any of these tags.
    pub tags: Vec<String>,
    /// Only the movies of this movie series.
    pub series: String,
    /// Only the movies this person directed.
    pub director: String,
    /// Words in the title, the original title or the overview.
    pub search: String,
    /// An artist, album artist or studio.
    pub artist: String,
    /// From this year, or 0.
    pub year_from: i64,
    /// Up to this year, or 0.
    pub year_to: i64,
    /// At least this rating, or 0.
    pub rating_min: f64,
    /// At least this long, in seconds, or 0.
    pub runtime_min_sec: f64,
    /// At most this long, in seconds, or 0.
    pub runtime_max_sec: f64,
    /// `yes`, `no` or `started`: what the account has watched. Empty is either.
    pub watched: String,
    /// Only what the account liked.
    pub liked: bool,
    /// Added within this many days, or 0.
    pub added_within_days: i64,
    /// `added`, `title`, `year`, `rating`, `runtime`, `random` or `played`.
    pub sort: String,
    /// Reversed.
    pub desc: bool,
    /// At most this many titles, 1 to 500. 500 when 0.
    pub limit: i64,
    /// Episodes too.
    pub episodes: bool,
}

impl CollectionRule {
    /// Checks a rule and tidies it. What it says is safe to show.
    pub fn clean(&mut self) -> Result<(), Error> {
        self.search = self.search.trim().to_owned();
        self.artist = self.artist.trim().to_owned();
        self.series = self.series.trim().to_owned();
        self.director = self.director.trim().to_owned();
        if self.libraries.len() > 100
            || self.library_types.len() > 30
            || self.genres.len() > 50
            || self.tags.len() > 50
            || self.search.chars().count() > 200
            || self.artist.chars().count() > 200
            || self.series.chars().count() > 200
            || self.director.chars().count() > 200
        {
            return Err(Error::invalid("rule", "That rule is too long."));
        }
        if !["", "yes", "no", "started"].contains(&self.watched.as_str()) {
            return Err(Error::invalid("rule/watched", "Watched must be yes, no or started."));
        }
        if !["", "added", "title", "year", "rating", "runtime", "random", "played"].contains(&self.sort.as_str()) {
            return Err(Error::invalid("rule/sort", "That sort isn't available."));
        }
        if self.limit <= 0 || self.limit > MAX_SMART_ITEMS {
            self.limit = MAX_SMART_ITEMS;
        }
        self.added_within_days = self.added_within_days.max(0);
        Ok(())
    }

    /// The rule as a condition on titles aliased `i`, with its values.
    fn condition(&self, account: i64, now: i64) -> (String, Vec<Value>) {
        let mut w = vec!["1=1".to_owned()];
        let mut args: Vec<Value> = Vec::new();
        let marks = |n: usize| vec!["?"; n].join(", ");
        // The playable kinds: a show, a season, an album or an extra is found by what it holds.
        let kinds = if self.episodes {
            "'movie', 'video', 'track', 'photo', 'book', 'comic', 'episode'"
        } else {
            "'movie', 'video', 'track', 'photo', 'book', 'comic'"
        };
        w.push(format!("i.kind IN ({kinds})"));
        // Another copy of a title is found under the main one.
        w.push("i.id NOT IN (SELECT item_id FROM item_links)".into());
        if !self.libraries.is_empty() {
            w.push(format!("i.library_id IN ({})", marks(self.libraries.len())));
            args.extend(self.libraries.iter().map(|l| Value::Integer(*l)));
        }
        if !self.library_types.is_empty() {
            w.push(format!(
                "i.library_id IN (SELECT id FROM libraries WHERE kind IN ({}))",
                marks(self.library_types.len())
            ));
            args.extend(self.library_types.iter().map(|t| Value::Text(t.clone())));
        }
        for (column, words) in [("i.genres", &self.genres), ("i.tags", &self.tags)] {
            if words.is_empty() {
                continue;
            }
            let each = format!("EXISTS (SELECT 1 FROM json_each({column}) j WHERE lower(j.value) = lower(?))");
            w.push(format!("({})", vec![each; words.len()].join(" OR ")));
            args.extend(words.iter().map(|g| Value::Text(g.clone())));
        }
        if !self.series.is_empty() {
            w.push("i.kind = 'movie' AND json_extract(i.extra, '$.series') = ? COLLATE NOCASE".into());
            args.push(Value::Text(self.series.clone()));
        }
        if !self.director.is_empty() {
            w.push(
                "i.kind = 'movie' AND i.id IN (SELECT cr.item_id FROM credits cr JOIN people pe ON pe.id = cr.person_id
                 WHERE cr.job = 'Director' COLLATE NOCASE AND pe.name = ? COLLATE NOCASE)"
                    .into(),
            );
            args.push(Value::Text(self.director.clone()));
        }
        if !self.search.is_empty() {
            let like = like(&self.search);
            w.push(
                "(i.title LIKE ? ESCAPE '\\' OR i.overview LIKE ? ESCAPE '\\' OR i.original_title LIKE ? ESCAPE '\\')"
                    .into(),
            );
            args.extend(std::iter::repeat_n(Value::Text(like), 3));
        }
        if !self.artist.is_empty() {
            let like = like(&self.artist);
            w.push(
                "(i.artist LIKE ? ESCAPE '\\' OR i.album_artist LIKE ? ESCAPE '\\' OR i.studios LIKE ? ESCAPE '\\')"
                    .into(),
            );
            args.extend(std::iter::repeat_n(Value::Text(like), 3));
        }
        if self.year_from > 0 {
            w.push("i.year >= ?".into());
            args.push(Value::Integer(self.year_from));
        }
        if self.year_to > 0 {
            w.push("i.year <= ?".into());
            args.push(Value::Integer(self.year_to));
        }
        if self.rating_min > 0.0 {
            w.push("i.rating >= ?".into());
            args.push(Value::Real(self.rating_min));
        }
        if self.runtime_min_sec > 0.0 {
            w.push("i.runtime_ms >= ?".into());
            args.push(Value::Integer((self.runtime_min_sec * 1000.0) as i64));
        }
        if self.runtime_max_sec > 0.0 {
            w.push("i.runtime_ms <= ?".into());
            args.push(Value::Integer((self.runtime_max_sec * 1000.0) as i64));
        }
        match self.watched.as_str() {
            "yes" => w.push("i.id IN (SELECT item_id FROM progress WHERE account_id = ? AND watched = 1)".into()),
            "no" => w.push("i.id NOT IN (SELECT item_id FROM progress WHERE account_id = ? AND watched = 1)".into()),
            "started" => w.push("i.id IN (SELECT item_id FROM progress WHERE account_id = ? AND watched = 0)".into()),
            _ => {}
        }
        if !self.watched.is_empty() {
            args.push(Value::Integer(account));
        }
        if self.liked {
            w.push("i.id IN (SELECT item_id FROM item_reactions WHERE account_id = ? AND value > 0)".into());
            args.push(Value::Integer(account));
        }
        if self.added_within_days > 0 {
            w.push("i.added_at >= ?".into());
            args.push(Value::Integer(now - self.added_within_days * 86_400));
        }
        (w.join(" AND "), args)
    }

    /// How a smart playlist is ordered, with its values.
    fn order(&self, account: i64) -> (String, Vec<Value>) {
        let dir = if self.desc { " DESC" } else { "" };
        match self.sort.as_str() {
            "title" => (format!("i.sort_title COLLATE NOCASE{dir}, i.id"), vec![]),
            "year" => (format!("coalesce(i.year, 0){dir}, i.id"), vec![]),
            "rating" => (format!("coalesce(i.rating, 0){dir}, i.id"), vec![]),
            "runtime" => (format!("coalesce(i.runtime_ms, 0){dir}, i.id"), vec![]),
            "random" => ("random()".into(), vec![]),
            "played" => (
                format!(
                    "(SELECT coalesce(sum(seconds), 0) FROM play_log p WHERE p.item_id = i.id AND p.account_id = ?){dir}, i.id"
                ),
                vec![Value::Integer(account)],
            ),
            _ => (format!("i.added_at{dir}, i.id"), vec![]),
        }
    }
}

/// A LIKE pattern for words anywhere in a text. `%`, `_` and `\` are matched as themselves.
fn like(words: &str) -> String {
    format!("%{}%", words.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))
}

/// How a collection is filled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CollectionKind {
    /// Titles put in by hand.
    Manual,
    /// A saved rule.
    Smart,
}

impl CollectionKind {
    fn word(self) -> &'static str {
        match self {
            CollectionKind::Manual => "manual",
            CollectionKind::Smart => "smart",
        }
    }
}

/// A list or a smart playlist, as a viewer sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Collection {
    /// Its number.
    pub id: i64,
    /// Whose it is.
    pub owner_id: i64,
    /// Their name.
    pub owner: String,
    /// What it is called.
    pub name: String,
    /// What it says about itself.
    pub description: String,
    /// How it is filled.
    pub kind: CollectionKind,
    /// A smart one's rule.
    pub rule: Option<CollectionRule>,
    /// Whether everyone may see it.
    pub shared: bool,
    /// `watchlater` for an account's Watch later list; none for the rest.
    pub system: Option<String>,
    /// How many titles it holds that the viewer may see.
    pub count: i64,
    /// A title of it to take a picture from, if the viewer may see one.
    pub cover_id: Option<i64>,
    /// When it last changed.
    pub updated_at: i64,
}

/// What a new collection says.
#[derive(Debug, Clone)]
pub struct NewCollection {
    /// Its name, 1 to 200 characters.
    pub name: String,
    /// Up to 4000 characters.
    pub description: String,
    /// How it is filled.
    pub kind: CollectionKind,
    /// Whether everyone may see it.
    pub shared: bool,
    /// A smart one's rule.
    pub rule: Option<CollectionRule>,
}

/// What changes in a collection. What is left out stays.
#[derive(Debug, Clone, Default)]
pub struct CollectionChange {
    /// A new name.
    pub name: Option<String>,
    /// A new description.
    pub description: Option<String>,
    /// Shared or not. Watch later is never shared.
    pub shared: Option<bool>,
    /// A smart one's new rule.
    pub rule: Option<CollectionRule>,
}

const COLLECTION: &str = "c.id, c.owner_id, coalesce(a.display_name, a.name, ''), c.name, c.description, c.kind, c.rule, \
    c.shared, c.system, c.updated_at";
const COLLECTION_FROM: &str = "collections c LEFT JOIN accounts a ON a.id = c.owner_id";

fn collection(r: &Row<'_>) -> wms_db::rusqlite::Result<Collection> {
    let kind: String = r.get(5)?;
    let rule: String = r.get(6)?;
    let system: String = r.get(8)?;
    let smart = kind == "smart";
    Ok(Collection {
        id: r.get(0)?,
        owner_id: r.get(1)?,
        owner: r.get(2)?,
        name: r.get(3)?,
        description: r.get(4)?,
        kind: if smart { CollectionKind::Smart } else { CollectionKind::Manual },
        rule: if smart { serde_json::from_str(&rule).ok() } else { None },
        shared: r.get(7)?,
        system: (!system.is_empty()).then_some(system),
        count: 0,
        cover_id: None,
        updated_at: r.get(9)?,
    })
}

/// A page of the titles a condition picks, in an order.
struct Slice<'a> {
    filter: &'a str,
    filter_args: Vec<Value>,
    order: &'a str,
    order_args: Vec<Value>,
    limit: i64,
    offset: i64,
}

/// The titles, as the viewer sees them, that a condition picks.
fn read_items(c: &Connection, viewer: &Viewer, slice: Slice<'_>) -> Result<Vec<Item>, Error> {
    let (limits_sql, mut args) = items::limits(viewer);
    args.extend(slice.filter_args);
    args.extend(slice.order_args);
    args.extend([Value::Integer(slice.limit), Value::Integer(slice.offset)]);
    let (filter, order) = (slice.filter, slice.order);
    let sql = format!(
        "SELECT {COLUMNS} FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND {filter} \
         ORDER BY {order} LIMIT ? OFFSET ?"
    );
    let rows = c.prepare(&sql)?.query_map(params_from_iter(&args), items::item)?.collect::<Result<_, _>>()?;
    Ok(rows)
}

/// How many titles a condition picks for the viewer, and the newest one's id.
fn count_items(
    c: &Connection,
    viewer: &Viewer,
    filter: &str,
    filter_args: Vec<Value>,
) -> Result<(i64, Option<i64>), Error> {
    let (limits_sql, mut args) = items::limits(viewer);
    args.extend(filter_args);
    let sql = format!(
        "SELECT count(*), max(i.id) FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND {filter}"
    );
    Ok(c.query_row(&sql, params_from_iter(&args), |r| Ok((r.get(0)?, r.get(1)?)))?)
}

fn smart_filter(rule: &CollectionRule, account: i64) -> (String, Vec<Value>) {
    rule.condition(account, now())
}

const MANUAL_FILTER: &str = "i.id IN (SELECT item_id FROM collection_items WHERE collection_id = ?)";

/// Which of these titles (a JSON list of numbers) a smart playlist holds now, worked out as `account` would open it:
/// those its rule picks, in its order, up to its limit. A playlist in random order with more than that holds no set
/// of its own, so none are named.
pub(crate) fn smart_members(
    c: &Connection,
    rule: &CollectionRule,
    account: i64,
    items: &str,
) -> Result<Vec<i64>, Error> {
    let cap = rule.limit.clamp(1, MAX_SMART_ITEMS);
    let (filter, mut args) = smart_filter(rule, account);
    let picked = format!("FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 AND {filter}");
    if rule.sort == "random" {
        let all: i64 = c.query_row(&format!("SELECT count(*) {picked}"), params_from_iter(&args), |r| r.get(0))?;
        if all > cap {
            return Ok(Vec::new());
        }
    }
    let (order, order_args) = rule.order(account);
    args.extend(order_args);
    args.extend([Value::Integer(cap), Value::Text(items.to_owned())]);
    let sql = format!(
        "SELECT id FROM (SELECT i.id AS id {picked} ORDER BY {order} LIMIT ?)
         WHERE id IN (SELECT value FROM json_each(?))"
    );
    Ok(c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// How many titles a collection holds for the viewer, and one to take a picture from.
fn summarize(c: &Connection, viewer: &Viewer, found: &mut Collection) -> Result<(), Error> {
    let (count, cover) = match (&found.kind, &found.rule) {
        (CollectionKind::Smart, Some(rule)) => {
            let (filter, args) = smart_filter(rule, viewer.account.id);
            let (count, cover) = count_items(c, viewer, &filter, args)?;
            (count.min(rule.limit.clamp(1, MAX_SMART_ITEMS)), cover)
        }
        (CollectionKind::Smart, None) => (0, None),
        (CollectionKind::Manual, _) => count_items(c, viewer, MANUAL_FILTER, vec![Value::Integer(found.id)])?,
    };
    found.count = count;
    found.cover_id = cover;
    Ok(())
}

/// Whether a collection of somebody else's holds nothing this person's limits let them see. It isn't there for them
/// then: its name and its description may tell of what is kept from them.
fn tells_nothing(viewer: &Viewer, found: &Collection) -> bool {
    found.owner_id != viewer.account.id && found.count == 0 && viewer.limits != wms_core::Limits::default()
}

/// The viewer's and the shared collections with a title within `within` that they may see. `manual` picks what a list
/// made by hand holds, with the list's number as each of its `numbers` arguments.
fn holding(
    c: &Connection,
    viewer: &Viewer,
    within: &str,
    manual: &str,
    numbers: usize,
) -> Result<Vec<Collection>, Error> {
    let sql = format!(
        "SELECT {COLLECTION} FROM {COLLECTION_FROM} WHERE c.owner_id = ?1 OR c.shared = 1
         ORDER BY c.name COLLATE NOCASE, c.id LIMIT 1000"
    );
    let all: Vec<Collection> =
        c.prepare(&sql)?.query_map([viewer.account.id], collection)?.collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    for mut one in all {
        let hidden = one.owner_id != viewer.account.id && viewer.limits.blocked.collections.contains(&one.id);
        if hidden || one.system.is_some() {
            continue;
        }
        let (filter, args, most) = match (&one.kind, &one.rule) {
            (CollectionKind::Smart, Some(rule)) => {
                let (filter, args) = smart_filter(rule, viewer.account.id);
                (filter, args, rule.limit.clamp(1, MAX_SMART_ITEMS))
            }
            (CollectionKind::Smart, None) => continue,
            (CollectionKind::Manual, _) => (manual.to_owned(), vec![Value::Integer(one.id); numbers], i64::MAX),
        };
        let filter = format!("({filter}) AND {within}");
        let (count, _) = count_items(c, viewer, &filter, args.clone())?;
        if count > 0 {
            one.count = count.min(most);
            one.cover_id = pictured(c, viewer, &filter, args)?;
            out.push(one);
        }
    }
    Ok(out)
}

/// A title with a picture among those a condition picks for the viewer: itself, or what holds it (a song's album).
fn pictured(c: &Connection, viewer: &Viewer, filter: &str, filter_args: Vec<Value>) -> Result<Option<i64>, Error> {
    let (limits_sql, mut args) = items::limits(viewer);
    args.extend(filter_args);
    let has = "EXISTS (SELECT 1 FROM item_pictures x WHERE x.role IN ('poster', 'cover') AND x.item_id";
    let sql = format!(
        "SELECT CASE WHEN {has} = i.id) THEN i.id ELSE p.id END FROM {FROM} \
         WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND {filter} AND {has} IN (i.id, p.id)) \
         ORDER BY i.id DESC LIMIT 1"
    );
    Ok(c.query_row(&sql, params_from_iter(&args), |r| r.get(0)).optional()?)
}

/// The titles of a collection the viewer can see, within their limits and as many as a queue holds.
pub(crate) fn all_titles(c: &Connection, viewer: &Viewer, id: i64) -> Result<Vec<i64>, Error> {
    let found = visible(c, viewer, id)?;
    let limit = i64::try_from(crate::MAX_QUEUE_ENTRIES).unwrap_or(i64::MAX);
    Ok(page(c, viewer, &found, limit, 0)?.into_iter().map(|i| i.id).collect())
}

/// A collection the viewer may see: their own, a shared one, or any for an administrator. A collection their limits
/// hide isn't there for them.
pub(crate) fn visible(c: &Connection, viewer: &Viewer, id: i64) -> Result<Collection, Error> {
    let sql = format!("SELECT {COLLECTION} FROM {COLLECTION_FROM} WHERE c.id = ?1");
    let found = c.prepare_cached(&sql)?.query_row([id], collection).optional()?.ok_or(Error::NotFound)?;
    let mine = found.owner_id == viewer.account.id;
    if !mine && !found.shared && !viewer.is_admin() {
        return Err(Error::NotFound);
    }
    if !mine && viewer.limits.blocked.collections.contains(&id) {
        return Err(Error::NotFound);
    }
    Ok(found)
}

/// A collection the viewer may change: their own, or any for an administrator.
pub(crate) fn own(c: &Connection, viewer: &Viewer, id: i64) -> Result<Collection, Error> {
    let found = visible(c, viewer, id)?;
    if found.owner_id != viewer.account.id && !viewer.is_admin() {
        return Err(Error::NotFound);
    }
    Ok(found)
}

fn clean_text(name: &str, description: &str) -> Result<(String, String), Error> {
    let (name, description) = (name.trim().to_owned(), description.trim().to_owned());
    if name.is_empty() || name.chars().count() > 200 {
        return Err(Error::invalid("name", "A collection needs a name of up to 200 characters."));
    }
    if description.chars().count() > 4000 {
        return Err(Error::invalid("description", "The description is too long."));
    }
    Ok((name, description))
}

/// Watch later for an account, made the first time it is needed.
pub(crate) fn watch_later(tx: &Connection, account: i64) -> Result<i64, Error> {
    let now = now();
    tx.execute(
        "INSERT OR IGNORE INTO collections (owner_id, name, kind, system, created_at, updated_at)
         VALUES (?1, 'Watch later', 'manual', 'watchlater', ?2, ?2)",
        wms_db::rusqlite::params![account, now],
    )?;
    Ok(tx.query_row("SELECT id FROM collections WHERE owner_id = ?1 AND system = 'watchlater'", [account], |r| {
        r.get(0)
    })?)
}

/// Puts titles the viewer may see into a collection. Returns how many were new.
fn add(tx: &Connection, viewer: &Viewer, collection: i64, ids: &[i64]) -> Result<i64, Error> {
    let now = now();
    let mut added = 0;
    for id in ids {
        if items::get(tx, viewer, *id).is_err() {
            continue;
        }
        added += tx.execute(
            "INSERT OR IGNORE INTO collection_items (collection_id, item_id, added_at) VALUES (?1, ?2, ?3)",
            wms_db::rusqlite::params![collection, id, now],
        )? as i64;
    }
    tx.execute("UPDATE collections SET updated_at = ?2 WHERE id = ?1", wms_db::rusqlite::params![collection, now])?;
    Ok(added)
}

/// Puts titles the viewer may see into their Watch later.
pub(crate) fn put_aside(tx: &Connection, viewer: &Viewer, ids: &[i64]) -> Result<i64, Error> {
    let list = watch_later(tx, viewer.account.id)?;
    add(tx, viewer, list, ids)
}

fn remove(tx: &Connection, collection: i64, ids: &[i64]) -> Result<(), Error> {
    for id in ids {
        tx.execute(
            "DELETE FROM collection_items WHERE collection_id = ?1 AND item_id = ?2",
            wms_db::rusqlite::params![collection, id],
        )?;
    }
    Ok(())
}

fn check_batch(ids: &[i64]) -> Result<(), Error> {
    if ids.is_empty() || ids.len() > MAX_BATCH {
        return Err(Error::invalid("items", "Name 1 to 2000 titles."));
    }
    Ok(())
}

impl Library {
    /// The collections the viewer can see: their own and those shared, Watch later first, with how many titles each
    /// holds for them.
    pub async fn collections(&self, viewer: &Viewer) -> Result<Vec<Collection>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let sql = format!(
                    "SELECT {COLLECTION} FROM {COLLECTION_FROM} WHERE c.owner_id = ?1 OR c.shared = 1
                     ORDER BY c.system DESC, c.name COLLATE NOCASE, c.id LIMIT 1000"
                );
                let all: Vec<Collection> =
                    c.prepare(&sql)?.query_map([viewer.account.id], collection)?.collect::<Result<_, _>>()?;
                let mut out = Vec::new();
                for mut one in all {
                    if one.owner_id != viewer.account.id && viewer.limits.blocked.collections.contains(&one.id) {
                        continue;
                    }
                    summarize(c, &viewer, &mut one)?;
                    if !tells_nothing(&viewer, &one) {
                        out.push(one);
                    }
                }
                Ok(out)
            })
            .await
    }

    /// The playlists the viewer can open that hold a song they may play from these music libraries, by name. Each
    /// counts only those songs, and takes its picture from one. Watch later is none of them.
    pub async fn playlists(&self, viewer: &Viewer, libraries: &[i64]) -> Result<Vec<Collection>, Error> {
        let (viewer, libraries) = (viewer.clone(), libraries.to_vec());
        self.db
            .read(move |c| {
                let ids: Vec<String> =
                    libraries.iter().filter(|l| viewer.limits.allows_library(**l)).map(i64::to_string).collect();
                if ids.is_empty() {
                    return Ok(Vec::new());
                }
                let within = format!("i.kind = 'track' AND i.library_id IN ({})", ids.join(", "));
                // A list may name songs, albums or artists.
                let held = "(SELECT item_id FROM collection_items WHERE collection_id = ?)";
                let songs = format!("i.id IN {held} OR i.parent_id IN {held} OR p.parent_id IN {held}");
                holding(c, &viewer, &within, &songs, 3)
            })
            .await
    }

    /// The viewer's own and the shared collections that hold a title of this library that they may see, by name. Each
    /// counts only those, and takes its picture from one. Watch later is none of them.
    pub async fn collections_of(&self, viewer: &Viewer, library: i64) -> Result<Vec<Collection>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                if !viewer.limits.allows_library(library) {
                    return Ok(Vec::new());
                }
                let within = items::listed_in(c, library)?.replace('?', &library.to_string());
                holding(c, &viewer, &within, MANUAL_FILTER, 1)
            })
            .await
    }

    /// One collection the viewer may see.
    pub async fn collection(&self, viewer: &Viewer, id: i64) -> Result<Collection, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let mut found = visible(c, &viewer, id)?;
                summarize(c, &viewer, &mut found)?;
                if tells_nothing(&viewer, &found) { Err(Error::NotFound) } else { Ok(found) }
            })
            .await
    }

    /// Makes a collection owned by the viewer. An account has at most 200.
    pub async fn create_collection(&self, viewer: &Viewer, new: NewCollection) -> Result<Collection, Error> {
        let (name, description) = clean_text(&new.name, &new.description)?;
        let kept = match (new.kind, new.rule) {
            (CollectionKind::Smart, Some(mut rule)) => {
                rule.clean()?;
                serde_json::to_string(&rule).map_err(|_| Error::invalid("rule", "That rule can't be kept."))?
            }
            (CollectionKind::Smart, None) => return Err(Error::invalid("rule", "A smart playlist needs a rule.")),
            (CollectionKind::Manual, _) => String::new(),
        };
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                let held: i64 =
                    tx.query_row("SELECT count(*) FROM collections WHERE owner_id = ?1", [viewer.account.id], |r| {
                        r.get(0)
                    })?;
                if held >= MAX_PER_ACCOUNT {
                    return Err(Error::Conflict(format!("An account can have {MAX_PER_ACCOUNT} collections.")));
                }
                let now = now();
                tx.execute(
                    "INSERT INTO collections (owner_id, name, description, kind, rule, shared, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
                    wms_db::rusqlite::params![
                        viewer.account.id,
                        name,
                        description,
                        new.kind.word(),
                        kept,
                        new.shared,
                        now
                    ],
                )?;
                let id = tx.last_insert_rowid();
                let mut made = visible(tx, &viewer, id)?;
                summarize(tx, &viewer, &mut made)?;
                Ok(made)
            })
            .await
    }

    /// Changes a collection of the viewer's (or any, for an administrator).
    pub async fn update_collection(
        &self,
        viewer: &Viewer,
        id: i64,
        change: CollectionChange,
    ) -> Result<Collection, Error> {
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                let mut found = own(tx, &viewer, id)?;
                let (name, description) = clean_text(
                    change.name.as_deref().unwrap_or(&found.name),
                    change.description.as_deref().unwrap_or(&found.description),
                )?;
                let mut rule = found.rule.clone();
                if let (CollectionKind::Smart, Some(mut new)) = (found.kind, change.rule) {
                    new.clean()?;
                    rule = Some(new);
                }
                let kept = match (&found.kind, &rule) {
                    (CollectionKind::Smart, Some(rule)) => {
                        serde_json::to_string(rule).map_err(|_| Error::invalid("rule", "That rule can't be kept."))?
                    }
                    _ => String::new(),
                };
                // Watch later stays personal.
                let shared = found.system.is_none() && change.shared.unwrap_or(found.shared);
                tx.execute(
                    "UPDATE collections SET name = ?2, description = ?3, rule = ?4, shared = ?5, updated_at = ?6
                     WHERE id = ?1",
                    wms_db::rusqlite::params![id, name, description, kept, shared, now()],
                )?;
                found = visible(tx, &viewer, id)?;
                summarize(tx, &viewer, &mut found)?;
                Ok(found)
            })
            .await
    }

    /// Deletes a collection of the viewer's. What it held stays. Watch later can't be deleted.
    pub async fn delete_collection(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                let found = own(tx, &viewer, id)?;
                if found.system.is_some() {
                    return Err(Error::invalid("collection", "This list can't be deleted."));
                }
                tx.execute("DELETE FROM collections WHERE id = ?1", [id])?;
                Ok(())
            })
            .await
    }

    /// A page of what a collection holds, as the viewer sees it: a manual one in its own order, a smart
    /// one by its rule.
    pub async fn collection_items(
        &self,
        viewer: &Viewer,
        id: i64,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<Item>, Error> {
        let viewer = viewer.clone();
        let limit = i64::from(if limit == 0 || limit > 200 { 100 } else { limit });
        self.db
            .read(move |c| {
                let found = visible(c, &viewer, id)?;
                page(c, &viewer, &found, limit, i64::from(offset))
            })
            .await
    }

    /// Which of these titles a collection holds, among those the viewer may see, in the order asked.
    pub async fn held_by_collection(&self, viewer: &Viewer, id: i64, items: &[i64]) -> Result<Vec<i64>, Error> {
        let (viewer, items) = (viewer.clone(), items.to_vec());
        self.db
            .read(move |c| {
                let held: std::collections::HashSet<i64> = all(c, &viewer, id)?.into_iter().map(|i| i.id).collect();
                Ok(items.into_iter().filter(|id| held.contains(id)).collect())
            })
            .await
    }

    /// What a rule would find, before it is saved: the first titles and how many.
    pub async fn preview_rule(&self, viewer: &Viewer, mut rule: CollectionRule) -> Result<(Vec<Item>, i64), Error> {
        rule.clean()?;
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let (filter, args) = smart_filter(&rule, viewer.account.id);
                let (count, _) = count_items(c, &viewer, &filter, args)?;
                let fake = Collection {
                    id: 0,
                    owner_id: viewer.account.id,
                    owner: String::new(),
                    name: String::new(),
                    description: String::new(),
                    kind: CollectionKind::Smart,
                    rule: Some(rule.clone()),
                    shared: false,
                    system: None,
                    count,
                    cover_id: None,
                    updated_at: 0,
                };
                Ok((page(c, &viewer, &fake, 12, 0)?, count.min(rule.limit)))
            })
            .await
    }

    /// Puts titles into one of the viewer's own collections. Only titles they may see are put in. A smart playlist
    /// fills itself, so it is refused. Returns how many were new.
    pub async fn add_to_collection(&self, viewer: &Viewer, id: i64, items: &[i64]) -> Result<i64, Error> {
        check_batch(items)?;
        let (viewer, items) = (viewer.clone(), items.to_vec());
        self.db
            .write(move |tx| {
                let found = own(tx, &viewer, id)?;
                if found.kind == CollectionKind::Smart {
                    return Err(Error::invalid("collection", "A smart playlist fills itself."));
                }
                add(tx, &viewer, id, &items)
            })
            .await
    }

    /// Takes titles out of one of the viewer's own collections. Titles that weren't in it are no error.
    pub async fn remove_from_collection(&self, viewer: &Viewer, id: i64, items: &[i64]) -> Result<(), Error> {
        check_batch(items)?;
        let (viewer, items) = (viewer.clone(), items.to_vec());
        self.db
            .write(move |tx| {
                own(tx, &viewer, id)?;
                remove(tx, id, &items)
            })
            .await
    }

    /// Puts titles on the viewer's Watch later list, made when it is first needed. Only titles they may see are
    /// added. Returns the list's number and how many were new.
    pub async fn add_to_watch_later(&self, viewer: &Viewer, items: &[i64]) -> Result<(i64, i64), Error> {
        check_batch(items)?;
        let (viewer, items) = (viewer.clone(), items.to_vec());
        self.db
            .write(move |tx| {
                let list = watch_later(tx, viewer.account.id)?;
                Ok((list, add(tx, &viewer, list, &items)?))
            })
            .await
    }

    /// Takes titles off the viewer's Watch later list. Titles that weren't on it are no error.
    pub async fn remove_from_watch_later(&self, viewer: &Viewer, items: &[i64]) -> Result<(), Error> {
        check_batch(items)?;
        let (viewer, items) = (viewer.clone(), items.to_vec());
        self.db
            .write(move |tx| {
                let list = watch_later(tx, viewer.account.id)?;
                remove(tx, list, &items)
            })
            .await
    }

    /// Which of the viewer's own collections hold any of these titles.
    pub async fn collections_holding(&self, viewer: &Viewer, items: &[i64]) -> Result<Vec<i64>, Error> {
        let (account, items) = (viewer.account.id, items.to_vec());
        if items.is_empty() {
            return Ok(Vec::new());
        }
        self.db
            .read(move |c| {
                let marks = vec!["?"; items.len()].join(", ");
                let sql = format!(
                    "SELECT c.id FROM collections c WHERE c.owner_id = ? AND EXISTS (SELECT 1 FROM collection_items x
                     WHERE x.collection_id = c.id AND x.item_id IN ({marks})) ORDER BY c.id"
                );
                let mut args = vec![Value::Integer(account)];
                args.extend(items.into_iter().map(Value::Integer));
                Ok(c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// What comes after a title when a collection is played through, for the viewer.
    pub async fn next_in_collection(&self, viewer: &Viewer, id: i64, after: i64) -> Result<Option<i64>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let found = visible(c, &viewer, id)?;
                let all = page(c, &viewer, &found, 1_000_000, 0)?;
                Ok(all.iter().position(|i| i.id == after).and_then(|n| all.get(n + 1)).map(|i| i.id))
            })
            .await
    }
}

/// All a collection the viewer may see holds, in its order.
pub(crate) fn all(c: &Connection, viewer: &Viewer, id: i64) -> Result<Vec<Item>, Error> {
    let found = visible(c, viewer, id)?;
    page(c, viewer, &found, 1_000_000, 0)
}

/// A page of what a collection holds.
pub(crate) fn page(
    c: &Connection,
    viewer: &Viewer,
    found: &Collection,
    limit: i64,
    offset: i64,
) -> Result<Vec<Item>, Error> {
    match (&found.kind, &found.rule) {
        (CollectionKind::Smart, Some(rule)) => {
            // A smart playlist's own limit is part of the rule.
            let cap = rule.limit.clamp(1, MAX_SMART_ITEMS);
            if offset >= cap {
                return Ok(Vec::new());
            }
            let limit = limit.min(cap - offset);
            let (filter, args) = smart_filter(rule, viewer.account.id);
            let (order, order_args) = rule.order(viewer.account.id);
            read_items(
                c,
                viewer,
                Slice { filter: &filter, filter_args: args, order: &order, order_args, limit, offset },
            )
        }
        (CollectionKind::Smart, None) => Ok(Vec::new()),
        (CollectionKind::Manual, _) => read_items(
            c,
            viewer,
            Slice {
                filter: MANUAL_FILTER,
                filter_args: vec![Value::Integer(found.id)],
                order: "(SELECT coalesce(x.place, 1000000000 + x.rowid) FROM collection_items x \
                          WHERE x.collection_id = ? AND x.item_id = i.id), i.id",
                order_args: vec![Value::Integer(found.id)],
                limit,
                offset,
            },
        ),
    }
}
