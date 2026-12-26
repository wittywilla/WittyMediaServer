// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an account watched, liked and put aside for later, in a form it can take along: written out, and read in again
//! here or on another server.
//!
//! Titles have other numbers on another server, so each is told by its numbers in the open catalogues, and by its name.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use wms_core::{Feature, Viewer};
use wms_db::rusqlite::{Connection, params, params_from_iter, types::Value};
use wms_scan::sidecars::nfo::{self, NfoKind, NfoSettings};

use crate::activity::SHOW_OF;
use crate::items::{self, FROM};
use crate::{Error, Library};

/// One title of a taken-along history.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    /// `movie`, `episode`, `song` and so on.
    pub kind: String,
    /// Its name.
    pub title: String,
    /// The year it came out.
    pub year: Option<i64>,
    /// Its numbers in the catalogues, by catalogue.
    pub ids: BTreeMap<String, String>,
    /// The show an episode is from.
    pub show: Option<String>,
    /// That show's numbers in the catalogues.
    pub show_ids: BTreeMap<String, String>,
    /// An episode's season.
    pub season: Option<i64>,
    /// Its number in its season or album.
    pub number: Option<i64>,
    /// Who a song is by.
    pub artist: Option<String>,
    /// The album it is on.
    pub album: Option<String>,
    /// Whether it was watched to the end.
    pub watched: bool,
    /// How often.
    pub plays: i64,
    /// Where they are in it.
    pub position_ms: i64,
    /// When that last changed, in seconds since 1970. `None`: it was never started.
    pub at: Option<i64>,
    /// 1 when they like it, -1 when they don't, and 0 for neither.
    pub reaction: i64,
    /// Whether it is in their Watch later.
    pub later: bool,
    /// How many seconds of it they watched on which day (YYYYMMDD).
    pub days: Vec<(i64, f64)>,
}

/// What came of reading a history in.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TakenIn {
    /// How many of its titles are here.
    pub found: usize,
    /// Those that aren't, by their places in what was given.
    pub missing: Vec<usize>,
}

fn json(text: &str) -> BTreeMap<String, String> {
    let read: BTreeMap<String, serde_json::Value> = serde_json::from_str(text).unwrap_or_default();
    let word = |v: serde_json::Value| match v {
        serde_json::Value::String(s) => s,
        other => other.to_string(),
    };
    read.into_iter().map(|(k, v)| (k, word(v))).filter(|(_, v)| !v.is_empty()).collect()
}

/// A name without case, spaces and marks, so that two ways of writing one meet.
fn bare(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// What tells a title, the surest first.
fn told_by(k: &Kept) -> Vec<(u8, String)> {
    let mut by: Vec<(u8, String)> = k.ids.iter().map(|(of, id)| (0, format!("id/{}/{of}/{id}", k.kind))).collect();
    if k.kind == "episode" {
        let Some((season, number)) = k.season.zip(k.number) else {
            // One without a number, as a daily show's may be, is told by its show and its own name.
            let (show, title) = (k.show.as_deref().map(bare).unwrap_or_default(), bare(&k.title));
            if !show.is_empty() && !title.is_empty() {
                by.push((2, format!("named/{show}/{title}")));
            }
            return by;
        };
        by.extend(k.show_ids.iter().map(|(of, id)| (1, format!("of/{of}/{id}/{season}/{number}"))));
        if let Some(show) = k.show.as_deref().map(bare).filter(|s| !s.is_empty()) {
            by.push((2, format!("in/{show}/{season}/{number}")));
        }
        return by;
    }
    // Every show has a first season: one is told by its show.
    if k.kind == "season" {
        let Some(number) = k.number else { return by };
        by.extend(k.show_ids.iter().map(|(of, id)| (1, format!("season/{of}/{id}/{number}"))));
        if let Some(show) = k.show.as_deref().map(bare).filter(|s| !s.is_empty()) {
            by.push((2, format!("season-in/{show}/{number}")));
        }
        return by;
    }
    let title = bare(&k.title);
    if title.is_empty() {
        return by;
    }
    if let Some(artist) = k.artist.as_deref().map(bare).filter(|a| !a.is_empty()) {
        let album = k.album.as_deref().map(bare).unwrap_or_default();
        by.push((2, format!("by/{}/{artist}/{album}/{title}", k.kind)));
        by.push((3, format!("by/{}/{artist}/{title}", k.kind)));
    } else if let Some(year) = k.year {
        by.push((2, format!("name/{}/{title}/{year}", k.kind)));
    } else {
        by.push((3, format!("name/{}/{title}", k.kind)));
    }
    by
}

/// The titles a filter leaves, as they are told.
pub(crate) fn told(c: &Connection, filter: &str, args: &[Value], mut each: impl FnMut(i64, Kept)) -> Result<(), Error> {
    let sql = format!(
        "SELECT i.id, i.kind, i.title, i.year, i.ids, s.title, s.ids, CASE WHEN p.kind = 'season' THEN p.number END, i.number,
                coalesce(i.album_artist, i.artist), i.album
         FROM {FROM} LEFT JOIN items s ON s.id = ({SHOW_OF}) AND s.id <> i.id WHERE {filter}"
    );
    let mut query = c.prepare(&sql)?;
    let mut rows = query.query(params_from_iter(args))?;
    while let Some(r) = rows.next()? {
        let kept = Kept {
            kind: r.get(1)?,
            title: r.get(2)?,
            year: r.get(3)?,
            ids: json(&r.get::<_, String>(4)?),
            show: r.get(5)?,
            show_ids: r.get::<_, Option<String>>(6)?.map(|t| json(&t)).unwrap_or_default(),
            season: r.get(7)?,
            number: r.get(8)?,
            artist: r.get(9)?,
            album: r.get(10)?,
            ..Kept::default()
        };
        each(r.get(0)?, kept);
    }
    Ok(())
}

/// The titles the viewer may see, for a WHERE.
pub(crate) fn seen_by(viewer: &Viewer) -> (String, Vec<Value>) {
    let (limits, args) = items::limits(viewer);
    (format!("i.missing = 0 AND i.hidden = 0 AND ({limits})"), args)
}

fn take_along(c: &Connection, viewer: &Viewer) -> Result<Vec<Kept>, Error> {
    let account = viewer.account.id;
    let (seen, mut args) = seen_by(viewer);
    let filter = format!(
        "{seen} AND i.id IN (SELECT item_id FROM progress WHERE account_id = ?
           UNION SELECT item_id FROM item_reactions WHERE account_id = ? UNION SELECT item_id FROM play_log WHERE account_id = ?
           UNION SELECT x.item_id FROM collection_items x JOIN collections l ON l.id = x.collection_id
             WHERE l.owner_id = ? AND l.system = 'watchlater') ORDER BY i.id"
    );
    args.extend(std::iter::repeat_n(Value::Integer(account), 4));
    let mut all: Vec<(i64, Kept)> = Vec::new();
    told(c, &filter, &args, |id, kept| all.push((id, kept)))?;
    let place: HashMap<i64, usize> = all.iter().enumerate().map(|(at, (id, _))| (*id, at)).collect();

    let sql = "SELECT item_id, watched, play_count, position_ms, updated_at FROM progress WHERE account_id = ?1";
    let mut query = c.prepare(sql)?;
    let mut rows = query.query([account])?;
    while let Some(r) = rows.next()? {
        if let Some(at) = place.get(&r.get(0)?) {
            let k = &mut all[*at].1;
            (k.watched, k.plays, k.position_ms, k.at) = (r.get(1)?, r.get(2)?, r.get(3)?, Some(r.get(4)?));
        }
    }
    let mut query = c.prepare("SELECT item_id, value FROM item_reactions WHERE account_id = ?1")?;
    let mut rows = query.query([account])?;
    while let Some(r) = rows.next()? {
        if let Some(at) = place.get(&r.get(0)?) {
            all[*at].1.reaction = r.get(1)?;
        }
    }
    let mut query = c.prepare("SELECT item_id, day, seconds FROM play_log WHERE account_id = ?1 ORDER BY day")?;
    let mut rows = query.query([account])?;
    while let Some(r) = rows.next()? {
        if let Some(at) = place.get(&r.get(0)?) {
            all[*at].1.days.push((r.get(1)?, r.get(2)?));
        }
    }
    let sql = "SELECT x.item_id FROM collection_items x JOIN collections l ON l.id = x.collection_id
               WHERE l.owner_id = ?1 AND l.system = 'watchlater'";
    let mut query = c.prepare(sql)?;
    let mut rows = query.query([account])?;
    while let Some(r) = rows.next()? {
        if let Some(at) = place.get(&r.get(0)?) {
            all[*at].1.later = true;
        }
    }
    Ok(all.into_iter().map(|(_, k)| k).collect())
}

/// Told only by its name: another title may have the same.
pub(crate) const BY_NAME: u8 = 3;

/// Which titles here each of these is, and how surely: 0 by its own number, up to [`BY_NAME`]. A title that is here
/// twice is both.
pub(crate) fn found<'a>(
    c: &Connection,
    viewer: &Viewer,
    list: impl IntoIterator<Item = &'a Kept>,
) -> Result<Vec<(u8, Vec<i64>)>, Error> {
    found_among(c, seen_by(viewer), list)
}

/// [`found`] among the titles a WHERE names.
pub(crate) fn found_among<'a>(
    c: &Connection,
    (seen, args): (String, Vec<Value>),
    list: impl IntoIterator<Item = &'a Kept>,
) -> Result<Vec<(u8, Vec<i64>)>, Error> {
    let mut wanted: HashMap<String, Vec<(usize, u8)>> = HashMap::new();
    let mut many = 0;
    for (at, kept) in list.into_iter().enumerate() {
        many = at + 1;
        for (sure, key) in told_by(kept) {
            wanted.entry(key).or_default().push((at, sure));
        }
    }
    let mut best: Vec<(u8, Vec<i64>)> = vec![(u8::MAX, Vec::new()); many];
    told(c, &seen, &args, |id, here| {
        let mut keys = told_by(&here);
        // One written down without its year is looked for by its name alone.
        if here.artist.is_none() && !matches!(here.kind.as_str(), "episode" | "season") {
            keys.push((BY_NAME, format!("name/{}/{}", here.kind, bare(&here.title))));
        }
        for (_, key) in keys {
            for (at, sure) in wanted.get(&key).into_iter().flatten() {
                let (was, ids) = &mut best[*at];
                if *sure < *was {
                    (*was, *ids) = (*sure, vec![id]);
                } else if *sure == *was && !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
    })?;
    Ok(best)
}

fn put(tx: &Connection, account: i64, item: i64, k: &Kept, now: i64) -> Result<(), Error> {
    if let Some(at) = k.at {
        // What was watched here later than that stays as it is.
        tx.execute(
            "INSERT INTO progress (account_id, item_id, position_ms, runtime_ms, watched, play_count, updated_at)
             SELECT ?1, id, CASE WHEN ?4 THEN 0 ELSE min(?3, coalesce(runtime_ms, ?3)) END, runtime_ms, ?4, ?5, ?6 FROM items
             WHERE id = ?2
             ON CONFLICT (account_id, item_id) DO UPDATE SET play_count = max(play_count, excluded.play_count),
               position_ms = CASE WHEN excluded.updated_at > updated_at THEN excluded.position_ms ELSE position_ms END,
               watched = CASE WHEN excluded.updated_at > updated_at THEN excluded.watched ELSE watched END,
               updated_at = max(updated_at, excluded.updated_at)",
            params![account, item, k.position_ms.max(0), k.watched, k.plays.clamp(0, 100_000), at.clamp(0, now)],
        )?;
    }
    if k.reaction != 0 {
        tx.execute(
            "INSERT OR IGNORE INTO item_reactions (account_id, item_id, value, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![account, item, k.reaction.signum(), now],
        )?;
    }
    for (day, seconds) in k.days.iter().filter(|(_, s)| *s > 0.0) {
        // Reading the same file in twice counts nothing twice.
        tx.execute(
            "INSERT INTO play_log (account_id, item_id, day, seconds) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (account_id, item_id, day) DO UPDATE SET seconds = max(seconds, excluded.seconds)",
            params![account, item, day, seconds.min(86_400.0)],
        )?;
    }
    Ok(())
}

impl Library {
    /// Everything the viewer watched, liked and put aside, to take along.
    pub async fn history_to_take(&self, viewer: &Viewer) -> Result<Vec<Kept>, Error> {
        viewer.may(Feature::Activity)?;
        let viewer = viewer.clone();
        self.db.read(move |c| take_along(c, &viewer)).await
    }

    /// Reads a history in for the viewer, among the titles they may see. One they may not see is told as missing, like
    /// one that isn't here.
    pub async fn take_history_in(&self, viewer: &Viewer, list: Vec<Kept>) -> Result<TakenIn, Error> {
        viewer.may(Feature::Activity)?;
        let viewer = viewer.clone();
        let write = self.db.write(move |tx| {
            let (now, account) = (crate::now(), viewer.account.id);
            let mut came = TakenIn::default();
            let mut later = Vec::new();
            for (at, (kept, (_, ids))) in list.iter().zip(found(tx, &viewer, &list)?).enumerate() {
                if ids.is_empty() {
                    came.missing.push(at);
                    continue;
                }
                came.found += 1;
                for id in ids {
                    put(tx, account, id, kept, now)?;
                    if kept.later {
                        later.push(id);
                    }
                }
            }
            if !later.is_empty() {
                crate::collections::put_aside(tx, &viewer, &later)?;
            }
            Ok::<_, Error>(came)
        });
        let came = write.await?;
        tracing::info!(found = came.found, missing = came.missing.len(), "a watch history was read in");
        Ok(came)
    }
}

/// A film or an episode, with where its NFO may be.
struct Beside {
    item: i64,
    kind: NfoKind,
    nfo: Vec<PathBuf>,
}

/// The films, episodes and music videos the viewer may see that lie in a file of their own.
fn with_files(c: &Connection, viewer: &Viewer) -> Result<Vec<Beside>, Error> {
    let (seen, args) = seen_by(viewer);
    let sql = format!(
        "SELECT i.id, i.kind, (SELECT f.path FROM media_files f WHERE f.item_id = i.id AND f.missing = 0 ORDER BY f.part LIMIT 1)
         FROM {FROM} WHERE {seen} AND i.kind IN ('movie', 'episode')"
    );
    let mut query = c.prepare(&sql)?;
    let mut rows = query.query(params_from_iter(args))?;
    let mut all = Vec::new();
    while let Some(r) = rows.next()? {
        let Some(path) = r.get::<_, Option<String>>(2)?.map(PathBuf::from) else { continue };
        let (Some(folder), Some(base)) = (path.parent(), path.file_stem()) else { continue };
        let film = r.get::<_, String>(1)? == "movie";
        let mut nfo = vec![folder.join(format!("{}.nfo", base.to_string_lossy()))];
        if film {
            nfo.push(folder.join("movie.nfo"));
        }
        all.push(Beside { item: r.get(0)?, kind: if film { NfoKind::Movie } else { NfoKind::Episode }, nfo });
    }
    Ok(all)
}

/// What the first of these files says was watched. Without a day of its own, the file's day is taken.
fn watched_in(b: &Beside) -> Option<Kept> {
    // The server's own files say nothing of who watched what.
    let read = |p: &PathBuf| Some((p.clone(), nfo::read_file(p, Some(b.kind), NfoSettings::default()).ok()??));
    let (path, n) = b.nfo.iter().find_map(read)?;
    if !n.watched || nfo::file_is_ours(&path) {
        return None;
    }
    let played = n.last_played.and_then(|(y, m, d)| {
        let day = jiff::civil::Date::new(i16::try_from(y).ok()?, i8::try_from(m).ok()?, i8::try_from(d).ok()?).ok()?;
        Some(day.at(12, 0, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::UTC).ok()?.timestamp().as_second())
    });
    let written = || {
        let at = std::fs::metadata(&path).ok()?.modified().ok()?;
        i64::try_from(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs()).ok()
    };
    Some(Kept { watched: true, plays: n.play_count.max(1), at: Some(played.or_else(written)?), ..Kept::default() })
}

/// How many titles are read at a time before what they say is kept.
const AT_ONCE: usize = 200;

impl Library {
    /// Marks as watched, for the viewer, the films and episodes whose NFO files say they were: what another media server
    /// left beside them. What was watched here later stays as it is. `progress` is told how many of how many were looked
    /// at, and says whether to go on. Gives how many were marked.
    pub async fn watched_from_nfo(
        &self,
        viewer: &Viewer,
        mut progress: impl FnMut(usize, usize) -> bool + Send,
    ) -> Result<usize, Error> {
        viewer.may(Feature::Activity)?;
        let (asking, account) = (viewer.clone(), viewer.account.id);
        let mut left = self.db.read(move |c| with_files(c, &asking)).await?;
        let (all, mut marked, mut done) = (left.len(), 0, 0);
        while !left.is_empty() && progress(done, all) {
            let some = left.split_off(left.len().saturating_sub(AT_ONCE));
            done += some.len();
            let found = tokio::task::spawn_blocking(move || {
                some.iter().filter_map(|b| Some((b.item, watched_in(b)?))).collect::<Vec<_>>()
            });
            let found = found.await.unwrap_or_default();
            if found.is_empty() {
                continue;
            }
            let kept = self.db.write(move |tx| {
                let (now, mut marked) = (crate::now(), 0);
                for (item, k) in &found {
                    // Gone, or seen here already.
                    let sql = "SELECT EXISTS (SELECT 1 FROM items WHERE id = ?2)
                               AND NOT EXISTS (SELECT 1 FROM progress WHERE account_id = ?1 AND item_id = ?2 AND watched = 1)";
                    if tx.query_row(sql, [account, *item], |r| r.get(0))? {
                        put(tx, account, *item, k, now)?;
                        marked += 1;
                    }
                }
                Ok::<_, Error>(marked)
            });
            marked += kept.await?;
        }
        tracing::info!(looked = done, marked, "watched marks were read from NFO files");
        Ok(marked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_told_by_number_first_and_name_after() {
        let film = Kept {
            kind: "movie".into(),
            title: "The Kite, Again".into(),
            year: Some(2020),
            ids: [("a".to_owned(), "7".to_owned())].into(),
            ..Kept::default()
        };
        assert_eq!(told_by(&film), [(0, "id/movie/a/7".to_owned()), (2, "name/movie/thekiteagain/2020".to_owned())]);
        let part = Kept {
            kind: "episode".into(),
            show: Some("Kites".into()),
            season: Some(1),
            number: Some(2),
            title: "Whatever it is called".into(),
            ..Kept::default()
        };
        assert_eq!(told_by(&part), [(2, "in/kites/1/2".to_owned())]);
        let unnumbered = Kept { number: None, ..part };
        assert_eq!(told_by(&unnumbered), [(2, "named/kites/whateveritiscalled".to_owned())]);
        assert!(told_by(&Kept { kind: "movie".into(), title: "?!".into(), ..Kept::default() }).is_empty());
    }
}
