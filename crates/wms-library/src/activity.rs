// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an account does with titles and what the server learns from it: likes, plays, watch statistics, Year in
//! review, what to continue, what is next, what to recommend, the order of the For You feed, and recent searches. All
//! of it comes from the account's own record on this server, and what it names keeps to what the account may open.

use std::collections::{BTreeMap, HashMap};

use jiff::civil::Date;
use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};

use crate::items::{self, COLUMNS, FROM, Item, ItemKind, WITHIN};
use crate::{Error, Library, LibraryEvent, now};

/// How many recent searches are kept.
const RECENT_KEPT: usize = 10;

/// A day as the play log writes it: YYYYMMDD on the server's calendar.
pub fn day_number(day: Date) -> i64 {
    i64::from(day.year()) * 10_000 + i64::from(day.month()) * 100 + i64::from(day.day())
}

fn today() -> i64 {
    day_number(jiff::ZonedDateTime::now().date())
}

fn date_of(day: i64) -> Option<Date> {
    Date::new(i16::try_from(day / 10_000).ok()?, i8::try_from(day / 100 % 100).ok()?, i8::try_from(day % 100).ok()?)
        .ok()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn json_list(text: Option<String>) -> Vec<String> {
    text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// The show an episode, season or show belongs to, over [`FROM`].
pub(crate) const SHOW_OF: &str =
    "CASE WHEN i.kind = 'show' THEN i.id WHEN p.kind = 'show' THEN p.id WHEN g.kind = 'show' THEN g.id END";

// ---------------------------------------------------------------------------
// Watch statistics
// ---------------------------------------------------------------------------

/// What watch statistics add up by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WatchBy {
    /// Each title.
    #[default]
    Title,
    /// A show's episodes together.
    Show,
    /// Each library.
    Library,
}

/// Which time to add up.
#[derive(Debug, Clone, Default)]
pub struct WatchQuery {
    /// Whose: `None` is everyone's, which only an administrator may be shown.
    pub account: Option<i64>,
    /// What to group by.
    pub by: WatchBy,
    /// The first day counted, as the play log writes days (YYYYMMDD); 0 is all.
    pub from_day: i64,
    /// Only this library.
    pub library: Option<i64>,
    /// At most this many (500 at the most; 500 when 0).
    pub limit: u32,
}

/// One title's, show's or library's time.
#[derive(Debug, Clone, PartialEq)]
pub struct WatchTotal {
    /// The title's, show's or library's number.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Time watched.
    pub seconds: f64,
    /// How many accounts watched it.
    pub people: i64,
    /// How many titles of a library or show were watched.
    pub titles: i64,
}

/// One line of a top list.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewEntry {
    /// The title's or show's number, for a line that is one.
    pub id: Option<i64>,
    /// Its name.
    pub name: String,
    /// What kind of library it was in.
    pub sub: Option<String>,
    /// Time watched.
    pub seconds: f64,
}

/// What one account's year looked like.
#[derive(Debug, Clone, PartialEq)]
pub struct YearReview {
    /// The year.
    pub year: i64,
    /// Time watched.
    pub seconds: f64,
    /// How many titles.
    pub items: i64,
    /// On how many days.
    pub days: i64,
    /// The most days in a row.
    pub longest_run: i64,
    /// The busiest day (YYYYMMDD), or 0.
    pub busiest_day: i64,
    /// What it held.
    pub busiest_seconds: f64,
    /// Time by what kind of library.
    pub by_type: Vec<ReviewEntry>,
    /// Time by month.
    pub by_month: [f64; 12],
    /// The most watched titles that aren't episodes.
    pub top_titles: Vec<ReviewEntry>,
    /// The most watched shows.
    pub top_shows: Vec<ReviewEntry>,
    /// The most listened-to artists.
    pub top_artists: Vec<ReviewEntry>,
    /// The most watched creators.
    pub top_creators: Vec<ReviewEntry>,
    /// The most watched genres.
    pub top_genres: Vec<ReviewEntry>,
    /// The years with something watched, newest first.
    pub years: Vec<i64>,
}

fn by_seconds(map: HashMap<String, f64>, most: usize) -> Vec<ReviewEntry> {
    let mut out: Vec<ReviewEntry> =
        map.into_iter().map(|(name, seconds)| ReviewEntry { id: None, name, sub: None, seconds }).collect();
    sort_entries(&mut out);
    out.truncate(most);
    out
}

fn sort_entries(list: &mut [ReviewEntry]) {
    list.sort_by(|a, b| b.seconds.total_cmp(&a.seconds).then_with(|| a.name.cmp(&b.name)));
}

/// Over the titles of the play log, with the play log as `pl`.
pub(crate) const LOGGED: &str = "play_log pl JOIN items i ON i.id = pl.item_id LEFT JOIN items p ON p.id = i.parent_id \
    LEFT JOIN items g ON g.id = p.parent_id";

fn most_watched(c: &Connection, viewer: &Viewer, q: &WatchQuery) -> Result<Vec<WatchTotal>, Error> {
    let (limits_sql, mut args) = items::limits(viewer);
    let mut filter = vec!["i.missing = 0".to_owned(), "i.hidden = 0".to_owned(), format!("({limits_sql})")];
    if let Some(account) = q.account {
        filter.push("pl.account_id = ?".into());
        args.push(Value::Integer(account));
    }
    if q.from_day > 0 {
        filter.push("pl.day >= ?".into());
        args.push(Value::Integer(q.from_day));
    }
    if let Some(library) = q.library {
        filter.push("i.library_id = ?".into());
        args.push(Value::Integer(library));
    }
    let (key, name) = match q.by {
        WatchBy::Title => ("i.id".to_owned(), "i.title".to_owned()),
        WatchBy::Library => {
            ("i.library_id".to_owned(), "(SELECT name FROM libraries WHERE id = i.library_id)".to_owned())
        }
        WatchBy::Show => {
            filter.push(format!("({SHOW_OF}) IS NOT NULL"));
            (SHOW_OF.to_owned(), format!("(SELECT title FROM items WHERE id = {SHOW_OF})"))
        }
    };
    let limit = if q.limit == 0 || q.limit > 500 { 500 } else { q.limit };
    args.push(Value::Integer(i64::from(limit)));
    let sql = format!(
        "SELECT {key}, sum(pl.seconds), count(DISTINCT pl.account_id), count(DISTINCT pl.item_id), min({name}) FROM {LOGGED}
         WHERE {} GROUP BY 1 HAVING sum(pl.seconds) > 0 ORDER BY 2 DESC, 1 LIMIT ?",
        filter.join(" AND ")
    );
    let rows = c
        .prepare(&sql)?
        .query_map(params_from_iter(&args), |r| {
            Ok(WatchTotal {
                id: r.get(0)?,
                seconds: r.get(1)?,
                people: r.get(2)?,
                titles: r.get(3)?,
                name: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

fn review(c: &Connection, viewer: &Viewer, year: i64) -> Result<YearReview, Error> {
    let account = viewer.account.id;
    let mut r = YearReview {
        year,
        seconds: 0.0,
        items: 0,
        days: 0,
        longest_run: 0,
        busiest_day: 0,
        busiest_seconds: 0.0,
        by_type: vec![],
        by_month: [0.0; 12],
        top_titles: vec![],
        top_shows: vec![],
        top_artists: vec![],
        top_creators: vec![],
        top_genres: vec![],
        years: vec![],
    };
    // Every number here keeps to what the account may see now: a title since hidden or taken from it counts nowhere.
    let (limits_sql, limit_args) = items::limits(viewer);
    let seen = format!("pl.account_id = ? AND i.hidden = 0 AND ({limits_sql})");
    let mut own = vec![Value::Integer(account)];
    own.extend(limit_args.iter().cloned());
    r.years = c
        .prepare(&format!("SELECT DISTINCT pl.day / 10000 FROM {LOGGED} WHERE {seen} ORDER BY 1 DESC"))?
        .query_map(params_from_iter(&own), |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let (from, to) = (year * 10_000, (year + 1) * 10_000);
    let days: Vec<(i64, f64)> = c
        .prepare(&format!(
            "SELECT pl.day, sum(pl.seconds) FROM {LOGGED} WHERE {seen} AND pl.day >= ? AND pl.day < ?
             GROUP BY pl.day ORDER BY pl.day"
        ))?
        .query_map(params_from_iter(own.iter().chain(&[Value::Integer(from), Value::Integer(to)])), |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<Result<_, _>>()?;
    let (mut run, mut previous) = (0, None::<Date>);
    for (day, seconds) in days {
        r.days += 1;
        r.seconds += seconds;
        if let Some(slot) = usize::try_from(day / 100 % 100 - 1).ok().and_then(|m| r.by_month.get_mut(m)) {
            *slot += seconds;
        }
        if seconds > r.busiest_seconds {
            (r.busiest_seconds, r.busiest_day) = (seconds, day);
        }
        let date = date_of(day);
        run = match (previous, date) {
            (Some(before), Some(now)) if before.tomorrow().ok() == Some(now) => run + 1,
            _ => 1,
        };
        r.longest_run = r.longest_run.max(run);
        previous = date;
    }
    if r.days == 0 {
        return Ok(r);
    }
    let mut args = vec![Value::Integer(account), Value::Integer(from), Value::Integer(to)];
    args.extend(limit_args);
    let sql = format!(
        "SELECT i.id, i.title, coalesce(l.kind, ''), coalesce(i.artist, ''), coalesce(i.album_artist, ''),
           (SELECT cr.name FROM creator_items ci JOIN creators cr ON cr.id = ci.creator_id WHERE ci.item_id = i.id),
           i.genres, p.genres, g.genres, {SHOW_OF}, sum(pl.seconds)
         FROM {LOGGED} LEFT JOIN libraries l ON l.id = i.library_id
         WHERE pl.account_id = ? AND pl.day >= ? AND pl.day < ? AND i.hidden = 0 AND ({limits_sql}) GROUP BY i.id"
    );
    let mut by_type = HashMap::new();
    let (mut artists, mut creators, mut genres) = (HashMap::new(), HashMap::new(), HashMap::new());
    let mut shows: BTreeMap<i64, f64> = BTreeMap::new();
    let mut titles = Vec::new();
    let mut stmt = c.prepare(&sql)?;
    let mut rows = stmt.query(params_from_iter(&args))?;
    while let Some(row) = rows.next()? {
        let (id, title, kind, artist, album_artist): (i64, String, String, String, String) =
            (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?);
        let creator: Option<String> = row.get(5)?;
        let found: Vec<String> =
            [6, 7, 8].into_iter().flat_map(|n| row.get::<_, Option<String>>(n).ok().map(json_list)).flatten().collect();
        let show: Option<i64> = row.get(9)?;
        let seconds: f64 = row.get(10)?;
        r.items += 1;
        *by_type.entry(kind.clone()).or_insert(0.0) += seconds;
        match show {
            Some(show) => *shows.entry(show).or_insert(0.0) += seconds,
            None => titles.push(ReviewEntry { id: Some(id), name: title, sub: Some(kind.clone()), seconds }),
        }
        if kind == "music" || kind == "musicvideos" {
            let name = if artist.is_empty() { album_artist } else { artist };
            if !name.is_empty() {
                *artists.entry(name).or_insert(0.0) += seconds;
            }
        }
        if let Some(creator) = creator {
            *creators.entry(creator).or_insert(0.0) += seconds;
        }
        let mut seen = Vec::new();
        for genre in found {
            if !seen.contains(&genre) {
                *genres.entry(genre.clone()).or_insert(0.0) += seconds;
                seen.push(genre);
            }
        }
    }
    r.by_type = by_seconds(by_type, 12);
    r.top_artists = by_seconds(artists, 5);
    r.top_creators = by_seconds(creators, 5);
    r.top_genres = by_seconds(genres, 5);
    let mut top_shows = Vec::new();
    for (id, seconds) in shows {
        if let Some(show) = crate::timeline::shown(c, viewer, id)? {
            top_shows.push(ReviewEntry { id: Some(id), name: show.title, sub: None, seconds });
        }
    }
    sort_entries(&mut top_shows);
    top_shows.truncate(5);
    r.top_shows = top_shows;
    sort_entries(&mut titles);
    titles.truncate(5);
    r.top_titles = titles;
    Ok(r)
}

// ---------------------------------------------------------------------------
// Continue watching, next up
// ---------------------------------------------------------------------------

/// A title in progress, over [`FROM`].
fn continue_watching(c: &Connection, viewer: &Viewer, limit: u32) -> Result<Vec<Item>, Error> {
    let (limits_sql, mut args) = items::limits(viewer);
    args.insert(0, Value::Integer(viewer.account.id));
    args.push(Value::Integer(i64::from(limit.clamp(1, 100))));
    // A book counts pages, not milliseconds, so any place counts.
    let sql = format!(
        "SELECT {COLUMNS} FROM {FROM} JOIN progress pr ON pr.item_id = i.id
         WHERE pr.account_id = ? AND pr.watched = 0 AND pr.put_off <> pr.updated_at AND i.missing = 0 AND i.hidden = 0
           AND (pr.position_ms > 60000 OR (i.kind = 'book' AND pr.position_ms > 0)
             OR EXISTS (SELECT 1 FROM disc_titles d WHERE d.account_id = pr.account_id AND d.item_id = i.id
               AND d.episode > 0 AND (d.seen = 1 OR d.position_ms > 60000))) AND ({limits_sql})
         ORDER BY pr.updated_at DESC, i.id LIMIT ?"
    );
    Ok(c.prepare(&sql)?.query_map(params_from_iter(&args), items::item)?.collect::<Result<_, _>>()?)
}

/// What the account has of one episode.
#[derive(Debug, Clone, Copy)]
struct Episode {
    id: i64,
    started: Option<(i64, bool)>,
}

/// The episode to offer next: one in progress, else the first unwatched after the last watched, else the first.
fn next_episode(episodes: &[Episode]) -> Option<&Episode> {
    let mut last = None;
    for (n, e) in episodes.iter().enumerate() {
        match e.started {
            Some((position, false)) if position > 30_000 => return Some(e),
            Some((_, true)) => last = Some(n),
            _ => {}
        }
    }
    let from = last.map_or(0, |n| n + 1);
    let unwatched = |e: &&Episode| e.started.is_none_or(|(_, watched)| !watched);
    episodes[from..].iter().find(unwatched).or_else(|| if last.is_none() { episodes.first() } else { None })
}

fn next_up(c: &Connection, viewer: &Viewer, limit: u32) -> Result<Vec<Item>, Error> {
    let account = viewer.account.id;
    let (limits_sql, limit_args) = items::limits(viewer);
    // The shows the account started, the one it watched last first.
    let sql = format!(
        "SELECT {SHOW_OF}, max(pr.updated_at) FROM {FROM} JOIN progress pr ON pr.item_id = i.id
         WHERE pr.account_id = ? AND i.kind = 'episode' AND i.missing = 0 AND i.hidden = 0 AND ({limits_sql})
           AND ({SHOW_OF}) IS NOT NULL
         GROUP BY 1 HAVING max(pr.updated_at) > max(pr.put_off) ORDER BY 2 DESC, 1 LIMIT 100"
    );
    let mut args = vec![Value::Integer(account)];
    args.extend(limit_args.iter().cloned());
    let started: Vec<i64> =
        c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?;
    let sql = format!(
        "SELECT i.id, pr.position_ms, pr.watched FROM {FROM} LEFT JOIN progress pr ON pr.item_id = i.id AND pr.account_id = ?
         WHERE {WITHIN} AND ({SHOW_OF}) = ? AND i.kind = 'episode' AND i.missing = 0 AND i.hidden = 0 AND ({limits_sql})
         ORDER BY coalesce(p.number, 0), coalesce(i.number, 0), i.id"
    );
    let mut picks = Vec::new();
    for show in started {
        let mut args = vec![Value::Integer(account)];
        args.extend([show; 3].map(Value::Integer));
        args.extend(limit_args.iter().cloned());
        let episodes: Vec<Episode> = c
            .prepare_cached(&sql)?
            .query_map(params_from_iter(&args), |r| {
                let position: Option<i64> = r.get(1)?;
                let watched: Option<bool> = r.get(2)?;
                Ok(Episode { id: r.get(0)?, started: position.zip(watched) })
            })?
            .collect::<Result<_, _>>()?;
        // Finished shows have nothing next; one in progress is for Continue watching.
        if episodes.iter().all(|e| e.started.is_some_and(|(_, watched)| watched)) {
            continue;
        }
        if let Some(next) = next_episode(&episodes).filter(|n| n.started.is_none_or(|(position, _)| position <= 60_000))
        {
            picks.push(next.id);
            if picks.len() >= limit.clamp(1, 100) as usize {
                break;
            }
        }
    }
    picks.into_iter().map(|id| items::get(c, viewer, id)).collect()
}

// ---------------------------------------------------------------------------
// Recommendations
// ---------------------------------------------------------------------------

/// A number from 0 to 1 that depends only on the seed and the title (FNV-1a over both).
pub fn jitter(seed: i64, id: i64) -> f64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in seed.to_le_bytes().into_iter().chain(id.to_le_bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    (hash >> 11) as f64 / (1u64 << 53) as f64
}

/// A seed that changes each day for an account that has none of its own.
pub fn feed_seed(account: i64) -> i64 {
    account.wrapping_mul(1_000_003).wrapping_add(now() / 86_400)
}

fn recommend(c: &Connection, viewer: &Viewer, seed: i64, limit: usize) -> Result<(Vec<Item>, String), Error> {
    let account = viewer.account.id;
    let (limits_sql, limit_args) = items::limits(viewer);
    // What the account spends its time on: the genres of what it started or finished, as it may still see them.
    let sql = format!(
        "SELECT i.genres, p.genres, g.genres, pr.watched FROM {FROM} JOIN progress pr ON pr.item_id = i.id
         WHERE pr.account_id = ? AND i.hidden = 0 AND ({limits_sql}) ORDER BY pr.updated_at DESC LIMIT 400"
    );
    let mut args = vec![Value::Integer(account)];
    args.extend(limit_args.iter().cloned());
    let mut genres: HashMap<String, f64> = HashMap::new();
    let mut stmt = c.prepare(&sql)?;
    let mut rows = stmt.query(params_from_iter(&args))?;
    while let Some(row) = rows.next()? {
        let weight = if row.get::<_, bool>(3)? { 2.0 } else { 1.0 };
        for n in 0..3 {
            for genre in json_list(row.get(n)?) {
                *genres.entry(genre).or_insert(0.0) += weight;
            }
        }
    }
    if genres.is_empty() {
        return Ok((Vec::new(), String::new()));
    }
    // Films, videos and shows the account has not started, newest first. What it has started is read once: the titles
    // it has a place in, and what holds those (an episode's season and show). Asked title by title, that reads every
    // place for every title there is.
    let sql = format!(
        "SELECT {COLUMNS} FROM {FROM}
         WHERE i.kind IN ('movie', 'show', 'video') AND i.parent_id IS NULL AND i.missing = 0 AND i.hidden = 0
           AND ({limits_sql}) AND i.id NOT IN (SELECT item_id FROM item_links)
           AND i.id NOT IN (
             SELECT pr.item_id FROM progress pr WHERE pr.account_id = ?
             UNION SELECT e.parent_id FROM progress pr JOIN items e ON e.id = pr.item_id
               WHERE pr.account_id = ? AND e.parent_id IS NOT NULL
             UNION SELECT s.parent_id FROM progress pr JOIN items e ON e.id = pr.item_id
               JOIN items s ON s.id = e.parent_id WHERE pr.account_id = ? AND s.parent_id IS NOT NULL)
         ORDER BY i.added_at DESC, i.id DESC LIMIT 600"
    );
    // The account's id is named last in the text, after the limits.
    let mut args = limit_args;
    args.extend([account; 3].map(Value::Integer));
    let candidates: Vec<Item> =
        c.prepare(&sql)?.query_map(params_from_iter(&args), items::item)?.collect::<Result<_, _>>()?;
    let mut pool: Vec<(f64, Item)> = candidates
        .into_iter()
        .filter_map(|it| {
            let mut score = if it.genres.is_empty() {
                0.0
            } else {
                it.genres.iter().map(|g| genres.get(g).copied().unwrap_or(0.0)).sum::<f64>() / it.genres.len() as f64
            };
            score += it.rating.map_or(0.0, |r| r / 10.0) + jitter(seed, it.id);
            (score > 1.0).then_some((score, it))
        })
        .collect();
    pool.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.id.cmp(&b.1.id)));
    pool.truncate(limit);
    let mut counted: Vec<(String, i64)> = genres.into_iter().map(|(g, v)| (g, (v * 100.0) as i64)).collect();
    counted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let because = counted.into_iter().take(2).map(|(g, _)| g).collect::<Vec<_>>().join(" and ");
    Ok((pool.into_iter().map(|(_, i)| i).collect(), because))
}

// ---------------------------------------------------------------------------
// The For You feed
// ---------------------------------------------------------------------------

/// How long what someone did keeps its weight: tastes change.
const TASTE_HALF_LIFE: f64 = 45.0 * 24.0 * 3600.0;
const TASTE_LIKE: f64 = 3.0;
const TASTE_DISLIKE: f64 = -4.0;
const TASTE_COMMENT: f64 = 2.0;
const TASTE_COMPLETE: f64 = 1.0;
const TASTE_SKIP: f64 = -0.75;
/// The most videos one feed page weighs.
const MAX_FEED_CANDIDATES: i64 = 5000;

/// One thing an account did, and what it says about the video's tags and creator.
#[derive(Debug, Clone)]
pub(crate) struct TasteEvent {
    pub tags: Vec<String>,
    pub creator: i64,
    pub platform: String,
    pub weight: f64,
    pub at: i64,
}

/// What an account seems to like.
#[derive(Debug, Default)]
pub(crate) struct Taste {
    tags: HashMap<String, f64>,
    creators: HashMap<i64, f64>,
    platforms: HashMap<String, f64>,
}

pub(crate) fn build_taste(events: &[TasteEvent], now: i64) -> Taste {
    let mut t = Taste::default();
    for e in events {
        let age = (now - e.at).max(0) as f64;
        let w = e.weight * 0.5f64.powf(age / TASTE_HALF_LIFE);
        for tag in &e.tags {
            *t.tags.entry(tag.to_lowercase()).or_insert(0.0) += w;
        }
        if e.creator != 0 {
            *t.creators.entry(e.creator).or_insert(0.0) += w;
        }
        if !e.platform.is_empty() {
            *t.platforms.entry(e.platform.clone()).or_insert(0.0) += w * 0.2;
        }
    }
    t
}

/// One video the feed could offer.
#[derive(Debug, Clone, Default)]
pub(crate) struct Candidate {
    pub id: i64,
    pub creator: i64,
    pub creator_name: String,
    pub tags: Vec<String>,
    pub platform: String,
    pub added: i64,
    pub plays: i64,
    pub completes: i64,
    pub skips: i64,
    pub last_at: i64,
    pub reaction: i64,
}

#[derive(Debug, Clone)]
pub(crate) struct Ranked {
    pub candidate: Candidate,
    pub score: f64,
    pub reason: String,
}

/// Puts candidates in the order to show them. Videos the account disliked are left out; those already seen sink, so a
/// feed that has been watched to the end starts over rather than stopping.
pub(crate) fn rank_feed(candidates: Vec<Candidate>, taste: &Taste, seed: i64, now: i64) -> Vec<Ranked> {
    let mut out: Vec<Ranked> = Vec::with_capacity(candidates.len());
    for v in candidates {
        if v.reaction < 0 {
            continue;
        }
        let (mut best_tag, mut best_score, mut tag_score) = (String::new(), 0.0, 0.0);
        for tag in &v.tags {
            let w = taste.tags.get(&tag.to_lowercase()).copied().unwrap_or(0.0);
            tag_score += w;
            if w > best_score {
                (best_tag, best_score) = (tag.clone(), w);
            }
        }
        if !v.tags.is_empty() {
            // Many tags must not outweigh one good one.
            tag_score /= (v.tags.len() as f64).sqrt();
        }
        let creator_score = taste.creators.get(&v.creator).copied().unwrap_or(0.0) * 0.8;
        let age = (now - v.added) as f64;
        let fresh = if age >= 0.0 { 1.2 * 0.5f64.powf(age / (14.0 * 24.0 * 3600.0)) } else { 0.0 };
        let mut score = tag_score
            + creator_score
            + taste.platforms.get(&v.platform).copied().unwrap_or(0.0)
            + fresh
            + 1.5 * jitter(seed, v.id);
        if v.plays > 0 {
            // Seen already: sink by how recently, and by how it went.
            let recent = 0.5f64.powf((now - v.last_at) as f64 / (7.0 * 24.0 * 3600.0));
            score -= 3.0 + 4.0 * recent;
            if v.completes == 0 && v.skips > 0 {
                score -= 1.0;
            }
        }
        let reason = if v.plays == 0 && creator_score > 1.0 && creator_score >= best_score {
            format!("More from {}", v.creator_name)
        } else if v.plays == 0 && best_score > 0.5 {
            format!("Because you like #{best_tag}")
        } else if v.plays == 0 && fresh > 0.6 {
            "New on this server".to_owned()
        } else if v.plays > 0 {
            "Watch again".to_owned()
        } else {
            String::new()
        };
        out.push(Ranked { candidate: v, score, reason });
    }
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.candidate.id.cmp(&a.candidate.id)));
    diversify(out)
}

/// Keeps one creator from filling the screen: no creator shows three times in a row while someone else has a video
/// left.
fn diversify(list: Vec<Ranked>) -> Vec<Ranked> {
    let mut left: std::collections::VecDeque<Ranked> = list.into();
    let mut out: Vec<Ranked> = Vec::with_capacity(left.len());
    while !left.is_empty() {
        // The best one that doesn't make three of one creator in a row; when only such are left, the best of those.
        let run = match out.as_slice() {
            [.., a, b] if a.candidate.creator == b.candidate.creator => Some(b.candidate.creator),
            _ => None,
        };
        let at = left.iter().position(|v| Some(v.candidate.creator) != run).unwrap_or(0);
        out.extend(left.remove(at));
    }
    out
}

/// One video of the feed, and why it is there.
#[derive(Debug, Clone, PartialEq)]
pub struct FeedCard {
    /// The video.
    pub item: Item,
    /// Why, in a few words. Empty when there is nothing to say.
    pub reason: String,
}

/// One page of an account's feed.
#[derive(Debug, Clone, PartialEq)]
pub struct Feed {
    /// The videos.
    pub cards: Vec<FeedCard>,
    /// Whether there are more.
    pub more: bool,
}

fn taste_events(c: &Connection, account: i64) -> Result<Vec<TasteEvent>, Error> {
    let mut out = Vec::new();
    let mut add = |sql: &str, weigh: &dyn Fn(f64, f64) -> f64| -> Result<(), Error> {
        let mut stmt = c.prepare(sql)?;
        let mut rows = stmt.query([account])?;
        while let Some(r) = rows.next()? {
            let (tags, creator, platform, at, a, b): (Option<String>, i64, String, i64, f64, f64) =
                (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?);
            let weight = weigh(a, b);
            if weight != 0.0 {
                out.push(TasteEvent { tags: json_list(tags), creator, platform, weight, at });
            }
        }
        Ok(())
    };
    add(
        "SELECT i.tags, ci.creator_id, ci.platform, r.created_at, r.value, 0 FROM item_reactions r
         JOIN creator_items ci ON ci.item_id = r.item_id JOIN items i ON i.id = r.item_id
         WHERE r.account_id = ?1 ORDER BY r.created_at DESC LIMIT 1000",
        &|a, _| if a > 0.0 { TASTE_LIKE } else { TASTE_DISLIKE },
    )?;
    add(
        "SELECT i.tags, ci.creator_id, ci.platform, st.last_at, st.completes, st.skips FROM item_stats st
         JOIN creator_items ci ON ci.item_id = st.item_id JOIN items i ON i.id = st.item_id
         WHERE st.account_id = ?1 ORDER BY st.last_at DESC LIMIT 2000",
        &|completes, skips| completes * TASTE_COMPLETE + skips * TASTE_SKIP,
    )?;
    add(
        "SELECT i.tags, ci.creator_id, ci.platform, cm.created_at, 1, 0 FROM item_comments cm
         JOIN creator_items ci ON ci.item_id = cm.item_id JOIN items i ON i.id = cm.item_id
         WHERE cm.account_id = ?1 ORDER BY cm.created_at DESC LIMIT 500",
        &|_, _| TASTE_COMMENT,
    )?;
    Ok(out)
}

fn for_you(
    c: &Connection,
    viewer: &Viewer,
    library: i64,
    vertical: Option<bool>,
    limit: usize,
    offset: usize,
    seed: i64,
) -> Result<Feed, Error> {
    if !viewer.limits.allows_library(library) {
        return Err(Error::NotFound);
    }
    let account = viewer.account.id;
    let (limits_sql, limit_args) = items::limits(viewer);
    let mut args = vec![Value::Integer(account), Value::Integer(account), Value::Integer(library)];
    args.extend(limit_args);
    let mut extra = String::new();
    if let Some(vertical) = vertical {
        extra = " AND ci.vertical = ?".into();
        args.push(Value::Integer(i64::from(vertical)));
    }
    args.push(Value::Integer(MAX_FEED_CANDIDATES));
    let sql = format!(
        "SELECT i.id, ci.creator_id, cr.name, i.tags, ci.platform, i.added_at, coalesce(st.plays, 0),
           coalesce(st.completes, 0), coalesce(st.skips, 0), coalesce(st.last_at, 0), coalesce(r.value, 0)
         FROM {FROM} JOIN creator_items ci ON ci.item_id = i.id JOIN creators cr ON cr.id = ci.creator_id
           LEFT JOIN item_stats st ON st.item_id = i.id AND st.account_id = ?
           LEFT JOIN item_reactions r ON r.item_id = i.id AND r.account_id = ?
         WHERE i.library_id = ? AND i.missing = 0 AND i.hidden = 0 AND ({limits_sql}){extra}
         ORDER BY i.id DESC LIMIT ?"
    );
    let candidates: Vec<Candidate> = c
        .prepare(&sql)?
        .query_map(params_from_iter(&args), |r| {
            Ok(Candidate {
                id: r.get(0)?,
                creator: r.get(1)?,
                creator_name: r.get(2)?,
                tags: json_list(r.get(3)?),
                platform: r.get(4)?,
                added: r.get(5)?,
                plays: r.get(6)?,
                completes: r.get(7)?,
                skips: r.get(8)?,
                last_at: r.get(9)?,
                reaction: r.get(10)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    let at = now();
    let ranked = rank_feed(candidates, &build_taste(&taste_events(c, account)?, at), seed, at);
    let limit = if limit == 0 || limit > 50 { 12 } else { limit };
    let offset = offset.min(ranked.len());
    let end = (offset + limit).min(ranked.len());
    let mut cards = Vec::new();
    for r in &ranked[offset..end] {
        if let Ok(item) = items::get(c, viewer, r.candidate.id) {
            cards.push(FeedCard { item, reason: r.reason.clone() });
        }
    }
    Ok(Feed { cards, more: end < ranked.len() })
}

// ---------------------------------------------------------------------------
// Recent searches
// ---------------------------------------------------------------------------

fn recent(c: &Connection, account: i64) -> Result<Vec<String>, Error> {
    Ok(c.prepare_cached("SELECT query FROM recent_searches WHERE account_id = ?1 ORDER BY at DESC LIMIT 10")?
        .query_map([account], |r| r.get(0))?
        .collect::<Result<_, _>>()?)
}

// ---------------------------------------------------------------------------
// The library's side
// ---------------------------------------------------------------------------

impl Library {
    /// Keeps the viewer's like (1), dislike (-1) or neither (0) of a title they may see.
    pub async fn set_reaction(&self, viewer: &Viewer, item: i64, value: i64) -> Result<(), Error> {
        self.react(Some(viewer.clone()), viewer.account.id, item, value).await
    }

    /// The same for an account a module acts for. Whether it may see the title is asked before it comes here.
    pub async fn set_reaction_of(&self, account: i64, item: i64, value: i64) -> Result<(), Error> {
        self.react(None, account, item, value).await
    }

    async fn react(&self, viewer: Option<Viewer>, account: i64, item: i64, value: i64) -> Result<(), Error> {
        if !(-1..=1).contains(&value) {
            return Err(Error::invalid("value", "Value must be 1, 0 or -1."));
        }
        let changed = self
            .db
            .write(move |tx| {
                if let Some(viewer) = &viewer {
                    items::get(tx, viewer, item)?;
                }
                let sql = "SELECT value FROM item_reactions WHERE account_id = ?1 AND item_id = ?2";
                let old: Option<i64> = tx.query_row(sql, params![account, item], |r| r.get(0)).optional()?;
                if old.unwrap_or(0) == value {
                    return Ok::<_, Error>(false);
                }
                if value == 0 {
                    tx.execute(
                        "DELETE FROM item_reactions WHERE account_id = ?1 AND item_id = ?2",
                        params![account, item],
                    )?;
                } else {
                    tx.execute(
                        "INSERT INTO item_reactions (account_id, item_id, value, created_at) VALUES (?1, ?2, ?3, ?4)
                         ON CONFLICT (account_id, item_id) DO UPDATE SET value = excluded.value,
                           created_at = excluded.created_at",
                        params![account, item, value, now()],
                    )?;
                }
                Ok(true)
            })
            .await?;
        // Told once, and only when it is not what it was.
        if changed {
            self.emit(|| LibraryEvent::Reaction { item, account, value });
        }
        Ok(())
    }

    /// Counts one play of a title the viewer may see: its seconds (up to a day), and whether it was watched to the end
    /// or skipped. What the For You feed and the statistics learn from.
    pub async fn record_view(
        &self,
        viewer: &Viewer,
        item: i64,
        seconds: f64,
        completed: bool,
        skipped: bool,
    ) -> Result<(), Error> {
        let viewer = viewer.clone();
        let seconds = if seconds.is_finite() { seconds.clamp(0.0, 86_400.0) } else { 0.0 };
        self.db
            .write(move |tx| {
                items::get(tx, &viewer, item)?;
                tx.execute(
                    "INSERT INTO item_stats (account_id, item_id, plays, seconds, completes, skips, last_at)
                     VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6)
                     ON CONFLICT (account_id, item_id) DO UPDATE SET plays = plays + 1, seconds = seconds + excluded.seconds,
                       completes = completes + excluded.completes, skips = skips + excluded.skips,
                       last_at = excluded.last_at",
                    params![viewer.account.id, item, seconds, i64::from(completed), i64::from(skipped), now()],
                )?;
                log_play(tx, viewer.account.id, item, seconds)
            })
            .await
    }

    /// The most watched titles, shows or libraries. Only titles the viewer may see count. Everyone's time (`account`
    /// of `None`) is for an administrator.
    pub async fn most_watched(&self, viewer: &Viewer, query: WatchQuery) -> Result<Vec<WatchTotal>, Error> {
        if query.account.is_none() && !viewer.is_admin() {
            return Err(Error::NotFound);
        }
        let viewer = viewer.clone();
        self.db.read(move |c| most_watched(c, &viewer, &query)).await
    }

    /// The viewer's year in review: what they watched in a year (2000 to 3000), added up from their play log.
    pub async fn year_in_review(&self, viewer: &Viewer, year: i64) -> Result<YearReview, Error> {
        if !(2000..=3000).contains(&year) {
            return Err(Error::invalid("year", "That isn't a year."));
        }
        viewer.may(wms_core::Feature::Activity)?;
        let viewer = viewer.clone();
        self.db.read(move |c| review(c, &viewer, year)).await
    }

    /// Titles the viewer started and didn't finish, the latest first.
    pub async fn continue_watching(&self, viewer: &Viewer, limit: u32) -> Result<Vec<Item>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| continue_watching(c, &viewer, limit)).await
    }

    /// Takes a title out of what the viewer is part way through, and an episode's show out of what is next. Their places
    /// stay, and playing it again brings it back.
    pub async fn leave_continue_watching(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                let item = items::get(tx, &viewer, id)?;
                let account = viewer.account.id;
                let show: Option<i64> = match item.kind {
                    ItemKind::Show => Some(id),
                    ItemKind::Season => item.parent_id,
                    ItemKind::Episode => tx
                        .query_row(&format!("SELECT {SHOW_OF} FROM {FROM} WHERE i.id = ?1"), [id], |r| r.get(0))
                        .optional()?
                        .flatten(),
                    _ => None,
                };
                match show {
                    Some(show) => tx.execute(
                        &format!(
                            "UPDATE progress SET put_off = updated_at WHERE account_id = ?1 AND item_id IN
                             (SELECT i.id FROM {FROM} WHERE i.kind = 'episode' AND ({SHOW_OF}) = ?2
                                AND i.parent_id IN (SELECT ?2 UNION ALL SELECT k.id FROM items k WHERE k.parent_id = ?2))"
                        ),
                        params![account, show],
                    )?,
                    None => tx.execute(
                        "UPDATE progress SET put_off = updated_at WHERE account_id = ?1 AND item_id = ?2",
                        params![account, id],
                    )?,
                };
                Ok::<_, Error>(())
            })
            .await
    }

    /// The next episode of each show the viewer is part way through.
    pub async fn next_up(&self, viewer: &Viewer, limit: u32) -> Result<Vec<Item>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| next_up(c, &viewer, limit)).await
    }

    /// Films, videos and shows for the viewer to start, from the genres they spend their time on, and the genres that
    /// say why. Nothing leaves this server.
    pub async fn recommended(&self, viewer: &Viewer, limit: u32) -> Result<(Vec<Item>, String), Error> {
        let viewer = viewer.clone();
        let limit = if limit == 0 || limit > 50 { 20 } else { limit as usize };
        let seed = feed_seed(viewer.account.id);
        self.db.read(move |c| recommend(c, &viewer, seed, limit)).await
    }

    /// One page of a library's For You feed for the viewer. The same seed gives the same order, so pages follow on from
    /// each other; without one, the seed changes each day.
    pub async fn for_you(
        &self,
        viewer: &Viewer,
        library: i64,
        vertical: Option<bool>,
        limit: u32,
        offset: u32,
        seed: Option<i64>,
    ) -> Result<Feed, Error> {
        let viewer = viewer.clone();
        let seed = seed.unwrap_or_else(|| feed_seed(viewer.account.id));
        self.db.read(move |c| for_you(c, &viewer, library, vertical, limit as usize, offset as usize, seed)).await
    }

    /// Forgets what the viewer watched: their statistics and their daily record. Their places, likes and lists stay.
    pub async fn clear_watch_history(&self, viewer: &Viewer) -> Result<(), Error> {
        viewer.may(wms_core::Feature::Activity)?;
        let account = viewer.account.id;
        self.db.write(move |tx| crate::history::clear(tx, account)).await
    }

    /// What the viewer searched for lately, the newest first.
    pub async fn recent_searches(&self, viewer: &Viewer) -> Result<Vec<String>, Error> {
        let account = viewer.account.id;
        self.db.read(move |c| recent(c, account)).await
    }

    /// Keeps a search among the viewer's recent ones. Typing asks again every few letters, so a search that carries on
    /// from the newest one takes its place instead of adding to the list. Searches under two letters aren't kept.
    pub async fn note_search(&self, viewer: &Viewer, text: &str) -> Result<(), Error> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.chars().count() < 2 || text.len() > 100 {
            return Ok(());
        }
        let account = viewer.account.id;
        self.db
            .write(move |tx| {
                let lower = text.to_lowercase();
                if let Some(newest) = recent(tx, account)?.first().map(|n| n.to_lowercase()) {
                    if newest == lower {
                        return Ok(());
                    }
                    if lower.starts_with(&newest) || newest.starts_with(&lower) {
                        tx.execute(
                            "DELETE FROM recent_searches WHERE account_id = ?1 AND lower(query) = ?2",
                            params![account, newest],
                        )?;
                    }
                }
                tx.execute(
                    "DELETE FROM recent_searches WHERE account_id = ?1 AND lower(query) = ?2",
                    params![account, lower],
                )?;
                tx.execute(
                    "INSERT INTO recent_searches (account_id, query, at) VALUES (?1, ?2, MAX(?3,
                       COALESCE((SELECT MAX(at) + 1 FROM recent_searches WHERE account_id = ?1), 0)))",
                    params![account, text, now_ms()],
                )?;
                tx.execute(
                    "DELETE FROM recent_searches WHERE account_id = ?1 AND query NOT IN
                       (SELECT query FROM recent_searches WHERE account_id = ?1 ORDER BY at DESC LIMIT ?2)",
                    params![account, RECENT_KEPT as i64],
                )?;
                Ok(())
            })
            .await
    }

    /// Forgets the viewer's recent searches, or just one of them.
    pub async fn forget_searches(&self, viewer: &Viewer, only: Option<&str>) -> Result<(), Error> {
        let (account, only) = (viewer.account.id, only.map(str::to_owned));
        self.db
            .write(move |tx| {
                match only {
                    Some(q) => tx.execute(
                        "DELETE FROM recent_searches WHERE account_id = ?1 AND query = ?2",
                        params![account, q],
                    )?,
                    None => tx.execute("DELETE FROM recent_searches WHERE account_id = ?1", [account])?,
                };
                Ok(())
            })
            .await
    }
}

/// Adds time to an account's daily record.
pub(crate) fn log_play(c: &Connection, account: i64, item: i64, seconds: f64) -> Result<(), Error> {
    if seconds <= 0.0 {
        return Ok(());
    }
    c.execute(
        "INSERT INTO play_log (account_id, item_id, day, seconds) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (account_id, item_id, day) DO UPDATE SET seconds = seconds + excluded.seconds",
        params![account, item, today(), seconds],
    )?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn video(id: i64, creator: i64, tags: &[&str]) -> Candidate {
        Candidate {
            id,
            creator,
            creator_name: format!("Maker {creator}"),
            tags: tags.iter().map(|t| (*t).to_owned()).collect(),
            added: 1_000_000,
            ..Candidate::default()
        }
    }

    #[test]
    fn jitter_is_steady_and_in_range() {
        for id in 0..200 {
            let j = jitter(7, id);
            assert!((0.0..1.0).contains(&j));
            assert_eq!(j, jitter(7, id));
        }
        assert_ne!(jitter(7, 1), jitter(8, 1));
    }

    #[test]
    fn the_feed_order_is_steady_for_one_seed_and_leaves_out_dislikes() {
        let list = || (1..=30).map(|n| video(n, n % 4, &["kites"])).collect::<Vec<_>>();
        let mut with_dislike = list();
        with_dislike[4].reaction = -1;
        let now = 1_000_100;
        let a = rank_feed(with_dislike.clone(), &Taste::default(), 3, now);
        let b = rank_feed(with_dislike, &Taste::default(), 3, now);
        let ids = |r: &[Ranked]| r.iter().map(|v| v.candidate.id).collect::<Vec<_>>();
        assert_eq!(ids(&a), ids(&b));
        assert_eq!(a.len(), 29);
        assert!(!ids(&a).contains(&5));
        assert_ne!(ids(&a), ids(&rank_feed(list(), &Taste::default(), 4, now)), "another seed, another order");
    }

    #[test]
    fn liked_tags_rise_and_seen_videos_sink() {
        let now = 2_000_000;
        let taste = build_taste(
            &[TasteEvent {
                tags: vec!["Kites".into()],
                creator: 0,
                platform: String::new(),
                weight: TASTE_LIKE,
                at: now,
            }],
            now,
        );
        let mut seen = video(1, 1, &["kites"]);
        seen.plays = 1;
        seen.last_at = now;
        let fresh = video(2, 2, &["kites"]);
        let other = video(3, 3, &["boats"]);
        let order = rank_feed(vec![seen, other, fresh], &taste, 1, now);
        assert_eq!(order[0].candidate.id, 2);
        assert_eq!(order[0].reason, "Because you like #kites");
        assert_eq!(order.last().map(|v| v.candidate.id), Some(1));
        assert_eq!(order.last().map(|v| v.reason.as_str()), Some("Watch again"));
    }

    #[test]
    fn one_creator_does_not_fill_the_screen() {
        let now = 1_000_100;
        let mut list: Vec<Candidate> = (1..=4).map(|n| video(n, 1, &[])).collect();
        list.extend((5..=8).map(|n| video(n, 2, &[])));
        let order = rank_feed(list, &Taste::default(), 9, now);
        let creators: Vec<i64> = order.iter().map(|v| v.candidate.creator).collect();
        assert!(creators.windows(3).all(|w| !(w[0] == w[1] && w[1] == w[2])), "{creators:?}");
    }

    #[test]
    fn next_episode_follows_the_last_watched() {
        let ep = |id, started| Episode { id, started };
        let eps = [ep(1, Some((0, true))), ep(2, Some((0, true))), ep(3, None), ep(4, None)];
        assert_eq!(next_episode(&eps).map(|e| e.id), Some(3));
        let in_progress = [ep(1, Some((0, true))), ep(2, Some((40_000, false))), ep(3, None)];
        assert_eq!(next_episode(&in_progress).map(|e| e.id), Some(2));
        assert_eq!(next_episode(&[ep(1, None), ep(2, None)]).map(|e| e.id), Some(1));
        assert_eq!(next_episode(&[ep(1, Some((0, true)))]).map(|e| e.id), None);
    }

    #[test]
    fn days_are_numbered_the_way_the_log_writes_them() {
        let d = Date::new(2026, 12, 18).unwrap();
        assert_eq!(day_number(d), 20_261_218);
        assert_eq!(date_of(20_261_218), Some(d));
        assert_eq!(date_of(20_261_399), None);
    }
}
