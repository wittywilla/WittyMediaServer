// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Each profile's stored notifications and the kinds it has turned off.

use std::{
    collections::HashSet,
    sync::{Arc, PoisonError, RwLock},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use wms_db::{
    Db,
    rusqlite::{Connection, OptionalExtension, Row, params},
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
/// `read_at` of one its profile put off.
const LATER: i64 = -2;
/// The columns [`read_note`] reads.
const NOTE: &str =
    "id, kind, title, body, link, created_at, read_at, item_id, count, urgent, expires_at, from_session, asks";

/// What a notification is about. Each profile chooses which kinds it gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// New films, albums and books the profile can open.
    Titles,
    /// New episodes of a show the profile can open.
    Episodes,
    /// A recording the profile set up finished or failed.
    Recordings,
    /// A copy for one of the profile's devices is ready, or could not be made.
    Downloads,
    /// Someone invites the profile to watch together.
    Invites,
    /// What someone would like to have here: asked for (administrators), answered, or here now.
    Requests,
    /// Something someone here sent the profile, or did for it.
    People,
    /// A new device signed in as the profile.
    Signins,
    /// A library scan failed (administrators).
    Scans,
    /// Modules have updates (administrators).
    Modules,
    /// A new version of the server (administrators).
    Server,
    /// Once a week: what is new, and what the profile is part way through. Off until the profile chooses it.
    Weekly,
    /// What a module has to say, of one of the kinds its manifest declares (`notifyKinds`), and what people here have to
    /// say to each other: a wish and its answer, a title marked as watched together.
    Messages,
}

impl Kind {
    /// Every kind, in the order the choices are shown.
    pub const ALL: [Kind; 13] = [
        Kind::Titles,
        Kind::Episodes,
        Kind::Recordings,
        Kind::Downloads,
        Kind::Invites,
        Kind::Requests,
        Kind::People,
        Kind::Signins,
        Kind::Scans,
        Kind::Modules,
        Kind::Server,
        Kind::Weekly,
        Kind::Messages,
    ];

    /// The kind's name, as it is stored and sent.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Titles => "titles",
            Kind::Episodes => "episodes",
            Kind::Recordings => "recordings",
            Kind::Downloads => "downloads",
            Kind::Invites => "invites",
            Kind::Requests => "requests",
            Kind::People => "people",
            Kind::Signins => "signins",
            Kind::Scans => "scans",
            Kind::Modules => "modules",
            Kind::Server => "server",
            Kind::Weekly => "weekly",
            Kind::Messages => "messages",
        }
    }

    /// The kind with this name, if the server has one.
    pub fn parse(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == name)
    }

    /// Whether a profile gets it only after choosing it.
    pub fn off_at_first(self) -> bool {
        self == Kind::Weekly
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
    /// The title it is about, or 0. Whoever may not open that title is not shown it.
    #[serde(default)]
    pub item: i64,
    /// How many things it stands for.
    #[serde(default)]
    pub count: i64,
    /// Whether it may come over a film: only what can't wait until the film is over.
    #[serde(default)]
    pub urgent: bool,
    /// When it means nothing any more, in Unix seconds, or 0.
    #[serde(default)]
    pub expires: i64,
    /// The sign-in it came from, or 0. That device isn't told aloud what it did itself.
    #[serde(default)]
    pub from_session: i64,
    /// The question it asks, for whoever takes the answer to read. Empty: none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub asks: String,
}

impl Note {
    /// A new notification with only what is needed.
    pub fn new(kind: Kind, title: impl Into<String>) -> Note {
        Note {
            id: 0,
            kind,
            title: title.into(),
            body: String::new(),
            link: String::new(),
            at: 0,
            read: false,
            item: 0,
            count: 1,
            urgent: false,
            expires: 0,
            from_session: 0,
            asks: String::new(),
        }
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

/// What changed for a profile, told as it is kept.
#[derive(Debug, Clone)]
pub struct Told {
    /// The profile.
    pub uid: i64,
    /// Its version now.
    pub version: i64,
    /// One that is new, joined to or back.
    pub note: Option<Note>,
    /// Those to take away.
    pub gone: Vec<i64>,
}

/// Who is told of each change. It must not wait.
type Out = Arc<dyn Fn(Told) + Send + Sync>;

/// The title and body for a count of things.
pub type JoinedWords = Arc<dyn Fn(i64) -> (String, String) + Send + Sync>;

/// How a notification is joined to an unread one about the same.
#[derive(Clone, Default)]
pub struct Join {
    /// Those with the same key are one.
    pub key: String,
    /// What it says once it stands for more than the note itself does. Without any the new one takes the old one's
    /// place, as when something is said again.
    pub words: Option<JoinedWords>,
    /// Where one that stands for several leads, when that is somewhere else.
    pub link: Option<String>,
}

impl Join {
    /// Joined to others like it: `words` gives the title and body for a count of them.
    pub fn several(key: impl Into<String>, words: impl Fn(i64) -> (String, String) + Send + Sync + 'static) -> Join {
        Join { key: key.into(), words: Some(Arc::new(words)), link: None }
    }

    /// In the place of the one before it.
    pub fn again(key: impl Into<String>) -> Join {
        Join { key: key.into(), words: None, link: None }
    }

    /// The same, leading to `link` once it stands for several.
    #[must_use]
    pub fn to(mut self, link: impl Into<String>) -> Join {
        self.link = Some(link.into());
        self
    }
}

/// What changed since a version.
#[derive(Debug, Clone, Default)]
pub struct Changes {
    /// The version now.
    pub version: i64,
    /// Whether `notes` is every unread one.
    pub whole: bool,
    /// Unread ones that are new or changed, the oldest first.
    pub notes: Vec<Note>,
    /// Those to take away.
    pub gone: Vec<i64>,
}

/// The store of notifications. Cloning it is cheap.
#[derive(Clone)]
pub struct Notifications {
    pub(crate) db: Db,
    out: Arc<RwLock<Option<Out>>>,
    /// Woken when one is put off or runs out some day, as it may be the next.
    pub(crate) put_off: Arc<tokio::sync::Notify>,
    pub(crate) clock: fn() -> i64,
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
        Notifications { db, out: Arc::default(), put_off: Arc::default(), clock: now }
    }

    /// Uses another clock, which gives Unix seconds. For tests.
    pub fn with_clock(mut self, clock: fn() -> i64) -> Notifications {
        self.clock = clock;
        self
    }

    /// Sets who is told of each change. It must not wait.
    pub fn set_out(&self, out: impl Fn(Told) + Send + Sync + 'static) {
        *self.out.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(out));
    }

    /// Tells of changes made through this store the same as `other` does.
    pub fn tell_as(&self, other: &Notifications) {
        let other = other.clone();
        self.set_out(move |told| other.tell(told));
    }

    fn tell(&self, told: Told) {
        let out = self.out.read().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(out) = out {
            out(told);
        }
    }

    /// Keeps `note` for each profile in `to` that hasn't turned its kind off, and returns how many got it.
    /// `dedupe`, if it isn't empty, stops the same thing being said twice to one profile (a version found again at the
    /// next check, say), even after the profile cleared it.
    pub async fn send(&self, to: &[i64], note: Note, dedupe: &str) -> Result<usize, Error> {
        self.send_joined(to, note, dedupe, None).await
    }

    /// The same, joined to an unread one with the same key where there is one: it keeps its id, counts both and is as
    /// new again.
    pub async fn send_joined(&self, to: &[i64], note: Note, dedupe: &str, join: Option<Join>) -> Result<usize, Error> {
        let title = clip(&note.title, MAX_TITLE);
        if to.is_empty() || title.is_empty() {
            return Ok(0);
        }
        let note = Note {
            id: 0,
            title,
            body: clip(&note.body, MAX_BODY),
            link: safe_link(&note.link),
            at: (self.clock)(),
            read: false,
            count: note.count.max(1),
            ..note
        };
        let dedupe = clip(dedupe, MAX_DEDUPE);
        let mut seen = HashSet::new();
        let to: Vec<i64> = to.iter().copied().filter(|&uid| uid > 0 && seen.insert(uid)).collect();
        let kept = self
            .db
            .write(move |tx| -> Result<Vec<Told>, Error> {
                let mut kept = Vec::new();
                for uid in to {
                    if let Some(told) = keep(tx, uid, &note, &dedupe, join.as_ref())? {
                        kept.push(told);
                    }
                }
                Ok(kept)
            })
            .await?;
        let count = kept.len();
        if kept.iter().any(|told| told.note.as_ref().is_some_and(|n| n.expires > 0)) {
            self.put_off.notify_one();
        }
        kept.into_iter().for_each(|told| self.tell(told));
        Ok(count)
    }

    /// A profile's notifications, newest first, older than `before` (an id) if that's set. `limit` is 1 to 100;
    /// anything else is 50.
    pub async fn list(&self, uid: i64, before: i64, limit: i64) -> Result<Vec<Note>, Error> {
        self.expire(uid).await?;
        let limit = if (1..=100).contains(&limit) { limit } else { 50 };
        self.db
            .read(move |c| -> Result<Vec<Note>, Error> {
                // One that something was joined to is newer than its id says.
                let from: Option<i64> = c
                    .query_row(
                        "SELECT created_at FROM notifications WHERE account_id = ?1 AND id = ?2",
                        [uid, before],
                        |r| r.get(0),
                    )
                    .optional()?;
                let (at, before) = if before <= 0 { (i64::MAX, 0) } else { (from.unwrap_or(i64::MAX), before) };
                let mut stmt = c.prepare_cached(&format!(
                    "SELECT {NOTE} FROM notifications WHERE account_id = ?1 AND read_at >= 0
                       AND (?3 = 0 OR created_at < ?2 OR (created_at = ?2 AND id < ?3) OR (?2 = {} AND id < ?3))
                     ORDER BY created_at DESC, id DESC LIMIT ?4",
                    i64::MAX
                ))?;
                let rows = stmt.query_map(params![uid, at, before, limit], read_note)?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect())
            })
            .await
    }

    /// One of a profile's unread notifications.
    pub async fn unread(&self, uid: i64, id: i64) -> Result<Option<Note>, Error> {
        self.expire(uid).await?;
        self.db
            .read(move |c| -> Result<Option<Note>, Error> {
                let sql = format!("SELECT {NOTE} FROM notifications WHERE account_id = ?1 AND id = ?2 AND read_at = 0");
                Ok(c.query_row(&sql, [uid, id], read_note).optional()?.flatten())
            })
            .await
    }

    /// One a profile has, read or not: for the answer to what it asks, which may come after it was looked at.
    pub async fn one(&self, uid: i64, id: i64) -> Result<Option<Note>, Error> {
        self.expire(uid).await?;
        self.db
            .read(move |c| -> Result<Option<Note>, Error> {
                let sql =
                    format!("SELECT {NOTE} FROM notifications WHERE account_id = ?1 AND id = ?2 AND read_at >= 0");
                Ok(c.query_row(&sql, [uid, id], read_note).optional()?.flatten())
            })
            .await
    }

    /// How many a profile hasn't read, and the newest one's id (0 for none), which is all a bell needs to ask for
    /// while it waits.
    pub async fn count(&self, uid: i64) -> Result<(i64, i64), Error> {
        self.expire(uid).await?;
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

    /// What changed for a profile since a version. Everything unread when there is none, or when too much was let go
    /// since.
    pub async fn changes(&self, uid: i64, since: Option<i64>) -> Result<Changes, Error> {
        self.expire(uid).await?;
        self.db
            .read(move |c| -> Result<Changes, Error> {
                let (version, forgotten) = c
                    .query_row("SELECT version, forgotten FROM notify_people WHERE account_id = ?1", [uid], |r| {
                        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
                    })
                    .optional()?
                    .unwrap_or_default();
                let since = since.filter(|s| (forgotten..=version).contains(s));
                let after = since.unwrap_or(-1);
                let sql = format!(
                    "SELECT {NOTE} FROM notifications WHERE account_id = ?1 AND version > ?2 AND read_at = 0
                     ORDER BY created_at, id"
                );
                let mut stmt = c.prepare_cached(&sql)?;
                let notes = stmt.query_map([uid, after], read_note)?.collect::<Result<Vec<_>, _>>()?;
                let mut gone = Vec::new();
                if since.is_some() {
                    let sql = "SELECT id FROM notifications WHERE account_id = ?1 AND version > ?2 AND read_at <> 0";
                    let mut stmt = c.prepare_cached(sql)?;
                    gone = stmt.query_map([uid, after], |r| r.get(0))?.collect::<Result<_, _>>()?;
                }
                Ok(Changes { version, whole: since.is_none(), notes: notes.into_iter().flatten().collect(), gone })
            })
            .await
    }

    /// Marks some (or, with no ids, all) of a profile's notifications read. At most 200 ids at once.
    pub async fn mark_read(&self, uid: i64, ids: &[i64]) -> Result<(), Error> {
        if ids.len() > 200 {
            return Err(Error::TooMany);
        }
        let at = (self.clock)();
        let which =
            if ids.is_empty() { "read_at = 0" } else { "read_at = 0 AND id IN (SELECT value FROM json_each(?4))" };
        self.away(uid, "read_at = ?3", at, which, ids.to_vec()).await
    }

    /// Forgets one (`id > 0`) or all of a profile's notifications. They are kept out of sight for a while: other
    /// devices must hear that they are gone, and one that is said once (`send`'s dedupe) isn't said again.
    pub async fn clear(&self, uid: i64, id: i64) -> Result<(), Error> {
        let set = "read_at = ?3, title = '', body = '', link = '', item_id = 0, joins = ''";
        let ids = if id > 0 { vec![id] } else { Vec::new() };
        let which = if id > 0 {
            "read_at <> -1 AND id IN (SELECT value FROM json_each(?4))"
        } else {
            "read_at NOT IN (-1, -2)"
        };
        self.away(uid, set, CLEARED, which, ids).await
    }

    /// Puts one away for some minutes. Whether there was one.
    pub async fn later(&self, uid: i64, id: i64, minutes: i64) -> Result<bool, Error> {
        let until = (self.clock)() + minutes.clamp(1, 7 * 24 * 60) * 60;
        if self.unread(uid, id).await?.is_none() {
            return Ok(false);
        }
        let set = format!("read_at = ?3, joins = '', later_at = {until}");
        let which = "read_at = 0 AND id IN (SELECT value FROM json_each(?4))";
        self.away(uid, &set, LATER, which, vec![id]).await?;
        self.put_off.notify_one();
        Ok(true)
    }

    /// Changes those that match and tells that they are gone.
    /// Keeps the unread notifications of a series (those whose dedupe starts with `series`) true, for every profile: one
    /// that says something else than `current` says `now` instead, without being told as new, or is taken away when there
    /// is nothing to say any more.
    pub async fn restate(&self, series: &str, current: &str, now: Option<(String, String)>) -> Result<(), Error> {
        let (series, current) = (series.to_owned(), clip(current, MAX_DEDUPE));
        let now = now.map(|(title, body)| (clip(&title, MAX_TITLE), clip(&body, MAX_BODY)));
        let changed = self
            .db
            .write(move |tx| -> Result<Vec<Told>, Error> {
                let stale: Vec<(i64, i64)> = tx
                    .prepare(
                        "SELECT id, account_id FROM notifications
                         WHERE read_at IN (0, -2) AND substr(dedupe, 1, length(?1)) = ?1 AND dedupe <> ?2 ORDER BY id DESC",
                    )?
                    .query_map(params![series, current], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<_, _>>()?;
                let mut changed = Vec::new();
                for (id, uid) in stale {
                    let version = next_version(tx, uid)?;
                    let said = "SELECT EXISTS (SELECT 1 FROM notifications WHERE account_id = ?1 AND dedupe = ?2)";
                    let said: bool = tx.query_row(said, params![uid, current], |r| r.get(0))?;
                    let gone = match &now {
                        Some((title, body)) if !said => {
                            let sql = "UPDATE notifications SET title = ?2, body = ?3, dedupe = ?4, version = ?5 WHERE id = ?1";
                            tx.execute(sql, params![id, title, body, current, version])?;
                            Vec::new()
                        }
                        _ => {
                            let sql = "UPDATE notifications SET read_at = ?2, title = '', body = '', link = '', item_id = 0,
                                         joins = '', version = ?3 WHERE id = ?1";
                            tx.execute(sql, params![id, CLEARED, version])?;
                            vec![id]
                        }
                    };
                    changed.push(Told { uid, version, note: None, gone });
                }
                Ok(changed)
            })
            .await?;
        changed.into_iter().for_each(|told| self.tell(told));
        Ok(())
    }

    async fn away(&self, uid: i64, set: &str, value: i64, which: &str, ids: Vec<i64>) -> Result<(), Error> {
        let sql = format!(
            "UPDATE notifications SET {set}, version = ?2 WHERE account_id = ?1 AND {which} AND ?4 IS NOT NULL
             RETURNING id"
        );
        let told = self
            .db
            .write(move |tx| -> Result<Option<Told>, Error> {
                let version = next_version(tx, uid)?;
                let gone = tx
                    .prepare(&sql)?
                    .query_map(params![uid, version, value, serde_json::json!(ids).to_string()], |r| r.get(0))?
                    .collect::<Result<Vec<i64>, _>>()?;
                Ok((!gone.is_empty()).then_some(Told { uid, version, note: None, gone }))
            })
            .await?;
        if let Some(told) = told {
            self.tell(told);
        }
        Ok(())
    }

    /// Takes away what a profile has that ran out.
    async fn expire(&self, uid: i64) -> Result<(), Error> {
        let now = (self.clock)();
        let sql = "SELECT EXISTS (SELECT 1 FROM notifications WHERE account_id = ?1 AND read_at IN (0, -2) \
                   AND expires_at BETWEEN 1 AND ?2)";
        let any = self.db.read(move |c| -> Result<bool, Error> { Ok(c.query_row(sql, [uid, now], |r| r.get(0))?) });
        if !any.await? {
            return Ok(());
        }
        let set = "read_at = ?3, title = '', body = '', link = '', item_id = 0, joins = ''";
        let which = format!("read_at IN (0, -2) AND expires_at BETWEEN 1 AND {now}");
        self.away(uid, set, CLEARED, &which, Vec::new()).await
    }

    /// Takes away everything that ran out, for everyone, so that no device keeps showing or counting it. Says when the
    /// next one does, in Unix seconds.
    pub async fn run_out(&self) -> Result<Option<i64>, Error> {
        let now = (self.clock)();
        let sql = "SELECT DISTINCT account_id FROM notifications WHERE expires_at BETWEEN 1 AND ?1 \
                   AND read_at IN (0, -2)";
        let due = self.db.read(move |c| -> Result<Vec<i64>, Error> {
            Ok(c.prepare(sql)?.query_map([now], |r| r.get(0))?.collect::<Result<_, _>>()?)
        });
        for uid in due.await? {
            self.expire(uid).await?;
        }
        let sql = "SELECT MIN(expires_at) FROM notifications WHERE expires_at > ?1 AND read_at IN (0, -2)";
        self.db.read(move |c| -> Result<Option<i64>, Error> { Ok(c.query_row(sql, [now], |r| r.get(0))?) }).await
    }

    /// Brings back those put off until now, and says when the next one comes back, in Unix seconds.
    pub async fn bring_back(&self) -> Result<Option<i64>, Error> {
        let now = (self.clock)();
        let next = |c: &Connection| -> Result<Option<i64>, Error> {
            Ok(c.query_row("SELECT MIN(later_at) FROM notifications WHERE read_at = -2", [], |r| r.get(0))?)
        };
        let first = self.db.read(move |c| next(c)).await?;
        if first.is_none_or(|at| at > now) {
            return Ok(first);
        }
        let (back, after) = self
            .db
            .write(move |tx| -> Result<_, Error> {
                let sql = "SELECT account_id, id FROM notifications WHERE read_at = -2 AND later_at <= ?1";
                let due = tx
                    .prepare(sql)?
                    .query_map([now], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<Vec<(i64, i64)>, _>>()?;
                let mut back = Vec::new();
                for (uid, id) in due {
                    let version = next_version(tx, uid)?;
                    let sql = format!(
                        "UPDATE notifications SET read_at = 0, later_at = 0, created_at = ?2, version = ?3
                         WHERE id = ?1 RETURNING {NOTE}"
                    );
                    let note = tx.query_row(&sql, [id, now, version], read_note)?;
                    back.push(Told { uid, version, note, gone: Vec::new() });
                }
                Ok((back, next(tx)?))
            })
            .await?;
        back.into_iter().for_each(|told| self.tell(told));
        Ok(after)
    }

    /// Whether a profile gets a kind: every kind is on until the profile turns it off, but for those that are off at
    /// first.
    pub async fn wants(&self, uid: i64, kind: Kind) -> bool {
        self.db
            .read(move |c| -> Result<bool, Error> { Ok(!muted(c, uid, kind)?) })
            .await
            .unwrap_or(!kind.off_at_first())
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
                    // What is kept is each kind that isn't as it was at first.
                    if c.on != c.kind.off_at_first() {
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
    Ok((n > 0) != kind.off_at_first())
}

/// Raises a profile's version, and gives the new one.
fn next_version(c: &Connection, uid: i64) -> Result<i64, Error> {
    Ok(c.query_row(
        "INSERT INTO notify_people (account_id, version) VALUES (?1, 1)
         ON CONFLICT (account_id) DO UPDATE SET version = version + 1 RETURNING version",
        [uid],
        |r| r.get(0),
    )?)
}

/// A row of [`NOTE`]. Nothing for a kind this server doesn't have.
fn read_note(r: &Row<'_>) -> Result<Option<Note>, wms_db::rusqlite::Error> {
    let Some(kind) = Kind::parse(&r.get::<_, String>(1)?) else { return Ok(None) };
    Ok(Some(Note {
        id: r.get(0)?,
        kind,
        title: r.get(2)?,
        body: r.get(3)?,
        link: r.get(4)?,
        at: r.get(5)?,
        read: r.get::<_, i64>(6)? > 0,
        item: r.get(7)?,
        count: r.get(8)?,
        urgent: r.get::<_, i64>(9)? == 1,
        expires: r.get(10)?,
        from_session: r.get(11)?,
        asks: r.get(12)?,
    }))
}

/// Keeps a notification for one profile, joined to an unread one with the same key where there is one. Nothing when the
/// profile doesn't want it, is gone, or was told already.
fn keep(c: &Connection, uid: i64, note: &Note, dedupe: &str, join: Option<&Join>) -> Result<Option<Told>, Error> {
    // A profile that's gone is not an error: others still get it.
    let sql = "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = ?1) AND NOT EXISTS \
               (SELECT 1 FROM notifications WHERE account_id = ?1 AND dedupe = ?2 AND dedupe <> '')";
    if !c.query_row(sql, params![uid, dedupe], |r| r.get::<_, bool>(0))? || muted(c, uid, note.kind)? {
        return Ok(None);
    }
    let key = join.map(|j| j.key.as_str()).unwrap_or_default();
    let sql = "SELECT id, count FROM notifications WHERE account_id = ?1 AND joins = ?2 AND joins <> '' \
               AND kind = ?3 AND read_at = 0 ORDER BY id DESC LIMIT 1";
    let found: Option<(i64, i64)> =
        c.query_row(sql, params![uid, key, note.kind.as_str()], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let version = next_version(c, uid)?;
    let note = match (found, join) {
        (Some((id, before)), Some(join)) => {
            let count = before.saturating_add(note.count);
            match &join.words {
                Some(words) => {
                    let (title, body) = words(count);
                    let link = join.link.as_deref().map_or_else(|| note.link.clone(), safe_link);
                    // It stands for several now, and none of them is the one it is about.
                    let (title, body) = (clip(&title, MAX_TITLE), clip(&body, MAX_BODY));
                    Note { id, count, title, body, link, item: 0, ..note.clone() }
                }
                None => Note { id, ..note.clone() },
            }
        }
        _ => note.clone(),
    };
    let sql = "INSERT INTO notifications (id, account_id, kind, title, body, link, dedupe, created_at, version, joins, count, \
                 item_id, urgent, expires_at, from_session, asks) \
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16) \
               ON CONFLICT (id) DO UPDATE SET title = excluded.title, body = excluded.body, link = excluded.link, \
                 dedupe = excluded.dedupe, created_at = excluded.created_at, version = excluded.version, \
                 count = excluded.count, item_id = excluded.item_id, expires_at = excluded.expires_at, \
                 from_session = excluded.from_session, asks = excluded.asks";
    c.execute(
        sql,
        params![
            (note.id > 0).then_some(note.id),
            uid,
            note.kind.as_str(),
            note.title,
            note.body,
            note.link,
            dedupe,
            note.at,
            version,
            key,
            note.count,
            note.item,
            i64::from(note.urgent),
            note.expires,
            note.from_session,
            note.asks
        ],
    )?;
    let id = if note.id > 0 { note.id } else { c.last_insert_rowid() };
    prune(c, uid, note.at)?;
    Ok(Some(Told { uid, version, note: Some(Note { id, ..note }), gone: Vec::new() }))
}

/// Removes what is older than 90 days, what is past the newest 200, and what is past the newest 200 cleared.
fn prune(c: &Connection, uid: i64, at: i64) -> Result<(), Error> {
    let old = "account_id = ?1 AND (created_at < ?2 \
         OR (read_at <> -1 AND id NOT IN (SELECT id FROM notifications WHERE account_id = ?1 AND read_at <> -1 \
             ORDER BY created_at DESC, id DESC LIMIT ?3)) \
         OR (read_at = -1 AND id NOT IN (SELECT id FROM notifications WHERE account_id = ?1 AND read_at = -1 \
             ORDER BY version DESC LIMIT ?3)))";
    let args = params![uid, at - KEEP_DAYS * 86_400, KEEP_PER_PROFILE];
    let last: Option<i64> =
        c.query_row(&format!("SELECT MAX(version) FROM notifications WHERE {old}"), args, |r| r.get(0))?;
    if let Some(last) = last {
        c.execute(&format!("DELETE FROM notifications WHERE {old}"), args)?;
        c.execute("UPDATE notify_people SET forgotten = max(forgotten, ?2) WHERE account_id = ?1", [uid, last])?;
    }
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
