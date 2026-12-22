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

/// The episode to go on with: one left part way, else the first not seen after the last seen, else the first not
/// seen. The web app's title page chooses the same way. `titles` is in episode order.
pub fn next_title(titles: &[DiscTitle]) -> Option<DiscTitle> {
    let open = || titles.iter().filter(|t| !t.watched);
    let last = titles.iter().filter(|t| t.watched).map(|t| t.episode).max().unwrap_or(0);
    open().find(|t| t.position_ms > 0).or_else(|| open().find(|t| t.episode > last)).or_else(|| open().next()).copied()
}

/// A disc page's address, playing one title from where it got to, whatever it said it would play.
pub fn title_route(route: &str, title: i64, position_ms: i64) -> String {
    let (path, query) = route.split_once('?').unwrap_or((route, ""));
    let dropped = |pair: &&str| {
        let name = pair.split('=').next().unwrap_or_default();
        !pair.is_empty() && !matches!(name, "mode" | "ttn" | "t" | "chapter")
    };
    let mut pairs: Vec<String> = query.split('&').filter(dropped).map(str::to_owned).collect();
    pairs.push(format!("ttn={title}"));
    if position_ms >= 1000 {
        pairs.push(format!("t={}", position_ms / 1000));
    }
    format!("{path}?{}", pairs.join("&"))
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
    // The episodes are the disc's as it is now. A title no longer among them loses its place, never a seen mark: it is
    // only unlisted (episode 0), and only so many of those are kept.
    let kept: Vec<(i64, bool)> = tx
        .prepare_cached("SELECT title, seen FROM disc_titles WHERE account_id = ?1 AND item_id = ?2")?
        .query_map([account, item.id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (gone, seen) in kept.iter().filter(|(t, _)| !input.episodes.contains(t)) {
        let sql = if *seen {
            "UPDATE disc_titles SET episode = 0 WHERE account_id = ?1 AND item_id = ?2 AND title = ?3 AND episode <> 0"
        } else {
            "DELETE FROM disc_titles WHERE account_id = ?1 AND item_id = ?2 AND title = ?3"
        };
        tx.execute(sql, [account, item.id, *gone])?;
    }
    tx.execute(
        "DELETE FROM disc_titles WHERE account_id = ?1 AND item_id = ?2 AND episode = 0 AND title NOT IN
           (SELECT title FROM disc_titles WHERE account_id = ?1 AND item_id = ?2 AND episode = 0
            ORDER BY updated_at DESC, title LIMIT ?3)",
        params![account, item.id, MOST_TITLES as i64],
    )?;
    // Saves come every few seconds: a row already in its place isn't written again.
    for (n, title) in input.episodes.iter().enumerate() {
        tx.execute(
            "INSERT INTO disc_titles (account_id, item_id, title, episode, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (account_id, item_id, title) DO UPDATE SET episode = excluded.episode
             WHERE episode <> excluded.episode",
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
        "SELECT count(*) FROM disc_titles WHERE account_id = ?1 AND item_id = ?2 AND seen = 0 AND episode > 0",
        [account, item.id],
        |r| r.get(0),
    )?;
    if seen && !was_seen && left == 0 {
        progress::set_watched_from_titles(tx, account, item.id, item.runtime_ms, now)?;
    }
    // Playing an episode puts the disc where started titles are listed (Continue watching), newest first. A watched
    // disc stays watched.
    if input.watched.is_none() {
        tx.execute(
            "INSERT INTO progress (account_id, item_id, position_ms, runtime_ms, watched, play_count, updated_at)
             VALUES (?1, ?2, 0, ?3, 0, 0, ?4)
             ON CONFLICT (account_id, item_id) DO UPDATE SET updated_at = excluded.updated_at",
            params![account, item.id, item.runtime_ms, now],
        )?;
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
                     WHERE account_id = ?1 AND item_id = ?2 AND episode > 0 ORDER BY episode",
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

#[cfg(test)]
mod tests {
    use super::*;

    fn title(episode: i64, position_ms: i64, watched: bool) -> DiscTitle {
        DiscTitle { title: episode + 10, episode, position_ms, runtime_ms: Some(1_000_000), watched }
    }

    #[test]
    fn the_next_episode_is_the_one_left_part_way_then_the_one_after_the_last_seen() {
        let found = |t: &[DiscTitle]| next_title(t).map(|t| t.episode);
        assert_eq!(found(&[title(1, 0, true), title(2, 0, false), title(3, 5000, false)]), Some(3));
        assert_eq!(found(&[title(1, 0, false), title(2, 0, true), title(3, 0, false)]), Some(3));
        assert_eq!(found(&[title(1, 0, false), title(2, 0, true)]), Some(1));
        assert_eq!(found(&[title(1, 0, true)]), None);
    }

    #[test]
    fn a_titles_address_keeps_the_rest_of_the_discs() {
        assert_eq!(title_route("/play/disc/m/1", 3, 0), "/play/disc/m/1?ttn=3");
        assert_eq!(
            title_route("/play/disc/m/1?mode=title&fx=off&ttn=2&t=9", 4, 61_500),
            "/play/disc/m/1?fx=off&ttn=4&t=61"
        );
    }
}
