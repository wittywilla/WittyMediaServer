// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looks for what a file told among the titles here, takes it in, and takes it back again.
//!
//! What is here wins. A title nobody here started gets what the file says. For one that somebody did start:
//!
//! * watched stays watched, and the number of times becomes the larger of the two;
//! * the place in it, and whether it was watched, change only when the file's was later;
//! * a like or a dislike given here stays;
//! * a day already in the record stays as it is.
//!
//! So nothing here gets older or is lost, and the same file taken in twice adds nothing.
//!
//! Every row that is added or changed is noted with what it was and what it became. Taking an import back puts each row
//! back only while it still is what the import made it: what somebody did since stays.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use super::{Brought, Mark, Thing, end_of};
use crate::activity::day_number;
use crate::collections::MAX_PER_ACCOUNT;
use crate::history_file::{BY_NAME, found, seen_by};
use crate::{Error, Library};

/// Which of a file's titles are here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BroughtMatches {
    /// The names of those that are.
    pub found: Vec<String>,
    /// The names of those that aren't, or that could be more than one title here.
    pub missing: Vec<String>,
}

/// What to take in, and for whom.
#[derive(Debug, Clone, Default)]
pub struct TakeIn {
    /// The account each person's things go to, by their places in the file. `None`: they stay behind.
    pub accounts: Vec<Option<i64>>,
    /// The accounts that were made for it, so that taking it back removes them.
    pub made: Vec<i64>,
    /// What was watched, and when.
    pub watched: bool,
    /// Where they stopped.
    pub positions: bool,
    /// What they rated or liked.
    pub ratings: bool,
    /// Their lists, and everybody's.
    pub lists: bool,
}

/// How many of each came in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BroughtCounts {
    /// Titles that are watched now, or were watched more often than was known here.
    pub watched: i64,
    /// Places in titles.
    pub positions: i64,
    /// Likes and dislikes.
    pub ratings: i64,
    /// Lists that were made.
    pub lists: i64,
    /// Titles put into lists.
    pub listed: i64,
    /// Accounts that were made.
    pub accounts: i64,
    /// What was here already, or was newer here, and stayed as it was.
    pub kept: i64,
    /// Lists there was no room for.
    pub lists_left: i64,
}

impl BroughtCounts {
    fn nothing(&self) -> bool {
        self.watched + self.positions + self.ratings + self.lists + self.listed + self.accounts == 0
    }
}

/// Something that was taken in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroughtRun {
    /// Its number.
    pub id: i64,
    /// When, in seconds since 1970.
    pub at: i64,
    /// Which kind of file it came from.
    pub source: String,
    /// How many of each came in.
    pub counts: BroughtCounts,
    /// When it was taken back.
    pub undone_at: Option<i64>,
}

/// What came of taking an import back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Undone {
    /// How many things were put back or removed.
    pub removed: i64,
    /// How many stayed, because somebody changed them since.
    pub kept: i64,
    /// Whose things changed.
    pub accounts: Vec<i64>,
    /// Accounts the import made that nobody used since, for the caller to remove.
    pub unused: Vec<i64>,
}

/// A row of `progress`: the place, the length, watched, how often and when. Kept as JSON in the notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Seen(i64, Option<i64>, bool, i64, i64);

/// What the row becomes, or `None` when the file has nothing newer.
fn merged(here: Option<&Seen>, m: &Mark, runtime: Option<i64>, take: &TakeIn, now: i64) -> Option<Seen> {
    let watched = take.watched && m.watched;
    let place = if take.positions && !m.watched { m.position_ms } else { 0 };
    let place = runtime.map_or(place, |r| place.min(r));
    // One without a date counts as older than anything here.
    let at = m.at.unwrap_or(0).clamp(0, now);
    if !watched && place <= 0 {
        return None;
    }
    let plays = if take.watched { m.plays } else { 0 };
    let Some(here) = here else { return Some(Seen(place, runtime, watched, plays, at)) };
    let mut new = here.clone();
    new.3 = new.3.max(plays);
    // Being part way through it again there doesn't make it unwatched here.
    if at > here.4 && (watched || !here.2) {
        (new.0, new.2, new.4) = (place, watched, at);
    }
    (new != *here).then_some(new)
}

/// A title's name as a person would tell it.
fn named(t: &Thing) -> String {
    let k = &t.told;
    let number = |n: Option<i64>| n.map_or_else(|| "?".to_owned(), |n| n.to_string());
    match (&k.show, &k.artist, k.year) {
        (Some(show), ..) => format!("{show} · {} × {} · {}", number(k.season), number(k.number), k.title),
        (None, Some(artist), _) => format!("{artist} · {}", k.title),
        (None, None, Some(year)) => format!("{} ({year})", k.title),
        _ => k.title.clone(),
    }
}

/// The titles here that each of the file's is. By its numbers and names first; else by its folder and file name, which
/// are only compared. One that could be several different titles is none of them.
fn matches(c: &Connection, viewer: &Viewer, things: &[Thing]) -> Result<Vec<Vec<i64>>, Error> {
    let by_told = found(c, viewer, things.iter().map(|t| &t.told))?;
    let sure = |(sure, ids): (u8, Vec<i64>)| if sure >= BY_NAME && ids.len() > 1 { Vec::new() } else { ids };
    let mut all: Vec<Vec<i64>> = by_told.into_iter().map(sure).collect();
    let mut wanted: HashMap<&str, Vec<usize>> = HashMap::new();
    for (at, thing) in things.iter().enumerate().filter(|(at, _)| all[*at].is_empty()) {
        if let Some(file) = &thing.file {
            wanted.entry(file).or_default().push(at);
        }
    }
    if wanted.is_empty() {
        return Ok(all);
    }
    let (seen, args) = seen_by(viewer);
    let sql = format!(
        "SELECT i.id, f.path FROM {} JOIN media_files f ON f.item_id = i.id WHERE f.missing = 0 AND {seen}",
        crate::items::FROM
    );
    let mut here: HashMap<&str, Option<i64>> = HashMap::new();
    let mut query = c.prepare(&sql)?;
    let mut rows = query.query(params_from_iter(args))?;
    while let Some(r) = rows.next()? {
        let Some((file, _)) = end_of(&r.get::<_, String>(1)?).and_then(|e| wanted.get_key_value(e.as_str())) else {
            continue;
        };
        let id: i64 = r.get(0)?;
        // Two titles with files of the same name are told apart by nothing here.
        here.entry(file).and_modify(|was| *was = was.filter(|w| *w == id)).or_insert(Some(id));
    }
    for (file, id) in here {
        for at in wanted.get(file).into_iter().flatten() {
            all[*at].extend(id);
        }
    }
    Ok(all)
}

/// Notes a change. A second one to the same row keeps what it was at first.
struct Notes<'a> {
    tx: &'a Connection,
    run: i64,
}

impl Notes<'_> {
    fn add(&self, kind: &str, row: (i64, i64, i64), was: Option<String>, made: &str) -> Result<(), Error> {
        self.tx
            .prepare_cached(
                "INSERT INTO brought_changes (brought_id, kind, account_id, item_id, extra, was, made)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (brought_id, kind, account_id, item_id, extra) DO UPDATE SET made = excluded.made",
            )?
            .execute(params![self.run, kind, row.0, row.1, row.2, was, made])?;
        Ok(())
    }
}

fn progress_of(c: &Connection, account: i64, item: i64) -> Result<Option<Seen>, Error> {
    let sql = "SELECT position_ms, runtime_ms, watched, play_count, updated_at FROM progress WHERE account_id = ?1 AND item_id = ?2";
    let read = |r: &wms_db::rusqlite::Row<'_>| Ok(Seen(r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?));
    Ok(c.prepare_cached(sql)?.query_row([account, item], read).optional()?)
}

fn set_progress(c: &Connection, account: i64, item: i64, s: &Seen) -> Result<(), Error> {
    c.prepare_cached(
        "INSERT INTO progress (account_id, item_id, position_ms, runtime_ms, watched, play_count, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT (account_id, item_id) DO UPDATE SET
           position_ms = excluded.position_ms, runtime_ms = excluded.runtime_ms, watched = excluded.watched,
           play_count = excluded.play_count, updated_at = excluded.updated_at",
    )?
    .execute(params![account, item, s.0, s.1, s.2, s.3, s.4])?;
    Ok(())
}

fn as_json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

/// Takes one person's mark on one title in.
fn put(
    notes: &Notes<'_>,
    account: i64,
    item: i64,
    m: &Mark,
    take: &TakeIn,
    now: i64,
    n: &mut BroughtCounts,
) -> Result<(), Error> {
    let tx = notes.tx;
    let runtime: Option<i64> =
        tx.prepare_cached("SELECT runtime_ms FROM items WHERE id = ?1")?.query_row([item], |r| r.get(0))?;
    let here = progress_of(tx, account, item)?;
    match merged(here.as_ref(), m, runtime, take, now) {
        Some(new) => {
            set_progress(tx, account, item, &new)?;
            notes.add("progress", (account, item, 0), here.as_ref().map(as_json), &as_json(&new))?;
            if new.2 { n.watched += 1 } else { n.positions += 1 }
        }
        None if here.is_some() => n.kept += 1,
        None => {}
    }
    let reaction = if take.ratings { m.reaction() } else { 0 };
    if reaction != 0 {
        let put = tx
            .prepare_cached(
                "INSERT OR IGNORE INTO item_reactions (account_id, item_id, value, created_at) VALUES (?1, ?2, ?3, ?4)",
            )?
            .execute(params![account, item, reaction, now])?;
        if put > 0 {
            notes.add("reaction", (account, item, 0), None, &reaction.to_string())?;
            n.ratings += 1;
        } else {
            n.kept += 1;
        }
    }
    // The days it was watched, for the record of what was watched when. How long isn't told, so it is the title's length.
    let seconds = runtime.map_or(0.0, |r| (r as f64 / 1000.0).min(86_400.0));
    if take.watched && m.watched && seconds > 0.0 {
        let once = m.at.into_iter().filter(|_| m.times.is_empty());
        for time in m.times.iter().copied().chain(once) {
            let Ok(at) = jiff::Timestamp::from_second(time) else { continue };
            let day = day_number(at.to_zoned_datetime(jiff::tz::TimeZone::system()).date());
            let put = tx
                .prepare_cached(
                    "INSERT OR IGNORE INTO play_log (account_id, item_id, day, seconds) VALUES (?1, ?2, ?3, ?4)",
                )?
                .execute(params![account, item, day, seconds])?;
            if put > 0 {
                notes.add("day", (account, item, day), None, &as_json(&seconds))?;
            }
        }
    }
    Ok(())
}

/// Puts titles into a list, and notes those that weren't in it.
fn fill(
    notes: &Notes<'_>,
    account: i64,
    list: i64,
    items: &[i64],
    now: i64,
    n: &mut BroughtCounts,
) -> Result<(), Error> {
    for item in items {
        let put = notes
            .tx
            .prepare_cached(
                "INSERT OR IGNORE INTO collection_items (collection_id, item_id, added_at) VALUES (?1, ?2, ?3)",
            )?
            .execute([list, *item, now])?;
        if put > 0 {
            notes.add("listed", (account, *item, list), None, &now.to_string())?;
            n.listed += 1;
        }
    }
    Ok(())
}

fn put_list(
    notes: &Notes<'_>,
    owner: i64,
    shared: bool,
    name: &str,
    items: &[i64],
    now: i64,
    n: &mut BroughtCounts,
) -> Result<(), Error> {
    let tx = notes.tx;
    let there: Option<i64> = tx
        .query_row(
            "SELECT id FROM collections WHERE owner_id = ?1 AND name = ?2 AND kind = 'manual' AND system = '' AND shared = ?3
             ORDER BY id LIMIT 1",
            params![owner, name, shared],
            |r| r.get(0),
        )
        .optional()?;
    let list = match there {
        Some(id) => id,
        None => {
            let many: i64 =
                tx.query_row("SELECT count(*) FROM collections WHERE owner_id = ?1 AND system = ''", [owner], |r| {
                    r.get(0)
                })?;
            if many >= MAX_PER_ACCOUNT {
                n.lists_left += 1;
                return Ok(());
            }
            tx.execute(
                "INSERT INTO collections (owner_id, name, kind, shared, created_at, updated_at)
                 VALUES (?1, ?2, 'manual', ?3, ?4, ?4)",
                params![owner, name, shared, now],
            )?;
            let id = tx.last_insert_rowid();
            notes.add("list", (owner, 0, id), None, name)?;
            n.lists += 1;
            id
        }
    };
    fill(notes, owner, list, items, now, n)
}

/// Takes in what was read, for titles that have been found already: `here` has each title's places here, and `me` is
/// the administrator who asks, whose everybody's lists become.
pub(super) fn take_in_found(
    tx: &Connection,
    me: i64,
    b: &Brought,
    take: &TakeIn,
    here: &[Vec<i64>],
) -> Result<BroughtCounts, Error> {
    let now = crate::now();
    let known = |id: i64| tx.query_row("SELECT 1 FROM accounts WHERE id = ?1", [id], |_| Ok(())).optional();
    for account in take.accounts.iter().flatten() {
        known(*account)?.ok_or(Error::NotFound)?;
    }
    tx.execute("INSERT INTO brought (at, by_id, source) VALUES (?1, ?2, ?3)", params![now, me, b.source.word()])?;
    let notes = Notes { tx, run: tx.last_insert_rowid() };
    let mut n = BroughtCounts { accounts: take.made.len() as i64, ..BroughtCounts::default() };
    for account in &take.made {
        notes.add("account", (*account, 0, 0), None, "")?;
    }
    let account = |person: usize| take.accounts.get(person).copied().flatten();
    let mut later: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for (person, thing, m) in &b.marks {
        let Some(account) = account(*person) else { continue };
        for item in &here[*thing] {
            put(&notes, account, *item, m, take, now, &mut n)?;
            if m.later {
                later.entry(account).or_default().push(*item);
            }
        }
    }
    if take.lists {
        for (account, items) in later {
            let list = crate::collections::watch_later(tx, account)?;
            fill(&notes, account, list, &items, now, &mut n)?;
        }
        for list in &b.lists {
            let items: Vec<i64> = list.things.iter().flat_map(|t| here[*t].iter().copied()).collect();
            let owner = list.person.map_or(Some(me), account);
            let Some(owner) = owner.filter(|_| !items.is_empty()) else { continue };
            put_list(&notes, owner, list.person.is_none(), &list.name, &items, now, &mut n)?;
        }
    }
    if n.nothing() {
        // Nothing to take back.
        tx.execute("DELETE FROM brought WHERE id = ?1", [notes.run])?;
    } else {
        tx.execute("UPDATE brought SET counts = ?2 WHERE id = ?1", params![notes.run, as_json(&n)])?;
    }
    Ok(n)
}

fn take_in(tx: &Connection, viewer: &Viewer, b: &Brought, take: &TakeIn) -> Result<BroughtCounts, Error> {
    let here = matches(tx, viewer, &b.things)?;
    take_in_found(tx, viewer.account.id, b, take, &here)
}

struct Change {
    kind: String,
    account: i64,
    item: i64,
    extra: i64,
    was: Option<String>,
    made: String,
}

/// Puts one row back, when it still is what the import made it.
fn put_back(tx: &Connection, c: &Change) -> Result<bool, Error> {
    let (account, item) = (c.account, c.item);
    Ok(match c.kind.as_str() {
        "progress" => {
            let made: Option<Seen> = serde_json::from_str(&c.made).ok();
            if made.is_none() || progress_of(tx, account, item)? != made {
                return Ok(false);
            }
            match c.was.as_deref().map(serde_json::from_str::<Seen>) {
                Some(Ok(was)) => set_progress(tx, account, item, &was)?,
                Some(Err(_)) => return Ok(false),
                None => {
                    tx.execute("DELETE FROM progress WHERE account_id = ?1 AND item_id = ?2", [account, item])?;
                }
            }
            true
        }
        "reaction" => {
            let sql = "DELETE FROM item_reactions WHERE account_id = ?1 AND item_id = ?2 AND value = ?3";
            tx.execute(sql, params![account, item, c.made.parse::<i64>().unwrap_or(0)])? > 0
        }
        "day" => {
            let made: f64 = c.made.parse().unwrap_or(0.0);
            let row = "account_id = ?1 AND item_id = ?2 AND day = ?3";
            let gone = format!("DELETE FROM play_log WHERE {row} AND abs(seconds - ?4) < 0.001");
            // What was watched here on the same day since stays.
            let less = format!("UPDATE play_log SET seconds = seconds - ?4 WHERE {row} AND seconds > ?4");
            tx.execute(&gone, params![account, item, c.extra, made])? > 0
                || tx.execute(&less, params![account, item, c.extra, made])? > 0
        }
        "listed" => {
            let sql = "DELETE FROM collection_items WHERE collection_id = ?1 AND item_id = ?2 AND added_at = ?3";
            tx.execute(sql, [c.extra, item, c.made.parse().unwrap_or(0)])? > 0
        }
        // One that somebody renamed, described or put a title in is theirs now.
        "list" => {
            let sql = "DELETE FROM collections WHERE id = ?1 AND name = ?2 AND description = '' AND system = ''
                       AND NOT EXISTS (SELECT 1 FROM collection_items WHERE collection_id = ?1)";
            tx.execute(sql, params![c.extra, c.made])? > 0
        }
        _ => false,
    })
}

fn take_back(tx: &Connection, id: i64) -> Result<Undone, Error> {
    let undone: Option<Option<i64>> =
        tx.query_row("SELECT undone_at FROM brought WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    if undone.ok_or(Error::NotFound)?.is_some() {
        return Err(Error::Conflict("This was taken back already.".into()));
    }
    // The titles in a list go before the list.
    let changes = tx
        .prepare(
            "SELECT kind, account_id, item_id, extra, was, made FROM brought_changes WHERE brought_id = ?1
             ORDER BY kind = 'account', kind = 'list'",
        )?
        .query_map([id], |r| {
            Ok(Change {
                kind: r.get(0)?,
                account: r.get(1)?,
                item: r.get(2)?,
                extra: r.get(3)?,
                was: r.get(4)?,
                made: r.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut done = Undone::default();
    for c in &changes {
        if !done.accounts.contains(&c.account) {
            done.accounts.push(c.account);
        }
        if c.kind == "account" {
            // Nobody signed in with it, and nothing of its own is left.
            let used = "SELECT EXISTS (SELECT 1 FROM sessions WHERE account_id = ?1)
                OR EXISTS (SELECT 1 FROM progress WHERE account_id = ?1)
                OR EXISTS (SELECT 1 FROM item_reactions WHERE account_id = ?1)
                OR EXISTS (SELECT 1 FROM play_log WHERE account_id = ?1)
                OR EXISTS (SELECT 1 FROM collections WHERE owner_id = ?1 AND system = '')
                OR EXISTS (SELECT 1 FROM collection_items x JOIN collections l ON l.id = x.collection_id WHERE l.owner_id = ?1)";
            if tx.query_row(used, [c.account], |r| r.get::<_, bool>(0))? {
                done.kept += 1;
            } else {
                done.unused.push(c.account);
            }
            continue;
        }
        if put_back(tx, c)? {
            done.removed += 1
        } else {
            done.kept += 1
        }
        // An import after this one that changed the same row goes back to what was there before this one.
        tx.prepare_cached(
            "UPDATE brought_changes SET was = ?5 WHERE kind = ?1 AND account_id = ?2 AND item_id = ?3 AND extra = ?4
               AND brought_id > ?6 AND was = ?7",
        )?
        .execute(params![c.kind, c.account, c.item, c.extra, c.was, id, c.made])?;
    }
    tx.execute("DELETE FROM brought_changes WHERE brought_id = ?1", [id])?;
    tx.execute("UPDATE brought SET undone_at = ?2 WHERE id = ?1", [id, crate::now()])?;
    Ok(done)
}

impl Library {
    /// Which of a file's titles are here, among those the viewer may see. For an administrator.
    pub async fn match_brought(&self, viewer: &Viewer, brought: Arc<Brought>) -> Result<BroughtMatches, Error> {
        admin(viewer)?;
        let viewer = viewer.clone();
        let read = move |c: &Connection| {
            let mut came = BroughtMatches::default();
            for (thing, ids) in brought.things.iter().zip(matches(c, &viewer, &brought.things)?) {
                let list = if ids.is_empty() { &mut came.missing } else { &mut came.found };
                list.push(named(thing));
            }
            Ok::<_, Error>(came)
        };
        self.db.read(read).await
    }

    /// Takes a file's things in, all of them or none. For an administrator who has confirmed their password.
    pub async fn take_brought(
        &self,
        viewer: &Viewer,
        brought: Arc<Brought>,
        take: TakeIn,
    ) -> Result<BroughtCounts, Error> {
        admin(viewer)?;
        viewer.confirmed()?;
        let (viewer, by) = (viewer.clone(), viewer.account.id);
        let counts = self.db.write(move |tx| take_in(tx, &viewer, &brought, &take)).await?;
        tracing::info!(by, watched = counts.watched, positions = counts.positions, "things were brought over");
        Ok(counts)
    }

    /// Everything that was brought over, the latest first.
    pub async fn brought_runs(&self, viewer: &Viewer) -> Result<Vec<BroughtRun>, Error> {
        admin(viewer)?;
        let read = |c: &Connection| {
            let sql = "SELECT id, at, source, counts, undone_at FROM brought ORDER BY id DESC LIMIT 50";
            let each = |r: &wms_db::rusqlite::Row<'_>| {
                Ok(BroughtRun {
                    id: r.get(0)?,
                    at: r.get(1)?,
                    source: r.get(2)?,
                    counts: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
                    undone_at: r.get(4)?,
                })
            };
            Ok::<_, Error>(c.prepare(sql)?.query_map([], each)?.collect::<Result<_, _>>()?)
        };
        self.db.read(read).await
    }

    /// Takes one import back. The accounts nobody used are named for the caller to remove. For an administrator who has
    /// confirmed their password.
    pub async fn undo_brought(&self, viewer: &Viewer, id: i64) -> Result<Undone, Error> {
        admin(viewer)?;
        viewer.confirmed()?;
        let done = self.db.write(move |tx| take_back(tx, id)).await?;
        tracing::info!(by = viewer.account.id, removed = done.removed, kept = done.kept, "an import was taken back");
        Ok(done)
    }
}

fn admin(viewer: &Viewer) -> Result<(), Error> {
    if viewer.is_admin() {
        Ok(())
    } else {
        Err(wms_core::Error::NotAllowed("Only an administrator can do this.").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: TakeIn =
        TakeIn { accounts: Vec::new(), made: Vec::new(), watched: true, positions: true, ratings: true, lists: true };

    fn mark(watched: bool, plays: i64, position_ms: i64, at: i64) -> Mark {
        Mark { watched, plays, position_ms, at: (at > 0).then_some(at), ..Mark::default() }
    }

    #[test]
    fn what_is_here_never_gets_older() {
        let merge = |here: Option<Seen>, m: Mark| merged(here.as_ref(), &m, Some(1000), &ALL, 100);
        // Nobody started it.
        assert_eq!(merge(None, mark(true, 2, 0, 50)), Some(Seen(0, Some(1000), true, 2, 50)));
        assert_eq!(merge(None, mark(false, 0, 5000, 0)), Some(Seen(1000, Some(1000), false, 0, 0)));
        assert_eq!(merge(None, mark(false, 3, 0, 50)), None);
        // Watched here, whatever the file says of a place in it.
        let watched = || Some(Seen(0, Some(1000), true, 1, 60));
        assert_eq!(merge(watched(), mark(false, 0, 500, 90)), None);
        assert_eq!(merge(watched(), mark(true, 4, 0, 50)), Some(Seen(0, Some(1000), true, 4, 60)));
        assert_eq!(merge(watched(), mark(true, 1, 0, 60)), None);
        // Part way through here.
        let started = || Some(Seen(300, Some(1000), false, 0, 60));
        assert_eq!(merge(started(), mark(false, 0, 500, 50)), None);
        assert_eq!(merge(started(), mark(false, 0, 500, 0)), None);
        assert_eq!(merge(started(), mark(false, 0, 500, 70)), Some(Seen(500, Some(1000), false, 0, 70)));
        assert_eq!(merge(started(), mark(true, 1, 0, 70)), Some(Seen(0, Some(1000), true, 1, 70)));
        // A date in the future is now.
        assert_eq!(merge(None, mark(true, 1, 0, 5000)), Some(Seen(0, Some(1000), true, 1, 100)));
    }

    #[test]
    fn only_what_was_asked_for_is_taken() {
        let places = TakeIn { watched: false, ..ALL };
        assert_eq!(merged(None, &mark(true, 2, 0, 50), None, &places, 100), None);
        let watched = TakeIn { positions: false, ..ALL };
        assert_eq!(merged(None, &mark(false, 0, 500, 50), None, &watched, 100), None);
    }
}
