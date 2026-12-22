// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The play queue: what is playing and what comes next, kept by the server. One belongs to each sign-in session and
//! goes with it. A device that signs in later starts from a copy of the queue the profile changed last. Every change
//! makes a new version, and a write has to name the version it was made from.
//!
//! Entries are limited by the viewer's limits when they are read, so a child's queue never shows or plays a title
//! outside them.

use std::collections::HashSet;

use wms_core::{Change, Viewer};
use wms_db::rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter, types::Value};

use crate::{Error, ItemKind, Library, collections, items, now};

/// The most entries a queue holds.
pub const MAX_ENTRIES: usize = 1000;
/// The most played entries a queue keeps behind the one that is playing.
pub const MAX_PLAYED: usize = 100;
/// How long a device counts down before it plays the next one on its own, as the clients have always had it.
const COUNTDOWN_SEC: u32 = 8;

/// What happens at the end of the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    /// It stops.
    #[default]
    Off,
    /// The same one plays again.
    One,
    /// It starts over.
    All,
}

impl Repeat {
    fn word(self) -> &'static str {
        match self {
            Repeat::Off => "off",
            Repeat::One => "one",
            Repeat::All => "all",
        }
    }

    fn from_word(word: &str) -> Repeat {
        match word {
            "one" => Repeat::One,
            "all" => Repeat::All,
            _ => Repeat::Off,
        }
    }
}

/// Which way to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// To the one after.
    Next,
    /// To the one before.
    Previous,
}

/// Where added titles go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Right after the one that is playing.
    Next,
    /// At the end.
    End,
}

/// What a queue is started from.
#[derive(Debug, Clone, PartialEq)]
pub enum Start {
    /// These titles (a show, season, artist or album stands for what it holds), and which of them plays first.
    Items {
        /// The titles.
        items: Vec<i64>,
        /// The index in `items` that plays first.
        start: Option<usize>,
        /// Whether to play them in a shuffled order.
        shuffle: bool,
    },
    /// The queue of another of this profile's sessions.
    Session(i64),
}

/// What [`Library::queue_play_all`] plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayAll {
    /// Everything in a music library.
    Library(i64),
    /// An album, an artist, or anything else that holds what plays.
    Title(i64),
    /// A collection or a playlist.
    List(i64),
}

/// One entry of a queue, as the viewer sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueEntry {
    /// Its number in the queue. The same title may be in a queue twice.
    pub entry_id: i64,
    /// The title.
    pub item_id: i64,
    /// Its name.
    pub title: String,
    /// The artist of a song, or the show and number of an episode.
    pub subtitle: Option<String>,
    /// A picture for it, as `getPicture` knows it.
    pub picture: Option<String>,
    /// What kind of title it is.
    pub kind: ItemKind,
    /// The module that said what it is, or described it.
    pub module: Option<String>,
    /// That module's own word for what it is.
    pub module_kind: Option<String>,
    /// Whether it has a picture to play, as against sound alone.
    pub has_video: bool,
    /// How long it plays, in milliseconds; 0 when that isn't known.
    pub runtime_ms: i64,
    /// Whether it has been played.
    pub played: bool,
}

/// A queue.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Queue {
    /// Changes by one with every change. 0 for a queue that was never used.
    pub version: i64,
    /// What plays, in order.
    pub items: Vec<QueueEntry>,
    /// The entry that is playing.
    pub current: Option<i64>,
    /// Whether the order is shuffled.
    pub shuffle: bool,
    /// What happens at the end.
    pub repeat: Repeat,
}

/// What another session of the profile is playing.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueCurrent {
    /// Its name.
    pub title: String,
    /// The artist, or the show and number.
    pub subtitle: Option<String>,
    /// A picture.
    pub picture: Option<String>,
}

/// Another session's queue, in short.
#[derive(Debug, Clone, PartialEq)]
pub struct OtherQueue {
    /// The session.
    pub session_id: i64,
    /// The device's name.
    pub device: String,
    /// What it is playing.
    pub current: Option<QueueCurrent>,
    /// When the queue last changed.
    pub updated_at: i64,
}

/// What `advance` did.
#[derive(Debug, Clone, PartialEq)]
pub enum Advance {
    /// Something else had moved the queue already, or the entry asked from isn't the one playing. Nothing changed.
    Unchanged(Queue),
    /// Moved: the queue, and the title that plays now.
    Moved(Queue, i64),
    /// At the end, with nothing to repeat.
    End,
}

/// Why the next one is the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// It is next in the queue.
    Queue,
    /// It is the next episode.
    Episode,
    /// It is the next song of the album.
    Album,
    /// It is the next in the collection that is being played through.
    Collection,
}

/// What plays after a title.
#[derive(Debug, Clone, PartialEq)]
pub struct NextUp {
    /// The queue entry, when it comes from the queue.
    pub entry_id: Option<i64>,
    /// The title.
    pub item_id: i64,
    /// Its name.
    pub title: String,
    /// The artist, or the show and number.
    pub subtitle: Option<String>,
    /// A picture.
    pub picture: Option<String>,
    /// What kind of title it is.
    pub kind: ItemKind,
    /// The module that said what it is, or described it.
    pub module: Option<String>,
    /// That module's own word for what it is.
    pub module_kind: Option<String>,
    /// Why this one.
    pub reason: Reason,
    /// Whether to go on to it without being asked.
    pub autoplay: bool,
    /// How many seconds to count down first.
    pub countdown_sec: u32,
}

// ---------------------------------------------------------------------------
// Stored state
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Entry {
    /// Negative until it is stored.
    id: i64,
    item: i64,
    played: bool,
    /// Where it was before shuffling.
    base: f64,
}

#[derive(Debug, Clone)]
struct State {
    session: i64,
    account: i64,
    version: i64,
    current: Option<i64>,
    shuffle: bool,
    repeat: Repeat,
    seed: i64,
    entries: Vec<Entry>,
    /// Whether a row for it is stored.
    stored: bool,
    fresh: i64,
}

impl State {
    fn empty(viewer: &Viewer) -> State {
        State {
            session: viewer.session,
            account: viewer.account.id,
            version: 0,
            current: None,
            shuffle: false,
            repeat: Repeat::Off,
            seed: 0,
            entries: Vec::new(),
            stored: false,
            fresh: 0,
        }
    }

    fn index_of(&self, entry: i64) -> Option<usize> {
        self.entries.iter().position(|e| e.id == entry)
    }

    /// A new, unstored entry's number.
    fn temporary(&mut self) -> i64 {
        self.fresh -= 1;
        self.fresh
    }

    /// Takes played entries beyond the most that are kept, the oldest first.
    fn prune(&mut self) {
        let played = self.entries.iter().filter(|e| e.played && Some(e.id) != self.current).count();
        let mut extra = played.saturating_sub(MAX_PLAYED);
        self.entries.retain(|e| {
            if extra > 0 && e.played && Some(e.id) != self.current {
                extra -= 1;
                false
            } else {
                true
            }
        });
    }

    /// After a change in an order that isn't shuffled, the order is the base.
    fn settle(&mut self) {
        if !self.shuffle {
            for (n, e) in self.entries.iter_mut().enumerate() {
                e.base = n as f64;
            }
        }
    }

    /// Puts entries after the one playing in a stable order that looks random.
    fn shuffle_tail(&mut self) {
        let from = self.current.and_then(|c| self.index_of(c)).map_or(0, |n| n + 1);
        let seed = self.seed;
        self.entries[from..].sort_by_key(|e| (rank(seed, e.id), e.id));
    }

    fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        if on {
            self.seed = now() ^ self.account.wrapping_mul(7919) ^ self.version;
            self.shuffle = true;
            self.shuffle_tail();
        } else {
            self.entries.sort_by(|a, b| a.base.total_cmp(&b.base).then(a.id.cmp(&b.id)));
            self.shuffle = false;
            self.settle();
        }
    }

    /// Adds entries. Where they go is after the one playing, or at the end.
    fn add(&mut self, items: &[i64], place: Place) -> Result<Vec<i64>, Error> {
        self.prune();
        if self.entries.len() + items.len() > MAX_ENTRIES {
            return Err(Error::Full);
        }
        let at = match place {
            Place::End => self.entries.len(),
            Place::Next => self.current.and_then(|c| self.index_of(c)).map_or(self.entries.len(), |n| n + 1),
        };
        // In a shuffled queue, what was before is the base order: new ones go in it after what they follow.
        let base_from = match place {
            Place::End => self.entries.iter().map(|e| e.base).fold(f64::NEG_INFINITY, f64::max),
            Place::Next if at == 0 => f64::NEG_INFINITY,
            Place::Next => self.entries[at - 1].base,
        };
        let base_to = self.entries.iter().map(|e| e.base).filter(|b| *b > base_from).fold(f64::INFINITY, f64::min);
        let mut ids = Vec::with_capacity(items.len());
        for (n, item) in items.iter().enumerate() {
            let id = self.temporary();
            let base = match (base_from.is_finite(), base_to.is_finite()) {
                (true, true) => base_from + (base_to - base_from) * (n as f64 + 1.0) / (items.len() as f64 + 1.0),
                (true, false) => base_from + n as f64 + 1.0,
                (false, true) => base_to - (items.len() - n) as f64,
                (false, false) => n as f64,
            };
            self.entries.insert(at + n, Entry { id, item: *item, played: false, base });
            ids.push(id);
        }
        if self.current.is_none() {
            self.current = ids.first().copied();
        }
        self.settle();
        Ok(ids)
    }
}

/// A number from an entry and a seed that has no order to it.
fn rank(seed: i64, id: i64) -> u64 {
    let mut x = (seed as u64) ^ (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn load(c: &Connection, session: i64) -> Result<Option<State>, Error> {
    let head = c
        .query_row(
            "SELECT account_id, version, current, shuffle, repeat, seed FROM queues WHERE session_id = ?1",
            [session],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, bool>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            },
        )
        .optional()?;
    let Some((account, version, current, shuffle, repeat, seed)) = head else { return Ok(None) };
    let mut stmt = c.prepare_cached(
        "SELECT id, item_id, played, base FROM queue_entries WHERE session_id = ?1 ORDER BY position",
    )?;
    let entries = stmt
        .query_map([session], |r| Ok(Entry { id: r.get(0)?, item: r.get(1)?, played: r.get(2)?, base: r.get(3)? }))?
        .collect::<Result<Vec<_>, _>>()?;
    let current = current.filter(|c| entries.iter().any(|e| e.id == *c));
    Ok(Some(State {
        session,
        account,
        version,
        current,
        shuffle,
        repeat: Repeat::from_word(&repeat),
        seed,
        entries,
        stored: true,
        fresh: 0,
    }))
}

/// The state of the viewer's own queue; for a session that has none, a copy of the profile's newest one, or nothing.
fn ensure(c: &Connection, viewer: &Viewer) -> Result<State, Error> {
    if let Some(state) = load(c, viewer.session)? {
        return Ok(state);
    }
    let newest: Option<i64> = c
        .query_row(
            "SELECT session_id FROM queues WHERE account_id = ?1 ORDER BY updated_at DESC, version DESC LIMIT 1",
            [viewer.account.id],
            |r| r.get(0),
        )
        .optional()?;
    let mut state = State::empty(viewer);
    if let Some(from) = newest.and_then(|s| load(c, s).transpose()).transpose()? {
        state = copy_of(&from, viewer);
        state.version = 0;
    }
    Ok(state)
}

/// What another queue holds, as a new queue's start.
fn copy_of(from: &State, viewer: &Viewer) -> State {
    let mut state = State::empty(viewer);
    state.shuffle = from.shuffle;
    state.repeat = from.repeat;
    state.seed = from.seed;
    for e in &from.entries {
        let id = state.temporary();
        if from.current == Some(e.id) {
            state.current = Some(id);
        }
        state.entries.push(Entry { id, item: e.item, played: e.played, base: e.base });
    }
    state
}

/// Writes a state, as a new version.
fn save(tx: &Connection, state: &mut State) -> Result<(), Error> {
    state.prune();
    state.version += 1;
    let stamp = now();
    let current = state.current.filter(|c| state.entries.iter().any(|e| e.id == *c));
    if state.stored {
        tx.execute(
            "UPDATE queues SET version = ?2, shuffle = ?3, repeat = ?4, seed = ?5, updated_at = ?6 WHERE session_id = ?1",
            params![state.session, state.version, state.shuffle, state.repeat.word(), state.seed, stamp],
        )?;
    } else {
        tx.execute(
            "INSERT INTO queues (session_id, account_id, version, shuffle, repeat, seed, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![state.session, state.account, state.version, state.shuffle, state.repeat.word(), state.seed, stamp],
        )?;
        state.stored = true;
    }
    let keep: HashSet<i64> = state.entries.iter().map(|e| e.id).filter(|id| *id > 0).collect();
    let stored: Vec<i64> = {
        let mut stmt = tx.prepare_cached("SELECT id FROM queue_entries WHERE session_id = ?1")?;
        stmt.query_map([state.session], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    for id in stored.into_iter().filter(|id| !keep.contains(id)) {
        tx.execute("DELETE FROM queue_entries WHERE id = ?1", [id])?;
    }
    let mut made = None;
    for (n, e) in state.entries.iter_mut().enumerate() {
        if e.id > 0 {
            tx.execute(
                "UPDATE queue_entries SET position = ?2, base = ?3, played = ?4 WHERE id = ?1",
                params![e.id, n as i64, e.base, e.played],
            )?;
        } else {
            tx.execute(
                "INSERT INTO queue_entries (session_id, item_id, position, base, played) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![state.session, e.item, n as i64, e.base, e.played],
            )?;
            let real = tx.last_insert_rowid();
            if current == Some(e.id) {
                made = Some(real);
            }
            e.id = real;
        }
    }
    state.current = made.or(current.filter(|c| *c > 0));
    tx.execute("UPDATE queues SET current = ?2 WHERE session_id = ?1", params![state.session, state.current])?;
    Ok(())
}

// ---------------------------------------------------------------------------
// How titles are shown
// ---------------------------------------------------------------------------

const PICTURES: &str = "(SELECT group_concat(role) FROM item_pictures x WHERE x.item_id = ";

/// What a queue shows of a title: the columns, over `items i LEFT JOIN items p ... LEFT JOIN items g`.
fn info_columns() -> String {
    format!(
        "i.id, i.title, i.kind, i.runtime_ms, i.number, p.id, p.kind, p.number, p.title, g.kind, g.title, {PICTURES}i.id), \
         {PICTURES}p.id), i.identified_by, json_extract(i.extra, '$.moduleKind')"
    )
}

#[derive(Debug, Clone)]
struct Info {
    item: i64,
    title: String,
    kind: ItemKind,
    runtime_ms: i64,
    subtitle: Option<String>,
    picture: Option<String>,
    module: Option<String>,
    module_kind: Option<String>,
}

impl Info {
    fn has_video(&self) -> bool {
        matches!(self.kind, ItemKind::Movie | ItemKind::Episode | ItemKind::Video | ItemKind::Extra)
    }

    fn current(self) -> QueueCurrent {
        QueueCurrent { title: self.title, subtitle: self.subtitle, picture: self.picture }
    }
}

fn info(r: &Row<'_>, at: usize) -> wms_db::rusqlite::Result<Info> {
    let word: String = r.get(at + 2)?;
    let kind = ItemKind::from_word(&word).unwrap_or(ItemKind::Video);
    let number: Option<i64> = r.get(at + 4)?;
    let parent: Option<i64> = r.get(at + 5)?;
    let parent_kind: Option<String> = r.get(at + 6)?;
    let parent_number: Option<i64> = r.get(at + 7)?;
    let parent_title: Option<String> = r.get(at + 8)?;
    let grand_kind: Option<String> = r.get(at + 9)?;
    let grand_title: Option<String> = r.get(at + 10)?;
    let own: Option<String> = r.get(at + 11)?;
    let held: Option<String> = r.get(at + 12)?;
    let item: i64 = r.get(at)?;
    let subtitle = match kind {
        ItemKind::Track => match (grand_kind.as_deref(), parent_kind.as_deref()) {
            (Some("artist"), _) => grand_title,
            (_, Some("artist")) => parent_title,
            _ => parent_title,
        },
        ItemKind::Episode => {
            let numbered = |season: Option<i64>| match (season, number) {
                (Some(s), Some(e)) => Some(format!("S{s}E{e}")),
                (None, Some(e)) => Some(format!("E{e}")),
                _ => None,
            };
            let (show, season) = match parent_kind.as_deref() {
                Some("season") => (grand_title, parent_number),
                _ => (parent_title, None),
            };
            match (show, numbered(season)) {
                (Some(show), Some(n)) => Some(format!("{show} \u{b7} {n}")),
                (Some(show), None) => Some(show),
                (None, n) => n,
            }
        }
        _ => None,
    };
    let roles = |text: &Option<String>| -> Vec<String> {
        text.as_deref().map(|t| t.split(',').map(str::to_owned).collect()).unwrap_or_default()
    };
    let pick = |id: i64, roles: &[String], order: &[&str]| {
        order.iter().find(|w| roles.iter().any(|r| r == **w)).map(|w| format!("{id}-{w}"))
    };
    let (own_roles, held_roles) = (roles(&own), roles(&held));
    let order: &[&str] = if matches!(kind, ItemKind::Episode | ItemKind::Video) {
        &["thumbnail", "poster", "cover"]
    } else {
        &["poster", "cover", "thumbnail"]
    };
    let picture =
        pick(item, &own_roles, order).or_else(|| parent.and_then(|p| pick(p, &held_roles, &["poster", "cover"])));
    Ok(Info {
        item,
        title: r.get(at + 1)?,
        kind,
        runtime_ms: r.get::<_, Option<i64>>(at + 3)?.unwrap_or(0),
        subtitle,
        picture,
        module: r.get(at + 13)?,
        module_kind: r.get(at + 14)?,
    })
}

/// One title as a queue shows it, if the viewer may see it.
fn describe(c: &Connection, viewer: &Viewer, item: i64) -> Result<Option<Info>, Error> {
    let (limits_sql, limit_args) = items::limits(viewer);
    let sql = format!(
        "SELECT {} FROM {} WHERE i.id = ? AND i.missing = 0 AND i.hidden = 0 AND ({limits_sql})",
        info_columns(),
        items::FROM
    );
    let mut args = vec![Value::Integer(item)];
    args.extend(limit_args);
    Ok(c.prepare(&sql)?.query_row(params_from_iter(&args), |r| info(r, 0)).optional()?)
}

/// The entries of a stored queue that the viewer may see, in order.
fn visible_entries(c: &Connection, viewer: &Viewer, session: i64) -> Result<Vec<QueueEntry>, Error> {
    let (limits_sql, limit_args) = items::limits(viewer);
    let sql = format!(
        "SELECT e.id, e.played, {} FROM queue_entries e JOIN items i ON i.id = e.item_id \
         LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items g ON g.id = p.parent_id \
         WHERE e.session_id = ? AND i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) ORDER BY e.position",
        info_columns()
    );
    let mut args = vec![Value::Integer(session)];
    args.extend(limit_args);
    let rows = c
        .prepare(&sql)?
        .query_map(params_from_iter(&args), |r| {
            let (entry, played): (i64, bool) = (r.get(0)?, r.get(1)?);
            Ok((entry, played, info(r, 2)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .map(|(entry_id, played, i)| QueueEntry {
            entry_id,
            item_id: i.item,
            has_video: i.has_video(),
            title: i.title,
            subtitle: i.subtitle,
            picture: i.picture,
            kind: i.kind,
            module: i.module,
            module_kind: i.module_kind,
            runtime_ms: i.runtime_ms,
            played,
        })
        .collect())
}

/// A stored queue as the viewer sees it.
fn view(c: &Connection, viewer: &Viewer, state: &State) -> Result<Queue, Error> {
    let items = if state.stored { visible_entries(c, viewer, state.session)? } else { Vec::new() };
    let current = state.current.filter(|id| items.iter().any(|e| e.entry_id == *id));
    Ok(Queue { version: state.version, items, current, shuffle: state.shuffle, repeat: state.repeat })
}

/// Titles to queue for these: a playable title stands for itself, and a show, season, artist or album for what it
/// holds, in order. What the viewer may not see, or what is missing, is left out. Where each one starts is told too.
fn expand(c: &Connection, viewer: &Viewer, wanted: &[i64]) -> Result<(Vec<i64>, Vec<usize>), Error> {
    let (limits_sql, limit_args) = items::limits(viewer);
    let one = format!(
        "SELECT i.kind FROM {} WHERE i.id = ? AND i.missing = 0 AND i.hidden = 0 AND ({limits_sql})",
        items::FROM
    );
    let kids = format!(
        "SELECT i.id, i.kind FROM {} WHERE i.parent_id = ? AND i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) \
         ORDER BY i.number, i.sort_title, i.id",
        items::FROM
    );
    struct Sql<'a> {
        one: &'a str,
        kids: &'a str,
        args: &'a [Value],
    }
    fn walk(
        c: &Connection,
        sql: &Sql<'_>,
        id: i64,
        kind: Option<String>,
        depth: u8,
        out: &mut Vec<i64>,
    ) -> Result<(), Error> {
        let (one, kids, args) = (sql.one, sql.kids, sql.args);
        if out.len() > MAX_ENTRIES {
            return Ok(());
        }
        let kind = match kind {
            Some(k) => k,
            None => {
                let mut with = vec![Value::Integer(id)];
                with.extend_from_slice(args);
                match c.prepare_cached(one)?.query_row(params_from_iter(&with), |r| r.get::<_, String>(0)).optional()? {
                    Some(k) => k,
                    None => return Ok(()),
                }
            }
        };
        match kind.as_str() {
            "movie" | "episode" | "video" | "track" => out.push(id),
            "show" | "season" | "artist" | "album" if depth < 3 => {
                let mut with = vec![Value::Integer(id)];
                with.extend_from_slice(args);
                let found = c
                    .prepare_cached(kids)?
                    .query_map(params_from_iter(&with), |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
                    .collect::<Result<Vec<_>, _>>()?;
                for (child, kind) in found {
                    walk(c, sql, child, Some(kind), depth + 1, out)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    let sql = Sql { one: &one, kids: &kids, args: &limit_args };
    let mut out = Vec::new();
    let mut starts = Vec::with_capacity(wanted.len());
    for id in wanted {
        starts.push(out.len());
        walk(c, &sql, *id, None, 0, &mut out)?;
    }
    Ok((out, starts))
}

/// The artists, and the albums and songs of none, of a music library the viewer may see: in their order, or mixed up.
fn top_of(c: &Connection, viewer: &Viewer, library: i64, shuffle: bool) -> Result<Vec<i64>, Error> {
    let music: Option<bool> =
        c.query_row("SELECT kind = 'music' FROM libraries WHERE id = ?1", [library], |r| r.get(0)).optional()?;
    if music != Some(true) {
        return Err(Error::NotFound);
    }
    let (limits_sql, limit_args) = items::limits(viewer);
    let sql = format!(
        "SELECT i.id FROM {} WHERE i.library_id = ? AND i.parent_id IS NULL AND i.missing = 0 AND i.hidden = 0 \
         AND ({limits_sql}) ORDER BY CASE WHEN ? THEN random() ELSE 0 END, i.sort_title, i.id",
        items::FROM
    );
    let mut args = vec![Value::Integer(library)];
    args.extend(limit_args);
    args.push(Value::Integer(shuffle.into()));
    let found: Vec<i64> =
        c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(found)
}

// ---------------------------------------------------------------------------
// The library's calls
// ---------------------------------------------------------------------------

impl Library {
    /// The viewer's queue. A session with none yet starts as a copy of the one the profile changed last.
    pub async fn queue(&self, viewer: &Viewer) -> Result<Queue, Error> {
        let who = viewer.clone();
        let viewer = viewer.clone();
        let seen = {
            let viewer = viewer.clone();
            self.db
                .read(move |c| match load(c, viewer.session)? {
                    Some(state) => Ok::<_, Error>(Some(view(c, &viewer, &state)?)),
                    None => Ok(None),
                })
                .await?
        };
        if let Some(queue) = seen {
            return Ok(queue);
        }
        let made = self
            .db
            .write(move |tx| {
                let mut state = ensure(tx, &viewer)?;
                // Nothing to copy: there is no queue to make yet.
                if state.entries.is_empty() {
                    return Ok::<_, Error>((view(tx, &viewer, &state)?, false));
                }
                save(tx, &mut state)?;
                Ok((view(tx, &viewer, &state)?, true))
            })
            .await?;
        if made.1 {
            self.core.tell(Change::Queue { account: who.account.id, version: made.0.version });
        }
        Ok(made.0)
    }

    /// What the profile's other sessions are playing, the newest change first.
    pub async fn queues(&self, viewer: &Viewer) -> Result<Vec<OtherQueue>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let found = c
                    .prepare(
                        "SELECT q.session_id, s.device, q.current, q.updated_at FROM queues q
                         JOIN sessions s ON s.id = q.session_id
                         WHERE q.account_id = ?1 AND q.session_id <> ?2 AND s.expires_at > ?3
                         ORDER BY q.updated_at DESC, q.session_id DESC",
                    )?
                    .query_map(params![viewer.account.id, viewer.session, now()], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, Option<i64>>(2)?,
                            r.get::<_, i64>(3)?,
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                let mut out = Vec::with_capacity(found.len());
                for (session_id, device, current, updated_at) in found {
                    let playing = match current {
                        Some(entry) => c
                            .query_row("SELECT item_id FROM queue_entries WHERE id = ?1", [entry], |r| {
                                r.get::<_, i64>(0)
                            })
                            .optional()?
                            .map(|item| describe(c, &viewer, item))
                            .transpose()?
                            .flatten()
                            .map(Info::current),
                        None => None,
                    };
                    out.push(OtherQueue { session_id, device, current: playing, updated_at });
                }
                Ok(out)
            })
            .await
    }

    /// Starts the queue over, from titles or from another session's queue.
    pub async fn queue_start(&self, viewer: &Viewer, if_match: i64, start: Start) -> Result<Queue, Error> {
        self.edit(viewer, Some(if_match), move |c, viewer, state| {
            match start {
                Start::Session(from) => {
                    let found = load(c, from)?.filter(|s| s.account == viewer.account.id).ok_or(Error::NotFound)?;
                    let copied = copy_of(&found, viewer);
                    state.entries = copied.entries;
                    state.current = copied.current;
                    state.shuffle = copied.shuffle;
                    state.repeat = copied.repeat;
                    state.seed = copied.seed;
                    state.fresh = copied.fresh;
                }
                Start::Items { items, start, shuffle } => {
                    let (ids, starts) = expand(c, viewer, &items)?;
                    if ids.len() > MAX_ENTRIES {
                        return Err(Error::Full);
                    }
                    let first = match start {
                        Some(n) => {
                            *starts.get(n).ok_or_else(|| Error::invalid("start", "There is no title at that index."))?
                        }
                        None => 0,
                    };
                    state.entries.clear();
                    state.current = None;
                    state.shuffle = false;
                    state.fresh = 0;
                    state.add(&ids, Place::End)?;
                    state.current = state.entries.get(first).map(|e| e.id);
                    if shuffle && !state.entries.is_empty() {
                        // The one that starts plays first, and the others follow in a shuffled order.
                        let at = first.min(state.entries.len() - 1);
                        let chosen = state.entries.remove(at);
                        state.entries.insert(0, chosen);
                        state.set_shuffle(true);
                    }
                }
            }
            Ok(((), true))
        })
        .await
        .map(|(q, ())| q)
    }

    /// Puts everything of `what` that the viewer may open and play in place of the queue, up to what a queue holds, and
    /// makes the first the one playing. With nothing to play it is an error and the queue stays as it was.
    pub async fn queue_play_all(&self, viewer: &Viewer, what: PlayAll, shuffle: bool) -> Result<Queue, Error> {
        self.edit(viewer, None, move |c, viewer, state| {
            let wanted = match what {
                PlayAll::Library(id) => top_of(c, viewer, id, shuffle)?,
                PlayAll::Title(id) => vec![id],
                PlayAll::List(id) => collections::all_titles(c, viewer, id)?,
            };
            let (mut ids, _) = expand(c, viewer, &wanted)?;
            ids.truncate(MAX_ENTRIES);
            if ids.is_empty() {
                return Err(Error::Conflict("There is nothing here to play.".to_owned()));
            }
            state.entries.clear();
            state.current = None;
            state.shuffle = false;
            state.fresh = 0;
            state.add(&ids, Place::End)?;
            if shuffle {
                // None has started, so all of them are mixed.
                state.current = None;
                state.set_shuffle(true);
                state.current = state.entries.first().map(|e| e.id);
            }
            Ok(((), true))
        })
        .await
        .map(|(q, ())| q)
    }

    /// Adds titles, to play next or at the end.
    pub async fn queue_add(
        &self,
        viewer: &Viewer,
        if_match: i64,
        items: Vec<i64>,
        place: Place,
    ) -> Result<Queue, Error> {
        self.edit(viewer, Some(if_match), move |c, viewer, state| {
            let (ids, _) = expand(c, viewer, &items)?;
            state.add(&ids, place)?;
            Ok(((), true))
        })
        .await
        .map(|(q, ())| q)
    }

    /// Takes an entry out. When it was the one playing, the one after it plays.
    pub async fn queue_remove(&self, viewer: &Viewer, if_match: i64, entry: i64) -> Result<Queue, Error> {
        self.edit(viewer, Some(if_match), move |_, _, state| {
            let at = state.index_of(entry).ok_or(Error::NotFound)?;
            state.entries.remove(at);
            if state.current == Some(entry) {
                state.current = state
                    .entries
                    .get(at)
                    .or_else(|| at.checked_sub(1).and_then(|n| state.entries.get(n)))
                    .map(|e| e.id);
            }
            state.settle();
            Ok(((), true))
        })
        .await
        .map(|(q, ())| q)
    }

    /// Moves an entry to a place in the order.
    pub async fn queue_move(&self, viewer: &Viewer, if_match: i64, entry: i64, index: usize) -> Result<Queue, Error> {
        self.edit(viewer, Some(if_match), move |_, _, state| {
            let at = state.index_of(entry).ok_or(Error::NotFound)?;
            let moved = state.entries.remove(at);
            state.entries.insert(index.min(state.entries.len()), moved);
            state.settle();
            Ok(((), true))
        })
        .await
        .map(|(q, ())| q)
    }

    /// Makes an entry the one that is playing.
    pub async fn queue_play(&self, viewer: &Viewer, if_match: i64, entry: i64) -> Result<Queue, Error> {
        self.edit(viewer, Some(if_match), move |_, _, state| {
            let at = state.index_of(entry).ok_or(Error::NotFound)?;
            if let Some(old) = state.current.and_then(|c| state.index_of(c)) {
                state.entries[old].played = true;
            }
            state.entries[at].played = false;
            state.current = Some(entry);
            Ok(((), true))
        })
        .await
        .map(|(q, ())| q)
    }

    /// Turns shuffling on or off, and says what happens at the end.
    pub async fn queue_set(
        &self,
        viewer: &Viewer,
        if_match: i64,
        shuffle: Option<bool>,
        repeat: Option<Repeat>,
    ) -> Result<Queue, Error> {
        self.edit(viewer, Some(if_match), move |_, _, state| {
            if let Some(on) = shuffle {
                state.set_shuffle(on);
            }
            if let Some(repeat) = repeat {
                state.repeat = repeat;
            }
            Ok(((), true))
        })
        .await
        .map(|(q, ())| q)
    }

    /// Goes to the next or the previous entry, if `from` is still the one that is playing. At the end with repeat off
    /// there is nothing to go to. `if_match`, when given, must be the version the caller has.
    pub async fn queue_advance(
        &self,
        viewer: &Viewer,
        if_match: Option<i64>,
        direction: Direction,
        from: i64,
    ) -> Result<Advance, Error> {
        let (queue, how) = self
            .edit(viewer, if_match, move |c, viewer, state| {
                let seen: Vec<i64> =
                    visible_entries(c, viewer, state.session)?.into_iter().map(|e| e.entry_id).collect();
                let here = state.current.filter(|c| *c == from).and_then(|c| seen.iter().position(|e| *e == c));
                let Some(here) = here else { return Ok((None, false)) };
                let target = match direction {
                    Direction::Next => match state.repeat {
                        Repeat::One => Some(seen[here]),
                        _ if here + 1 < seen.len() => Some(seen[here + 1]),
                        Repeat::All => Some(seen[0]),
                        Repeat::Off => None,
                    },
                    Direction::Previous => match here {
                        0 if state.repeat == Repeat::All => seen.last().copied(),
                        0 => Some(seen[0]),
                        n => Some(seen[n - 1]),
                    },
                };
                let Some(target) = target else { return Ok((Some(None), false)) };
                let wrapped = direction == Direction::Next && state.repeat == Repeat::All && here + 1 == seen.len();
                if wrapped {
                    for e in &mut state.entries {
                        e.played = false;
                    }
                }
                if target != from || state.repeat != Repeat::One {
                    if direction == Direction::Next
                        && !wrapped
                        && let Some(old) = state.index_of(from)
                    {
                        state.entries[old].played = true;
                    }
                    if let Some(new) = state.index_of(target) {
                        state.entries[new].played = false;
                    }
                }
                state.current = Some(target);
                let item = state.entries[state.index_of(target).unwrap_or(0)].item;
                Ok((Some(Some(item)), target != from))
            })
            .await?;
        Ok(match how {
            None => Advance::Unchanged(queue),
            Some(None) => Advance::End,
            Some(Some(item)) => Advance::Moved(queue, item),
        })
    }

    /// What plays after `item`, and why. The queue first; then, when a collection is being played through, its next
    /// title; then the next episode or the next song of the album.
    pub async fn next_for(
        &self,
        viewer: &Viewer,
        session: i64,
        item: i64,
        collection: Option<i64>,
    ) -> Result<Option<NextUp>, Error> {
        let viewer = viewer.clone();
        let from_queue = {
            let viewer = viewer.clone();
            self.db
                .read(move |c| {
                    let Some(state) = load(c, session)?.filter(|s| s.account == viewer.account.id) else {
                        return Ok(None);
                    };
                    let seen = visible_entries(c, &viewer, session)?;
                    let here = state
                        .current
                        .and_then(|cur| seen.iter().position(|e| e.entry_id == cur && e.item_id == item))
                        .or_else(|| seen.iter().position(|e| e.item_id == item));
                    let Some(here) = here else { return Ok(None) };
                    let next = match state.repeat {
                        Repeat::One => seen.get(here),
                        _ => seen.get(here + 1).or_else(|| (state.repeat == Repeat::All).then(|| &seen[0])),
                    };
                    Ok::<_, Error>(next.map(|e| (e.entry_id, e.item_id)))
                })
                .await?
        };
        if let Some((entry, next)) = from_queue {
            return self.up_next(&viewer, next, Some(entry), Reason::Queue).await;
        }
        if let Some(list) = collection
            && let Some(next) = self.next_in_collection(&viewer, list, item).await?
        {
            return self.up_next(&viewer, next, None, Reason::Collection).await;
        }
        let after = {
            let viewer = viewer.clone();
            self.db.read(move |c| next_sibling(c, &viewer, item)).await?
        };
        match after {
            Some((next, reason)) => self.up_next(&viewer, next, None, reason).await,
            None => Ok(None),
        }
    }

    async fn up_next(
        &self,
        viewer: &Viewer,
        item: i64,
        entry: Option<i64>,
        reason: Reason,
    ) -> Result<Option<NextUp>, Error> {
        let viewer = viewer.clone();
        let found = self.db.read(move |c| describe(c, &viewer, item)).await?;
        Ok(found.map(|i| NextUp {
            entry_id: entry,
            item_id: i.item,
            title: i.title,
            subtitle: i.subtitle,
            picture: i.picture,
            kind: i.kind,
            module: i.module,
            module_kind: i.module_kind,
            reason,
            // Everything goes on by itself unless the profile says no; songs follow one another with no count.
            autoplay: true,
            countdown_sec: if matches!(i.kind, ItemKind::Track) { 0 } else { COUNTDOWN_SEC },
        }))
    }

    /// The common way of a change: look at the version, change, store, tell.
    async fn edit<T, F>(&self, viewer: &Viewer, if_match: Option<i64>, change: F) -> Result<(Queue, T), Error>
    where
        T: Send + 'static,
        F: FnOnce(&Connection, &Viewer, &mut State) -> Result<(T, bool), Error> + Send + 'static,
    {
        let who = viewer.clone();
        let (queue, value, changed) = self
            .db
            .write(move |tx| {
                let mut state = ensure(tx, &who)?;
                // A session's first change starts from the copy it was given, which counts as version 0 here.
                if let Some(wanted) = if_match
                    && wanted != state.version
                {
                    return Err(Error::Stale(Box::new(view(tx, &who, &state)?)));
                }
                let (value, changed) = change(tx, &who, &mut state)?;
                if changed {
                    save(tx, &mut state)?;
                }
                Ok((view(tx, &who, &state)?, value, changed))
            })
            .await?;
        if changed {
            self.core.tell(Change::Queue { account: viewer.account.id, version: queue.version });
        }
        Ok((queue, value))
    }
}

/// The title after this one in what holds it: an episode's next, over to the next season; a song's next on its album.
fn next_sibling(c: &Connection, viewer: &Viewer, item: i64) -> Result<Option<(i64, Reason)>, Error> {
    let (limits_sql, limit_args) = items::limits(viewer);
    let own: Option<(String, Option<i64>)> = c
        .query_row("SELECT kind, parent_id FROM items WHERE id = ?1", [item], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((kind, Some(parent))) = own else { return Ok(None) };
    let (reason, wanted) = match kind.as_str() {
        "episode" => (Reason::Episode, "episode"),
        "track" => (Reason::Album, "track"),
        _ => return Ok(None),
    };
    let sql = format!(
        "SELECT i.id FROM {} WHERE i.parent_id = ? AND i.kind = ? AND i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) \
         ORDER BY i.number, i.sort_title, i.id",
        items::FROM
    );
    let siblings = |c: &Connection, parent: i64| -> Result<Vec<i64>, Error> {
        let mut args = vec![Value::Integer(parent), Value::Text(wanted.to_owned())];
        args.extend(limit_args.iter().cloned());
        Ok(c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?)
    };
    // The title itself may be one the viewer can't list (it is what plays now), so it is found by its place.
    let (number, sort): (Option<i64>, String) =
        c.query_row("SELECT number, sort_title FROM items WHERE id = ?1", [item], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let order = |id: i64| -> Result<(Option<i64>, String, i64), Error> {
        Ok(c.query_row("SELECT number, sort_title, id FROM items WHERE id = ?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?)
    };
    let me = (number, sort, item);
    for id in siblings(c, parent)? {
        if order(id)? > me {
            return Ok(Some((id, reason)));
        }
    }
    if kind == "episode" {
        // Over to the first episode of a later season.
        let up: Option<(String, Option<i64>)> = c
            .query_row("SELECT kind, parent_id FROM items WHERE id = ?1", [parent], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        if let Some((up_kind, Some(show))) = up
            && up_kind == "season"
        {
            {
                let (n, s): (Option<i64>, String) =
                    c.query_row("SELECT number, sort_title FROM items WHERE id = ?1", [parent], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })?;
                let seasons_sql = format!(
                    "SELECT i.id FROM {} WHERE i.parent_id = ? AND i.kind = 'season' AND i.missing = 0 AND i.hidden = 0 \
                     AND ({limits_sql}) ORDER BY i.number, i.sort_title, i.id",
                    items::FROM
                );
                let mut args = vec![Value::Integer(show)];
                args.extend(limit_args.iter().cloned());
                let seasons: Vec<i64> = c
                    .prepare(&seasons_sql)?
                    .query_map(params_from_iter(&args), |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                for season in seasons {
                    if order(season)? > (n, s.clone(), parent)
                        && let Some(first) = siblings(c, season)?.first()
                    {
                        return Ok(Some((*first, Reason::Episode)));
                    }
                }
            }
        }
    }
    Ok(None)
}
