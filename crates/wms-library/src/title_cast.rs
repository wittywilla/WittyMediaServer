// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A title's cast and crew, edited by hand. The whole list is written at once, in its order, so adding, taking away,
//! moving and renaming are all the same step. From then on the list is locked, as a typed field is: no scan, NFO file or
//! service changes it until it is given back. What the sources said before is kept, for giving it back.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, params};
use wms_metadata::merge::Baseline;
use wms_scan::sidecars::clean;
use wms_scan::sidecars::people::{DEPARTMENTS, department_of, person_key};

use crate::describe::credits::{self, StoredCredit};
use crate::describe::history;
use crate::describe::store::{self, Title};
use crate::{Error, Library, items, search};

/// The word among a title's locks (and what is kept for giving back) that stands for its cast and crew. It is no field.
pub(crate) const CAST_LOCK: &str = "credits";
/// The source of a credit someone wrote by hand.
pub(crate) const BY_HAND: &str = "you";
/// The most credits a title takes by hand.
pub const MAX_CAST: usize = 1000;

/// What someone is in a title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastRole {
    /// In front of the camera.
    Cast,
    /// A guest star.
    Guest,
    /// Behind the camera.
    Crew,
}

impl CastRole {
    fn word(self) -> &'static str {
        match self {
            CastRole::Cast => "cast",
            CastRole::Guest => "guest",
            CastRole::Crew => "crew",
        }
    }
}

/// One credit, as someone writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastLine {
    /// Who it is, when they are known here. Left out for someone new, or found by their name.
    pub person: Option<i64>,
    /// Their name. A name that isn't the known person's makes it someone else's credit.
    pub name: String,
    /// What they are.
    pub role: CastRole,
    /// Crew: the department. Empty goes by the job.
    pub department: String,
    /// Crew: the job.
    pub job: String,
    /// Cast and guests: who they played.
    pub character: String,
}

/// What the sources said before someone wrote the cast by hand, and the match it belongs to.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Before {
    #[serde(rename = "match")]
    matched: String,
    credits: Vec<StoredCredit>,
}

/// Whether a title's cast is someone's own, which nothing but a person changes.
pub(crate) fn locked(c: &Connection, item: i64) -> Result<bool, Error> {
    Ok(c.query_row(
        "SELECT EXISTS (SELECT 1 FROM items i, json_each(i.locks) l WHERE i.id = ?1 AND l.value = ?2)",
        params![item, CAST_LOCK],
        |r| r.get(0),
    )?)
}

fn admin(viewer: &Viewer) -> Result<(), Error> {
    if viewer.is_admin() {
        Ok(())
    } else {
        Err(wms_core::Error::NotAllowed("Only an administrator can edit the cast.").into())
    }
}

/// The title to edit, if this administrator may see it and it is of a kind that has a cast to edit.
fn editable(c: &Connection, viewer: &Viewer, item: i64) -> Result<Title, Error> {
    items::get(c, viewer, item)?;
    store::load(c, item).map_err(|e| match e {
        Error::Invalid { .. } => {
            Error::invalid("credits", "Only movies, videos, shows and episodes have a cast to edit.")
        }
        e => e,
    })
}

fn match_of(t: &Title) -> String {
    t.state.provider.as_ref().map(|(source, id)| format!("{}:{id}", source.as_str())).unwrap_or_default()
}

/// The person a line is about, and the line as it is kept.
fn person_of(c: &Connection, n: usize, line: &CastLine) -> Result<(i64, StoredCredit), Error> {
    let name = clean::line(&line.name, 160);
    if person_key(&name).is_empty() {
        return Err(Error::invalid(format!("credits/{n}/name"), "Give everyone a name."));
    }
    let crew = line.role == CastRole::Crew;
    let job = if crew { clean::line(&line.job, 100) } else { String::new() };
    let mut department = if crew { clean::line(&line.department, 100) } else { String::new() };
    if crew && department.is_empty() {
        let key = department_of("", &job);
        department = DEPARTMENTS.iter().find(|d| d.0 == key).map_or("Crew", |d| d.1).to_owned();
    }
    let credit = StoredCredit {
        name,
        ids: BTreeMap::new(),
        photo: String::new(),
        source: BY_HAND.to_owned(),
        role: line.role.word().to_owned(),
        department,
        job,
        character: if crew { String::new() } else { clean::line(&line.character, 200) },
        position: 0,
    };
    if let Some(id) = line.person {
        let known: Option<String> =
            c.query_row("SELECT name FROM people WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        let known =
            known.ok_or_else(|| Error::invalid(format!("credits/{n}/personId"), "That person isn't here any more."))?;
        if clean::line(&known, 160) == credit.name {
            return Ok((id, credit));
        }
    }
    Ok((credits::person_for(c, &credit)?, credit))
}

/// Puts these credits in place of all a title had. The cast (guests among them) and the crew each count from 0.
fn write(c: &Connection, item: i64, lines: &[CastLine]) -> Result<(), Error> {
    // Everyone is found before the old credits go, so that nobody is lost in between.
    let people = lines.iter().enumerate().map(|(n, l)| person_of(c, n, l)).collect::<Result<Vec<_>, _>>()?;
    let mut there = HashSet::new();
    for (n, (person, cr)) in people.iter().enumerate() {
        if !there.insert((*person, &cr.role, &cr.job, &cr.character)) {
            return Err(Error::invalid(format!("credits/{n}"), format!("{} is listed twice for the same.", cr.name)));
        }
    }
    c.execute("DELETE FROM credits WHERE item_id = ?1", [item])?;
    let (mut cast, mut crew) = (0_i64, 0_i64);
    for (person, cr) in &people {
        let next = if cr.role == "crew" { &mut crew } else { &mut cast };
        c.execute(
            "INSERT INTO credits (item_id, person_id, source, role, department, job, character, position)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![item, person, BY_HAND, cr.role, cr.department, cr.job, cr.character, *next],
        )?;
        *next += 1;
    }
    credits::prune_people(c)
}

impl Library {
    /// Whether the cast of a title the viewer may see was edited by hand.
    pub async fn cast_edited(&self, viewer: &Viewer, item: i64) -> Result<bool, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                items::get(c, &viewer, item)?;
                locked(c, item)
            })
            .await
    }

    /// Writes a title's whole cast and crew, in this order, and keeps it from every refresh. An empty list is a cast of
    /// nobody. Administrators only. Remembered for undo; its group's name is returned.
    pub async fn edit_cast(&self, viewer: &Viewer, item: i64, lines: Vec<CastLine>) -> Result<String, Error> {
        admin(viewer)?;
        if lines.len() > MAX_CAST {
            return Err(Error::invalid("credits", "A title takes up to 1000 credits."));
        }
        let viewer = viewer.clone();
        let (library, batch) = self
            .db
            .write(move |tx| {
                let mut t = editable(tx, &viewer, item)?;
                let batch = history::new_batch();
                history::remember(tx, &t, &batch, "edit", Some(viewer.account.id))?;
                if !locked(tx, item)? {
                    let credits = credits::credits_of(tx, item)?;
                    // A hand-written cast that was only unlocked is not what a source said.
                    if credits.iter().any(|c| c.source != BY_HAND) || !t.state.meta.baseline.contains_key(CAST_LOCK) {
                        let before = Before { matched: match_of(&t), credits };
                        let value = serde_json::to_string(&before).unwrap_or_default();
                        t.state.meta.baseline.insert(CAST_LOCK.to_owned(), Baseline { value, source: None });
                    }
                }
                write(tx, item, &lines)?;
                t.state.meta.locks.insert(CAST_LOCK.to_owned());
                let country = store::default_country(tx);
                store::save(tx, &mut t, &country)?;
                Ok::<_, Error>((t.library_id, batch))
            })
            .await?;
        self.items_changed(library, &[item]).await;
        Ok(batch)
    }

    /// Gives a title's cast back to its sources: what they said before it was edited, or, when the title has been matched
    /// to something else since, nothing until the next scan looks it up. Administrators only. Remembered for undo.
    pub async fn reset_cast(&self, viewer: &Viewer, item: i64) -> Result<String, Error> {
        admin(viewer)?;
        let viewer = viewer.clone();
        let (library, batch) = self
            .db
            .write(move |tx| {
                let mut t = editable(tx, &viewer, item)?;
                let now = credits::credits_of(tx, item)?;
                if !locked(tx, item)? && !now.iter().any(|c| c.source == BY_HAND) {
                    return Err(Error::Conflict("This title's cast wasn't edited by hand.".into()));
                }
                let batch = history::new_batch();
                history::remember(tx, &t, &batch, "revert", Some(viewer.account.id))?;
                t.state.meta.locks.remove(CAST_LOCK);
                let before = t
                    .state
                    .meta
                    .baseline
                    .remove(CAST_LOCK)
                    .and_then(|b| serde_json::from_str::<Before>(&b.value).ok())
                    .filter(|b| b.matched == match_of(&t))
                    .unwrap_or_default();
                let country = store::default_country(tx);
                // The lock goes first: a locked cast takes nothing from a source.
                store::save(tx, &mut t, &country)?;
                credits::restore(tx, item, &before.credits)?;
                search::index(tx, item)?;
                if before.credits.is_empty() {
                    tx.execute("UPDATE items SET describe = 1 WHERE id = ?1", [item])?;
                }
                Ok::<_, Error>((t.library_id, batch))
            })
            .await?;
        self.items_changed(library, &[item]).await;
        Ok(batch)
    }
}
