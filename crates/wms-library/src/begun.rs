// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a person began to listen to and didn't finish: audiobooks, albums heard from their first song, and long tracks
//! (mixes, radio plays). It starts from what the account played lately, never from the library.

use std::collections::HashSet;

use rusqlite::{Connection, params_from_iter, types::Value};
use wms_core::Viewer;

use crate::browse_music::song_seen;
use crate::{Error, Library, items};

/// A track this long is something a person comes back to in the middle.
const LONG_MS: i64 = 20 * 60 * 1000;
/// Before this far in, a track was only tried.
const PAST_MS: i64 = 60_000;
/// How many of the account's last played tracks are looked at, and how many albums of theirs.
const LOOKED: u32 = 500;
const ALBUMS: usize = 40;
/// An album left this long ago was left.
const ALBUM_AGE: i64 = 60 * 24 * 60 * 60;

/// Something begun.
#[derive(Debug, Clone, PartialEq)]
pub struct Begun {
    /// The album or book, or the long track itself.
    pub item: i64,
    /// The track to carry on with, and how far into it.
    pub track: i64,
    /// How far into that track.
    pub position_ms: i64,
    /// How much of it all was heard, from 0 to 1.
    pub percent: f64,
}

/// One track of an album as this account has it.
#[derive(Debug, Clone, Copy, Default)]
struct Track {
    id: i64,
    runtime_ms: i64,
    position_ms: i64,
    watched: bool,
    plays: i64,
    updated_at: i64,
}

/// Where to carry on in a book (`book`) or an album: nothing when it wasn't begun or is finished. A book is begun by any
/// chapter; an album only when heard from its first song on, so that songs met by chance don't make one.
fn place(tracks: &[Track], book: bool) -> Option<(usize, i64)> {
    let heard = |t: &Track| t.watched || (!book && t.plays > 0);
    if tracks.iter().all(heard) {
        return None;
    }
    if book {
        let touched = |t: &&(usize, &Track)| t.1.watched || t.1.position_ms > PAST_MS;
        let all: Vec<(usize, &Track)> = tracks.iter().enumerate().collect();
        let (last, latest) = *all.iter().filter(touched).max_by_key(|(n, t)| (t.updated_at, *n))?;
        let at = if latest.watched {
            let unheard = |(_, t): &(usize, &Track)| !t.watched;
            all.iter().skip(last + 1).find(|t| unheard(t)).or_else(|| all.iter().find(|t| unheard(t)))?.0
        } else {
            last
        };
        return Some((at, tracks[at].position_ms));
    }
    let first = tracks.iter().take_while(|t| heard(t)).count();
    let next = tracks.get(first)?;
    (first >= 2 || (first == 1 && next.position_ms > PAST_MS)).then_some((first, next.position_ms))
}

/// How much of `tracks` was heard when carrying on at `at`.
fn percent(tracks: &[Track], at: usize, position_ms: i64, book: bool) -> f64 {
    let total: i64 = tracks.iter().map(|t| t.runtime_ms).sum();
    let heard = |t: &Track| t.watched || (!book && t.plays > 0);
    let part = if total > 0 {
        let done: i64 =
            tracks.iter().enumerate().filter(|(n, t)| *n != at && heard(t)).map(|(_, t)| t.runtime_ms).sum();
        (done + position_ms) as f64 / total as f64
    } else {
        tracks.iter().filter(|t| heard(t)).count() as f64 / tracks.len().max(1) as f64
    };
    part.clamp(0.0, 0.99)
}

/// The tracks of an album the viewer may hear, in its order.
fn tracks_of(c: &Connection, viewer: &Viewer, album: i64) -> Result<Vec<Track>, Error> {
    let seen = song_seen(viewer);
    let sql = format!(
        "SELECT i.id, coalesce(i.runtime_ms, 0), coalesce(pr.position_ms, 0), coalesce(pr.watched, 0),
           coalesce(pr.play_count, 0), coalesce(pr.updated_at, 0)
         FROM {} LEFT JOIN progress pr ON pr.account_id = ? AND pr.item_id = i.id
         WHERE i.parent_id = ? AND {} ORDER BY coalesce(i.disc_number, 1), i.number, i.sort_title, i.id",
        items::FROM,
        seen.text
    );
    let mut args = vec![Value::Integer(viewer.account.id), Value::Integer(album)];
    args.extend(seen.args);
    let mut found = c.prepare_cached(&sql)?;
    let rows = found.query_map(params_from_iter(&args), |r| {
        Ok(Track {
            id: r.get(0)?,
            runtime_ms: r.get(1)?,
            position_ms: r.get(2)?,
            watched: r.get(3)?,
            plays: r.get(4)?,
            updated_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn begun_in(album: i64, tracks: &[Track], book: bool) -> Option<Begun> {
    let (at, position_ms) = place(tracks, book)?;
    let percent = percent(tracks, at, position_ms, book);
    Some(Begun { item: album, track: tracks[at].id, position_ms, percent })
}

fn begun(c: &Connection, viewer: &Viewer, libraries: &[i64], limit: usize, now: i64) -> Result<Vec<Begun>, Error> {
    let ids: Vec<String> =
        libraries.iter().filter(|l| viewer.limits.allows_library(**l)).map(|l| l.to_string()).collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let seen = song_seen(viewer);
    let sql = format!(
        "SELECT i.id, i.parent_id, l.kind = 'audiobooks', coalesce(i.runtime_ms, 0), pr.position_ms, pr.watched,
           pr.updated_at, coalesce(p.kind, '')
         FROM progress pr CROSS JOIN items i ON i.id = pr.item_id LEFT JOIN items p ON p.id = i.parent_id
           LEFT JOIN items g ON g.id = p.parent_id JOIN libraries l ON l.id = i.library_id
         WHERE pr.account_id = ? AND +i.library_id IN ({}) AND {}
           AND (pr.position_ms > 0 OR pr.play_count > 0 OR pr.watched = 1)
         ORDER BY pr.updated_at DESC, pr.item_id LIMIT {LOOKED}",
        ids.join(","),
        seen.text
    );
    let mut args = vec![Value::Integer(viewer.account.id)];
    args.extend(seen.args);
    type Row = (i64, Option<i64>, bool, i64, i64, bool, i64, String);
    let rows: Vec<Row> = c
        .prepare(&sql)?
        .query_map(params_from_iter(&args), |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?))
        })?
        .collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    let mut done = HashSet::new();
    let mut albums = 0;
    for (id, parent, book, runtime_ms, position_ms, watched, updated_at, parent_kind) in rows {
        if out.len() >= limit {
            break;
        }
        let album = parent.filter(|_| parent_kind == "album");
        // A chapter that is in no book is carried on with by itself.
        let by_itself = if book { album.is_none() } else { runtime_ms >= LONG_MS };
        if by_itself && !watched && position_ms > PAST_MS && done.insert(id) {
            done.extend(album);
            let percent = (position_ms as f64 / runtime_ms.max(position_ms) as f64).clamp(0.0, 0.99);
            out.push(Begun { item: id, track: id, position_ms, percent });
            continue;
        }
        let Some(album) = album else { continue };
        if albums >= ALBUMS || (!book && now - updated_at > ALBUM_AGE) || !done.insert(album) {
            continue;
        }
        albums += 1;
        out.extend(begun_in(album, &tracks_of(c, viewer, album)?, book));
    }
    Ok(out)
}

impl Library {
    /// What the viewer began in these libraries and didn't finish, the latest first.
    pub async fn begun_listening(&self, viewer: &Viewer, libraries: Vec<i64>, limit: u32) -> Result<Vec<Begun>, Error> {
        let viewer = viewer.clone();
        let now = crate::now();
        self.db.read(move |c| begun(c, &viewer, &libraries, limit as usize, now)).await
    }

    /// Where to carry on in an audiobook the viewer is part way through.
    pub async fn book_place(&self, viewer: &Viewer, album: i64) -> Result<Option<Begun>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| Ok(begun_in(album, &tracks_of(c, &viewer, album)?, true))).await
    }
}
