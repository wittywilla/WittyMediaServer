// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A title left for someone else here, with a short line. Only its recipient reads or dismisses it, and only while their
//! own limits let them open the title.

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{Origin, Role, Viewer};
use wms_db::rusqlite::params;

use crate::items::{self, Item};
use crate::{Error, Library};

/// The longest line, in characters.
pub const MAX_NOTE_LINE: usize = 200;
/// The most notes from one person that wait for another.
pub const MOST_WAITING: i64 = 50;
/// The most that are listed.
const MOST_LISTED: i64 = 200;

/// Someone a title may be left for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotePerson {
    /// Their account.
    pub id: i64,
    /// What they are called.
    pub name: String,
}

/// A title left for the viewer.
#[derive(Debug, Clone)]
pub struct TitleNote {
    /// Its number.
    pub id: i64,
    /// What the sender is called.
    pub from: String,
    /// The title, as the viewer may see it.
    pub item: Item,
    /// The sender's words, or empty.
    pub line: String,
}

fn guest(viewer: &Viewer) -> bool {
    viewer.account.role == Role::Guest
}

impl Library {
    /// Who the viewer may leave this title for: the people they can already see (those shown on the sign-in screen at
    /// home, and those they look after), but no guest, and only those who may open it. A title the viewer may not open
    /// is not found.
    pub async fn note_people(&self, viewer: &Viewer, item: i64) -> Result<Vec<NotePerson>, Error> {
        if guest(viewer) {
            return Ok(Vec::new());
        }
        if !self.may_open(viewer, item).await? {
            return Err(Error::NotFound);
        }
        let at_home =
            Origin { address: IpAddr::V4(Ipv4Addr::LOCALHOST), here: false, home: true, secure: false, proxied: false };
        let mut seen = self.core.accounts(viewer).await?;
        seen.extend(self.core.profiles(at_home).await?.1);
        seen.sort_by_key(|a| (a.shown_name().to_lowercase(), a.id));
        seen.dedup_by_key(|a| a.id);
        let mut people = Vec::new();
        for account in seen {
            if account.id == viewer.account.id || account.role == Role::Guest {
                continue;
            }
            // Gone, ended, or limits that can't be read: left out.
            let Ok(Some(theirs)) = self.core.viewer_for(account.id).await else { continue };
            if self.may_open(&theirs, item).await? {
                people.push(NotePerson { id: account.id, name: account.shown_name().to_owned() });
            }
        }
        Ok(people)
    }

    /// Leaves a title for someone. Sent again, the new line takes the old one's place. Someone the viewer can't choose
    /// is not found, whatever the reason.
    pub async fn send_note(&self, viewer: &Viewer, to: i64, item: i64, line: &str) -> Result<(), Error> {
        if guest(viewer) {
            return Err(Error::NotFound);
        }
        let line = line.trim().to_owned();
        if line.chars().count() > MAX_NOTE_LINE || line.chars().any(char::is_control) {
            let message = format!("A line is at most {MAX_NOTE_LINE} characters.");
            return Err(Error::Invalid { field: "line".into(), message });
        }
        if !self.note_people(viewer, item).await?.iter().any(|p| p.id == to) {
            return Err(Error::NotFound);
        }
        let (from, now) = (viewer.account.id, crate::now());
        self.db
            .write(move |tx| {
                tx.execute(
                    "DELETE FROM title_notes WHERE to_id = ?1 AND from_id = ?2 AND item_id = ?3",
                    params![to, from, item],
                )?;
                let waiting: i64 = tx.query_row(
                    "SELECT count(*) FROM title_notes WHERE to_id = ?1 AND from_id = ?2",
                    params![to, from],
                    |r| r.get(0),
                )?;
                if waiting >= MOST_WAITING {
                    let words = "They have many of your notes waiting. Try again once they have read some.";
                    return Err(Error::Conflict(words.into()));
                }
                tx.execute(
                    "INSERT INTO title_notes (from_id, to_id, item_id, line, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![from, to, item, line, now],
                )?;
                Ok(())
            })
            .await
    }

    /// What was left for the viewer, newest first. A title their limits keep from them now is left out.
    pub async fn my_notes(&self, viewer: &Viewer) -> Result<Vec<TitleNote>, Error> {
        if guest(viewer) {
            return Ok(Vec::new());
        }
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let sql = "SELECT n.id, coalesce(a.display_name, a.name), n.item_id, n.line FROM title_notes n
                           JOIN accounts a ON a.id = n.from_id WHERE n.to_id = ?1
                           ORDER BY n.created_at DESC, n.id DESC LIMIT ?2";
                let rows: Vec<(i64, String, i64, String)> = c
                    .prepare_cached(sql)?
                    .query_map([viewer.account.id, MOST_LISTED], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                    .collect::<Result<_, _>>()?;
                let mut notes = Vec::new();
                for (id, from, item, line) in rows {
                    match items::get(c, &viewer, item) {
                        Ok(item) => notes.push(TitleNote { id, from, item, line }),
                        Err(Error::NotFound) => {}
                        Err(error) => return Err(error),
                    }
                }
                Ok(notes)
            })
            .await
    }

    /// Takes a note off the viewer's own list. Anyone else's is not found.
    pub async fn dismiss_note(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        let account = viewer.account.id;
        self.db
            .write(move |tx| {
                match tx.execute("DELETE FROM title_notes WHERE id = ?1 AND to_id = ?2", [id, account])? {
                    0 => Err(Error::NotFound),
                    _ => Ok(()),
                }
            })
            .await
    }
}
