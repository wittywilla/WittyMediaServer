// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Cast and crew (LIB-122): read from NFO files, TMDB, TheTVDB, TVmaze and file tags, kept as people and credits. A
//! person is kept only while a title names them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use wms_db::rusqlite::{Connection, OptionalExtension, params};
use wms_metadata::model::{CreditIn, Role};
use wms_scan::sidecars::people::person_key;

use crate::Error;
use crate::title_cast::{self, BY_HAND};

/// One credit as stored, with the person it names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredCredit {
    /// The person's name.
    pub name: String,
    /// Their ids on the services.
    pub ids: BTreeMap<String, String>,
    /// A picture address or cache reference.
    #[serde(default)]
    pub photo: String,
    /// Where the credit came from: `nfo`, `tmdb`, `tvdb`, `tvmaze` or `tags`.
    pub source: String,
    /// `cast`, `guest` or `crew`.
    pub role: String,
    /// Crew: the department.
    #[serde(default)]
    pub department: String,
    /// Crew: the job.
    #[serde(default)]
    pub job: String,
    /// Cast and guests: who they played.
    #[serde(default)]
    pub character: String,
    /// Billing order, 0 first.
    #[serde(default)]
    pub position: i64,
}

/// The sources of credits that come from a metadata service.
pub(crate) const SERVICE_SOURCES: [&str; 3] = ["tmdb", "tvdb", "tvmaze"];

fn role_word(r: Role) -> &'static str {
    match r {
        Role::Cast => "cast",
        Role::Guest => "guest",
        Role::Crew => "crew",
    }
}

/// A service's credit as it is stored.
pub(crate) fn stored_of(source: &str, c: &CreditIn) -> Option<StoredCredit> {
    if person_key(&c.name).is_empty() {
        return None;
    }
    let mut ids = BTreeMap::new();
    for (k, v) in [("tmdb", &c.ids.tmdb), ("tvdb", &c.ids.tvdb), ("tvmaze", &c.ids.tvmaze)] {
        if !v.is_empty() {
            ids.insert(k.to_string(), v.clone());
        }
    }
    Some(StoredCredit {
        name: wms_scan::sidecars::clean::line(&c.name, 160),
        ids,
        photo: c.photo.clone(),
        source: source.to_string(),
        role: role_word(c.role).to_string(),
        department: c.department.clone(),
        job: c.job.clone(),
        character: wms_scan::sidecars::clean::line(&c.character, 200),
        position: i64::from(c.order),
    })
}

/// A credit read from a file beside the media or its tags.
pub(crate) fn stored_of_file(source: &str, c: &wms_scan::sidecars::people::CreditIn) -> StoredCredit {
    use wms_scan::sidecars::people::Role as R;
    let mut ids = BTreeMap::new();
    for (k, v) in [("tmdb", &c.ids.tmdb), ("imdb", &c.ids.imdb), ("tvdb", &c.ids.tvdb), ("tvmaze", &c.ids.tvmaze)] {
        if !v.is_empty() {
            ids.insert(k.to_string(), v.clone());
        }
    }
    StoredCredit {
        name: c.name.clone(),
        ids,
        photo: c.photo.clone(),
        source: source.to_string(),
        role: match c.role {
            R::Cast => "cast",
            R::Guest => "guest",
            R::Crew => "crew",
        }
        .to_string(),
        department: c.department.clone(),
        job: c.job.clone(),
        character: c.character.clone(),
        position: i64::from(c.order),
    }
}

/// The person a credit names: found by a service id, else by name, else made.
pub(crate) fn person_for(c: &Connection, cr: &StoredCredit) -> Result<i64, Error> {
    for (svc, id) in &cr.ids {
        let found: Option<i64> = c
            .query_row(
                "SELECT id FROM people WHERE json_extract(ids, '$.' || ?1) = ?2 LIMIT 1",
                params![svc, id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(p) = found {
            merge_person(c, p, cr)?;
            return Ok(p);
        }
    }
    let key = person_key(&cr.name);
    let mut stmt = c.prepare_cached("SELECT id, ids FROM people WHERE key = ?1")?;
    let rows: Vec<(i64, String)> = stmt.query_map([&key], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    for (p, ids) in rows {
        let have: BTreeMap<String, String> = serde_json::from_str(&ids).unwrap_or_default();
        // Two people with one name are told apart by their ids.
        let clash = cr.ids.iter().any(|(k, v)| have.get(k).is_some_and(|h| h != v));
        if !clash {
            merge_person(c, p, cr)?;
            return Ok(p);
        }
    }
    c.execute(
        "INSERT INTO people (name, key, sort_name, ids, photo) VALUES (?1, ?2, ?1, ?3, nullif(?4, ''))",
        params![cr.name, key, serde_json::to_string(&cr.ids).unwrap_or_else(|_| "{}".into()), cr.photo],
    )?;
    Ok(c.last_insert_rowid())
}

/// Adds what a credit knows of a person that they don't have yet.
fn merge_person(c: &Connection, person: i64, cr: &StoredCredit) -> Result<(), Error> {
    let (ids, photo): (String, Option<String>) =
        c.query_row("SELECT ids, photo FROM people WHERE id = ?1", [person], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let mut have: BTreeMap<String, String> = serde_json::from_str(&ids).unwrap_or_default();
    let before = have.len();
    for (k, v) in &cr.ids {
        have.entry(k.clone()).or_insert_with(|| v.clone());
    }
    let photo_new = photo.as_deref().unwrap_or("").is_empty() && !cr.photo.is_empty();
    if have.len() != before || photo_new {
        c.execute(
            "UPDATE people SET ids = ?2, photo = CASE WHEN ?3 THEN ?4 ELSE photo END WHERE id = ?1",
            params![person, serde_json::to_string(&have).unwrap_or_else(|_| "{}".into()), photo_new, cr.photo],
        )?;
    }
    Ok(())
}

/// What an item's credits are, best source first, in billing order.
pub(crate) fn credits_of(c: &Connection, item: i64) -> Result<Vec<StoredCredit>, Error> {
    let mut stmt = c.prepare_cached(
        "SELECT p.name, p.ids, coalesce(p.photo, ''), cr.source, cr.role, cr.department, cr.job, cr.character, cr.position
         FROM credits cr JOIN people p ON p.id = cr.person_id WHERE cr.item_id = ?1 ORDER BY cr.source, cr.role, cr.position, p.name",
    )?;
    let rows = stmt
        .query_map([item], |r| {
            let ids: String = r.get(1)?;
            Ok(StoredCredit {
                name: r.get(0)?,
                ids: serde_json::from_str(&ids).unwrap_or_default(),
                photo: r.get(2)?,
                source: r.get(3)?,
                role: r.get(4)?,
                department: r.get(5)?,
                job: r.get(6)?,
                character: r.get(7)?,
                position: r.get(8)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Replaces the credits of one source for an item. Returns how many were kept: none for a cast someone locked by
/// editing it, which no source changes.
pub(crate) fn set_source(c: &Connection, item: i64, source: &str, list: &[StoredCredit]) -> Result<usize, Error> {
    if source != BY_HAND {
        if title_cast::locked(c, item)? {
            return Ok(0);
        }
        // A hand-written cast that was unlocked gives way to what a source says.
        if !list.is_empty() {
            c.execute("DELETE FROM credits WHERE item_id = ?1 AND source = ?2", params![item, BY_HAND])?;
        }
    }
    c.execute("DELETE FROM credits WHERE item_id = ?1 AND source = ?2", params![item, source])?;
    let mut kept = 0;
    for (n, cr) in list.iter().enumerate() {
        let person = person_for(c, cr)?;
        let position = if cr.position > 0 || n == 0 { cr.position } else { n as i64 };
        let done = c.execute(
            "INSERT OR IGNORE INTO credits (item_id, person_id, source, role, department, job, character, position)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![item, person, source, cr.role, cr.department, cr.job, cr.character, position],
        )?;
        kept += done;
    }
    prune_people(c)?;
    Ok(kept)
}

/// A match with this service belongs to its credits: the other services' are dropped, a file's own stay.
pub(crate) fn drop_other_services(c: &Connection, item: i64, keep: &str) -> Result<(), Error> {
    for s in SERVICE_SOURCES {
        if s != keep {
            c.execute("DELETE FROM credits WHERE item_id = ?1 AND source = ?2", params![item, s])?;
        }
    }
    prune_people(c)
}

/// Puts back exactly the credits a snapshot held.
pub(crate) fn restore(c: &Connection, item: i64, list: &[StoredCredit]) -> Result<(), Error> {
    c.execute("DELETE FROM credits WHERE item_id = ?1", [item])?;
    let mut by: BTreeMap<&str, Vec<StoredCredit>> = BTreeMap::new();
    for cr in list {
        by.entry(cr.source.as_str()).or_default().push(cr.clone());
    }
    for (source, l) in by {
        set_source(c, item, source, &l)?;
    }
    prune_people(c)
}

/// A person is kept only while a title names them.
pub(crate) fn prune_people(c: &Connection) -> Result<(), Error> {
    c.execute("DELETE FROM people WHERE id NOT IN (SELECT person_id FROM credits)", [])?;
    Ok(())
}
