// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The timeline of a home: what an account watched and listened to, and what was added, month by month. The watching and
//! listening are the account's own, from its play log, and nobody else's. Everything keeps to what the account may see.
//! Totals and top lists for a year are Year in review's (`activity`); this is the titles themselves.

use jiff::civil::Date;
use wms_core::{Feature, Viewer};
use wms_db::rusqlite::{Connection, OptionalExtension, params_from_iter, types::Value};

use crate::activity::{LOGGED, SHOW_OF};
use crate::items::{self, FROM, Item};
use crate::{Error, Library};

/// One row of a month: what was done with some titles, or which kinds of them were added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TimelinePart {
    /// What the account watched.
    Watched,
    /// What the account listened to, by album.
    Listened,
    /// Movies, videos and shows that were added.
    Titles,
    /// Games that were added.
    Games,
    /// Music and audio that was added, by album.
    Music,
    /// Books and comics that were added.
    Books,
    /// Photos that were added.
    Photos,
}

impl TimelinePart {
    /// Every part, in the order a month shows them.
    pub const ALL: [TimelinePart; 7] =
        [Self::Watched, Self::Listened, Self::Titles, Self::Games, Self::Music, Self::Books, Self::Photos];

    /// Its word in a page's request.
    pub fn word(self) -> &'static str {
        match self {
            Self::Watched => "watched",
            Self::Listened => "listened",
            Self::Titles => "titles",
            Self::Games => "games",
            Self::Music => "music",
            Self::Books => "books",
            Self::Photos => "photos",
        }
    }

    /// The part a word names.
    pub fn from_word(word: &str) -> Option<TimelinePart> {
        Self::ALL.into_iter().find(|p| p.word() == word)
    }

    /// Whether it is the account's own record, rather than what was added.
    pub fn own(self) -> bool {
        matches!(self, Self::Watched | Self::Listened)
    }

    /// Which titles of the log or of the library are in it.
    fn kinds(self) -> String {
        let one = match self {
            Self::Watched => "i.kind <> 'track'",
            Self::Listened => "i.kind = 'track'",
            Self::Titles | Self::Games => "i.kind IN ('movie', 'video', 'episode')",
            Self::Music => "i.kind = 'track'",
            Self::Books => "i.kind IN ('book', 'comic')",
            Self::Photos => "i.kind = 'photo'",
        };
        match self {
            Self::Titles => format!("{one} AND NOT {GAME}"),
            Self::Games => format!("{one} AND {GAME}"),
            _ => one.to_owned(),
        }
    }
}

/// A title that is a game: what a module calls one, or whatever is in a games library.
const GAME: &str = "(coalesce(json_extract(i.extra, '$.moduleKind'), '') = 'game'
    OR i.library_id IN (SELECT id FROM libraries WHERE kind = 'games'))";

/// One title of a month, a show standing for its episodes and an album for its songs.
#[derive(Debug, Clone)]
pub struct TimelineCard {
    /// The title.
    pub item: Item,
    /// Time spent on it in the month; 0 for what was added.
    pub seconds: f64,
    /// How many episodes or songs of it are in the month.
    pub count: i64,
}

/// What an episode or a song is shown as.
fn card_of() -> String {
    format!(
        "CASE WHEN i.kind = 'episode' THEN coalesce(({SHOW_OF}), i.id)
              WHEN i.kind = 'track' AND p.kind = 'album' THEN p.id ELSE i.id END"
    )
}

/// The month after, or `None` past the last year there is.
fn after(year: i64, month: u32) -> (i64, u32) {
    if month >= 12 { (year + 1, 1) } else { (year, month + 1) }
}

/// When a month starts on the server's calendar, in seconds since 1970.
fn starts(year: i64, month: u32) -> i64 {
    let date = i16::try_from(year).ok().zip(i8::try_from(month).ok()).and_then(|(y, m)| Date::new(y, m, 1).ok());
    date.and_then(|d| d.at(0, 0, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::system()).ok())
        .map_or(0, |z| z.timestamp().as_second())
}

/// The first day of a month as the play log writes days.
fn first_day(year: i64, month: u32) -> i64 {
    year * 10_000 + i64::from(month) * 100
}

/// What of the account's own record in a stretch of days it may see: the condition and its values, over [`LOGGED`].
fn logged(viewer: &Viewer, from: i64, to: i64) -> (String, Vec<Value>) {
    let (limits_sql, limit_args) = items::limits(viewer);
    // A title only touched in a month was not watched or listened to: under a minute of it, or under half of one
    // that is shorter than two.
    let sql = format!(
        "pl.account_id = ? AND pl.day >= ? AND pl.day < ? AND i.missing = 0 AND i.hidden = 0 AND ({limits_sql})
           AND (SELECT sum(t.seconds) FROM play_log t
                 WHERE t.account_id = pl.account_id AND t.item_id = pl.item_id AND t.day / 100 = pl.day / 100)
               >= min(60.0, coalesce(i.runtime_ms / 2000.0, 60.0))"
    );
    let mut args = vec![Value::Integer(viewer.account.id), Value::Integer(from), Value::Integer(to)];
    args.extend(limit_args);
    (sql, args)
}

/// What was added in a stretch of time that the account may see, over [`FROM`]. A trailer or another copy of a title is
/// not news of its own.
fn added(viewer: &Viewer, from: i64, to: i64) -> (String, Vec<Value>) {
    let (limits_sql, limit_args) = items::limits(viewer);
    // Naming the libraries lets their index of when things were added find the stretch.
    let sql = format!(
        "i.library_id IN (SELECT id FROM libraries) AND i.added_at >= ? AND i.added_at < ? AND i.missing = 0
           AND i.hidden = 0 AND i.id NOT IN (SELECT item_id FROM item_links) AND ({limits_sql})"
    );
    let mut args = vec![Value::Integer(from), Value::Integer(to)];
    args.extend(limit_args);
    (sql, args)
}

/// Whether the account has a record of its own to show.
fn keeps_record(viewer: &Viewer) -> bool {
    viewer.may(Feature::Activity).is_ok()
}

fn years(c: &Connection, viewer: &Viewer) -> Result<Vec<i64>, Error> {
    let mut all = std::collections::BTreeSet::new();
    if keeps_record(viewer) {
        let (filter, args) = logged(viewer, 0, i64::MAX);
        let sql = format!("SELECT DISTINCT pl.day / 10000 FROM {LOGGED} WHERE {filter}");
        for year in c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get::<_, i64>(0))? {
            all.insert(year?);
        }
    }
    let (filter, args) = added(viewer, 1, i64::MAX);
    let kinds = "i.kind IN ('movie', 'video', 'episode', 'track', 'book', 'comic', 'photo')";
    let sql = format!(
        "SELECT DISTINCT CAST(strftime('%Y', i.added_at, 'unixepoch', 'localtime') AS INTEGER) FROM {FROM}
         WHERE {filter} AND {kinds}"
    );
    for year in c.prepare(&sql)?.query_map(params_from_iter(&args), |r| r.get::<_, i64>(0))? {
        all.insert(year?);
    }
    Ok(all.into_iter().rev().filter(|y| (2000..=3000).contains(y)).collect())
}

fn months(c: &Connection, viewer: &Viewer, year: i64) -> Result<Vec<(u32, Vec<TimelinePart>)>, Error> {
    let mut found: std::collections::BTreeMap<u32, std::collections::BTreeSet<TimelinePart>> = Default::default();
    if keeps_record(viewer) {
        let (filter, args) = logged(viewer, first_day(year, 1), first_day(year + 1, 1));
        let sql = format!("SELECT DISTINCT pl.day / 100 % 100, i.kind = 'track' FROM {LOGGED} WHERE {filter}");
        let mut stmt = c.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(&args))?;
        while let Some(r) = rows.next()? {
            let part = if r.get(1)? { TimelinePart::Listened } else { TimelinePart::Watched };
            found.entry(r.get(0)?).or_default().insert(part);
        }
    }
    let (filter, args) = added(viewer, starts(year, 1), starts(year + 1, 1));
    let sql = format!(
        "SELECT DISTINCT CAST(strftime('%m', i.added_at, 'unixepoch', 'localtime') AS INTEGER), i.kind,
                {GAME}
         FROM {FROM} WHERE {filter}"
    );
    let mut stmt = c.prepare(&sql)?;
    let mut rows = stmt.query(params_from_iter(&args))?;
    while let Some(r) = rows.next()? {
        let kind: String = r.get(1)?;
        let part = match kind.as_str() {
            "movie" | "video" | "episode" if r.get(2)? => TimelinePart::Games,
            "movie" | "video" | "episode" => TimelinePart::Titles,
            "track" => TimelinePart::Music,
            "book" | "comic" => TimelinePart::Books,
            "photo" => TimelinePart::Photos,
            _ => continue,
        };
        found.entry(r.get(0)?).or_default().insert(part);
    }
    Ok(found.into_iter().rev().map(|(month, parts)| (month, parts.into_iter().collect())).collect())
}

/// One page of a part of a month, the latest first, and how many there are.
fn cards(
    c: &Connection,
    viewer: &Viewer,
    (year, month): (i64, u32),
    part: TimelinePart,
    offset: usize,
    limit: usize,
) -> Result<(Vec<TimelineCard>, usize), Error> {
    if part.own() && !keeps_record(viewer) {
        return Ok((Vec::new(), 0));
    }
    let (next_year, next) = after(year, month);
    let ((filter, args), from, latest, seconds) = if part.own() {
        let within = logged(viewer, first_day(year, month), first_day(next_year, next));
        (within, LOGGED, "max(pl.day)", "sum(pl.seconds)")
    } else {
        let within = added(viewer, starts(year, month), starts(next_year, next));
        (within, FROM, "max(i.added_at)", "0.0")
    };
    let sql = format!(
        "SELECT {card}, {latest}, {seconds}, count(DISTINCT i.id) FROM {from} WHERE {filter} AND {kinds}
         GROUP BY 1 ORDER BY 2 DESC, 1 DESC",
        card = card_of(),
        kinds = part.kinds()
    );
    let all: Vec<(i64, f64, i64)> = c
        .prepare(&sql)?
        .query_map(params_from_iter(&args), |r| Ok((r.get(0)?, r.get(2)?, r.get(3)?)))?
        .collect::<Result<_, _>>()?;
    let total = all.len();
    let mut out = Vec::new();
    for (id, seconds, count) in all.into_iter().skip(offset).take(limit) {
        // The show or album that stands for them has to be theirs to see too.
        if let Some(item) = shown(c, viewer, id)? {
            out.push(TimelineCard { item, seconds, count });
        }
    }
    Ok((out, total))
}

/// A title, if the viewer may see it and it isn't kept off the menus.
pub(crate) fn shown(c: &Connection, viewer: &Viewer, id: i64) -> Result<Option<Item>, Error> {
    let hidden: Option<bool> =
        c.prepare_cached("SELECT hidden FROM items WHERE id = ?1")?.query_row([id], |r| r.get(0)).optional()?;
    if hidden != Some(false) {
        return Ok(None);
    }
    match items::get(c, viewer, id) {
        Ok(item) => Ok(Some(item)),
        Err(Error::NotFound) => Ok(None),
        Err(e) => Err(e),
    }
}

impl Library {
    /// The years with something for this viewer's timeline, newest first.
    pub async fn timeline_years(&self, viewer: &Viewer) -> Result<Vec<i64>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| years(c, &viewer)).await
    }

    /// The months of a year with something in them, newest first, and what each has.
    pub async fn timeline_months(&self, viewer: &Viewer, year: i64) -> Result<Vec<(u32, Vec<TimelinePart>)>, Error> {
        if !(2000..=3000).contains(&year) {
            return Err(Error::invalid("year", "That isn't a year."));
        }
        let viewer = viewer.clone();
        self.db.read(move |c| months(c, &viewer, year)).await
    }

    /// One page of a part of a month, the latest first, and how many there are.
    pub async fn timeline(
        &self,
        viewer: &Viewer,
        month: (i64, u32),
        part: TimelinePart,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<TimelineCard>, usize), Error> {
        if !(2000..=3000).contains(&month.0) || !(1..=12).contains(&month.1) {
            return Err(Error::invalid("month", "That isn't a month."));
        }
        let viewer = viewer.clone();
        self.db.read(move |c| cards(c, &viewer, month, part, offset, limit)).await
    }
}
