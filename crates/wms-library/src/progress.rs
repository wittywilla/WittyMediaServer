// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where each account got to, and what it has watched.

use wms_core::{Core, Viewer, Watching};
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Error, Library, items, items::ItemKind};

/// Past this share of a title, it counts as watched (0.9's rule).
pub const WATCHED_SHARE: f64 = 0.92;

/// The most that playing on between two saves counts as time watched: devices save every 10 seconds.
pub(crate) const MOST_BETWEEN_MS: i64 = 120_000;

/// A start less than this far in begins from the start instead (LIB2-017).
pub const RESUME_FLOOR_MS: i64 = 60_000;

/// Where an account got to in a title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// Where it stopped.
    pub position_ms: i64,
    /// Whether it's watched.
    pub watched: bool,
    /// How many times it was watched to the end.
    pub play_count: i64,
    /// When it last changed.
    pub updated_at: i64,
}

/// Whether a position counts as watched.
pub fn counts_as_watched(position_ms: i64, runtime_ms: Option<i64>) -> bool {
    runtime_ms.is_some_and(|r| r > 0 && position_ms as f64 / r as f64 > WATCHED_SHARE)
}

/// Where to start: a saved place under a minute in, or in the watched tail, starts from the beginning.
pub fn resume_at(saved: Option<Progress>, runtime_ms: Option<i64>) -> i64 {
    match saved {
        Some(p) if !p.watched && p.position_ms >= RESUME_FLOOR_MS && !counts_as_watched(p.position_ms, runtime_ms) => {
            p.position_ms
        }
        _ => 0,
    }
}

pub(crate) fn read(c: &Connection, account: i64, item: i64) -> Result<Option<Progress>, Error> {
    // The copies of one title share the main one's.
    let sql = "SELECT position_ms, watched, play_count, updated_at FROM progress WHERE account_id = ?1
               AND item_id = coalesce((SELECT main_id FROM item_links WHERE item_id = ?2 AND link = 'version'), ?2)";
    Ok(c.prepare_cached(sql)?
        .query_row([account, item], |r| {
            Ok(Progress { position_ms: r.get(0)?, watched: r.get(1)?, play_count: r.get(2)?, updated_at: r.get(3)? })
        })
        .optional()?)
}

/// The title a copy's place and watched mark are kept on: its main one, else itself.
pub(crate) fn main_of(c: &Connection, item: i64) -> Result<i64, Error> {
    let sql = "SELECT coalesce((SELECT main_id FROM item_links WHERE item_id = ?1 AND link = 'version'), ?1)";
    Ok(c.prepare_cached(sql)?.query_row([item], |r| r.get(0))?)
}

/// What a device says when it saves progress.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProgressInput {
    /// Where it is.
    pub position_ms: i64,
    /// Set to mark the title by hand.
    pub watched: Option<bool>,
    /// When the device made this note, in Unix seconds, for one sent later. Left out, it is now.
    pub made_at: Option<i64>,
}

fn write(
    tx: &Connection,
    core: &Core,
    viewer: &Viewer,
    item_id: i64,
    input: ProgressInput,
    now: i64,
) -> Result<Progress, Error> {
    let item = items::get(tx, viewer, item_id)?;
    // A book's or comic's place is the reader's own count (the chapter and how far into it, or the page, in
    // thousandths), kept the same way.
    let keeps_a_place = |kind: ItemKind| kind.playable() || kind.readable();
    if !keeps_a_place(item.kind) {
        // A show or an album is marked by marking what it holds.
        let watched = input.watched.ok_or_else(|| Error::invalid("watched", "Only whole titles can be marked."))?;
        let mut children = vec![item.id];
        let mut i = 0;
        while i < children.len() && children.len() < 100_000 {
            let mut s = tx.prepare_cached("SELECT id FROM items WHERE parent_id = ?1 AND missing = 0")?;
            let more: Vec<i64> = s.query_map([children[i]], |r| r.get(0))?.collect::<Result<_, _>>()?;
            children.extend(more);
            i += 1;
        }
        for child in children.into_iter().skip(1) {
            let child_item = items::get(tx, viewer, child);
            if matches!(child_item, Ok(ref c) if keeps_a_place(c.kind)) {
                let mark = ProgressInput { position_ms: 0, watched: Some(watched), made_at: input.made_at };
                write(tx, core, viewer, child, mark, now)?;
            }
        }
        return Ok(Progress { position_ms: 0, watched, play_count: 0, updated_at: now });
    }
    // A note a device kept while it was away says when it was made: what is kept from after that stands. A time still
    // to come is taken as now.
    let made = input.made_at.map_or(now, |at| at.min(now));
    let before = read(tx, viewer.account.id, item.id)?;
    if let Some(kept) = before.filter(|kept| input.made_at.is_some() && kept.updated_at > made) {
        return Ok(kept);
    }
    // A mark made by hand holds for each of a disc's titles too.
    if let Some(mark) = input.watched {
        tx.execute(
            "UPDATE disc_titles SET seen = ?3, position_ms = 0 WHERE account_id = ?1 AND item_id = ?2",
            params![viewer.account.id, item.id, mark],
        )?;
    }
    // Kept on the main title when this is a copy of it. The place and the length are those of what is playing.
    let kept = main_of(tx, item.id)?;
    let before = read(tx, viewer.account.id, kept)?;
    let position = input.position_ms.max(0).min(item.runtime_ms.unwrap_or(i64::MAX));
    let watched = input.watched.unwrap_or_else(|| counts_as_watched(position, item.runtime_ms));
    let was_watched = before.is_some_and(|b| b.watched);
    let play_count = before.map_or(0, |b| b.play_count) + i64::from(watched && !was_watched);
    // Playing on from the last place counts as time watched. A jump (a seek, or a device that was away) doesn't.
    // A place in a book isn't a time, so turning its pages adds none.
    if let (None, Some(b)) = (input.watched, before.filter(|b| !b.watched && item.kind.playable())) {
        let moved = position - b.position_ms;
        if moved > 0 && moved <= MOST_BETWEEN_MS {
            crate::activity::log_play(tx, viewer.account.id, kept, moved as f64 / 1000.0)?;
        }
    }
    // Watched titles keep no place: the next play starts at the beginning.
    let position = if watched { 0 } else { position };
    tx.execute(
        "INSERT INTO progress (account_id, item_id, position_ms, runtime_ms, watched, play_count, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (account_id, item_id) DO UPDATE SET position_ms = excluded.position_ms,
           runtime_ms = excluded.runtime_ms, watched = excluded.watched, play_count = excluded.play_count,
           updated_at = excluded.updated_at",
        params![viewer.account.id, kept, position, item.runtime_ms, watched, play_count, made],
    )?;
    // Playing on from the last place is time watched. A jump, or a mark made by hand, isn't.
    if input.watched.is_none() {
        let from = before.map_or(0, |b| b.position_ms);
        let ms = (input.position_ms.max(0) - from).max(0);
        let show = items::show_title(tx, item.id)?;
        let ms = if ms > MOST_BETWEEN_MS { 0 } else { ms };
        core.note_watched(tx, viewer, Watching { item: item.id, title: &item.title, show: show.as_deref(), ms })?;
    }
    Ok(Progress { position_ms: position, watched, play_count, updated_at: made })
}

/// Marks a disc watched because each of its titles is. Their own places and marks are left as they are.
pub(crate) fn set_watched_from_titles(
    tx: &Connection,
    account: i64,
    item: i64,
    runtime_ms: Option<i64>,
    now: i64,
) -> Result<(), Error> {
    if read(tx, account, item)?.is_some_and(|p| p.watched) {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO progress (account_id, item_id, position_ms, runtime_ms, watched, play_count, updated_at)
         VALUES (?1, ?2, 0, ?3, 1, 1, ?4)
         ON CONFLICT (account_id, item_id) DO UPDATE SET position_ms = 0, watched = 1,
           play_count = play_count + 1, updated_at = excluded.updated_at",
        params![account, item, runtime_ms, now],
    )?;
    Ok(())
}

impl Library {
    /// Keeps where the viewer got to in a title, or marks it watched or not.
    pub async fn save_progress(&self, viewer: &Viewer, item: i64, input: ProgressInput) -> Result<Progress, Error> {
        let viewer = viewer.clone();
        let now = crate::now();
        let core = self.core.clone();
        self.db.write(move |tx| write(tx, &core, &viewer, item, input, now)).await
    }

    /// Marks each of these titles watched or not, in one go; a show or an album by all it holds. Gives back the ids
    /// nothing was done for: there is no such title, or this viewer may not see it, which is answered the same.
    pub async fn mark_many(&self, viewer: &Viewer, items: &[i64], watched: bool) -> Result<Vec<i64>, Error> {
        let (viewer, items, now) = (viewer.clone(), items.to_vec(), crate::now());
        let core = self.core.clone();
        self.db
            .write(move |tx| {
                let mut unknown = Vec::new();
                let mark = ProgressInput { position_ms: 0, watched: Some(watched), made_at: None };
                for id in items {
                    match write(tx, &core, &viewer, id, mark, now) {
                        Ok(_) => {}
                        Err(Error::NotFound) => unknown.push(id),
                        Err(error) => return Err(error),
                    }
                }
                Ok(unknown)
            })
            .await
    }

    /// Where the viewer got to in each of these titles, for a list. Titles they have not started are left out. The
    /// ids are not checked against the viewer's limits: they come from a list that was.
    pub async fn progress_of(
        &self,
        viewer: &Viewer,
        items: &[i64],
    ) -> Result<std::collections::HashMap<i64, Progress>, Error> {
        let (account, items) = (viewer.account.id, items.to_vec());
        self.db
            .read(move |c| {
                let mut found = std::collections::HashMap::new();
                for id in items {
                    if let Some(p) = read(c, account, id)? {
                        found.insert(id, p);
                    }
                }
                Ok(found)
            })
            .await
    }

    /// Whether the viewer has watched anything of a show (or season) they may open, to the end.
    pub async fn has_watched_in(&self, viewer: &Viewer, item: i64) -> Result<bool, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let item = items::get(c, &viewer, item)?;
                let sql = "WITH RECURSIVE under (id) AS (
                             SELECT id FROM items WHERE parent_id = ?2 AND missing = 0 AND kind != 'extra'
                             UNION ALL SELECT i.id FROM items i JOIN under u ON i.parent_id = u.id
                               WHERE i.missing = 0 AND i.kind != 'extra')
                           SELECT EXISTS (SELECT 1 FROM progress p JOIN under u ON u.id = p.item_id
                                          WHERE p.account_id = ?1 AND p.watched = 1)";
                Ok(c.query_row(sql, [viewer.account.id, item.id], |r| r.get(0))?)
            })
            .await
    }

    /// Where the viewer got to in a title.
    pub async fn progress(&self, viewer: &Viewer, item: i64) -> Result<Option<Progress>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let item = items::get(c, &viewer, item)?;
                read(c, viewer.account.id, item.id)
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_minute_starts_over() {
        let p = |position_ms, watched| Some(Progress { position_ms, watched, play_count: 0, updated_at: 0 });
        assert_eq!(resume_at(p(59_000, false), Some(3_600_000)), 0);
        assert_eq!(resume_at(p(60_000, false), Some(3_600_000)), 60_000);
        assert_eq!(resume_at(p(3_400_000, false), Some(3_600_000)), 0, "in the end credits");
        assert_eq!(resume_at(p(600_000, true), Some(3_600_000)), 0, "watched");
        assert_eq!(resume_at(None, None), 0);
    }

    #[test]
    fn watched_past_ninety_two_percent() {
        assert!(!counts_as_watched(920, Some(1000)));
        assert!(counts_as_watched(921, Some(1000)));
        assert!(!counts_as_watched(5000, None));
        assert!(!counts_as_watched(5000, Some(0)));
    }
}
