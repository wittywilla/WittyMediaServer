// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where each account got to in each title of a disc that holds several episodes. Only the person's own, only for a
//! title they may see, and never more than [`MOST_TITLES`] a disc.

use wms_core::{Core, Viewer, Watching};
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Error, Library, items, progress};

/// The most episodes one disc keeps places for.
pub const MOST_TITLES: usize = 99;
/// The highest title (or playlist) number a disc has.
pub const MOST_TITLE_NUMBER: i64 = 99_999;
/// The longest a title can be.
const MOST_MS: i64 = 48 * 3_600_000;

/// Where an account got to in one title of a disc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscTitle {
    /// The title's number on the disc.
    pub title: i64,
    /// Its place among the disc's episodes, from 1.
    pub episode: i64,
    /// Where it stopped.
    pub position_ms: i64,
    /// How long it is, when a player has said.
    pub runtime_ms: Option<i64>,
    /// Whether it has been seen.
    pub watched: bool,
}

/// What a player says when it saves where a title of a disc got to.
#[derive(Debug, Clone)]
pub struct DiscTitleInput {
    /// The title playing.
    pub title: i64,
    /// Where it is.
    pub position_ms: i64,
    /// How long the title is.
    pub runtime_ms: i64,
    /// Set to mark the title by hand.
    pub watched: Option<bool>,
    /// The disc's episode-length titles, in viewing order. The disc is watched when all of them are.
    pub episodes: Vec<i64>,
}

fn check(input: &DiscTitleInput) -> Result<(), Error> {
    let number = |t: &i64| (0..=MOST_TITLE_NUMBER).contains(t);
    let list = &input.episodes;
    let once = list.iter().enumerate().all(|(i, t)| !list[..i].contains(t));
    if list.len() > MOST_TITLES || !once || !list.iter().all(number) || !list.contains(&input.title) {
        return Err(Error::invalid("episodes", "The disc's episodes, each once, the one playing among them."));
    }
    if !(1..=MOST_MS).contains(&input.runtime_ms) || !(0..=MOST_MS).contains(&input.position_ms) {
        return Err(Error::invalid("positionMs", "A place within the title."));
    }
    Ok(())
}

/// The item, when the viewer may see it and it is one a module plays, such as a disc.
fn disc(c: &Connection, viewer: &Viewer, item: i64) -> Result<items::Item, Error> {
    let found = items::get(c, viewer, item)?;
    let played: Option<String> = c.query_row("SELECT play_route FROM items WHERE id = ?1", [found.id], |r| r.get(0))?;
    if played.is_none() || !found.kind.playable() {
        return Err(Error::invalid("itemId", "Only a disc keeps a place for each title."));
    }
    Ok(found)
}

fn write(
    tx: &Connection,
    core: &Core,
    viewer: &Viewer,
    item_id: i64,
    input: &DiscTitleInput,
    now: i64,
) -> Result<(), Error> {
    check(input)?;
    let item = disc(tx, viewer, item_id)?;
    let account = viewer.account.id;
    // The rows are the disc's episodes as it is now: any the disc no longer has go.
    let kept: Vec<i64> = tx
        .prepare_cached("SELECT title FROM disc_titles WHERE account_id = ?1 AND item_id = ?2")?
        .query_map([account, item.id], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for gone in kept.iter().filter(|t| !input.episodes.contains(t)) {
        tx.execute(
            "DELETE FROM disc_titles WHERE account_id = ?1 AND item_id = ?2 AND title = ?3",
            [account, item.id, *gone],
        )?;
    }
    for (n, title) in input.episodes.iter().enumerate() {
        tx.execute(
            "INSERT INTO disc_titles (account_id, item_id, title, episode, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (account_id, item_id, title) DO UPDATE SET episode = excluded.episode",
            params![account, item.id, title, n as i64 + 1, now],
        )?;
    }
    let before: Option<(i64, bool)> = tx
        .query_row(
            "SELECT position_ms, seen FROM disc_titles WHERE account_id = ?1 AND item_id = ?2 AND title = ?3",
            [account, item.id, input.title],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (from, was_seen) = before.unwrap_or_default();
    let position = input.position_ms.min(input.runtime_ms);
    let ended = input.watched.unwrap_or_else(|| progress::counts_as_watched(position, Some(input.runtime_ms)));
    // Seen stays seen while it plays again; only a mark made by hand takes it back.
    let seen = input.watched.unwrap_or(was_seen || ended);
    tx.execute(
        "UPDATE disc_titles SET position_ms = ?4, runtime_ms = ?5, seen = ?6, updated_at = ?7
         WHERE account_id = ?1 AND item_id = ?2 AND title = ?3",
        params![account, item.id, input.title, if ended { 0 } else { position }, input.runtime_ms, seen, now],
    )?;
    // Playing on from the last place is time watched, as for a file.
    if input.watched.is_none() {
        let moved = position - from;
        let ms = if (1..=progress::MOST_BETWEEN_MS).contains(&moved) { moved } else { 0 };
        if ms > 0 {
            crate::activity::log_play(tx, account, item.id, ms as f64 / 1000.0)?;
        }
        let show = items::show_title(tx, item.id)?;
        core.note_watched(tx, viewer, Watching { item: item.id, title: &item.title, show: show.as_deref(), ms })?;
    }
    // The disc is watched once every episode is: said once, so it counts once.
    let left: i64 = tx.query_row(
        "SELECT count(*) FROM disc_titles WHERE account_id = ?1 AND item_id = ?2 AND seen = 0",
        [account, item.id],
        |r| r.get(0),
    )?;
    if seen && !was_seen && left == 0 {
        progress::set_watched_from_titles(tx, account, item.id, item.runtime_ms, now)?;
    }
    Ok(())
}

impl Library {
    /// Keeps where the viewer got to in one title of a disc.
    pub async fn save_disc_title(&self, viewer: &Viewer, item: i64, input: DiscTitleInput) -> Result<(), Error> {
        let viewer = viewer.clone();
        let now = crate::now();
        let core = self.core.clone();
        self.db.write(move |tx| write(tx, &core, &viewer, item, &input, now)).await
    }

    /// The titles of a disc the viewer has places for, in episode order. Empty before any is played.
    pub async fn disc_titles(&self, viewer: &Viewer, item: i64) -> Result<Vec<DiscTitle>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let item = disc(c, &viewer, item)?;
                let mut s = c.prepare_cached(
                    "SELECT title, episode, position_ms, runtime_ms, seen FROM disc_titles
                     WHERE account_id = ?1 AND item_id = ?2 ORDER BY episode",
                )?;
                let rows = s.query_map([viewer.account.id, item.id], |r| {
                    Ok(DiscTitle {
                        title: r.get(0)?,
                        episode: r.get(1)?,
                        position_ms: r.get(2)?,
                        runtime_ms: r.get(3)?,
                        watched: r.get(4)?,
                    })
                })?;
                Ok::<_, Error>(rows.collect::<Result<_, _>>()?)
            })
            .await
    }
}
