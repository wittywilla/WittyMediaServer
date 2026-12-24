// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a profile with limits watched, and what it asked for and was refused, for whoever looks after it. Nothing is
//! kept about anyone else. Also the most each account may stream, which only administrators set.

use jiff::ToSpan;
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Core, Error, Feature, Limits, Reason, Role, Verdict, Viewer, accounts, day_number, now};

/// The most days a report covers, which is also how long anything is kept.
pub const ACTIVITY_DAYS: u16 = 90;

/// The most rows of each kind in a report.
const ROWS: i64 = 1000;

/// The highest limits that mean anything: 16K, and 1 Gbit/s.
const MOST_LINES: u32 = 8640;
const MOST_KBPS: u32 = 1_000_000;

const STEPS: &[&str] = &[
    include_str!("../migrations/0001_activity.sql"),
    include_str!("../migrations/0002_module_switches.sql"),
    include_str!("../migrations/0003_module_switches_known.sql"),
    include_str!("../migrations/0004_episodes_a_day.sql"),
];

/// The area of the database that keeps what profiles did, what they may stream, and which module switches there are
/// and were seen.
pub fn activity_area() -> wms_db::Area {
    wms_db::Area::new("activity", STEPS)
}

/// A title someone watched some of.
#[derive(Debug, Clone, Copy)]
pub struct Watching<'a> {
    /// The item.
    pub item: i64,
    /// Its name.
    pub title: &'a str,
    /// The show it's an episode of.
    pub show: Option<&'a str>,
    /// How much more was watched, in milliseconds.
    pub ms: i64,
}

/// What was asked for and refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// A title the limits hide.
    Title {
        /// The item.
        item: i64,
        /// Its name.
        title: String,
    },
    /// Something turned off for the profile.
    Feature(Feature),
    /// Playing, when there was no screen time left.
    Time(Reason),
}

impl Refused {
    /// The kind, what it was, and its name, as they're kept.
    fn kept(self) -> (&'static str, String, Option<String>) {
        match self {
            Refused::Title { item, title } => ("title", item.to_string(), Some(title)),
            Refused::Feature(feature) => ("feature", feature.word().into(), None),
            Refused::Time(reason) => ("time", reason.word().into(), None),
        }
    }

    fn read(kind: &str, what: &str, title: Option<String>) -> Option<Refused> {
        match kind {
            "title" => Some(Refused::Title { item: what.parse().ok()?, title: title? }),
            "feature" => Feature::ALL.into_iter().find(|f| f.word() == what).map(Refused::Feature),
            "time" => Reason::ALL.into_iter().find(|r| r.word() == what).map(Refused::Time),
            _ => None,
        }
    }
}

/// Writes down what a profile is refused. It's its own type so that showing a viewer in a log shows nothing of the
/// server's.
#[derive(Clone)]
pub(crate) struct Refusals(Core);

impl Refusals {
    pub(crate) fn new(core: &Core) -> Refusals {
        Refusals(core.clone())
    }
}

impl std::fmt::Debug for Refusals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Refusals")
    }
}

impl Viewer {
    /// Writes down that they were refused something, when their profile has limits. It never holds up the answer, and
    /// never fails it.
    pub fn was_refused(&self, what: Refused) {
        self.refusals.0.note_refused(self.account.id, &self.limits, what);
    }
}

/// One day of screen time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DayTime {
    /// The day, as YYYYMMDD.
    pub day: i32,
    /// Seconds played.
    pub used: i64,
    /// Extra seconds a parent gave.
    pub extra: i64,
}

/// A title watched on one day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watched {
    /// The day, as YYYYMMDD.
    pub day: i32,
    /// The item.
    pub item: i64,
    /// Its name.
    pub title: String,
    /// The show it's an episode of.
    pub show: Option<String>,
    /// How long, in seconds.
    pub seconds: i64,
    /// When it was last watched that day.
    pub at: i64,
}

/// Something refused on one day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedThen {
    /// What.
    pub what: Refused,
    /// How often that day.
    pub times: i64,
    /// The last time.
    pub at: i64,
}

/// What a profile did lately, the newest first.
#[derive(Debug, Clone)]
pub struct Activity {
    /// Its screen time now.
    pub now: Verdict,
    /// Its screen time each day it played.
    pub days: Vec<DayTime>,
    /// What it watched.
    pub watched: Vec<Watched>,
    /// What it was refused.
    pub refused: Vec<RefusedThen>,
}

/// The most an account may stream. 0 is no limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StreamLimits {
    /// Lines, such as 1080.
    pub max_height: u32,
    /// Picture and sound together, in kbit/s.
    pub max_kbps: u32,
}

/// The limits of a profile whose activity this person may see: one they look after, never their own or an
/// administrator's.
fn watched_over(c: &Connection, viewer: &Viewer, id: i64) -> Result<Limits, Error> {
    if id == viewer.account.id {
        return Err(Error::NotAllowed("Activity is for whoever looks after a profile, not for the profile itself."));
    }
    let account = accounts::looked_after(c, viewer, id)?;
    if account.role == Role::Admin {
        return Err(Error::NotAllowed("Nothing is kept about what an administrator watches."));
    }
    crate::limits::read(c, &account)
}

/// Makes sure this person may see, and clear, another account's watch history: a kids' or guest profile they look
/// after. What an adult watched is nobody else's, an administrator's included.
pub fn history_watched_over(c: &Connection, viewer: &Viewer, id: i64) -> Result<(), Error> {
    if id == viewer.account.id {
        return Err(Error::NotAllowed("Your own history is in your own profile."));
    }
    if accounts::looked_after(c, viewer, id)?.role.is_adult() {
        return Err(Error::NotAllowed("Only that person can see and clear what they watched."));
    }
    Ok(())
}

/// Drops what is too old to show.
pub(crate) fn prune(tx: &Connection, core: &Core) -> Result<(), Error> {
    let old = core.day_before(ACTIVITY_DAYS);
    tx.execute("DELETE FROM profile_watched WHERE day <= ?1", [old])?;
    tx.execute("DELETE FROM profile_refused WHERE day <= ?1", [old])?;
    Ok(())
}

impl Core {
    fn day_before(&self, days: u16) -> i32 {
        let today = self.screen_now().date();
        today.checked_sub(i32::from(days).days()).map_or(0, day_number)
    }

    /// Writes down that someone watched more of a title, when their profile has limits. It takes the caller's own
    /// write, so that saving where they are and this are one.
    pub fn note_watched(&self, tx: &Connection, viewer: &Viewer, title: Watching<'_>) -> Result<(), Error> {
        if viewer.limits.is_none() || title.ms < 0 {
            return Ok(());
        }
        let account = viewer.account.id;
        let sql = "INSERT INTO profile_watched (account_id, day, item_id, title, show, ms, at)
                   VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT (account_id, day, item_id) DO UPDATE SET
                   title = excluded.title, show = excluded.show, ms = ms + excluded.ms, at = excluded.at";
        let day = day_number(self.screen_now().date());
        tx.prepare_cached(sql)?.execute(params![account, day, title.item, title.title, title.show, title.ms, now()])?;
        Ok(())
    }

    /// The same for an account by its number, with its limits as they are now.
    pub(crate) fn note_refused(&self, account: i64, limits: &Limits, what: Refused) {
        if limits.is_none() {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let core = self.clone();
        let day = day_number(self.screen_now().date());
        let (kind, what, title) = what.kept();
        runtime.spawn(async move {
            let write = core.inner.db.write(move |tx| {
                let sql = "INSERT INTO profile_refused (account_id, day, kind, what, title, times, at)
                           VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6) ON CONFLICT (account_id, day, kind, what) DO UPDATE SET
                           title = excluded.title, times = times + 1, at = excluded.at";
                tx.execute(sql, params![account, day, kind, what, title, now()]).map_err(Error::from)
            });
            if let Err(error) = write.await {
                tracing::warn!(%error, account, "couldn't write down what a profile was refused");
            }
        });
    }

    /// What a profile this person looks after did over the last `days` days, today included.
    pub async fn activity(&self, viewer: &Viewer, account: i64, days: u16) -> Result<Activity, Error> {
        if !(1..=ACTIVITY_DAYS).contains(&days) {
            return Err(Error::invalid("/days", "Choose between 1 and 90 days."));
        }
        let (person, since) = (viewer.clone(), self.day_before(days - 1));
        // Asked first: nothing is written or said about an account this person may not see.
        let limits = self.inner.db.read(move |c| watched_over(c, &person, account)).await?;
        if limits.is_none() {
            return Err(Error::Conflict("Activity is only kept for profiles with limits."));
        }
        self.flush_screen_time().await;
        let now = self.screen_time(viewer, account).await?;
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT day, seconds, extra_seconds FROM screen_time WHERE account_id = ?1 AND day >= ?2
                       ORDER BY day DESC";
            let days = c
                .prepare_cached(sql)?
                .query_map(params![account, since], |r| {
                    Ok(DayTime { day: r.get(0)?, used: r.get(1)?, extra: r.get(2)? })
                })?
                .collect::<Result<_, _>>()?;
            let sql = "SELECT day, item_id, title, show, ms / 1000, at FROM profile_watched
                       WHERE account_id = ?1 AND day >= ?2 ORDER BY day DESC, at DESC, item_id LIMIT ?3";
            let watched = c
                .prepare_cached(sql)?
                .query_map(params![account, since, ROWS], |r| {
                    Ok(Watched {
                        day: r.get(0)?,
                        item: r.get(1)?,
                        title: r.get(2)?,
                        show: r.get(3)?,
                        seconds: r.get(4)?,
                        at: r.get(5)?,
                    })
                })?
                .collect::<Result<_, _>>()?;
            let sql = "SELECT kind, what, title, times, at FROM profile_refused
                       WHERE account_id = ?1 AND day >= ?2 ORDER BY day DESC, at DESC, kind, what LIMIT ?3";
            let refused: Vec<Option<RefusedThen>> = c
                .prepare_cached(sql)?
                .query_map(params![account, since, ROWS], |r| {
                    let (kind, what): (String, String) = (r.get(0)?, r.get(1)?);
                    let (times, at) = (r.get(3)?, r.get(4)?);
                    Ok(Refused::read(&kind, &what, r.get(2)?).map(|what| RefusedThen { what, times, at }))
                })?
                .collect::<Result<_, _>>()?;
            Ok::<_, Error>((days, watched, refused.into_iter().flatten().collect()))
        });
        let (days, watched, refused) = read.await?;
        Ok(Activity { now, days, watched, refused })
    }

    /// Forgets what was written down about a profile this person looks after. Today's screen time stays, or clearing
    /// would hand it out again.
    pub async fn clear_activity(&self, viewer: &Viewer, account: i64) -> Result<(), Error> {
        let (person, by, now) = (viewer.clone(), viewer.account.id, self.screen_now());
        let (today, time) = (day_number(now.date()), now.timestamp().as_second());
        let clear = self.inner.db.write(move |tx| {
            watched_over(tx, &person, account)?;
            tx.execute("DELETE FROM profile_watched WHERE account_id = ?1", [account])?;
            tx.execute("DELETE FROM profile_refused WHERE account_id = ?1", [account])?;
            // Extra time given late last night may still be running.
            let sql = "DELETE FROM screen_time WHERE account_id = ?1 AND day <> ?2 AND extra_until <= ?3";
            tx.execute(sql, params![account, today, time]).map_err(Error::from)
        });
        clear.await?;
        tracing::info!(account, by, "a profile's activity was cleared");
        Ok(())
    }

    /// The most an account may stream. Administrators only.
    pub async fn stream_limits(&self, viewer: &Viewer, account: i64) -> Result<StreamLimits, Error> {
        administrator(viewer)?;
        let read = self.inner.db.read(move |c| {
            exists(c, account)?;
            stream_limits(c, account)
        });
        read.await
    }

    /// The most this person may stream, for whatever is about to play something for them.
    pub async fn my_stream_limits(&self, viewer: &Viewer) -> Result<StreamLimits, Error> {
        let account = viewer.account.id;
        self.inner.db.read(move |c| stream_limits(c, account)).await
    }

    /// Sets the most an account may stream. Administrators only. It holds from the next thing it plays.
    pub async fn set_stream_limits(
        &self,
        viewer: &Viewer,
        account: i64,
        limits: StreamLimits,
    ) -> Result<StreamLimits, Error> {
        administrator(viewer)?;
        if limits.max_height > MOST_LINES {
            return Err(Error::invalid("/maxHeight", format!("Choose at most {MOST_LINES} lines, or 0 for no limit.")));
        }
        if limits.max_kbps > MOST_KBPS {
            return Err(Error::invalid("/maxKbps", format!("Choose at most {MOST_KBPS} kbit/s, or 0 for no limit.")));
        }
        let by = viewer.account.id;
        let write = self.inner.db.write(move |tx| {
            exists(tx, account)?;
            let sql = "INSERT INTO stream_limits (account_id, max_height, max_kbps) VALUES (?1, ?2, ?3)
                       ON CONFLICT (account_id) DO UPDATE SET max_height = excluded.max_height,
                       max_kbps = excluded.max_kbps";
            tx.execute(sql, params![account, limits.max_height, limits.max_kbps]).map_err(Error::from)
        });
        write.await?;
        tracing::info!(account, by, limits.max_height, limits.max_kbps, "an account's stream limits were set");
        Ok(limits)
    }
}

fn administrator(viewer: &Viewer) -> Result<(), Error> {
    if viewer.is_admin() { Ok(()) } else { Err(Error::NotAllowed("Only an administrator can do that.")) }
}

fn exists(c: &Connection, account: i64) -> Result<(), Error> {
    let found = c.query_row("SELECT 1 FROM accounts WHERE id = ?1", [account], |_| Ok(())).optional()?;
    found.ok_or(Error::NotFound)
}

fn stream_limits(c: &Connection, account: i64) -> Result<StreamLimits, Error> {
    let sql = "SELECT max_height, max_kbps FROM stream_limits WHERE account_id = ?1";
    let read = c
        .prepare_cached(sql)?
        .query_row([account], |r| Ok(StreamLimits { max_height: r.get(0)?, max_kbps: r.get(1)? }));
    Ok(read.optional()?.unwrap_or_default())
}
