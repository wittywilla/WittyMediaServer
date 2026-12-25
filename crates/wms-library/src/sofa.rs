// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Something to watch for several people at once: titles none of them has started, that each of them may see, and that
//! fit what they have watched.

use std::collections::{HashMap, HashSet};

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, params_from_iter, types::Value};

use crate::items::{self, FROM};
use crate::{Error, Library};

/// How many titles are weighed for one answer, taken from all over the library.
const WEIGHED: i64 = 400;

/// How long a title `i` takes: a film's length, and of a show its first episode's.
pub(crate) const LENGTH: &str = "CASE WHEN i.kind = 'show' THEN (SELECT e.runtime_ms FROM items e JOIN items s ON s.id = e.parent_id
    WHERE s.parent_id = i.id AND e.kind = 'episode' AND e.missing = 0 AND s.number > 0 ORDER BY s.number, e.number LIMIT 1)
    ELSE i.runtime_ms END";

/// What they are looking for.
#[derive(Debug, Clone, Default)]
pub struct SofaWish {
    /// Films.
    pub films: bool,
    /// Shows, to start with the first episode.
    pub shows: bool,
    /// Nothing longer than this many minutes; of a show, its first episode.
    pub minutes: Option<i64>,
    /// Which draw it is: the same number draws the same titles.
    pub seed: i64,
    /// How many to give.
    pub count: usize,
    /// Titles they said "not today" to.
    pub skip: Vec<i64>,
    /// Home videos, photos and clips too: not an evening's viewing unless asked for.
    pub home: bool,
}

/// How much of what someone finished is of each genre.
fn likes(c: &Connection, account: i64) -> Result<HashMap<String, f64>, Error> {
    let sql = "SELECT lower(v.value), count(*) FROM (SELECT item_id FROM progress WHERE account_id = ?1 AND watched = 1
             ORDER BY updated_at DESC LIMIT 300) w
         JOIN items i ON i.id = w.item_id LEFT JOIN items p ON p.id = i.parent_id LEFT JOIN items g ON g.id = p.parent_id
         JOIN json_each(CASE WHEN i.genres <> '[]' THEN i.genres ELSE coalesce(g.genres, p.genres, '[]') END) v
         WHERE v.type = 'text' GROUP BY 1";
    let counted: HashMap<String, f64> = c
        .prepare(sql)?
        .query_map([account], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as f64)))?
        .collect::<Result<_, _>>()?;
    let most = counted.values().copied().fold(1.0, f64::max);
    Ok(counted.into_iter().map(|(genre, n)| (genre, n / most)).collect())
}

fn picks(c: &Connection, people: &[Viewer], wish: &SofaWish) -> Result<Vec<i64>, Error> {
    let mut args: Vec<Value> = Vec::new();
    let mut filters = vec![
        "i.missing = 0 AND i.hidden = 0".to_owned(),
        "i.id NOT IN (SELECT item_id FROM item_links)".to_owned(),
        match (wish.films, wish.shows) {
            (true, false) => "i.kind = 'movie'",
            (false, true) => "i.kind = 'show'",
            _ => "i.kind IN ('movie', 'show')",
        }
        .to_owned(),
    ];
    if !wish.home {
        filters.push(
            "i.library_id NOT IN (SELECT id FROM libraries WHERE kind IN ('videos', 'photos', 'commercials'))".into(),
        );
    }
    if !wish.skip.is_empty() {
        filters.push(format!("i.id NOT IN ({})", vec!["?"; wish.skip.len()].join(", ")));
        args.extend(wish.skip.iter().map(|id| Value::Integer(*id)));
    }
    for person in people {
        // Each one's own limits, so nobody is shown what they may not see.
        let (limits, theirs) = items::limits(person);
        filters.push(format!("({limits})"));
        args.extend(theirs);
        filters.push(
            "NOT EXISTS (SELECT 1 FROM progress q JOIN items x ON x.id = q.item_id LEFT JOIN items s ON s.id = x.parent_id
               WHERE q.account_id = ? AND (x.id = i.id OR s.id = i.id OR s.parent_id = i.id)
                 AND (q.watched = 1 OR (i.kind = 'show' AND q.position_ms > 0)))"
                .to_owned(),
        );
        args.push(Value::Integer(person.account.id));
    }
    if let Some(minutes) = wish.minutes {
        filters.push(format!("({LENGTH}) BETWEEN 1 AND ?"));
        args.push(Value::Integer(minutes.saturating_mul(60_000)));
    }
    // What the house has voted for comes first, most votes first, two of the three; "three others" goes on down the
    // list, and when it ends the draw is as without it. "One by chance" takes from it every other time.
    let draw = usize::try_from(wish.seed.max(1) - 1).unwrap_or(0);
    let from_list = if wish.count > 1 { wish.count - 1 } else { draw % 2 };
    let sql = format!(
        "SELECT i.id FROM {FROM} JOIN house_list h ON h.item_id = i.id WHERE {}
         ORDER BY (SELECT count(*) FROM house_votes v WHERE v.item_id = i.id) DESC, h.added_at, i.id LIMIT ? OFFSET ?",
        filters.join(" AND ")
    );
    let mut listed_args = args.clone();
    listed_args.push(Value::Integer(from_list as i64));
    listed_args.push(Value::Integer(if wish.count > 1 { draw.saturating_mul(from_list) } else { draw / 2 } as i64));
    let listed: Vec<i64> =
        c.prepare(&sql)?.query_map(params_from_iter(&listed_args), |r| r.get(0))?.collect::<Result<_, _>>()?;
    args.push(Value::Integer(wish.seed.rem_euclid(1_000_003)));
    args.push(Value::Integer(WEIGHED));
    let sql = format!(
        "SELECT i.id, i.genres, i.rating FROM {FROM} WHERE {}
         ORDER BY ((i.id * 7919 + ?) * 104729) % 1000003, i.id LIMIT ?",
        filters.join(" AND ")
    );
    let rows: Vec<(i64, String, Option<f64>)> = c
        .prepare(&sql)?
        .query_map(params_from_iter(&args), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;

    let tastes: Vec<HashMap<String, f64>> = people.iter().map(|p| likes(c, p.account.id)).collect::<Result<_, _>>()?;
    let mut weighed: Vec<(f64, i64, Vec<String>)> = rows
        .into_iter()
        .enumerate()
        .map(|(at, (id, genres, rating))| {
            let genres: Vec<String> = serde_json::from_str::<Vec<String>>(&genres).unwrap_or_default();
            let genres: Vec<String> = genres.iter().map(|g| g.to_lowercase()).collect();
            // As happy as the least happy of them: one person's favourite that bores another isn't for both.
            let fits = tastes
                .iter()
                .filter(|t| !t.is_empty())
                .map(|t| genres.iter().filter_map(|g| t.get(g)).copied().fold(0.0, f64::max))
                .fold(1.0, f64::min);
            // The draw counts too, or the same three would come every time.
            let draw = 1.0 - at as f64 / WEIGHED as f64;
            (fits + rating.unwrap_or(6.0) / 10.0 + draw, id, genres)
        })
        .collect();
    weighed.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));

    // Different ones to choose from: a second of the same first genre waits until there is nothing else.
    let mut seen = HashSet::new();
    let (first, again): (Vec<_>, Vec<_>) =
        weighed.into_iter().partition(|(_, _, genres)| genres.first().is_none_or(|g| seen.insert(g.clone())));
    let others = first.into_iter().chain(again).map(|(_, id, _)| id).filter(|id| !listed.contains(id));
    Ok(listed.iter().copied().chain(others).take(wish.count).collect())
}

impl Library {
    /// How long an evening with it takes: a film's length, or a show's first episode's.
    pub async fn sofa_length(&self, item: i64) -> Option<i64> {
        let sql = format!("SELECT {LENGTH} FROM items i WHERE i.id = ?");
        let found = self.db.read(move |c| Ok::<_, Error>(c.query_row(&sql, [item], |r| r.get::<_, Option<i64>>(0))?));
        found.await.ok().flatten()
    }

    /// Titles for these people to watch together, the best first. Nothing for nobody.
    pub async fn sofa_picks(&self, people: Vec<Viewer>, wish: SofaWish) -> Result<Vec<i64>, Error> {
        if people.is_empty() {
            return Ok(Vec::new());
        }
        self.db.read(move |c| picks(c, &people, &wish)).await
    }
}
