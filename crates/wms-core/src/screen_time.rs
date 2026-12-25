// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Screen time: when an account may play things, for how long each day, and how much it has had.
//!
//! It's counted by the server's own clock from the requests playing makes (a stream's parts, a progress report), never
//! from what an app says it played. Requests less than [`GAP`] apart are one stretch of watching and the time between
//! them counts; a longer silence is a pause. Two devices playing at once on one account count once.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
    time::Duration,
};

use jiff::{
    Timestamp, ToSpan, ZonedDateTime,
    civil::{Date, Weekday},
    tz::TimeZone,
};
use serde::{Deserialize, Serialize};
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Core, Error, Limits, Viewer, accounts, events::Change};

/// The longest silence that still counts as watching. Apps report where they are every ten seconds, and a stream asks
/// for a part every few.
pub const GAP: Duration = Duration::from_secs(90);
/// How much time is held in memory before it's written down.
const FLUSH_AFTER_MS: i64 = 5_000;
/// How many accounts are followed at once. One is an account that played lately.
const MAX_TRACKED: usize = 512;
/// How long a day's screen time is kept.
const KEPT_DAYS: i32 = 400;
/// A whole day: an allowance can't be more.
pub const MAX_DAY_MINUTES: u16 = 24 * 60;
/// The most episodes a day a limit can be set to.
pub const MAX_DAY_EPISODES: u16 = 100;
/// When the day starts for an account with a bedtime and no earliest time. Without it, bedtime would end at midnight.
const DEFAULT_FROM: u16 = 6 * 60;

/// How long after it was watched a stretch told of later still counts.
const REPORTED_DAYS: i32 = 30;
/// How far ahead a device's clock may be.
const CLOCK_SLACK_SECS: i64 = 120;

/// A stretch of watching a device had while it couldn't reach the server.
#[derive(Debug, Clone)]
pub struct AwayStretch {
    /// The app's own id for it, so that it counts once.
    pub id: String,
    /// When it began and ended, in Unix seconds.
    pub started: i64,
    /// See `started`.
    pub ended: i64,
    /// How long was watched between them.
    pub seconds: u32,
}

/// A stretch worked out: its id and what it adds to each day, or why it isn't counted.
type Planned = Result<(String, Vec<(i32, u32)>), &'static str>;

/// What came of a stretch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reported {
    /// This many seconds were added.
    Counted(u32),
    /// It was told of before.
    Before,
    /// It isn't counted, and why.
    Refused(&'static str),
}

/// When an account may play things, and for how long each day. The default is no rule at all.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeRules {
    /// Minutes a day on school days, Monday to Friday. 0 is no allowance, so only the hours apply.
    #[serde(default)]
    pub school_day_minutes: u16,
    /// Minutes a day at the weekend.
    #[serde(default)]
    pub weekend_minutes: u16,
    /// The earliest time of day, as `07:00`.
    pub from: Option<String>,
    /// Bedtime on the evening before a school day, Sunday to Thursday.
    pub school_night_until: Option<String>,
    /// Bedtime on Friday and Saturday.
    pub weekend_until: Option<String>,
    /// How many different episodes may be started a day. 0 is no limit.
    #[serde(default)]
    pub episodes_a_day: u16,
}

/// Minutes into the day of a time written `HH:MM`.
fn clock(time: &str) -> Option<u16> {
    let b = time.as_bytes();
    if b.len() != 5 || b[2] != b':' || ![0, 1, 3, 4].iter().all(|&i| b[i].is_ascii_digit()) {
        return None;
    }
    let digit = |i: usize| u16::from(b[i] - b'0');
    let (hours, minutes) = (digit(0) * 10 + digit(1), digit(3) * 10 + digit(4));
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

fn school_day(day: Weekday) -> bool {
    !matches!(day, Weekday::Saturday | Weekday::Sunday)
}

/// The moment `minutes` into a day, where the server is. A time skipped when the clocks go forward is read as the
/// moment after the jump.
fn at(day: Date, minutes: u16, zone: &TimeZone) -> Timestamp {
    let time = jiff::civil::time((minutes / 60) as i8, (minutes % 60) as i8, 0, 0);
    zone.to_ambiguous_timestamp(day.to_datetime(time)).compatible().unwrap_or(Timestamp::MAX)
}

pub(crate) fn midnight(day: Date, zone: &TimeZone) -> Timestamp {
    at(day, 0, zone)
}

impl TimeRules {
    /// What a child's account starts with: two hours on a school day and three at the weekend, between 7:00 and
    /// bedtime at 19:30 before a school day and 20:30 before the weekend.
    pub fn for_kids() -> TimeRules {
        TimeRules {
            school_day_minutes: 120,
            weekend_minutes: 180,
            from: Some("07:00".into()),
            school_night_until: Some("19:30".into()),
            weekend_until: Some("20:30".into()),
            episodes_a_day: 0,
        }
    }

    /// Whether they limit nothing.
    pub fn is_empty(&self) -> bool {
        self.school_day_minutes == 0
            && self.weekend_minutes == 0
            && self.from.is_none()
            && self.school_night_until.is_none()
            && self.weekend_until.is_none()
            && self.episodes_a_day == 0
    }

    /// What's wrong with rules someone typed. `field` is where they are in the request.
    pub fn check(&self, field: &str) -> Result<(), Error> {
        for (name, minutes) in [("schoolDayMinutes", self.school_day_minutes), ("weekendMinutes", self.weekend_minutes)]
        {
            if minutes > MAX_DAY_MINUTES {
                return Err(Error::invalid(format!("{field}/{name}"), "Minutes a day must be between 0 and 1440."));
            }
        }
        if self.episodes_a_day > MAX_DAY_EPISODES {
            return Err(Error::invalid(format!("{field}/episodesADay"), "Episodes a day must be between 0 and 100."));
        }
        let from = match &self.from {
            None => DEFAULT_FROM,
            Some(from) => clock(from)
                .ok_or_else(|| Error::invalid(format!("{field}/from"), "Write a time of day, such as 07:00."))?,
        };
        for (name, until) in [("schoolNightUntil", &self.school_night_until), ("weekendUntil", &self.weekend_until)] {
            let Some(until) = until else { continue };
            let until = clock(until)
                .ok_or_else(|| Error::invalid(format!("{field}/{name}"), "Write a time of day, such as 20:30."))?;
            if until <= from {
                return Err(Error::invalid(
                    format!("{field}/{name}"),
                    "Bedtime has to be later in the day than the earliest time.",
                ));
            }
        }
        Ok(())
    }

    /// How long it may play on a day, in seconds. `None` is no allowance that day.
    pub fn allowance(&self, day: Date) -> Option<u32> {
        let minutes = if school_day(day.weekday()) { self.school_day_minutes } else { self.weekend_minutes };
        (minutes > 0).then(|| u32::from(minutes) * 60)
    }

    /// The hours of a day in which playing is allowed. `None` when no hours are set.
    fn window(&self, day: Date, zone: &TimeZone) -> Option<(Timestamp, Timestamp)> {
        if self.from.is_none() && self.school_night_until.is_none() && self.weekend_until.is_none() {
            return None;
        }
        let tomorrow = day.tomorrow().ok()?;
        let bed = if school_day(tomorrow.weekday()) { &self.school_night_until } else { &self.weekend_until };
        let bed = bed.as_deref().and_then(clock);
        let start = match self.from.as_deref().and_then(clock) {
            Some(from) => from,
            None if bed.is_some() => DEFAULT_FROM,
            None => 0,
        };
        let until = bed.map_or_else(|| midnight(tomorrow, zone), |bed| at(day, bed, zone));
        Some((at(day, start, zone), until))
    }

    /// Whether it may play at `now`, having had `usage` today. Extra time counts twice over, as a parent means it to:
    /// it's added to the day's allowance, and until it runs out the hours don't apply.
    pub fn verdict(&self, now: &ZonedDateTime, usage: Usage) -> Verdict {
        let mut v = Verdict {
            allowed: true,
            reason: None,
            allowance: None,
            used: usage.used,
            extra: usage.extra,
            remaining: None,
            until: None,
            next_at: None,
        };
        if self.is_empty() {
            return v;
        }
        let (zone, day, moment) = (now.time_zone(), now.date(), now.timestamp());
        let seconds = |a: Timestamp, b: Timestamp| (b.as_second() - a.as_second()).clamp(0, i64::from(u32::MAX)) as u32;
        if let Some(allowance) = self.allowance(day) {
            let allowance = allowance + usage.extra;
            v.allowance = Some(allowance);
            let left = allowance.saturating_sub(usage.used);
            if left == 0 {
                let tomorrow = day.tomorrow().unwrap_or(day);
                let next = self.window(tomorrow, zone).map_or_else(|| midnight(tomorrow, zone), |(from, _)| from);
                return Verdict {
                    allowed: false,
                    reason: Some(Reason::Allowance),
                    remaining: Some(0),
                    next_at: Some(next),
                    ..v
                };
            }
            v.remaining = Some(left);
            v.until = moment.checked_add(i64::from(left).seconds()).ok();
        }
        let Some((from, until)) = self.window(day, zone) else { return v };
        let past = usage.extra_until > moment; // a parent said: a little longer
        if moment < from && !past {
            return Verdict {
                allowed: false,
                reason: Some(Reason::Early),
                remaining: Some(0),
                until: None,
                next_at: Some(from),
                ..v
            };
        }
        if moment >= until && !past {
            let next = day.tomorrow().ok().and_then(|d| self.window(d, zone)).map(|(from, _)| from);
            return Verdict {
                allowed: false,
                reason: Some(Reason::Bedtime),
                remaining: Some(0),
                until: None,
                next_at: next,
                ..v
            };
        }
        let stop =
            if past && (usage.extra_until > until || usage.extra_until < from) { usage.extra_until } else { until };
        let left = seconds(moment, stop).max(1);
        if v.remaining.is_none_or(|r| left < r) {
            v.remaining = Some(left);
            v.until = Some(stop);
        }
        v
    }
}

/// Why an account can't play right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    /// Today's time is used up.
    Allowance,
    /// It's past the last hour.
    Bedtime,
    /// It's before the first hour.
    Early,
    /// Today's episodes are used up.
    Episodes,
}

/// What an account has had today.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// Seconds played.
    pub used: u32,
    /// Extra seconds a parent gave.
    pub extra: u32,
    /// Until when a parent let it go on past its hours.
    pub extra_until: Timestamp,
}

/// Whether an account may play, at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// Whether it may.
    pub allowed: bool,
    /// Why not.
    pub reason: Option<Reason>,
    /// Today's allowance in seconds, extra time included. `None` for none.
    pub allowance: Option<u32>,
    /// Seconds played today.
    pub used: u32,
    /// Extra seconds a parent gave today.
    pub extra: u32,
    /// How long playing may go on from now, whichever limit comes first. `None` when nothing stops it today.
    pub remaining: Option<u32>,
    /// When playing must stop.
    pub until: Option<Timestamp>,
    /// When playing may start again.
    pub next_at: Option<Timestamp>,
}

impl Reason {
    /// Every reason.
    pub const ALL: [Reason; 4] = [Reason::Allowance, Reason::Bedtime, Reason::Early, Reason::Episodes];

    /// Its word, as the contract says it.
    pub fn word(self) -> &'static str {
        match self {
            Reason::Allowance => "allowance",
            Reason::Bedtime => "bedtime",
            Reason::Early => "early",
            Reason::Episodes => "episodes",
        }
    }
}

impl Verdict {
    /// What the person watching is told when they can't play.
    pub fn message(&self) -> &'static str {
        match self.reason {
            Some(Reason::Allowance) => "That's all the screen time for today. A parent can add more.",
            Some(Reason::Bedtime) => {
                "It's past the time this profile can watch tonight. A parent can allow a little longer."
            }
            Some(Reason::Early) => "It's too early for this profile to watch. A parent can allow it.",
            Some(Reason::Episodes) => "That's all the episodes for today. Good night.",
            None => "",
        }
    }
}

/// A day of the server's calendar as YYYYMMDD.
pub fn day_number(day: Date) -> i32 {
    i32::from(day.year()) * 10_000 + i32::from(day.month()) * 100 + i32::from(day.day())
}

#[derive(Debug, Default)]
struct Tracked {
    day: i32,
    loaded: bool,
    /// As written down.
    usage: Usage,
    /// Counted, not yet written down.
    pending_ms: i64,
    /// The last request that counted, in milliseconds since 1970.
    mark: Option<i64>,
}

/// The clock screen time goes by, and what's held of each account's day.
#[derive(Debug, Default)]
pub(crate) struct Tracker {
    /// Seconds the clock is turned, for tests.
    turned: AtomicI64,
    /// Wakes what waits for a moment, once the clock was turned.
    turning: tokio::sync::Notify,
    tracked: tokio::sync::Mutex<HashMap<i64, Tracked>>,
}

impl Tracker {
    pub(crate) fn now(&self) -> ZonedDateTime {
        let turned = self.turned.load(Ordering::Relaxed);
        let now = Timestamp::now().checked_add(turned.seconds()).unwrap_or_else(|_| Timestamp::now());
        now.to_zoned_datetime(wms_settings::clock::zone())
    }
}

/// An account's day as it was written down, and whether nothing was yet (the day's first look). It only reads: it runs
/// on a read-only connection.
fn load(c: &Connection, account: i64, day: i32) -> Result<(Usage, bool), Error> {
    let sql = "SELECT seconds, extra_seconds, extra_until FROM screen_time WHERE account_id = ?1 AND day = ?2";
    let row: Option<(u32, u32, i64)> =
        c.query_row(sql, params![account, day], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
    let first = row.is_none();
    let (used, extra, until) = row.unwrap_or_default();
    // More time given late in the evening is kept with that day, and may run past midnight: the new day honours it.
    let sql = "SELECT IFNULL(MAX(extra_until), 0) FROM screen_time WHERE account_id = ?1 AND day < ?2";
    let before: i64 = c.query_row(sql, params![account, day], |r| r.get(0))?;
    let extra_until = Timestamp::from_second(until.max(before)).unwrap_or(Timestamp::UNIX_EPOCH);
    Ok((Usage { used, extra, extra_until }, first))
}

/// An account's day couldn't be read; why is in the log.
fn unread() -> Error {
    Error::Kept("its screen time couldn't be read".into())
}

impl Core {
    /// Brings an account's day up to date in `tracked`, loading it the first time and when the day has turned.
    async fn entry<'a>(
        &self,
        tracked: &'a mut HashMap<i64, Tracked>,
        account: i64,
        now: &ZonedDateTime,
    ) -> &'a mut Tracked {
        let ms = now.timestamp().as_millisecond();
        if !tracked.contains_key(&account) && tracked.len() >= MAX_TRACKED {
            // Whoever stopped a while ago has nothing held here.
            tracked.retain(|_, t| t.mark.is_some_and(|m| ms - m <= GAP.as_millis() as i64) || t.pending_ms >= 1000);
            if tracked.len() >= MAX_TRACKED {
                for (id, t) in tracked.iter_mut() {
                    self.flush_one(*id, t).await;
                }
                tracked.clear();
            }
        }
        let day = day_number(now.date());
        let t = tracked.entry(account).or_default();
        if t.day != day || !t.loaded {
            self.flush_one(account, t).await; // what was held belongs to the day it was played on
            let (today, db) = (now.date(), self.inner.db.clone());
            let usage = db.read(move |c| load(c, account, day)).await;
            if let Ok((_, true)) = usage {
                // The first look of a day: a good moment to drop what's too old to show. It can wait if it fails.
                let old = today.checked_sub(KEPT_DAYS.days()).map_or(0, day_number);
                let prune = self.inner.db.write(move |tx| {
                    let sql = "DELETE FROM screen_time WHERE account_id = ?1 AND day < ?2";
                    tx.execute(sql, params![account, old]).map(drop).map_err(Error::from)
                });
                if let Err(error) = prune.await {
                    tracing::warn!(%error, account, "couldn't drop an account's old screen time");
                }
            }
            let usage = usage.map(|(usage, _)| usage);
            t.day = day;
            t.pending_ms = 0;
            t.loaded = usage.is_ok();
            t.usage = usage.unwrap_or_else(|error| {
                tracing::warn!(%error, account, "couldn't read an account's screen time");
                Usage::default()
            });
        }
        t
    }

    /// Writes down what's held of an account's day. What can't be written is kept, and tried again next time.
    async fn flush_one(&self, account: i64, t: &mut Tracked) {
        let seconds = t.pending_ms / 1000;
        if seconds <= 0 || t.day == 0 {
            return;
        }
        let day = t.day;
        let add = self.inner.db.write(move |tx| {
            let sql = "INSERT INTO screen_time (account_id, day, seconds) VALUES (?1, ?2, ?3)
                       ON CONFLICT (account_id, day) DO UPDATE SET seconds = seconds + excluded.seconds";
            tx.execute(sql, params![account, day, seconds]).map_err(Error::from)
        });
        match add.await {
            Ok(_) => {
                t.pending_ms -= seconds * 1000;
                t.usage.used = t.usage.used.saturating_add(seconds as u32);
            }
            Err(error) => tracing::warn!(%error, account, "couldn't write down screen time"),
        }
    }

    /// Notes that an account is playing something now, and what it has had today.
    async fn tick(&self, account: i64) -> (ZonedDateTime, Usage) {
        let now = self.inner.screen.now();
        let mut tracked = self.inner.screen.tracked.lock().await;
        let ms = now.timestamp().as_millisecond();
        // Watching through midnight: what was before it belongs to the day before, which entry writes down.
        if let Some(t) = tracked.get_mut(&account)
            && t.day != 0
            && t.day != day_number(now.date())
            && let Some(mark) = t.mark
        {
            let start = midnight(now.date(), now.time_zone()).as_millisecond();
            if mark < start && ms - mark <= GAP.as_millis() as i64 {
                t.pending_ms += start - mark;
                t.mark = Some(start);
            }
        }
        let t = self.entry(&mut tracked, account, &now).await;
        if let Some(mark) = t.mark
            && ms > mark
            && ms - mark <= GAP.as_millis() as i64
        {
            t.pending_ms += ms - mark;
        }
        t.mark = Some(ms);
        if t.pending_ms >= FLUSH_AFTER_MS {
            self.flush_one(account, t).await;
        }
        let mut usage = t.usage;
        usage.used = usage.used.saturating_add((t.pending_ms / 1000) as u32);
        (now, usage)
    }

    /// What an account has had today, with what isn't written down yet.
    async fn usage(&self, account: i64) -> (ZonedDateTime, Usage) {
        let now = self.inner.screen.now();
        let mut tracked = self.inner.screen.tracked.lock().await;
        let t = self.entry(&mut tracked, account, &now).await;
        let mut usage = t.usage;
        usage.used = usage.used.saturating_add((t.pending_ms / 1000) as u32);
        (now, usage)
    }

    /// The same, for deciding whether someone with time rules may play: when their day can't be read, that's an error and
    /// never a day with nothing played.
    async fn known_usage(&self, account: i64) -> Result<(ZonedDateTime, Usage), Error> {
        let now = self.inner.screen.now();
        let mut tracked = self.inner.screen.tracked.lock().await;
        let t = self.entry(&mut tracked, account, &now).await;
        if !t.loaded {
            return Err(unread());
        }
        let mut usage = t.usage;
        usage.used = usage.used.saturating_add((t.pending_ms / 1000) as u32);
        Ok((now, usage))
    }

    /// What an account has had today, counting the stretch it is watching now: the time since its last request, when
    /// that is short of a pause. A playback's stop asks this, so it comes at the moment the time runs out rather than
    /// at the next request.
    async fn usage_now(&self, account: i64) -> Result<(ZonedDateTime, Usage), Error> {
        let now = self.inner.screen.now();
        let mut tracked = self.inner.screen.tracked.lock().await;
        let t = self.entry(&mut tracked, account, &now).await;
        if !t.loaded {
            return Err(unread());
        }
        let ms = now.timestamp().as_millisecond();
        let stretch =
            t.mark.map_or(0, |mark| if ms > mark && ms - mark <= GAP.as_millis() as i64 { ms - mark } else { 0 });
        let mut usage = t.usage;
        usage.used = usage.used.saturating_add(((t.pending_ms + stretch) / 1000) as u32);
        Ok((now, usage))
    }

    /// The time by the clock screen time goes by.
    pub(crate) fn screen_now(&self) -> ZonedDateTime {
        self.inner.screen.now()
    }

    /// Writes down everything held: as the server stops, and before a report.
    pub async fn flush_screen_time(&self) {
        let mut tracked = self.inner.screen.tracked.lock().await;
        for (account, t) in tracked.iter_mut() {
            self.flush_one(*account, t).await;
        }
    }

    /// Turns the clock screen time goes by. Only for tests.
    #[doc(hidden)]
    pub fn turn_screen_clock(&self, by: Duration) {
        self.inner.screen.turned.fetch_add(by.as_secs() as i64, Ordering::Relaxed);
        self.inner.screen.turning.notify_waiters();
    }

    /// Starts playing something for this person. Refused when their time is up; otherwise counted. Whoever plays
    /// keeps the [`Playing`], tells it as they send, and stops when [`Playing::ended`] does.
    pub async fn start_playing(&self, viewer: &Viewer) -> Result<Playing, Error> {
        self.start_playing_for(viewer.account.id, &viewer.limits).await
    }

    /// The same for an account by its number, with its limits as they are now: for what the server plays for someone
    /// without a request of theirs. See [`Core::account_for_server`].
    pub async fn start_playing_for(&self, account: i64, limits: &Limits) -> Result<Playing, Error> {
        let rules = limits.time.clone().filter(|r| !r.is_empty());
        let Some(rules) = rules else {
            self.tick(account).await; // counted for the report, though nothing limits it
            return Ok(Playing::new(self, account, None, None));
        };
        let verdict = self.time_left(account, &rules).await.inspect_err(|e| {
            if let Error::ScreenTime(verdict) = e
                && let Some(reason) = verdict.reason
            {
                self.note_refused(account, limits, crate::Refused::Time(reason));
            }
        })?;
        self.tick(account).await;
        Ok(Playing::new(self, account, Some(rules), verdict.until))
    }

    /// Notes that an account starts the episode `item`, and refuses when its rules allow no more episodes today. An
    /// episode already started today goes on, and while a parent's extra time runs the number doesn't apply (what is
    /// started then still counts). Checked and written in one step, and refused when it can't be told.
    pub async fn start_episode(&self, account: i64, limits: &Limits, item: i64) -> Result<(), Error> {
        let most = limits.time.as_ref().map_or(0, |r| r.episodes_a_day);
        if most == 0 {
            return Ok(());
        }
        let (now, usage) = self.known_usage(account).await?;
        let day = day_number(now.date());
        let past = usage.extra_until > now.timestamp();
        let write = self.inner.db.write(move |tx| {
            let old = "DELETE FROM profile_episodes WHERE account_id = ?1 AND day < ?2";
            tx.execute(old, params![account, day])?;
            let sql = "SELECT COUNT(*), IFNULL(SUM(item_id = ?3), 0) FROM profile_episodes
                       WHERE account_id = ?1 AND day = ?2";
            let (count, seen): (i64, i64) =
                tx.query_row(sql, params![account, day, item], |r| Ok((r.get(0)?, r.get(1)?)))?;
            if seen > 0 {
                return Ok(true);
            }
            if count >= i64::from(most) && !past {
                return Ok(false);
            }
            let sql = "INSERT INTO profile_episodes (account_id, day, item_id) VALUES (?1, ?2, ?3)";
            tx.execute(sql, params![account, day, item])?;
            Ok::<_, Error>(true)
        });
        if write.await? {
            return Ok(());
        }
        tracing::info!(account, "playing refused: the account has had its episodes for today");
        self.note_refused(account, limits, crate::Refused::Time(Reason::Episodes));
        let tomorrow = now.date().tomorrow().unwrap_or(now.date());
        Err(Error::ScreenTime(Box::new(Verdict {
            allowed: false,
            reason: Some(Reason::Episodes),
            allowance: None,
            used: usage.used,
            extra: usage.extra,
            remaining: Some(0),
            until: None,
            next_at: Some(midnight(tomorrow, now.time_zone())),
        })))
    }

    /// Whether an account may play now, by the same rules as [`Core::start_playing_for`], without starting or counting
    /// anything.
    pub async fn may_play_for(&self, account: i64, limits: &Limits) -> Result<(), Error> {
        match limits.time.as_ref().filter(|r| !r.is_empty()) {
            Some(rules) => self.time_left(account, rules).await.map(drop),
            None => Ok(()),
        }
    }

    /// Refuses when the rules leave an account no time now, or that can't be told.
    async fn time_left(&self, account: i64, rules: &TimeRules) -> Result<Verdict, Error> {
        let (now, usage) = self.known_usage(account).await?;
        let verdict = rules.verdict(&now, usage);
        if !verdict.allowed {
            tracing::info!(account, reason = ?verdict.reason, "playing refused: the account's screen time is over");
            return Err(Error::ScreenTime(Box::new(verdict)));
        }
        Ok(verdict)
    }

    /// Notes that this person is watching, from a report of where they are. It's counted, and never refused, so
    /// where they got to is still kept when their time is up. Says how long they have left, if anything limits it.
    pub async fn still_watching(&self, viewer: &Viewer) -> Option<Verdict> {
        let account = viewer.account.id;
        let rules = viewer.limits.time.as_ref().filter(|r| !r.is_empty());
        let Some(rules) = rules else {
            self.tick(account).await;
            return None;
        };
        let (now, usage) = self.usage(account).await;
        let verdict = rules.verdict(&now, usage);
        if verdict.allowed {
            self.tick(account).await;
        }
        Some(verdict)
    }

    /// An account's screen time today: their own, or of an account they look after.
    pub async fn screen_time(&self, viewer: &Viewer, account: i64) -> Result<Verdict, Error> {
        let (rules, account) = self.rules_of(viewer, account).await?;
        let (now, usage) = self.usage(account).await;
        Ok(rules.unwrap_or_default().verdict(&now, usage))
    }

    /// An account's screen time today, for a check made on its behalf by someone who doesn't look after it, such as
    /// another account starting something on its device. It's never shown to that someone.
    pub async fn screen_time_guarding(&self, account: i64) -> Result<Verdict, Error> {
        let rules = self.inner.db.read(move |c| {
            let sql = format!("SELECT {} FROM accounts a WHERE a.id = ?1", accounts::Account::COLUMNS);
            let found = c.query_row(&sql, [account], accounts::Account::read).optional()?.ok_or(Error::NotFound)?;
            Ok::<_, Error>(crate::limits::read(c, &found)?.time)
        });
        let rules = rules.await?;
        let (now, usage) = self.usage(account).await;
        Ok(rules.unwrap_or_default().verdict(&now, usage))
    }

    /// Gives an account this person looks after more time today: `minutes` more of its allowance, and that long past
    /// its hours from now.
    pub async fn give_extra_time(&self, viewer: &Viewer, account: i64, minutes: u16) -> Result<Verdict, Error> {
        if minutes == 0 || minutes > MAX_DAY_MINUTES {
            return Err(Error::invalid("/minutes", "Give between 1 and 1440 minutes."));
        }
        if account == viewer.account.id && !viewer.limits.is_none() {
            return Err(Error::NotAllowed("Only whoever looks after this profile can give it more time."));
        }
        let (_, account) = self.rules_of(viewer, account).await?;
        self.add_time(account, minutes).await?;
        tracing::info!(target: "auth", audit = true, account, minutes, by = viewer.account.id, "extra screen time was given");
        self.screen_time(viewer, account).await
    }

    /// Counts what this person watched while their device was away into the days it was watched on. It only ever
    /// adds: never more than fits between the times given, never twice for one id, and only to their own account.
    pub async fn report_away(&self, viewer: &Viewer, stretches: &[AwayStretch]) -> Result<Vec<Reported>, Error> {
        let account = viewer.account.id;
        let now = self.inner.screen.now();
        let zone = now.time_zone().clone();
        let oldest = now.date().checked_sub(REPORTED_DAYS.days()).map_or(0, day_number);
        let latest = now.timestamp().as_second();
        // Each stretch as the days it adds to.
        let mut planned: Vec<Planned> = Vec::with_capacity(stretches.len());
        for s in stretches {
            let span = s.ended.saturating_sub(s.started);
            let day_of = |at: i64| Timestamp::from_second(at).ok().map(|t| t.to_zoned_datetime(zone.clone()).date());
            planned.push(match day_of(s.started) {
                _ if span < 0 || span > i64::from(MAX_DAY_MINUTES) * 60 => Err("Those times don't fit together."),
                _ if s.ended > latest + CLOCK_SLACK_SECS => Err("That time is still to come."),
                Some(day) if day_number(day) >= oldest => {
                    let counted = i64::from(s.seconds).min(span);
                    let tomorrow = day.tomorrow().unwrap_or(day);
                    let first = counted.min((midnight(tomorrow, &zone).as_second() - s.started).max(0));
                    let days = [(day_number(day), first), (day_number(tomorrow), counted - first)];
                    let days = days.into_iter().filter(|(_, secs)| *secs > 0).map(|(d, secs)| (d, secs as u32));
                    Ok((s.id.clone(), days.collect()))
                }
                _ => Err("That was too long ago to count."),
            });
        }
        let mut tracked = self.inner.screen.tracked.lock().await;
        if let Some(t) = tracked.get_mut(&account) {
            self.flush_one(account, t).await;
            t.loaded = false; // read again, with what is added
        }
        let write = self.inner.db.write(move |tx| {
            let old = "DELETE FROM screen_time_reports WHERE account_id = ?1 AND day < ?2";
            tx.execute(old, params![account, oldest])?;
            let mut out = Vec::with_capacity(planned.len());
            for stretch in planned {
                let (id, days) = match stretch {
                    Ok(found) => found,
                    Err(why) => {
                        out.push(Reported::Refused(why));
                        continue;
                    }
                };
                let sql = "INSERT OR IGNORE INTO screen_time_reports (account_id, report_id, day) VALUES (?1, ?2, ?3)";
                let day = days.first().map_or(oldest, |d| d.0);
                if tx.execute(sql, params![account, id, day])? == 0 {
                    out.push(Reported::Before);
                    continue;
                }
                let mut counted = 0;
                for (day, seconds) in days {
                    // A day holds no more than a day, and what is in it already is never lowered.
                    let sql = "INSERT INTO screen_time (account_id, day, seconds) VALUES (?1, ?2, min(?3, 86400))
                               ON CONFLICT (account_id, day) DO UPDATE SET
                               seconds = max(seconds, min(seconds + excluded.seconds, 86400))";
                    tx.execute(sql, params![account, day, seconds])?;
                    counted += seconds;
                }
                out.push(Reported::Counted(counted));
            }
            Ok::<_, Error>(out)
        });
        let out = write.await?;
        drop(tracked);
        // Whatever plays now looks again at how much is left.
        self.inner.screen.turning.notify_waiters();
        self.tell(Change::Me(account));
        Ok(out)
    }

    /// Adds time to an account's day. Whoever calls has checked that it may be given.
    pub(crate) async fn add_time(&self, account: i64, minutes: u16) -> Result<(), Error> {
        let now = self.inner.screen.now();
        let (day, until) = (day_number(now.date()), now.timestamp().as_second() + i64::from(minutes) * 60);
        let mut tracked = self.inner.screen.tracked.lock().await;
        if let Some(t) = tracked.get_mut(&account) {
            self.flush_one(account, t).await;
            t.loaded = false; // read again, with the extra time
        }
        let give = self.inner.db.write(move |tx| {
            let sql = "INSERT INTO screen_time (account_id, day, extra_seconds, extra_until) VALUES (?1, ?2, ?3, ?4)
                       ON CONFLICT (account_id, day) DO UPDATE SET extra_seconds = extra_seconds + excluded.extra_seconds,
                       extra_until = MAX(extra_until, excluded.extra_until)";
            tx.execute(sql, params![account, day, u32::from(minutes) * 60, until])?;
            crate::time_asked::answer(tx, account, day, minutes)
        });
        give.await?;
        drop(tracked);
        self.account_changed(account);
        self.tell(Change::Accounts);
        Ok(())
    }

    /// An account's time rules, if this person may see them.
    async fn rules_of(&self, viewer: &Viewer, account: i64) -> Result<(Option<TimeRules>, i64), Error> {
        if account == viewer.account.id {
            return Ok((viewer.limits.time.clone(), account));
        }
        let viewer = viewer.clone();
        let find = self.inner.db.read(move |c| {
            let account = accounts::looked_after(c, &viewer, account)?;
            let limits = crate::limits::read(c, &account)?;
            Ok::<_, Error>((limits.time, account.id))
        });
        find.await
    }
}

/// Something one account is playing, while its time rules allow.
#[derive(Debug, Clone)]
pub struct Playing {
    inner: Arc<PlayingInner>,
}

#[derive(Debug)]
struct PlayingInner {
    core: Core,
    account: i64,
    rules: Option<TimeRules>,
    /// When to look again, in seconds since 1970. `i64::MAX` for never.
    until: AtomicI64,
    /// When it was last counted, in seconds since 1970.
    counted: AtomicI64,
    over: AtomicBool,
}

impl Drop for PlayingInner {
    fn drop(&mut self) {
        self.core.play_ended();
    }
}

impl Playing {
    fn new(core: &Core, account: i64, rules: Option<TimeRules>, until: Option<Timestamp>) -> Playing {
        let until = until.map_or(i64::MAX, Timestamp::as_second);
        let counted = core.inner.screen.now().timestamp().as_second();
        core.play_started();
        Playing {
            inner: Arc::new(PlayingInner {
                core: core.clone(),
                account,
                rules,
                until: AtomicI64::new(until),
                counted: AtomicI64::new(counted),
                over: AtomicBool::new(false),
            }),
        }
    }

    /// Tells it that more was sent. Counted at most every five seconds; cheap otherwise. Returns false once the
    /// account's time is up: stop sending.
    pub fn sent(&self) -> bool {
        let inner = &self.inner;
        if inner.over.load(Ordering::Relaxed) {
            return false;
        }
        let now = inner.core.inner.screen.now().timestamp().as_second();
        let last = inner.counted.load(Ordering::Relaxed);
        if now - last >= FLUSH_AFTER_MS / 1000
            && inner.counted.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_ok()
        {
            let this = self.clone();
            tokio::spawn(async move {
                this.inner.core.tick(this.inner.account).await;
            });
        }
        true
    }

    /// Ends when the account's time runs out. A parent may have given more by then, so it asks again rather than
    /// stopping blindly. Never ends for an account with no time rules.
    pub async fn ended(&self) {
        let inner = &self.inner;
        let Some(rules) = &inner.rules else { return std::future::pending().await };
        loop {
            if inner.over.load(Ordering::Relaxed) {
                return;
            }
            let turned = inner.core.inner.screen.turning.notified();
            let until = inner.until.load(Ordering::Relaxed);
            let now = inner.core.inner.screen.now().timestamp().as_second();
            if now < until {
                // A second late, so the moment has surely passed. Never longer than an hour, so a turned clock is seen.
                let wait = (until.saturating_sub(now)).clamp(0, 3600) as u64 + 1;
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_secs(wait)) => {}
                    () = turned => {}
                }
                continue;
            }
            let Ok((now, usage)) = inner.core.usage_now(inner.account).await else {
                tracing::warn!(account = inner.account, "playing stopped: the account's screen time can't be read");
                inner.over.store(true, Ordering::Relaxed);
                return;
            };
            let verdict = rules.verdict(&now, usage);
            if !verdict.allowed {
                // What it watched since it was last heard from goes into the day, so whoever asks next hears the same.
                inner.core.tick(inner.account).await;
                tracing::info!(account = inner.account, "playing stopped: the account's screen time ran out");
                inner.over.store(true, Ordering::Relaxed);
                return;
            }
            let next = verdict.until.map_or(now.timestamp().as_second() + 3600, Timestamp::as_second);
            inner.until.store(next, Ordering::Relaxed);
        }
    }

    /// Whether the account's time ran out while it played.
    pub fn is_over(&self) -> bool {
        self.inner.over.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone() -> TimeZone {
        TimeZone::get("Europe/Amsterdam").expect("the zone")
    }

    /// A moment on a day of December 2026 where the server is: the 14th is a Monday.
    fn on(day: i8, hour: i8, minute: i8) -> ZonedDateTime {
        jiff::civil::date(2026, 12, day).at(hour, minute, 0, 0).to_zoned_datetime(zone()).expect("a moment")
    }

    fn rules() -> TimeRules {
        TimeRules {
            school_day_minutes: 60,
            weekend_minutes: 120,
            from: Some("08:00".into()),
            school_night_until: Some("20:00".into()),
            weekend_until: Some("21:30".into()),
            episodes_a_day: 0,
        }
    }

    #[test]
    fn times_are_read_and_checked() {
        assert_eq!(clock("07:30"), Some(450));
        assert_eq!(clock("23:59"), Some(1439));
        for wrong in ["7:30", "24:00", "12:60", "ab:cd", "07-30", ""] {
            assert_eq!(clock(wrong), None, "{wrong}");
        }
        assert!(rules().check("/time").is_ok());
        assert!(TimeRules::for_kids().check("/time").is_ok());
        let late = TimeRules { from: Some("21:00".into()), ..rules() };
        assert!(late.check("/time").is_err(), "bedtime before the earliest time");
        let early_bed = TimeRules { from: None, weekend_until: Some("05:00".into()), ..TimeRules::default() };
        assert!(early_bed.check("/time").is_err(), "bedtime before the day starts at 06:00");
        assert!(TimeRules { weekend_minutes: 1441, ..TimeRules::default() }.check("/time").is_err());
        assert!(TimeRules::default().is_empty());
    }

    #[test]
    fn allowance_by_school_day_and_weekend() {
        let r = rules();
        assert_eq!(r.allowance(on(14, 12, 0).date()), Some(3600), "Monday");
        assert_eq!(r.allowance(on(18, 12, 0).date()), Some(3600), "Friday");
        assert_eq!(r.allowance(on(19, 12, 0).date()), Some(7200), "Saturday");
        assert_eq!(TimeRules { school_day_minutes: 0, ..r }.allowance(on(14, 12, 0).date()), None);
    }

    #[test]
    fn verdicts() {
        let r = rules();
        let fresh = Usage::default();
        // Monday noon, nothing played: an hour left, which comes before bedtime.
        let v = r.verdict(&on(14, 12, 0), fresh);
        assert!(v.allowed);
        assert_eq!(v.remaining, Some(3600));
        assert_eq!(v.until, Some(on(14, 13, 0).timestamp()));

        // Used up: may start again at 08:00 tomorrow.
        let v = r.verdict(&on(14, 12, 0), Usage { used: 3600, ..fresh });
        assert_eq!((v.allowed, v.reason), (false, Some(Reason::Allowance)));
        assert_eq!(v.next_at, Some(on(15, 8, 0).timestamp()));
        assert_eq!(v.message(), "That's all the screen time for today. A parent can add more.");

        // Too early, and bedtime before a school day (Sunday) and before the weekend (Friday).
        let v = r.verdict(&on(14, 7, 59), fresh);
        assert_eq!((v.allowed, v.reason, v.next_at), (false, Some(Reason::Early), Some(on(14, 8, 0).timestamp())));
        assert_eq!(r.verdict(&on(20, 20, 0), fresh).reason, Some(Reason::Bedtime), "Sunday 20:00");
        assert!(r.verdict(&on(18, 21, 0), fresh).allowed, "Friday 21:00");
        let v = r.verdict(&on(18, 21, 30), fresh);
        assert_eq!((v.reason, v.next_at), (Some(Reason::Bedtime), Some(on(19, 8, 0).timestamp())));

        // Near bedtime, bedtime comes first.
        let v = r.verdict(&on(14, 19, 50), fresh);
        assert_eq!((v.remaining, v.until), (Some(600), Some(on(14, 20, 0).timestamp())));

        // Extra time: more allowance, and past bedtime until it runs out.
        let extra = Usage { used: 3600, extra: 1800, extra_until: on(14, 20, 30).timestamp() };
        let v = r.verdict(&on(14, 20, 10), extra);
        assert!(v.allowed);
        assert_eq!((v.allowance, v.remaining), (Some(5400), Some(1200)));
        assert_eq!(v.until, Some(on(14, 20, 30).timestamp()));
        assert!(!r.verdict(&on(14, 20, 31), extra).allowed);

        // No rules, no limits.
        let v = TimeRules::default().verdict(&on(14, 3, 0), Usage { used: 99_999, ..fresh });
        assert!(v.allowed && v.remaining.is_none() && v.allowance.is_none());
    }

    #[test]
    fn a_bedtime_alone_starts_the_day_at_six() {
        let r = TimeRules { school_night_until: Some("19:00".into()), ..TimeRules::default() };
        assert_eq!(r.verdict(&on(14, 5, 59), Usage::default()).reason, Some(Reason::Early));
        assert!(r.verdict(&on(14, 6, 0), Usage::default()).allowed);
        let r = TimeRules { from: Some("09:00".into()), ..TimeRules::default() };
        let v = r.verdict(&on(14, 23, 0), Usage::default());
        assert_eq!(v.until, Some(on(15, 0, 0).timestamp()), "no bedtime ends at midnight");
    }

    /// A core with accounts 1 to `n`, children nobody set rules for.
    async fn with_accounts(n: i64) -> (tempfile::TempDir, Core) {
        let folder = tempfile::tempdir().expect("folder");
        let core = Core::new(wms_db::Db::open(folder.path()).expect("database")).await.expect("core");
        let add = core.inner.db.write(move |tx| {
            for id in 1..=n {
                tx.execute(
                    "INSERT INTO accounts (id, name, name_key, role, password_hash, created_at)
                     VALUES (?1, ?2, ?2, 'kids', '', 0)",
                    params![id, format!("k{id}")],
                )?;
            }
            Ok::<_, Error>(())
        });
        add.await.expect("accounts");
        (folder, core)
    }

    async fn written(core: &Core, account: i64) -> Vec<(i32, i64)> {
        let read = core.inner.db.read(move |c| {
            let mut q = c.prepare("SELECT day, seconds FROM screen_time WHERE account_id = ?1 ORDER BY day")?;
            let rows = q.query_map([account], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)
        });
        read.await.expect("rows")
    }

    /// Requests less than the gap apart count the time between them; a longer silence is a pause; two devices playing
    /// at once count once.
    #[tokio::test]
    async fn stretches_count_and_pauses_and_a_second_device_do_not() {
        let (_folder, core) = with_accounts(1).await;
        core.tick(1).await;
        for _ in 0..3 {
            core.turn_screen_clock(Duration::from_secs(20));
            core.tick(1).await; // the television
            core.tick(1).await; // and a tablet, at the same moment
        }
        assert_eq!(core.usage(1).await.1.used, 60, "three stretches of 20 seconds, once");
        core.turn_screen_clock(GAP + Duration::from_secs(1));
        core.tick(1).await;
        assert_eq!(core.usage(1).await.1.used, 60, "a pause isn't counted");
        core.turn_screen_clock(Duration::from_secs(3));
        core.tick(1).await;
        assert_eq!(core.usage(1).await.1.used, 63);
        core.flush_screen_time().await;
        assert_eq!(written(&core, 1).await.iter().map(|(_, s)| s).sum::<i64>(), 63, "written down");
    }

    /// No more than 512 accounts are held; one pushed out has what it played written down first.
    #[tokio::test]
    async fn at_most_512_accounts_are_held() {
        let (_folder, core) = with_accounts(600).await;
        core.tick(1).await;
        core.turn_screen_clock(Duration::from_millis(3_000));
        core.tick(1).await; // three seconds, held: under the five that are written at once
        for account in 2..=600 {
            core.tick(account).await;
            assert!(core.inner.screen.tracked.lock().await.len() <= MAX_TRACKED);
        }
        assert_eq!(written(&core, 1).await.iter().map(|(_, s)| s).sum::<i64>(), 3, "written before it went");
        assert_eq!(core.usage(1).await.1.used, 3, "and read back");
    }

    /// The day turns at midnight where the server is: what was played before it stays with the day before.
    #[tokio::test]
    async fn the_day_rolls_over_at_midnight() {
        let (_folder, core) = with_accounts(1).await;
        let now = core.inner.screen.now();
        let tomorrow = now.date().tomorrow().expect("a day");
        let to_midnight = midnight(tomorrow, now.time_zone()).as_second() - now.timestamp().as_second();
        core.turn_screen_clock(Duration::from_secs((to_midnight - 10) as u64));
        core.tick(1).await;
        let before = core.inner.screen.now().date();
        core.turn_screen_clock(Duration::from_secs(20));
        core.tick(1).await;
        let after = core.inner.screen.now();
        assert_ne!(after.date(), before, "past midnight");
        assert!(core.usage(1).await.1.used <= 11, "a new day starts with only what was played since midnight");
        core.flush_screen_time().await;
        let days = written(&core, 1).await;
        assert_eq!(days.iter().map(|(d, _)| *d).collect::<Vec<_>>(), [day_number(before), day_number(after.date())]);
        assert!(days.iter().all(|(_, s)| (9..=11).contains(s)), "ten seconds each side: {days:?}");
    }

    /// A playback's stop comes when the time runs out, not at the next request: the stretch being watched counts.
    #[tokio::test]
    async fn playing_stops_at_the_moment_the_time_runs_out() {
        let (_folder, core) = with_accounts(1).await;
        let rules = TimeRules { school_day_minutes: 1, weekend_minutes: 1, ..TimeRules::default() };
        let playing = Playing::new(&core, 1, Some(rules), None);
        core.tick(1).await;
        core.turn_screen_clock(Duration::from_secs(30));
        core.tick(1).await;
        core.turn_screen_clock(Duration::from_secs(28));
        core.tick(1).await; // 58 seconds of the 60, and nothing asks again
        playing.inner.until.store(core.inner.screen.now().timestamp().as_second() + 2, Ordering::Relaxed);
        let started = std::time::Instant::now();
        tokio::time::timeout(Duration::from_secs(10), playing.ended()).await.expect("it stops");
        let took = started.elapsed();
        assert!(playing.is_over());
        assert!(
            took >= Duration::from_secs(2) && took < Duration::from_secs(5),
            "at the moment, give or take: {took:?}"
        );
    }

    /// Whoever has time rules isn't let through when their day can't be read, and what plays stops; nobody else is held up.
    #[tokio::test]
    async fn a_day_that_cannot_be_read_is_refused() {
        let (_folder, core) = with_accounts(1).await;
        let day = TimeRules { school_day_minutes: 1440, weekend_minutes: 1440, ..TimeRules::default() };
        let limits = Limits { time: Some(day), ..Limits::default() };
        assert!(core.may_play_for(1, &limits).await.is_ok());
        let playing = core.start_playing_for(1, &limits).await.expect("there is time");
        let hide = core
            .inner
            .db
            .write(|tx| tx.execute("ALTER TABLE screen_time RENAME TO elsewhere", []).map_err(Error::from));
        hide.await.expect("hidden");
        core.inner.screen.tracked.lock().await.clear();
        assert!(matches!(core.may_play_for(1, &limits).await, Err(Error::Kept(_))));
        assert!(matches!(core.start_playing_for(1, &limits).await, Err(Error::Kept(_))));
        playing.inner.until.store(0, Ordering::Relaxed);
        tokio::time::timeout(Duration::from_secs(5), playing.ended()).await.expect("it stops");
        assert!(playing.is_over() && !playing.sent());
        assert!(core.may_play_for(1, &Limits::default()).await.is_ok());
        assert!(core.start_playing_for(1, &Limits::default()).await.is_ok(), "no rules, no limits");
    }

    /// Only so many episodes a day: the same one goes on, another is refused, the limited account can't lift that, and a
    /// parent's extra time does.
    #[tokio::test]
    async fn only_so_many_episodes_a_day() {
        let (_folder, core) = with_accounts(1).await;
        let time = TimeRules { episodes_a_day: 2, ..TimeRules::default() };
        let limits = Limits { time: Some(time), ..Limits::default() };
        let json = limits.to_keep().expect("limits");
        let set = core.inner.db.write(move |tx| {
            tx.execute("UPDATE accounts SET limits = ?1 WHERE id = 1", params![json]).map_err(Error::from)
        });
        set.await.expect("set");
        // Midday, so nothing below crosses into the next day.
        let now = core.inner.screen.now();
        let to_noon = (12 * 3600 - i64::from(now.hour()) * 3600 - i64::from(now.minute()) * 60).rem_euclid(24 * 3600);
        core.turn_screen_clock(Duration::from_secs(to_noon.unsigned_abs()));
        for item in [10, 11, 10, 11] {
            core.start_episode(1, &limits, item).await.expect("within the limit");
        }
        let refused = core.start_episode(1, &limits, 12).await;
        let Err(Error::ScreenTime(verdict)) = refused else { panic!("{refused:?}") };
        assert_eq!(verdict.message(), "That's all the episodes for today. Good night.");
        let kid = core.viewer_for(1).await.expect("read").expect("the account");
        assert!(core.give_extra_time(&kid, 1, 30).await.is_err(), "not by the limited account");
        assert!(core.set_limits(&kid, 1, Limits::default()).await.is_err(), "nor by dropping the rules");
        assert!(core.start_episode(1, &limits, 12).await.is_err());
        core.add_time(1, 30).await.expect("a parent's extra time");
        core.start_episode(1, &limits, 12).await.expect("a little longer");
        core.turn_screen_clock(Duration::from_secs(31 * 60));
        assert!(core.start_episode(1, &limits, 13).await.is_err(), "and then no more");
        core.start_episode(1, &limits, 12).await.expect("one that was started goes on");
        core.turn_screen_clock(Duration::from_secs(24 * 3600));
        core.start_episode(1, &limits, 13).await.expect("a new day");
    }

    /// Asking whether someone may play counts nothing, and is refused as starting is.
    #[tokio::test]
    async fn asking_counts_nothing() {
        let (_folder, core) = with_accounts(1).await;
        let day = TimeRules { school_day_minutes: 1, weekend_minutes: 1, ..TimeRules::default() };
        let limits = Limits { time: Some(day), ..Limits::default() };
        // Midday, so nothing below crosses into the next day.
        let now = core.inner.screen.now();
        let to_noon = (12 * 3600 - i64::from(now.hour()) * 3600 - i64::from(now.minute()) * 60).rem_euclid(24 * 3600);
        core.turn_screen_clock(Duration::from_secs(to_noon.unsigned_abs()));
        for _ in 0..5 {
            core.turn_screen_clock(Duration::from_secs(30));
            assert!(core.may_play_for(1, &limits).await.is_ok());
        }
        assert_eq!(core.usage(1).await.1.used, 0);
        for _ in 0..3 {
            core.tick(1).await;
            core.turn_screen_clock(Duration::from_secs(40));
        }
        assert!(matches!(core.may_play_for(1, &limits).await, Err(Error::ScreenTime(_))));
    }

    #[test]
    fn days_are_numbered() {
        assert_eq!(day_number(on(14, 12, 0).date()), 20261214);
    }

    /// The day is read on a read-only connection: dropping old days goes through a write of its own, and what was
    /// played earlier in the day is kept.
    #[tokio::test]
    async fn a_day_is_read_with_what_was_played_and_old_days_go() {
        let folder = tempfile::tempdir().expect("folder");
        let core = Core::new(wms_db::Db::open(folder.path()).expect("database")).await.expect("core");
        let now = on(14, 12, 0);
        let (today, long_ago) =
            (day_number(now.date()), day_number(on(14, 12, 0).date().checked_sub(500.days()).expect("a day")));
        let setup = core.inner.db.write(move |tx| {
            tx.execute("INSERT INTO accounts (id, name, name_key, role, password_hash, created_at) VALUES (7, 'k', 'k', 'kids', '', 0)", [])?;
            tx.execute("INSERT INTO accounts (id, name, name_key, role, password_hash, created_at) VALUES (8, 'j', 'j', 'kids', '', 0)", [])?;
            tx.execute("INSERT INTO screen_time (account_id, day, seconds) VALUES (7, ?1, 50)", params![today])?;
            tx.execute("INSERT INTO screen_time (account_id, day, seconds) VALUES (8, ?1, 60)", params![long_ago])?;
            Ok::<_, Error>(())
        });
        setup.await.expect("set up");
        let mut tracked = HashMap::new();
        let t = core.entry(&mut tracked, 7, &now).await;
        assert!(t.loaded);
        assert_eq!(t.usage.used, 50, "what was played today is kept");
        let t = core.entry(&mut tracked, 8, &now).await;
        assert!(t.loaded, "the day's first look reads");
        assert_eq!(t.usage.used, 0);
        let left: i64 = core
            .inner
            .db
            .read(|c| {
                c.query_row("SELECT COUNT(*) FROM screen_time WHERE account_id = 8", [], |r| r.get(0))
                    .map_err(Error::from)
            })
            .await
            .expect("count");
        assert_eq!(left, 0, "too old to show");
    }

    #[tokio::test]
    async fn what_was_watched_away_is_added_once_to_the_day_and_never_taken_away() {
        let (_folder, core) = with_accounts(2).await;
        let now = core.screen_now().timestamp().as_second();
        let viewer = core.viewer_for(1).await.expect("read").expect("there");
        let stretch = |id: &str, ago: i64, long: i64, seconds| AwayStretch {
            id: id.into(),
            started: now - ago,
            ended: now - ago + long,
            seconds,
        };
        let day_of = |at: i64| {
            day_number(
                Timestamp::from_second(at).expect("a time").to_zoned_datetime(wms_settings::clock::zone()).date(),
            )
        };
        let total = |rows: Vec<(i32, i64)>| rows.iter().map(|r| r.1).sum::<i64>();
        // No more than fits between the times given.
        let got = core.report_away(&viewer, &[stretch("a", 3600, 600, 5000)]).await.expect("reported");
        assert_eq!(got, [Reported::Counted(600)]);
        // Told again, under the same id, it adds nothing, whatever it says now.
        let again = core.report_away(&viewer, &[stretch("a", 7200, 900, 900)]).await.expect("reported");
        assert_eq!(again, [Reported::Before]);
        assert_eq!(total(written(&core, 1).await), 600);
        assert!(written(&core, 2).await.is_empty(), "nobody else's");
        // Times the wrong way round, times still to come and days long past are refused; nothing takes time back.
        let bad = [
            stretch("b", 100, -50, 50),
            stretch("c", -3600, 60, 60),
            stretch("d", 40 * 86_400, 60, 60),
            stretch("e", 90_000 * 2, 90_000, 60),
        ];
        let got = core.report_away(&viewer, &bad).await.expect("reported");
        assert!(got.iter().all(|r| matches!(r, Reported::Refused(_))), "{got:?}");
        assert_eq!(total(written(&core, 1).await), 600);
        // A day holds no more than a day.
        let long: Vec<_> = (0..3).map(|n| stretch(&format!("f{n}"), 5 * 86_400, 86_400, 86_400)).collect();
        core.report_away(&viewer, &long).await.expect("reported");
        assert!(written(&core, 1).await.iter().all(|(day, secs)| *secs <= 86_400 || *day == day_of(now)));
    }
}
