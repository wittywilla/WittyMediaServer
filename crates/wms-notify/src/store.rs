// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Each profile's stored notifications and the kinds it has turned off.

use std::{
    collections::HashSet,
    sync::{Arc, RwLock},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use wms_db::{
    Db,
    rusqlite::{Connection, params},
};
use wms_words::{FSI, PDI, Words, plain};

use crate::Error;

/// How many a profile keeps.
pub const KEEP_PER_PROFILE: i64 = 200;
/// How many days a notification is kept.
pub const KEEP_DAYS: i64 = 90;
const MAX_TITLE: usize = 200;
const MAX_BODY: usize = 600;
const MAX_LINK: usize = 300;
const MAX_DEDUPE: usize = 200;
/// `read_at` of a notification its profile cleared, kept only so it isn't said again.
const CLEARED: i64 = -1;

/// What a notification is about. Each profile chooses which kinds it gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// New episodes of a show the profile can open.
    Episodes,
    /// A recording the profile set up finished or failed.
    Recordings,
    /// A library scan failed (administrators).
    Scans,
    /// Modules have updates (administrators).
    Modules,
    /// A new version of the server (administrators).
    Server,
    /// What a module has to say, of one of the kinds its manifest declares (`notifyKinds`), and what people here have to
    /// say to each other: a wish and its answer, a title marked as watched together.
    Messages,
}

impl Kind {
    /// Every kind, in the order the choices are shown.
    pub const ALL: [Kind; 6] =
        [Kind::Episodes, Kind::Recordings, Kind::Scans, Kind::Modules, Kind::Server, Kind::Messages];

    /// The kind's name, as it is stored and sent.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Episodes => "episodes",
            Kind::Recordings => "recordings",
            Kind::Scans => "scans",
            Kind::Modules => "modules",
            Kind::Server => "server",
            Kind::Messages => "messages",
        }
    }

    /// The kind with this name, if the server has one.
    pub fn parse(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == name)
    }

    /// Whether only administrators get this kind.
    pub fn admin_only(self) -> bool {
        matches!(self, Kind::Scans | Kind::Modules | Kind::Server)
    }
}

/// One notification. It is made in English when nobody is asking, with the names in it marked (`wms_words::isolate`),
/// and kept like that. Whoever shows it or sends it on calls [`Note::said`] first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// Its number, once it's kept. Zero before.
    #[serde(default)]
    pub id: i64,
    /// What it is about.
    pub kind: Kind,
    /// The headline, at most 200 characters.
    pub title: String,
    /// More words, at most 600 characters.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    /// A path in the app (`/show/12`), never an address elsewhere.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub link: String,
    /// When it was made, in Unix seconds.
    #[serde(default)]
    pub at: i64,
    /// Whether the profile has read it.
    #[serde(default)]
    pub read: bool,
}

impl Note {
    /// A new notification with only what is needed.
    pub fn new(kind: Kind, title: impl Into<String>) -> Note {
        Note { id: 0, kind, title: title.into(), body: String::new(), link: String::new(), at: 0, read: false }
    }

    /// The notification in a language, without the marks around its names.
    pub fn said(mut self, words: &Words) -> Note {
        for text in [&mut self.title, &mut self.body] {
            *text = plain(&words.say(text)).into_owned();
        }
        self
    }
}

/// One kind and whether a profile gets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// The kind.
    pub kind: Kind,
    /// Whether the profile gets it.
    pub on: bool,
}

/// What is told of each notification as it's kept: the profile and the notification. It must not wait.
type Out = Arc<dyn Fn(i64, Note) + Send + Sync>;

/// The store of notifications. Cloning it is cheap.
#[derive(Clone)]
pub struct Notifications {
    db: Db,
    out: Arc<RwLock<Option<Out>>>,
    clock: fn() -> i64,
}

impl std::fmt::Debug for Notifications {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notifications").finish_non_exhaustive()
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Cuts a text to `max` characters, with an ellipsis if it was longer. Spaces at the ends go. The marks around names
/// aren't counted, and a name that is cut keeps the one at its end.
fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    let mut seen = text.char_indices().filter(|(_, c)| ![FSI, PDI].contains(c));
    let Some((cut, _)) = seen.nth(max) else { return text.to_owned() };
    let start = &text[..cut];
    let open = start.matches(FSI).count() > start.matches(PDI).count();
    if open { format!("{start}…{PDI}") } else { format!("{start}…") }
}

/// Keeps links inside the app: a path, with no scheme or host.
fn safe_link(link: &str) -> String {
    if !link.starts_with('/') || link.starts_with("//") || link.contains(['\\', '\r', '\n']) || link.len() > MAX_LINK {
        return String::new();
    }
    link.to_string()
}

impl Notifications {
    /// Makes the store. The database must have had this crate's steps (`Db::steps(AREA, STEPS)`).
    pub fn new(db: Db) -> Notifications {
        Notifications { db, out: Arc::new(RwLock::new(None)), clock: now }
    }

    /// Uses another clock, which gives Unix seconds. For tests.
    pub fn with_clock(mut self, clock: fn() -> i64) -> Notifications {
        self.clock = clock;
        self
    }

    /// Sets what is told of each notification as it's kept, to send it on to the profile's own channels.
    /// It must not wait (`Sender::enqueue` doesn't).
    pub fn set_out(&self, out: impl Fn(i64, Note) + Send + Sync + 'static) {
        *self.out.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(out));
    }

    /// Keeps `note` for each profile in `to` that hasn't turned its kind off, and returns how many got it.
    /// `dedupe`, if it isn't empty, stops the same thing being said twice to one profile (a version found again at the
    /// next check, say), even after the profile cleared it.
    pub async fn send(&self, to: &[i64], note: Note, dedupe: &str) -> Result<usize, Error> {
        let title = clip(&note.title, MAX_TITLE);
        if to.is_empty() || title.is_empty() {
            return Ok(0);
        }
        let note = Note {
            id: 0,
            kind: note.kind,
            title,
            body: clip(&note.body, MAX_BODY),
            link: safe_link(&note.link),
            at: (self.clock)(),
            read: false,
        };
        let dedupe = clip(dedupe, MAX_DEDUPE);
        let mut seen = HashSet::new();
        let to: Vec<i64> = to.iter().copied().filter(|&uid| uid > 0 && seen.insert(uid)).collect();
        let kept = {
            let note = note.clone();
            self.db
                .write(move |tx| -> Result<Vec<(i64, Note)>, Error> {
                    let mut kept = Vec::new();
                    for uid in to {
                        if muted(tx, uid, note.kind)? {
                            continue;
                        }
                        // A profile that's gone is not an error: others still get it.
                        let added = tx.execute(
                            "INSERT OR IGNORE INTO notifications (account_id, kind, title, body, link, dedupe, created_at) \
                             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7 WHERE EXISTS (SELECT 1 FROM accounts WHERE id = ?1)",
                            params![uid, note.kind.as_str(), note.title, note.body, note.link, dedupe, note.at],
                        )?;
                        if added == 0 {
                            continue; // already said
                        }
                        let id = tx.last_insert_rowid();
                        prune(tx, uid, note.at)?;
                        kept.push((uid, Note { id, ..note.clone() }));
                    }
                    Ok(kept)
                })
                .await?
        };
        let out = self.out.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(out) = out {
            for (uid, one) in &kept {
                out(*uid, one.clone());
            }
        }
        Ok(kept.len())
    }

    /// A profile's notifications, newest first, older than `before` (an id) if that's set. `limit` is 1 to 100;
    /// anything else is 50.
    pub async fn list(&self, uid: i64, before: i64, limit: i64) -> Result<Vec<Note>, Error> {
        let limit = if (1..=100).contains(&limit) { limit } else { 50 };
        let before = if before <= 0 { i64::MAX } else { before };
        self.db
            .read(move |c| -> Result<Vec<Note>, Error> {
                let mut stmt = c.prepare_cached(
                    "SELECT id, kind, title, body, link, created_at, read_at FROM notifications \
                     WHERE account_id = ?1 AND id < ?2 AND read_at >= 0 ORDER BY id DESC LIMIT ?3",
                )?;
                let rows = stmt.query_map(params![uid, before, limit], |r| {
                    let kind: String = r.get(1)?;
                    let read_at: i64 = r.get(6)?;
                    Ok((
                        kind,
                        Note {
                            id: r.get(0)?,
                            kind: Kind::Server,
                            title: r.get(2)?,
                            body: r.get(3)?,
                            link: r.get(4)?,
                            at: r.get(5)?,
                            read: read_at > 0,
                        },
                    ))
                })?;
                let mut out = Vec::new();
                for row in rows {
                    let (kind, note) = row?;
                    if let Some(kind) = Kind::parse(&kind) {
                        out.push(Note { kind, ..note });
                    }
                }
                Ok(out)
            })
            .await
    }

    /// How many a profile hasn't read, and the newest one's id (0 for none), which is all a bell needs to ask for
    /// while it waits.
    pub async fn count(&self, uid: i64) -> Result<(i64, i64), Error> {
        self.db
            .read(move |c| -> Result<(i64, i64), Error> {
                Ok(c.query_row(
                    "SELECT COALESCE(SUM(read_at = 0), 0), COALESCE(MAX(id), 0) FROM notifications \
                     WHERE account_id = ?1 AND read_at >= 0",
                    [uid],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?)
            })
            .await
    }

    /// Marks some (or, with no ids, all) of a profile's notifications read. At most 200 ids at once.
    pub async fn mark_read(&self, uid: i64, ids: &[i64]) -> Result<(), Error> {
        if ids.len() > 200 {
            return Err(Error::TooMany);
        }
        let ids = ids.to_vec();
        let at = (self.clock)();
        self.db
            .write(move |tx| -> Result<(), Error> {
                if ids.is_empty() {
                    tx.execute(
                        "UPDATE notifications SET read_at = ?1 WHERE account_id = ?2 AND read_at = 0",
                        params![at, uid],
                    )?;
                }
                for id in ids {
                    tx.execute(
                        "UPDATE notifications SET read_at = ?1 WHERE account_id = ?2 AND id = ?3 AND read_at = 0",
                        params![at, uid, id],
                    )?;
                }
                Ok(())
            })
            .await
    }

    /// Forgets one (`id > 0`) or all of a profile's notifications. One that is said once (`send`'s dedupe) is kept out
    /// of sight, for as long as any is kept: forgetting it altogether would have it said again the next time its cause
    /// is looked at.
    pub async fn clear(&self, uid: i64, id: i64) -> Result<(), Error> {
        self.db
            .write(move |tx| -> Result<(), Error> {
                let one = if id > 0 { " AND id = ?2" } else { "" };
                let run = |sql: String, first: Option<i64>| -> Result<(), Error> {
                    let mut stmt = tx.prepare(&sql)?;
                    let mut args: Vec<i64> = first.into_iter().collect();
                    args.push(uid);
                    if id > 0 {
                        args.push(id);
                    }
                    stmt.execute(wms_db::rusqlite::params_from_iter(args))?;
                    Ok(())
                };
                run(format!("DELETE FROM notifications WHERE account_id = ?1 AND dedupe = ''{one}"), None)?;
                run(
                    format!(
                        "UPDATE notifications SET read_at = ?1, title = '', body = '', link = '' \
                         WHERE account_id = ?2 AND dedupe <> ''{}",
                        if id > 0 { " AND id = ?3" } else { "" }
                    ),
                    Some(CLEARED),
                )
            })
            .await
    }

    /// Whether a profile gets a kind: every kind is on until the profile turns it off.
    pub async fn wants(&self, uid: i64, kind: Kind) -> bool {
        self.db.read(move |c| -> Result<bool, Error> { Ok(!muted(c, uid, kind)?) }).await.unwrap_or(true)
    }

    /// A profile's kinds and whether each is on. Administrators' kinds are only for administrators.
    pub async fn choices(&self, uid: i64, admin: bool) -> Result<Vec<Choice>, Error> {
        self.db
            .read(move |c| -> Result<Vec<Choice>, Error> {
                let mut out = Vec::new();
                for kind in Kind::ALL {
                    if kind.admin_only() && !admin {
                        continue;
                    }
                    out.push(Choice { kind, on: !muted(c, uid, kind)? });
                }
                Ok(out)
            })
            .await
    }

    /// Saves a profile's choices. Kinds it doesn't name are left as they were.
    pub async fn set_choices(&self, uid: i64, list: &[Choice]) -> Result<(), Error> {
        let list = list.to_vec();
        self.db
            .write(move |tx| -> Result<(), Error> {
                for c in list {
                    if c.on {
                        tx.execute(
                            "DELETE FROM notify_muted WHERE account_id = ?1 AND kind = ?2",
                            params![uid, c.kind.as_str()],
                        )?;
                    } else {
                        tx.execute(
                            "INSERT OR IGNORE INTO notify_muted (account_id, kind) VALUES (?1, ?2)",
                            params![uid, c.kind.as_str()],
                        )?;
                    }
                }
                Ok(())
            })
            .await
    }
}

fn muted(c: &Connection, uid: i64, kind: Kind) -> Result<bool, Error> {
    let n: i64 = c.query_row(
        "SELECT COUNT(*) FROM notify_muted WHERE account_id = ?1 AND kind = ?2",
        params![uid, kind.as_str()],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

/// Removes what is older than 90 days and what is past the newest 200.
fn prune(c: &Connection, uid: i64, at: i64) -> Result<(), Error> {
    c.execute(
        "DELETE FROM notifications WHERE account_id = ?1 AND (created_at < ?2 OR id NOT IN \
         (SELECT id FROM notifications WHERE account_id = ?1 ORDER BY id DESC LIMIT ?3))",
        params![uid, at - KEEP_DAYS * 86_400, KEEP_PER_PROFILE],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use wms_words::isolate;

    use super::*;

    #[test]
    fn a_name_that_is_cut_is_still_marked() {
        assert_eq!(clip(&format!(" {} stopped ", isolate("Abc")), 11), format!("{} stopped", isolate("Abc")));
        assert_eq!(clip(&format!("{} stopped", isolate("Abcdef")), 3), isolate("Abc…"));
        assert_eq!(clip(&format!("{} stopped", isolate("Abc")), 5), format!("{} s…", isolate("Abc")));
    }

    #[test]
    fn a_notification_is_said_without_marks_in_every_language() {
        for (language, title) in [("en", "Update to Settings"), ("de", "Auf Settings aktualisieren"), ("ar", "")] {
            let mut note = Note::new(Kind::Server, format!("Update to {}", isolate("Settings")));
            note.body = isolate("Settings");
            let said = note.said(&Words::of(language));
            assert_eq!(said.body, "Settings", "a name is nobody's to translate");
            assert!(!said.title.contains([FSI, PDI]), "{language}: {}", said.title);
            assert!(title.is_empty() || said.title == title, "{}", said.title);
        }
    }
}
