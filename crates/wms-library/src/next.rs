// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What to watch once a title has ended: another film of its library, or another show after an episode, picked by the
//! genres they share.

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};

use crate::items::{self, COLUMNS, FROM, Item, ItemKind};
use crate::{Error, Library};

/// The most titles weighed for one answer.
const WEIGHED: i64 = 500;

/// How many genres two titles share.
fn shared(a: &[String], b: &[String]) -> usize {
    a.iter().filter(|x| b.iter().any(|y| x.eq_ignore_ascii_case(y))).count()
}

/// Whether two titles start with the same word, one long enough to mean something: a film and its sequel do.
fn same_start(a: &str, b: &str) -> bool {
    let first = |t: &str| t.split_whitespace().next().unwrap_or_default().to_lowercase();
    let (a, b) = (first(a), first(b));
    a == b && a.chars().count() > 3
}

/// The titles of a library the viewer may see that stand on their own, the best scored first.
fn others(c: &Connection, viewer: &Viewer, library: i64, kinds: &str, not: i64) -> Result<Vec<Item>, Error> {
    let (limits_sql, limit_args) = items::limits(viewer);
    let sql = format!(
        "SELECT {COLUMNS} FROM {FROM} WHERE i.library_id = ? AND i.kind IN ({kinds}) AND i.parent_id IS NULL
           AND i.missing = 0 AND i.hidden = 0 AND i.id <> ? AND ({limits_sql})
         ORDER BY i.rating DESC, i.id LIMIT ?"
    );
    let mut args = vec![Value::Integer(library), Value::Integer(not)];
    args.extend(limit_args);
    args.push(Value::Integer(WEIGHED));
    Ok(c.prepare(&sql)?.query_map(params_from_iter(&args), items::item)?.collect::<Result<_, _>>()?)
}

fn watched(c: &Connection, viewer: &Viewer, item: i64) -> Result<bool, Error> {
    let mut q = c.prepare_cached("SELECT watched FROM progress WHERE account_id = ?1 AND item_id = ?2")?;
    Ok(q.query_row(params![viewer.account.id, item], |r| r.get(0)).optional()?.unwrap_or(false))
}

/// How many episodes of a show the viewer may see, how many of them they have not watched, and when the last was added.
fn left(c: &Connection, viewer: &Viewer, show: i64) -> Result<(i64, i64, i64), Error> {
    let (limits_sql, limit_args) = items::limits(viewer);
    let sql = format!(
        "SELECT count(*), coalesce(sum(coalesce(pr.watched, 0) = 0), 0), coalesce(max(i.added_at), 0)
         FROM {FROM} LEFT JOIN progress pr ON pr.item_id = i.id AND pr.account_id = ?
         WHERE i.kind = 'episode' AND (i.parent_id = ? OR p.parent_id = ?) AND i.missing = 0 AND i.hidden = 0
           AND ({limits_sql})"
    );
    let mut args = vec![Value::Integer(viewer.account.id), Value::Integer(show), Value::Integer(show)];
    args.extend(limit_args);
    Ok(c.query_row(&sql, params_from_iter(&args), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?)
}

fn after(c: &Connection, viewer: &Viewer, id: i64) -> Result<Option<Item>, Error> {
    let from = items::get(c, viewer, id)?;
    if matches!(from.kind, ItemKind::Episode | ItemKind::Season | ItemKind::Show) {
        // The show an episode is of: its parent, or its season's.
        let mut show = from;
        while show.kind != ItemKind::Show {
            let Some(parent) = show.parent_id else { return Ok(None) };
            show = items::get(c, viewer, parent)?;
        }
        let mut best: Option<((usize, i64), Item)> = None;
        for other in others(c, viewer, show.library_id, "'show'", show.id)? {
            let (all, unwatched, added) = left(c, viewer, other.id)?;
            if unwatched == 0 {
                continue;
            }
            // One that was started counts for half a genre.
            let score = (shared(&show.genres, &other.genres) * 10 + if unwatched < all { 5 } else { 0 }, added);
            if best.as_ref().is_none_or(|(most, _)| score > *most) {
                best = Some((score, other));
            }
        }
        return Ok(best.map(|(_, show)| show));
    }
    if !matches!(from.kind, ItemKind::Movie | ItemKind::Video) {
        return Ok(None);
    }
    let mut best: Option<(f64, Item)> = None;
    for other in others(c, viewer, from.library_id, "'movie', 'video'", from.id)? {
        if watched(c, viewer, other.id)? {
            continue;
        }
        let mut score = shared(&from.genres, &other.genres) as f64 * 10.0 + other.rating.unwrap_or(0.0) / 2.0;
        if from.year.zip(other.year).is_some_and(|(a, b)| (a - b).abs() <= 5) {
            score += 2.0;
        }
        if same_start(&from.sort_title, &other.sort_title) {
            score += 30.0;
        }
        if best.as_ref().is_none_or(|(most, _)| score > *most) {
            best = Some((score, other));
        }
    }
    Ok(best.map(|(_, film)| film))
}

impl Library {
    /// One title to watch after this one, or none: a film the viewer hasn't watched after a film, a show with something
    /// left to watch after an episode.
    pub async fn watch_after(&self, viewer: &Viewer, id: i64) -> Result<Option<Item>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| after(c, &viewer, id)).await
    }

    /// The next episode of a show for the viewer: the first they haven't watched, or the first of all.
    pub async fn next_episode(&self, viewer: &Viewer, show: i64) -> Result<Option<Item>, Error> {
        let (episodes, _) = self.season_episodes(viewer, show, None, 0, 500).await?;
        let ids: Vec<i64> = episodes.items.iter().map(|e| e.id).collect();
        let kept = self.progress_of(viewer, &ids).await?;
        let at = episodes.items.iter().position(|e| !kept.get(&e.id).is_some_and(|p| p.watched)).unwrap_or(0);
        Ok(episodes.items.into_iter().nth(at))
    }

    /// Whose picture stands in for a show's when it has none: the first episode the viewer may see, a special only
    /// when there is nothing else.
    pub async fn picture_episode(&self, viewer: &Viewer, show: i64) -> Result<Option<i64>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let (limits_sql, limit_args) = items::limits(&viewer);
                let sql = format!(
                    "SELECT i.id FROM {FROM} WHERE i.kind = 'episode' AND (i.parent_id = ? OR p.parent_id = ?)
                       AND i.missing = 0 AND i.hidden = 0 AND ({limits_sql})
                     ORDER BY coalesce(p.number, 0) = 0, p.number, i.number, i.id LIMIT 1"
                );
                let mut args = vec![Value::Integer(show), Value::Integer(show)];
                args.extend(limit_args);
                Ok(c.query_row(&sql, params_from_iter(&args), |r| r.get(0)).optional()?)
            })
            .await
    }

    /// A season of a show, by its number, when the viewer may see it.
    pub async fn season_of(&self, viewer: &Viewer, show: i64, number: i64) -> Result<Option<i64>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                items::get(c, &viewer, show)?;
                let id: Option<i64> = c
                    .query_row(
                        "SELECT id FROM items WHERE parent_id = ?1 AND kind = 'season' AND number = ?2 AND hidden = 0",
                        params![show, number],
                        |r| r.get(0),
                    )
                    .optional()?;
                match id.map(|id| items::get(c, &viewer, id)) {
                    None | Some(Err(Error::NotFound)) => Ok(None),
                    Some(found) => Ok(Some(found?.id)),
                }
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sequel_starts_like_the_film_before_it() {
        assert!(same_start("swamptale", "Swamptale 2") && same_start("Swamptale the Third", "swamptale"));
        assert!(!same_start("the", "the other") && !same_start("", "") && !same_start("kites", "boats"));
        let words = |w: &[&str]| w.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>();
        assert_eq!(shared(&words(&["Drama", "comedy"]), &words(&["Comedy", "Family"])), 1);
    }
}
