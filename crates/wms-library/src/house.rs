// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The house's list: films and shows that several people here put on one list and vote for. Each person sees only the
//! titles their own limits allow, and nothing is said of the rest: not their number, their names or their pictures.
//! Guests look and don't add, vote or take off, as they keep no Watch later.

use wms_core::{Role, Viewer};
use wms_db::rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};

use crate::items::{self, COLUMNS, FROM, Item, ItemKind};
use crate::{Error, Library, now};

/// The most titles the list holds.
pub const MOST_HOUSE: i64 = 500;

/// A title on the list, as one person sees it.
#[derive(Debug, Clone)]
pub struct HouseEntry {
    /// The title.
    pub item: Item,
    /// Who put it there; none when their account is gone.
    pub added_by: Option<String>,
    /// How many people voted for it.
    pub votes: i64,
    /// Whether this person did.
    pub voted: bool,
    /// Whether this person may take it off: they added it, or they run the server.
    pub may_remove: bool,
    /// Whether this person has watched it: for a show, every episode of it they may see.
    pub watched: bool,
    /// When it was put there.
    pub added_at: i64,
}

/// Where one title stands, for its own page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HouseState {
    /// Whether it is on the list.
    pub listed: bool,
    /// Its votes.
    pub votes: i64,
    /// Whether this person voted for it.
    pub voted: bool,
    /// Whether this person may take it off.
    pub may_remove: bool,
}

/// What putting a title on the list did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HouseAdded {
    /// It is new there, with this person's vote.
    New,
    /// It was there already, and now has this person's vote.
    Voted,
    /// It was there with their vote: nothing changed.
    Already,
}

fn may_change(viewer: &Viewer) -> Result<(), Error> {
    if viewer.account.role == Role::Guest {
        return Err(wms_core::Error::NotAllowed("A guest can't add to the house's list or vote.").into());
    }
    Ok(())
}

/// A title as this person may be shown it in a list: not one that is missing, hidden or kept from them.
fn seen(c: &Connection, viewer: &Viewer, id: i64) -> Result<Item, Error> {
    let (limits_sql, mut args) = items::limits(viewer);
    args.push(Value::Integer(id));
    let sql =
        format!("SELECT {COLUMNS} FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND i.id = ?");
    c.prepare_cached(&sql)?.query_row(params_from_iter(&args), items::item).optional()?.ok_or(Error::NotFound)
}

fn watched(c: &Connection, viewer: &Viewer, item: &Item) -> Result<bool, Error> {
    let account = viewer.account.id;
    if item.kind != ItemKind::Show {
        let sql = "SELECT EXISTS (SELECT 1 FROM progress WHERE account_id = ?1 AND item_id = ?2 AND watched = 1)";
        return Ok(c.prepare_cached(sql)?.query_row([account, item.id], |r| r.get(0))?);
    }
    let (limits_sql, mut args) = items::limits(viewer);
    let mut all = vec![Value::Integer(account)];
    all.append(&mut args);
    all.extend([Value::Integer(item.id), Value::Integer(item.id)]);
    let sql = format!(
        "SELECT count(*), coalesce(sum(EXISTS (SELECT 1 FROM progress w
                  WHERE w.account_id = ? AND w.item_id = i.id AND w.watched = 1)), 0)
         FROM {FROM} WHERE i.missing = 0 AND i.hidden = 0 AND ({limits_sql}) AND i.kind = 'episode'
           AND (p.id = ? OR g.id = ?)"
    );
    let (episodes, seen): (i64, i64) =
        c.prepare_cached(&sql)?.query_row(params_from_iter(&all), |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(episodes > 0 && seen == episodes)
}

/// Every title of the list this person may see, the most voted first.
fn entries(c: &Connection, viewer: &Viewer) -> Result<Vec<HouseEntry>, Error> {
    let sql = "SELECT h.item_id, h.account_id, coalesce(a.display_name, a.name), h.added_at,
                 (SELECT count(*) FROM house_votes v WHERE v.item_id = h.item_id) AS votes,
                 EXISTS (SELECT 1 FROM house_votes v WHERE v.item_id = h.item_id AND v.account_id = ?1)
               FROM house_list h LEFT JOIN accounts a ON a.id = h.account_id
               ORDER BY votes DESC, h.added_at, h.item_id";
    type Row = (i64, Option<i64>, Option<String>, i64, i64, bool);
    let rows: Vec<Row> = c
        .prepare_cached(sql)?
        .query_map([viewer.account.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
        .collect::<Result<_, _>>()?;
    let guest = viewer.account.role == Role::Guest;
    let mut out = Vec::with_capacity(rows.len());
    for (id, adder, added_by, added_at, votes, voted) in rows {
        let item = match seen(c, viewer, id) {
            Ok(item) => item,
            Err(Error::NotFound) => continue,
            Err(error) => return Err(error),
        };
        let watched = watched(c, viewer, &item)?;
        let may_remove = !guest && (viewer.is_admin() || adder == Some(viewer.account.id));
        out.push(HouseEntry { item, added_by, votes, voted, may_remove, watched, added_at });
    }
    Ok(out)
}

/// Who added a title on the list; `None` when it isn't on it.
fn adder(c: &Connection, id: i64) -> Result<Option<Option<i64>>, Error> {
    let sql = "SELECT account_id FROM house_list WHERE item_id = ?1";
    Ok(c.prepare_cached(sql)?.query_row([id], |r| r.get(0)).optional()?)
}

fn state(c: &Connection, viewer: &Viewer, id: i64) -> Result<HouseState, Error> {
    seen(c, viewer, id)?;
    let Some(adder) = adder(c, id)? else { return Ok(HouseState::default()) };
    let sql = "SELECT count(*), coalesce(sum(account_id = ?2), 0) FROM house_votes WHERE item_id = ?1";
    let (votes, mine): (i64, i64) =
        c.prepare_cached(sql)?.query_row([id, viewer.account.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let may_remove = viewer.account.role != Role::Guest && (viewer.is_admin() || adder == Some(viewer.account.id));
    Ok(HouseState { listed: true, votes, voted: mine > 0, may_remove })
}

impl Library {
    /// The list as this person may see it, the most voted first, then the longest there.
    pub async fn house_list(&self, viewer: &Viewer) -> Result<Vec<HouseEntry>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| entries(c, &viewer)).await
    }

    /// Where one title stands. A title this person may not see isn't there.
    pub async fn house_state(&self, viewer: &Viewer, id: i64) -> Result<HouseState, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| state(c, &viewer, id)).await
    }

    /// Puts a film or a show this person may see on the list, with their vote.
    pub async fn house_add(&self, viewer: &Viewer, id: i64) -> Result<HouseAdded, Error> {
        may_change(viewer)?;
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                let item = seen(tx, &viewer, id)?;
                if !matches!(item.kind, ItemKind::Movie | ItemKind::Show) {
                    return Err(Error::invalid("item", "Only movies and shows go on the house's list."));
                }
                let account = viewer.account.id;
                let new = adder(tx, id)?.is_none();
                if new {
                    let held: i64 = tx.query_row("SELECT count(*) FROM house_list", [], |r| r.get(0))?;
                    if held >= MOST_HOUSE {
                        return Err(Error::Conflict("The house's list is full. Take something off first.".into()));
                    }
                    tx.execute(
                        "INSERT INTO house_list (item_id, account_id, added_at) VALUES (?1, ?2, ?3)",
                        params![id, account, now()],
                    )?;
                }
                let voted = tx.execute(
                    "INSERT OR IGNORE INTO house_votes (item_id, account_id) VALUES (?1, ?2)",
                    [id, account],
                )?;
                Ok(match (new, voted) {
                    (true, _) => HouseAdded::New,
                    (false, 0) => HouseAdded::Already,
                    (false, _) => HouseAdded::Voted,
                })
            })
            .await
    }

    /// Gives or takes back this person's vote for a title on the list.
    pub async fn house_vote(&self, viewer: &Viewer, id: i64, on: bool) -> Result<(), Error> {
        may_change(viewer)?;
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                seen(tx, &viewer, id)?;
                adder(tx, id)?.ok_or(Error::NotFound)?;
                let sql = if on {
                    "INSERT OR IGNORE INTO house_votes (item_id, account_id) VALUES (?1, ?2)"
                } else {
                    "DELETE FROM house_votes WHERE item_id = ?1 AND account_id = ?2"
                };
                tx.execute(sql, [id, viewer.account.id])?;
                Ok(())
            })
            .await
    }

    /// Takes a title off the list: for whoever added it, or an administrator. One that isn't on it is no error.
    pub async fn house_remove(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        may_change(viewer)?;
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                seen(tx, &viewer, id)?;
                let Some(who) = adder(tx, id)? else { return Ok(()) };
                if !viewer.is_admin() && who != Some(viewer.account.id) {
                    return Err(wms_core::Error::NotAllowed(
                        "Only whoever added it, or an administrator, can take it off.",
                    )
                    .into());
                }
                tx.execute("DELETE FROM house_list WHERE item_id = ?1", [id])?;
                Ok(())
            })
            .await
    }

    /// Takes off the titles this person has watched, of those they may take off. Gives how many went.
    pub async fn house_clear_watched(&self, viewer: &Viewer) -> Result<i64, Error> {
        may_change(viewer)?;
        let viewer = viewer.clone();
        self.db
            .write(move |tx| {
                let gone: Vec<i64> = entries(tx, &viewer)?
                    .into_iter()
                    .filter(|e| e.watched && e.may_remove)
                    .map(|e| e.item.id)
                    .collect();
                for id in &gone {
                    tx.execute("DELETE FROM house_list WHERE item_id = ?1", [id])?;
                }
                Ok(i64::try_from(gone.len()).unwrap_or(0))
            })
            .await
    }
}
