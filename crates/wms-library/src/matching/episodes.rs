// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A show's episodes against what its service lists (LIB-051): the map, and renumbering a file. A renumbered episode
//! is locked, so a scan and a refresh leave its number alone.

use serde::Serialize;
use wms_core::Change;
use wms_metadata::merge::{self, EpisodeNumber, TitleKind};
use wms_metadata::model::Episodes;

use crate::describe::run::read_inputs;
use crate::describe::{Sources, history, store};
use crate::{Error, Library};

/// A file beside what the source says its number is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EpisodeRow {
    /// The episode's id.
    pub id: i64,
    /// Its file's name.
    pub file: String,
    /// Its title.
    pub title: String,
    /// Season.
    pub season: Option<i32>,
    /// Episode.
    pub episode: Option<i32>,
    /// Last episode of a file holding several.
    pub episode_end: Option<i32>,
    /// Its numbers are locked.
    pub locked: bool,
    /// What the source calls this number.
    pub known: Option<String>,
}

/// One number on the source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EpisodeListing {
    /// Season.
    pub season: i32,
    /// Episode.
    pub episode: i32,
    /// Its name.
    pub title: String,
    /// Air date.
    pub aired: String,
}

/// Everything renumbering needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EpisodeMap {
    /// The show's files.
    pub rows: Vec<EpisodeRow>,
    /// What the source lists, at most 5000.
    pub listed: Vec<EpisodeListing>,
    /// The source's name for people.
    pub source: Option<String>,
    /// Why there is nothing to compare with, when there isn't.
    pub note: Option<String>,
}

impl Library {
    /// A show's files beside what its source calls each number.
    pub async fn episode_map(&self, show: i64, s: &Sources) -> Result<EpisodeMap, Error> {
        let inp = self.db.read(move |c| read_inputs(c, show)).await?;
        if inp.title.state.kind != TitleKind::Show {
            return Err(Error::invalid("show", "That isn't a show."));
        }
        let mut note = None;
        let mut listed_eps: Episodes = Episodes::new();
        let provider = inp.title.state.provider.clone();
        match &provider {
            Some((src, id)) if !id.is_empty() => match s.meta.series_episodes(inp.lib.lib, Some(src), id).await {
                Ok(l) => listed_eps = l,
                Err(_) => {
                    note = Some(format!("{} couldn't answer just now, so its episode names aren't shown.", src.label()))
                }
            },
            _ => note = Some("This show has no match, so there are no episode names to compare with.".into()),
        }
        let rows = self
            .db
            .read(move |c| {
                let mut stmt = c.prepare(
                    "SELECT e.id, coalesce((SELECT path FROM media_files m WHERE m.item_id = e.id ORDER BY part LIMIT 1), ''),
                        e.title, s.number, e.number, e.number_end, e.locks
                     FROM items e LEFT JOIN items s ON s.id = e.parent_id AND s.kind = 'season'
                     WHERE e.kind = 'episode' AND (e.parent_id = ?1 OR s.parent_id = ?1)
                     ORDER BY s.number, e.number, e.id",
                )?;
                let rows = stmt
                    .query_map([show], |r| {
                        let locks: String = r.get(6)?;
                        let path: String = r.get(1)?;
                        Ok((r.get::<_, i64>(0)?, path, r.get::<_, String>(2)?, r.get::<_, Option<i64>>(3)?, r.get::<_, Option<i64>>(4)?, r.get::<_, Option<i64>>(5)?, locks))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                // What a person renumbered stands even if a rescan has put the row back.
                let mut out = Vec::with_capacity(rows.len());
                for (id, path, title, season, ep, end, locks) in rows {
                    let Ok(t) = store::load(c, id) else {
                        out.push((id, path, title, season, ep, end, locks));
                        continue;
                    };
                    let num = |f: &str, old: Option<i64>| {
                        if t.state.has_field(f) { t.state.field(f).parse::<i64>().ok() } else { old }
                    };
                    let locks = serde_json::to_string(&t.state.meta.locks).unwrap_or(locks);
                    out.push((id, path, title, num("season", season), num("episode", ep), num("episodeEnd", end), locks));
                }
                Ok::<_, Error>(out)
            })
            .await?;
        let rows = rows
            .into_iter()
            .map(|(id, path, title, season, ep, end, locks)| {
                let locked = serde_json::from_str::<Vec<String>>(&locks)
                    .unwrap_or_default()
                    .iter()
                    .any(|f| f == "episode" || f == "season");
                let known = season
                    .zip(ep)
                    .and_then(|(sn, e)| listed_eps.get(&(sn as i32, e as i32)))
                    .map(|m| wms_scan::sidecars::clean::line(&m.title, 200));
                EpisodeRow {
                    id,
                    file: path.rsplit(['/', '\\']).next().unwrap_or("").to_string(),
                    title,
                    season: season.map(|n| n as i32),
                    episode: ep.map(|n| n as i32),
                    episode_end: end.map(|n| n as i32),
                    locked,
                    known,
                }
            })
            .collect();
        let listed = listed_eps
            .iter()
            .take(5000)
            .map(|((sn, e), m)| EpisodeListing {
                season: *sn,
                episode: *e,
                title: wms_scan::sidecars::clean::line(&m.title, 200),
                aired: wms_scan::sidecars::clean::line(&m.aired, 20),
            })
            .collect();
        Ok(EpisodeMap { rows, listed, source: provider.map(|(s, _)| s.label()), note })
    }

    /// Renumbers some of a show's files, locks the numbers so a scan keeps them, and fills each from what its source
    /// says that number is (LIB-051). Only files of this show can be touched. Returns how many changed.
    pub async fn remap_episodes(
        &self,
        show: i64,
        list: Vec<EpisodeNumber>,
        account: Option<i64>,
        s: &Sources,
    ) -> Result<usize, Error> {
        if list.is_empty() || list.len() > 5000 {
            return Err(Error::invalid("episodes", "Nothing to renumber."));
        }
        let inp = self.db.read(move |c| read_inputs(c, show)).await?;
        let provider = inp.title.state.provider.clone();
        let eps = match &provider {
            Some((src, id)) if !id.is_empty() => s.meta.series_episodes(inp.lib.lib, Some(src), id).await.ok(),
            _ => None,
        };
        let lib = inp.lib.id;
        let country = inp.lib.country.clone();
        let n = self
            .db
            .write(move |tx| {
                let batch = history::new_batch();
                let mut changed = 0;
                for num in &list {
                    let mut t = store::load(tx, num.id)?;
                    let in_show: bool = tx.query_row(
                        "SELECT EXISTS (SELECT 1 FROM items e LEFT JOIN items s ON s.id = e.parent_id
                           WHERE e.id = ?1 AND e.kind = 'episode' AND (e.parent_id = ?2 OR s.parent_id = ?2))",
                        [num.id, show],
                        |r| r.get(0),
                    )?;
                    if !in_show {
                        return Err(Error::invalid("episodes", format!("That file ({}) isn't an episode of this show.", num.id)));
                    }
                    let before = t.state.clone();
                    history::remember(tx, &t, &batch, "renumber", account)?;
                    let did = merge::remap_episode(&mut t.state, num, provider.as_ref().map(|(s, _)| s), eps.as_ref())
                        .map_err(|e| Error::invalid("episodes", e.0))?;
                    if did && t.state != before {
                        store::save(tx, &mut t, &country)?;
                        changed += 1;
                    } else {
                        tx.execute(
                            "DELETE FROM item_history WHERE id = (SELECT max(id) FROM item_history WHERE item_id = ?1 AND batch = ?2)",
                            wms_db::rusqlite::params![num.id, batch],
                        )?;
                    }
                }
                Ok::<_, Error>(changed)
            })
            .await?;
        self.core.tell(Change::Items { library: lib });
        Ok(n)
    }
}
