// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an account watched, day by day: for itself, and for whoever looks after a child's or a guest's.

use wms_core::{Feature, Viewer};
use wms_db::rusqlite::{Connection, params_from_iter, types::Value};

use crate::activity::{LOGGED, SHOW_OF, day_number};
use crate::items::{self, ItemKind};
use crate::{Error, Library};

/// The most entries on a page.
const MOST: u32 = 200;

/// Which part of a history to read.
#[derive(Debug, Clone, Default)]
pub struct HistoryQuery {
    /// Only the last this many days, today included.
    pub days: Option<u16>,
    /// Where the page before ended.
    pub cursor: Option<String>,
    /// How many entries, at most 200; 50 when 0.
    pub limit: u32,
}

/// One title on one day.
#[derive(Debug, Clone, PartialEq)]
pub struct WatchedEntry {
    /// The day, as YYYYMMDD on the server's calendar.
    pub day: i64,
    /// The title.
    pub item: i64,
    /// What it is.
    pub kind: ItemKind,
    /// Its name.
    pub title: String,
    /// The show an episode is from: its number and its name.
    pub show: Option<(i64, String)>,
    /// How long it was watched that day.
    pub seconds: f64,
}

/// A page of a history, the newest day first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct History {
    /// The entries.
    pub entries: Vec<WatchedEntry>,
    /// The cursor of the page after this one, when there is one.
    pub next: Option<String>,
}

fn read_cursor(cursor: &str) -> Result<(i64, i64), Error> {
    let parts = cursor.split_once('-').and_then(|(day, item)| Some((day.parse().ok()?, item.parse().ok()?)));
    parts.ok_or_else(|| Error::invalid("cursor", "That cursor isn't from this list."))
}

/// What `account` watched, as far as `viewer` may see the titles.
fn history(c: &Connection, viewer: &Viewer, account: i64, query: &HistoryQuery) -> Result<History, Error> {
    let (limits_sql, mut args) = items::limits(viewer);
    let mut filter = format!("i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND pl.account_id = ?");
    args.push(Value::Integer(account));
    if let Some(days) = query.days {
        let first = jiff::ZonedDateTime::now().date().checked_sub(jiff::Span::new().days(i64::from(days.max(1)) - 1));
        filter.push_str(" AND pl.day >= ?");
        args.push(Value::Integer(first.map_or(0, day_number)));
    }
    if let Some(cursor) = &query.cursor {
        let (day, item) = read_cursor(cursor)?;
        filter.push_str(" AND (pl.day, pl.item_id) < (?, ?)");
        args.extend([Value::Integer(day), Value::Integer(item)]);
    }
    let limit = if query.limit == 0 { 50 } else { query.limit.min(MOST) } as usize;
    args.push(Value::Integer(limit as i64 + 1));
    let sql = format!(
        "SELECT pl.day, i.id, i.kind, i.title, s.id, s.title, pl.seconds
         FROM {LOGGED} LEFT JOIN items s ON s.id = ({SHOW_OF}) AND s.id <> i.id
         WHERE {filter} ORDER BY pl.day DESC, pl.item_id DESC LIMIT ?"
    );
    let mut entries: Vec<WatchedEntry> = c
        .prepare_cached(&sql)?
        .query_map(params_from_iter(&args), |r| {
            let kind: String = r.get(2)?;
            Ok(WatchedEntry {
                day: r.get(0)?,
                item: r.get(1)?,
                kind: ItemKind::from_word(&kind).unwrap_or(ItemKind::Video),
                title: r.get(3)?,
                show: r.get::<_, Option<i64>>(4)?.zip(r.get::<_, Option<String>>(5)?),
                seconds: r.get(6)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    let more = entries.len() > limit;
    entries.truncate(limit);
    let next = entries.last().filter(|_| more).map(|e| format!("{}-{}", e.day, e.item));
    Ok(History { entries, next })
}

/// Forgets an account's statistics and daily record.
pub(crate) fn clear(c: &Connection, account: i64) -> Result<(), Error> {
    c.execute("DELETE FROM item_stats WHERE account_id = ?1", [account])?;
    c.execute("DELETE FROM play_log WHERE account_id = ?1", [account])?;
    Ok(())
}

impl Library {
    /// What the viewer watched, the newest day first.
    pub async fn watch_history(&self, viewer: &Viewer, query: HistoryQuery) -> Result<History, Error> {
        viewer.may(Feature::Activity)?;
        let viewer = viewer.clone();
        self.db.read(move |c| history(c, &viewer, viewer.account.id, &query)).await
    }

    /// What a child's or a guest's account watched, for whoever looks after it.
    pub async fn history_of(&self, viewer: &Viewer, account: i64, query: HistoryQuery) -> Result<History, Error> {
        let viewer = viewer.clone();
        let read = self.db.read(move |c| {
            wms_core::history_watched_over(c, &viewer, account)?;
            history(c, &viewer, account, &query)
        });
        read.await
    }

    /// Forgets what a child's or a guest's account watched, for whoever looks after it. The account's places, likes and
    /// lists stay.
    pub async fn clear_history_of(&self, viewer: &Viewer, account: i64) -> Result<(), Error> {
        let (person, by) = (viewer.clone(), viewer.account.id);
        let write = self.db.write(move |tx| {
            wms_core::history_watched_over(tx, &person, account)?;
            clear(tx, account)
        });
        write.await?;
        tracing::info!(target: "auth", audit = true, account, by, "a profile's watch history was cleared");
        Ok(())
    }
}
