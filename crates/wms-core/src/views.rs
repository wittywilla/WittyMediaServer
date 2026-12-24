// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Saved views: a library filter a profile keeps under a name. Only its owner sees or changes one. A view holds no
//! titles and no permissions: what it shows is whatever its library shows that person, under their limits.

use std::collections::{BTreeMap, BTreeSet};

use wms_db::rusqlite::{Connection, params};

use crate::{Core, Error, Role, Viewer, clean_name, events::Change};

/// The most views one account keeps.
pub const MOST_VIEWS: i64 = 100;
/// The longest name of a view, in characters.
const MOST_NAME: usize = 60;
/// The longest value of one filter, in characters.
const MOST_VALUE: usize = 100;

/// What a view can filter and sort by: the parameters of WittyScreens' FilterBar.
pub const VIEW_KEYS: [&str; 23] = [
    "genre",
    "decade",
    "year",
    "content",
    "resolution",
    "watched",
    "studio",
    "network",
    "tag",
    "audio",
    "subtitle",
    "audioFormat",
    "edition",
    "series",
    "kind",
    "service",
    "reading",
    "format",
    "platform",
    "minRating",
    "within",
    "sort",
    "desc",
];

/// A saved view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedView {
    /// Its number.
    pub id: i64,
    /// The library it filters.
    pub library: i64,
    /// Its name.
    pub name: String,
    /// The filter: [`VIEW_KEYS`] and their values.
    pub filter: BTreeMap<String, String>,
    /// Whether it's a row on Home.
    pub pinned: bool,
    /// The first day of the year (MM-DD) it is a row on Home, or empty for all year.
    pub season_from: String,
    /// The last such day, or empty. Before the first when the season runs over New Year.
    pub season_to: String,
    /// Its place among the person's views, from 0.
    pub position: i64,
}

impl SavedView {
    /// Whether its row is shown on this day of the year: always, unless it has a season.
    #[must_use]
    pub fn in_season(&self, month: i8, day: i8) -> bool {
        let (from, to) = (self.season_from.as_str(), self.season_to.as_str());
        if from.is_empty() || to.is_empty() {
            return true;
        }
        let today = format!("{month:02}-{day:02}");
        let today = today.as_str();
        if from <= to { from <= today && today <= to } else { today >= from || today <= to }
    }
}

/// A view as someone saves it.
#[derive(Debug, Clone, Default)]
pub struct ViewDraft {
    /// Its name.
    pub name: String,
    /// The library it filters.
    pub library: i64,
    /// The filter.
    pub filter: BTreeMap<String, String>,
    /// Whether it's a row on Home.
    pub pinned: bool,
    /// The season's first day (MM-DD), or empty. Given with `season_to`.
    pub season_from: String,
    /// The season's last day, or empty.
    pub season_to: String,
}

/// What to change about a view. What's `None` stays.
#[derive(Debug, Clone, Default)]
pub struct ViewChange {
    /// A new name.
    pub name: Option<String>,
    /// Another library.
    pub library: Option<i64>,
    /// A new filter, in place of the old one.
    pub filter: Option<BTreeMap<String, String>>,
    /// Pinned or not.
    pub pinned: Option<bool>,
    /// Another season, as its first and last day; both empty for all year.
    pub season: Option<(String, String)>,
    /// Its new place among the person's views, from 0. Past the end is the end.
    pub position: Option<usize>,
}

/// A filter as it's kept: known keys with values that make sense. An empty value means "any" and is left out.
fn checked(filter: BTreeMap<String, String>) -> Result<BTreeMap<String, String>, Error> {
    let mut kept = BTreeMap::new();
    for (key, value) in filter {
        let field = format!("/filter/{key}");
        if !VIEW_KEYS.contains(&key.as_str()) {
            return Err(Error::invalid(field, "That isn't something a view can filter by."));
        }
        if value.is_empty() {
            continue;
        }
        let four_digits = || value.len() == 4 && value.bytes().all(|b| b.is_ascii_digit());
        let fine = match key.as_str() {
            // Which orders there are is the FilterBar's to say: the caller checks it against the SDK's list.
            "sort" => value.len() <= 20 && value.bytes().all(|b| b.is_ascii_alphabetic()),
            "desc" => matches!(value.as_str(), "0" | "1"),
            "watched" => matches!(value.as_str(), "yes" | "no"),
            "reading" => matches!(value.as_str(), "reading" | "finished" | "unread"),
            "format" => matches!(value.as_str(), "epub" | "pdf" | "cbz"),
            "year" => four_digits(),
            "decade" => four_digits() && value.ends_with('0'),
            "within" => value.parse::<u16>().is_ok_and(|n| (1..=1440).contains(&n)),
            "minRating" => value.parse::<u8>().is_ok_and(|n| (1..=10).contains(&n)),
            // Genres, studios and the like are whatever the library's files say.
            _ => value.chars().count() <= MOST_VALUE && !value.chars().any(char::is_control),
        };
        if !fine {
            return Err(Error::invalid(field, "That isn't a value this filter has."));
        }
        kept.insert(key, value);
    }
    Ok(kept)
}

fn view_name(name: &str) -> Result<String, Error> {
    let name = clean_name(name, "/name")?;
    if name.chars().count() > MOST_NAME {
        return Err(Error::invalid("/name", format!("A name is at most {MOST_NAME} characters.")));
    }
    Ok(name)
}

/// Whether this is a day of the year, written MM-DD.
fn day_of_year(written: &str) -> bool {
    let Some((month, day)) = written.split_once('-') else { return false };
    let two = |s: &str| (s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<u8>().ok()).flatten();
    let (Some(month), Some(day)) = (two(month), two(day)) else { return false };
    let most = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 29,
        _ => return false,
    };
    (1..=most).contains(&day)
}

/// A season as it's kept: two days of the year, or neither.
fn season(from: &str, to: &str) -> Result<(), Error> {
    if from.is_empty() && to.is_empty() {
        return Ok(());
    }
    for (field, day) in [("/seasonFrom", from), ("/seasonTo", to)] {
        if !day_of_year(day) {
            return Err(Error::invalid(field, "Give both the first and the last day."));
        }
    }
    Ok(())
}

/// A guest's account is whoever is visiting, so it keeps nothing.
fn may_keep(viewer: &Viewer) -> Result<(), Error> {
    if viewer.account.role == Role::Guest {
        return Err(Error::NotAllowed("A guest can't save views."));
    }
    Ok(())
}

/// The libraries there are that this person may open.
fn open_libraries(c: &Connection, viewer: &Viewer) -> Result<BTreeSet<i64>, Error> {
    let mut query = c.prepare_cached("SELECT id FROM libraries")?;
    let all = query.query_map([], |r| r.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?;
    Ok(all.into_iter().filter(|id| viewer.limits.allows_library(*id)).collect())
}

fn may_open(c: &Connection, viewer: &Viewer, library: i64) -> Result<(), Error> {
    if !open_libraries(c, viewer)?.contains(&library) {
        return Err(Error::invalid("/libraryId", "There's no such library."));
    }
    Ok(())
}

/// Every view the account keeps, in order, those of libraries it may no longer open included.
fn all_views(c: &Connection, account: i64) -> Result<Vec<SavedView>, Error> {
    let mut query = c.prepare_cached(
        "SELECT id, library_id, name, filter, pinned, season_from, season_to FROM saved_views
         WHERE account_id = ?1 ORDER BY position, id",
    )?;
    let rows = query.query_map([account], |r| {
        let filter: String = r.get(3)?;
        Ok(SavedView {
            id: r.get(0)?,
            library: r.get(1)?,
            name: r.get(2)?,
            // One that no longer reads filters nothing.
            filter: serde_json::from_str(&filter).unwrap_or_default(),
            pinned: r.get(4)?,
            season_from: r.get(5)?,
            season_to: r.get(6)?,
            position: 0,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The views this person is shown: their own, of libraries they may open, numbered from 0.
fn shown_views(c: &Connection, viewer: &Viewer) -> Result<Vec<SavedView>, Error> {
    let open = open_libraries(c, viewer)?;
    let shown = all_views(c, viewer.account.id)?.into_iter().filter(|v| open.contains(&v.library));
    Ok(shown.zip(0..).map(|(v, position)| SavedView { position, ..v }).collect())
}

fn shown_view(c: &Connection, viewer: &Viewer, id: i64) -> Result<SavedView, Error> {
    shown_views(c, viewer)?.into_iter().find(|v| v.id == id).ok_or(Error::NotFound)
}

fn kept_filter(filter: &BTreeMap<String, String>) -> Result<String, Error> {
    serde_json::to_string(filter).map_err(|e| Error::Kept(e.to_string()))
}

/// Puts `id` at `place` among the views shown, and the ones not shown after them.
fn move_view(c: &Connection, viewer: &Viewer, id: i64, place: usize) -> Result<(), Error> {
    let mut order: Vec<i64> = shown_views(c, viewer)?.iter().map(|v| v.id).filter(|v| *v != id).collect();
    order.insert(place.min(order.len()), id);
    let hidden: Vec<i64> =
        all_views(c, viewer.account.id)?.iter().map(|v| v.id).filter(|v| !order.contains(v)).collect();
    order.extend(hidden);
    let mut put = c.prepare_cached("UPDATE saved_views SET position = ?1 WHERE id = ?2")?;
    for (position, view) in (0_i64..).zip(order) {
        put.execute(params![position, view])?;
    }
    Ok(())
}

impl Core {
    /// This person's saved views, in their order.
    pub async fn saved_views(&self, viewer: &Viewer) -> Result<Vec<SavedView>, Error> {
        let viewer = viewer.clone();
        self.inner.db.read(move |c| shown_views(c, &viewer)).await
    }

    /// Keeps a filter as a view, after the others.
    pub async fn save_view(&self, viewer: &Viewer, draft: ViewDraft) -> Result<SavedView, Error> {
        may_keep(viewer)?;
        let name = view_name(&draft.name)?;
        let filter = kept_filter(&checked(draft.filter)?)?;
        season(&draft.season_from, &draft.season_to)?;
        let (viewer, account) = (viewer.clone(), viewer.account.id);
        let write = self.inner.db.write(move |tx| {
            may_open(tx, &viewer, draft.library)?;
            let (count, next): (i64, i64) = tx.query_row(
                "SELECT count(*), ifnull(max(position) + 1, 0) FROM saved_views WHERE account_id = ?1",
                [account],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if count >= MOST_VIEWS {
                return Err(Error::Conflict("An account keeps at most 100 saved views. Remove one first."));
            }
            tx.execute(
                "INSERT INTO saved_views (account_id, library_id, name, filter, pinned, position, season_from, season_to)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![account, draft.library, name, filter, draft.pinned, next, draft.season_from, draft.season_to],
            )?;
            shown_view(tx, &viewer, tx.last_insert_rowid())
        });
        let view = write.await?;
        self.tell(Change::Me(account));
        Ok(view)
    }

    /// Renames, re-filters, pins or moves one of this person's views.
    pub async fn change_view(&self, viewer: &Viewer, id: i64, change: ViewChange) -> Result<SavedView, Error> {
        may_keep(viewer)?;
        let name = change.name.as_deref().map(view_name).transpose()?;
        let filter = change.filter.map(checked).transpose()?.map(|f| kept_filter(&f)).transpose()?;
        if let Some((from, to)) = &change.season {
            season(from, to)?;
        }
        let (viewer, account) = (viewer.clone(), viewer.account.id);
        let write = self.inner.db.write(move |tx| {
            shown_view(tx, &viewer, id)?;
            if let Some(library) = change.library {
                may_open(tx, &viewer, library)?;
            }
            tx.execute(
                "UPDATE saved_views SET name = ifnull(?1, name), library_id = ifnull(?2, library_id),
                 filter = ifnull(?3, filter), pinned = ifnull(?4, pinned) WHERE id = ?5",
                params![name, change.library, filter, change.pinned, id],
            )?;
            if let Some((from, to)) = &change.season {
                tx.execute(
                    "UPDATE saved_views SET season_from = ?1, season_to = ?2 WHERE id = ?3",
                    params![from, to, id],
                )?;
            }
            if let Some(place) = change.position {
                move_view(tx, &viewer, id, place)?;
            }
            shown_view(tx, &viewer, id)
        });
        let view = write.await?;
        self.tell(Change::Me(account));
        Ok(view)
    }

    /// Deletes one of this person's views.
    pub async fn delete_view(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        may_keep(viewer)?;
        let account = viewer.account.id;
        let write = self.inner.db.write(move |tx| {
            match tx.execute("DELETE FROM saved_views WHERE id = ?1 AND account_id = ?2", params![id, account])? {
                0 => Err(Error::NotFound),
                _ => Ok(()),
            }
        });
        write.await?;
        self.tell(Change::Me(account));
        Ok(())
    }
}
