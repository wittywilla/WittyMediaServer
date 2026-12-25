// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where the disc of a title is kept in the house, and who borrowed it. Administrators write it down; adults who may
//! open the title read it, and only administrators read who has it.

use wms_core::Viewer;
use wms_db::rusqlite::{OptionalExtension, params};

use crate::items::{self, Item};
use crate::{Error, Library};

/// The longest place or name, in characters.
pub const MAX_DISC_WORDS: usize = 120;
/// The most that are listed.
const MOST_LISTED: i64 = 5000;

/// Where one title's disc is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscPlace {
    /// The shelf, box or room, in the words of whoever wrote it down.
    pub place: String,
    /// Who borrowed it. Empty while it is at home, and for anyone but an administrator.
    pub lent_to: String,
    /// Since when, in seconds since 1970. 0 while it is at home.
    pub lent_at: i64,
}

impl DiscPlace {
    fn seen_by(mut self, viewer: &Viewer) -> DiscPlace {
        if !viewer.is_admin() {
            self.lent_to.clear();
        }
        self
    }
}

fn words(field: &str, said: &str) -> Result<String, Error> {
    let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
    if said.chars().count() > MAX_DISC_WORDS || said.chars().any(char::is_control) {
        let message = format!("That is at most {MAX_DISC_WORDS} characters.");
        return Err(Error::Invalid { field: field.into(), message });
    }
    Ok(said)
}

impl Library {
    /// Where this title's disc is, when that was written down. Nothing for a child or a guest.
    pub async fn disc_place(&self, viewer: &Viewer, item: i64) -> Result<Option<DiscPlace>, Error> {
        if !viewer.account.role.is_adult() {
            return Ok(None);
        }
        if !self.may_open(viewer, item).await? {
            return Err(Error::NotFound);
        }
        let sql = "SELECT place, lent_to, lent_at FROM disc_places WHERE item_id = ?1";
        let found = self.db.read(move |c| {
            let read = c.query_row(sql, [item], |r| {
                Ok(DiscPlace { place: r.get(0)?, lent_to: r.get(1)?, lent_at: r.get(2)? })
            });
            Ok::<_, Error>(read.optional()?)
        });
        Ok(found.await?.map(|d| d.seen_by(viewer)))
    }

    /// Writes down where a title's disc is and who has it. With neither, nothing is kept. The day it was lent stays while
    /// the same person has it. Administrators only.
    pub async fn keep_disc_place(&self, viewer: &Viewer, item: i64, place: &str, lent_to: &str) -> Result<(), Error> {
        if !viewer.is_admin() || !self.may_open(viewer, item).await? {
            return Err(Error::NotFound);
        }
        let (place, lent_to, now) = (words("place", place)?, words("lentTo", lent_to)?, crate::now());
        self.db
            .write(move |tx| {
                if place.is_empty() && lent_to.is_empty() {
                    tx.execute("DELETE FROM disc_places WHERE item_id = ?1", [item])?;
                    return Ok(());
                }
                tx.execute(
                    "INSERT INTO disc_places (item_id, place, lent_to, lent_at)
                     VALUES (?1, ?2, ?3, CASE WHEN ?3 = '' THEN 0 ELSE ?4 END)
                     ON CONFLICT (item_id) DO UPDATE SET place = excluded.place, lent_to = excluded.lent_to,
                       lent_at = CASE WHEN excluded.lent_to = lent_to THEN lent_at ELSE excluded.lent_at END",
                    params![item, place, lent_to, now],
                )?;
                Ok(())
            })
            .await
    }

    /// The discs written down whose title, place or borrower holds `find`: the borrowed ones first, then by place.
    pub async fn disc_places(&self, viewer: &Viewer, find: &str) -> Result<Vec<(Item, DiscPlace)>, Error> {
        if !viewer.account.role.is_adult() {
            return Ok(Vec::new());
        }
        let (viewer, find) = (viewer.clone(), find.trim().to_lowercase());
        self.db
            .read(move |c| {
                let sql = "SELECT item_id, place, lent_to, lent_at FROM disc_places
                           ORDER BY lent_at = 0, lent_at, place COLLATE NOCASE, item_id LIMIT ?1";
                let rows: Vec<(i64, DiscPlace)> = c
                    .prepare_cached(sql)?
                    .query_map([MOST_LISTED], |r| {
                        Ok((r.get(0)?, DiscPlace { place: r.get(1)?, lent_to: r.get(2)?, lent_at: r.get(3)? }))
                    })?
                    .collect::<Result<_, _>>()?;
                let mut out = Vec::new();
                for (id, disc) in rows {
                    let item = match items::get(c, &viewer, id) {
                        Ok(item) => item,
                        Err(Error::NotFound) => continue,
                        Err(error) => return Err(error),
                    };
                    let disc = disc.seen_by(&viewer);
                    if [&item.title, &disc.place, &disc.lent_to].iter().any(|w| w.to_lowercase().contains(&find)) {
                        out.push((item, disc));
                    }
                }
                Ok(out)
            })
            .await
    }
}
