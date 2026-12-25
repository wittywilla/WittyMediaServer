// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Mixes made for each person once a day, ahead of time, and the albums they may like next: all from what they play on
//! this server. No service is asked.

use std::collections::{HashMap, HashSet};

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};

use super::{
    Album, Plan, Song, Sql, album_seen, albums, down, libraries, mixes, played_albums, radio, song_seen, songs,
};
use crate::{Error, Library, items};

/// The most mixes a day for one person in one library.
const MIXES_A_DAY: usize = 3;
/// The songs of one mix.
const SONGS: usize = 40;
/// The fewest songs worth calling a mix.
const FEWEST: usize = 8;
/// Of this many songs in a row, at most one is by the same artist, as far as the songs allow it.
const APART: usize = 2;
/// The artists a mix names.
const NAMED: usize = 3;
/// How long an album rests before one is asked back to it, in seconds.
const RESTED: i64 = 90 * 24 * 60 * 60;
/// The albums in a row.
const ROW: u32 = 20;
/// The artists whose other albums are offered.
const LIKED_ARTISTS: i64 = 12;

/// A mix made ahead for one person.
#[derive(Debug, Clone, PartialEq)]
pub struct DailyMix {
    /// Its library.
    pub library: i64,
    /// 1 to 3.
    pub number: i64,
    /// The day it was made for, as YYYYMMDD.
    pub day: i64,
    /// A few of the artists in it, the one it is built around first.
    pub artists: Vec<String>,
    /// Up to four albums whose covers stand for it.
    pub covers: Vec<i64>,
    /// Its songs that the person may hear now, in the order they play.
    pub songs: Vec<Song>,
}

/// Puts songs in an order in which one artist doesn't follow themselves, as far as there are others.
fn spread(songs: Vec<Song>) -> Vec<Song> {
    let mut left = std::collections::VecDeque::from(songs);
    let mut all: Vec<Song> = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let lately: Vec<_> = all.iter().rev().take(APART).map(|s| s.artist.clone()).collect();
        let next = left.iter().position(|s| s.artist.is_none() || !lately.contains(&s.artist)).unwrap_or(0);
        all.extend(left.remove(next));
    }
    all
}

/// The songs of a person's mixes for a day. Each is built around an artist they play, from another genre than the ones
/// before it where there is one, and no song is in two.
fn make(c: &Connection, viewer: &Viewer, library: i64) -> Result<Vec<Vec<i64>>, Error> {
    let own = mixes(c, viewer, Some(library))?;
    let seeds: Vec<i64> = own.iter().map(|m| m.seed).collect();
    let genre = |s: &Song| s.genres.first().map(|g| g.to_lowercase());
    let seeds: Vec<(i64, Option<String>)> = songs(c, viewer, &seeds)?.iter().map(|s| (s.id, genre(s))).collect();
    let mut chosen: Vec<i64> = Vec::new();
    let mut genres = HashSet::new();
    for (id, genre) in &seeds {
        if genres.insert(genre) {
            chosen.push(*id);
        }
    }
    let others: Vec<i64> = seeds.iter().map(|(id, _)| *id).filter(|id| !chosen.contains(id)).collect();
    chosen.extend(others);
    let mut used: HashSet<i64> = HashSet::new();
    let mut all = Vec::new();
    for seed in chosen {
        if all.len() == MIXES_A_DAY {
            break;
        }
        let mut list = radio(c, viewer, seed, (SONGS * 2) as u32)?;
        list.retain(|s| !used.contains(&s.id));
        list.truncate(SONGS);
        if list.len() < FEWEST {
            continue;
        }
        let ids: Vec<i64> = spread(list).into_iter().map(|s| s.id).collect();
        used.extend(&ids);
        all.push(ids);
    }
    Ok(all)
}

/// The songs of these that the viewer may hear now, in the same order.
pub(crate) fn heard(c: &Connection, viewer: &Viewer, ids: &[i64]) -> Result<Vec<Song>, Error> {
    let seen = song_seen(viewer);
    let sql =
        format!("SELECT i.id FROM {} WHERE {} AND i.id IN (SELECT value FROM json_each(?))", items::FROM, seen.text);
    let mut args = seen.args;
    args.push(Value::Text(serde_json::json!(ids).to_string()));
    let mut q = c.prepare_cached(&sql)?;
    let may: HashSet<i64> = q.query_map(params_from_iter(&args), |r| r.get(0))?.collect::<Result<_, _>>()?;
    let ids: Vec<i64> = ids.iter().copied().filter(|id| may.contains(id)).collect();
    songs(c, viewer, &ids)
}

fn shown(library: i64, number: i64, day: i64, songs: Vec<Song>) -> DailyMix {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut artists: Vec<String> = Vec::new();
    let mut covers: Vec<i64> = Vec::new();
    for song in &songs {
        if let Some(name) = song.album_artist.clone().or_else(|| song.artist.clone()) {
            if !artists.contains(&name) {
                artists.push(name.clone());
            }
            *counts.entry(name).or_default() += 1;
        }
        if let Some(cover) = song.picture_of.filter(|p| covers.len() < 4 && !covers.contains(p)) {
            covers.push(cover);
        }
    }
    // Stable: artists with as many songs stay in the order they come.
    artists.sort_by_key(|name| std::cmp::Reverse(counts.get(name).copied().unwrap_or(0)));
    artists.truncate(NAMED);
    DailyMix { library, number, day, artists, covers, songs }
}

fn read(c: &Connection, viewer: &Viewer, library: Option<i64>, number: Option<i64>) -> Result<Vec<DailyMix>, Error> {
    let sql = "SELECT library_id, number, day, songs FROM daily_mixes
               WHERE account_id = ?1 AND (?2 IS NULL OR library_id = ?2) AND (?3 IS NULL OR number = ?3)
               ORDER BY library_id, number";
    let mut q = c.prepare_cached(sql)?;
    let rows = q.query_map(params![viewer.account.id, library, number], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, String>(3)?))
    })?;
    let mut all = Vec::new();
    for row in rows {
        let (library, number, day, ids) = row?;
        // What can't be read is no mix: the next night makes another.
        let ids: Vec<i64> = serde_json::from_str(&ids).unwrap_or_default();
        let songs = heard(c, viewer, &ids)?;
        if !songs.is_empty() {
            all.push(shown(library, number, day, songs));
        }
    }
    Ok(all)
}

/// Albums played before and not for months, the most played first.
fn back_to(c: &Connection, viewer: &Viewer, library: Option<i64>, now: i64) -> Result<Vec<i64>, Error> {
    let mut filter = album_seen(viewer);
    filter.push(libraries(c, viewer, library, "al")?, []);
    filter.push("mine.last < ? AND mine.plays > 0", [Value::Integer(now - RESTED)]);
    let keys = vec![down("mine.plays"), down("mine.last"), down("al.id")];
    let from = "mine CROSS JOIN items al ON al.id = mine.album".into();
    Ok(Plan { with: played_albums(viewer.account.id), from, filter, keys }.page(c, Some(ROW), None)?.rows)
}

/// Albums never played, by the artists played most, the newest first.
fn more_by(c: &Connection, viewer: &Viewer, library: Option<i64>) -> Result<Vec<i64>, Error> {
    let mut filter = album_seen(viewer);
    filter.push(libraries(c, viewer, library, "al")?, []);
    let account = Value::Integer(viewer.account.id);
    filter.push(
        "NOT EXISTS (SELECT 1 FROM items t CROSS JOIN progress pr ON pr.item_id = t.id AND pr.account_id = ? \
         WHERE t.parent_id = al.id AND (pr.play_count > 0 OR pr.position_ms > 0))",
        [account.clone()],
    );
    let with = Sql {
        text: format!(
            "WITH theirs (artist, plays) AS MATERIALIZED (SELECT al.parent_id, sum(pr.play_count) FROM progress pr \
             CROSS JOIN items t ON t.id = pr.item_id CROSS JOIN items al ON al.id = t.parent_id \
             WHERE pr.account_id = ? AND t.kind = 'track' AND pr.play_count > 0 AND al.parent_id IS NOT NULL \
             GROUP BY al.parent_id ORDER BY 2 DESC LIMIT {LIKED_ARTISTS}) "
        ),
        args: vec![account],
    };
    let from = "theirs CROSS JOIN items al ON al.parent_id = theirs.artist AND al.kind = 'album'".into();
    let keys = vec![down("coalesce(al.year, 0)"), down("al.added_at"), down("al.id")];
    Ok(Plan { with, from, filter, keys }.page(c, Some(ROW), None)?.rows)
}

impl Library {
    /// Whether a person's mixes for a day are still to be made: they play music, and have none of that day.
    pub async fn daily_mixes_due(&self, viewer: &Viewer, day: i64) -> Result<Vec<i64>, Error> {
        let viewer = viewer.clone();
        let due = move |c: &Connection| -> Result<Vec<i64>, Error> {
            let sql = "SELECT l.id FROM libraries l WHERE l.kind = 'music'
                       AND NOT EXISTS (SELECT 1 FROM daily_mixes d
                                       WHERE d.account_id = ?1 AND d.library_id = l.id AND d.day >= ?2)
                       AND EXISTS (SELECT 1 FROM progress pr CROSS JOIN items t ON t.id = pr.item_id
                                   WHERE pr.account_id = ?1 AND pr.play_count > 0 AND t.kind = 'track'
                                   AND t.library_id = l.id)";
            let mut q = c.prepare_cached(sql)?;
            let all: Vec<i64> = q.query_map([viewer.account.id, day], |r| r.get(0))?.collect::<Result<_, _>>()?;
            Ok(all.into_iter().filter(|id| viewer.limits.allows_library(*id)).collect())
        };
        self.db.read(due).await
    }

    /// Makes a person's mixes of one library for a day, in place of the ones before. Says how many there are.
    pub async fn make_daily_mixes(&self, viewer: &Viewer, library: i64, day: i64) -> Result<usize, Error> {
        let of = viewer.clone();
        let made = self.db.read(move |c| make(c, &of, library)).await?;
        let (account, count) = (viewer.account.id, made.len());
        let keep = move |tx: &wms_db::rusqlite::Transaction<'_>| -> Result<(), Error> {
            // The library may have gone while they were made.
            let sql = "SELECT 1 FROM libraries WHERE id = ?1";
            if tx.query_row(sql, [library], |_| Ok(())).optional()?.is_none() {
                return Ok(());
            }
            tx.execute("DELETE FROM daily_mixes WHERE account_id = ?1 AND library_id = ?2", [account, library])?;
            // With too little played for one, that is noted too, so that it isn't tried again until tomorrow.
            let made = if made.is_empty() { vec![Vec::new()] } else { made };
            for (n, songs) in (1_i64..).zip(made) {
                let sql =
                    "INSERT INTO daily_mixes (account_id, library_id, number, day, songs) VALUES (?1, ?2, ?3, ?4, ?5)";
                tx.execute(sql, params![account, library, n, day, serde_json::json!(songs).to_string()])?;
            }
            Ok(())
        };
        self.db.write(keep).await?;
        Ok(count)
    }

    /// A person's mixes, as they were made last.
    pub async fn daily_mixes(&self, viewer: &Viewer, library: Option<i64>) -> Result<Vec<DailyMix>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| read(c, &viewer, library, None)).await
    }

    /// One of them.
    pub async fn daily_mix(&self, viewer: &Viewer, library: i64, number: i64) -> Result<DailyMix, Error> {
        let viewer = viewer.clone();
        let found = self.db.read(move |c| read(c, &viewer, Some(library), Some(number)));
        found.await?.pop().ok_or(Error::NotFound)
    }

    /// Albums to go back to, and more by the artists a person plays, at `now` (seconds since 1970).
    pub async fn music_next(
        &self,
        viewer: &Viewer,
        library: Option<i64>,
        now: i64,
    ) -> Result<(Vec<Album>, Vec<Album>), Error> {
        let viewer = viewer.clone();
        let next = move |c: &Connection| -> Result<_, Error> {
            let back = albums(c, &viewer, &back_to(c, &viewer, library, now)?)?;
            Ok((back, albums(c, &viewer, &more_by(c, &viewer, library)?)?))
        };
        self.db.read(next).await
    }
}
