// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which episodes come when, and which are missing here: from what the service a show is matched with lists.

use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::civil::Date;
use sha2::{Digest, Sha256};
use wms_core::{Role, Spoilers, Viewer};
use wms_db::rusqlite::{Connection, OptionalExtension, params};
use wms_metadata::Source;
use wms_metadata::merge::TitleKind;

use crate::describe::Sources;
use crate::describe::run::read_inputs;
use crate::{Error, Library, items, now};

/// How far ahead a person is told.
pub const DAYS_AHEAD: i64 = 180;
/// How far back a calendar goes, so that yesterday's episode doesn't vanish from it.
const DAYS_BACK: i64 = 30;
/// A show with something new is asked about once a day; one that has ended, once in two weeks.
const LIVELY: i64 = 20 * 60 * 60;
const RESTING: i64 = 14 * 24 * 60 * 60;
/// A show counts as followed when they watched some of it within this long, or liked it.
const FOLLOWED: i64 = 365 * 24 * 60 * 60;
const MOST_EPISODES: usize = 5000;
const SECRET: usize = 43;

/// An episode that comes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coming {
    /// Its show here.
    pub show: i64,
    /// What the show is called.
    pub show_title: String,
    /// Season.
    pub season: i64,
    /// Number in the season.
    pub number: i64,
    /// Its name; empty when the service doesn't say, or the person doesn't want to know.
    pub title: String,
    /// The day.
    pub day: Date,
}

/// An episode that has come out and isn't here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingEpisode {
    /// Season.
    pub season: i64,
    /// Number in the season.
    pub number: i64,
    /// Its name.
    pub title: String,
    /// The day it came out.
    pub day: Date,
}

/// What is missing of a show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingOf {
    /// The show.
    pub show: i64,
    /// What it is called.
    pub title: String,
    /// The service that lists the episodes, by its name for people.
    pub source: String,
    /// An administrator doesn't want to hear of it.
    pub quiet: bool,
    /// The episodes that are missing, in order.
    pub episodes: Vec<MissingEpisode>,
    /// How many of those that came out are here, and how many came out, counting only the seasons collected.
    pub here: usize,
    /// See `here`.
    pub out: usize,
    /// The seasons an administrator doesn't collect.
    pub skipped: Vec<i64>,
}

/// Someone's calendar address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarLink {
    /// The scheme, name and port it was made on.
    pub base: String,
    /// What opens it.
    pub secret: String,
}

fn today() -> Date {
    jiff::ZonedDateTime::now().date()
}

fn days_from(day: Date, days: i64) -> Date {
    day.saturating_add(jiff::Span::new().days(days))
}

/// The seasons and numbers of a show that are here, a file with several counted for each.
fn held(c: &Connection, show: i64) -> Result<HashSet<(i64, i64)>, Error> {
    let mut q = c.prepare_cached(
        "SELECT coalesce(s.number, 1), e.number, coalesce(e.number_end, e.number) FROM items e
         LEFT JOIN items s ON s.id = e.parent_id AND s.kind = 'season'
         WHERE e.kind = 'episode' AND e.missing = 0 AND e.number IS NOT NULL AND (e.parent_id = ?1 OR s.parent_id = ?1)",
    )?;
    let rows = q.query_map([show], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))?;
    let mut out = HashSet::new();
    for row in rows {
        let (season, from, to) = row?;
        out.extend((from..=to.clamp(from, from + 50)).map(|n| (season, n)));
    }
    Ok(out)
}

fn hash(secret: &str) -> Vec<u8> {
    Sha256::digest(secret).to_vec()
}

fn only_admins(viewer: &Viewer) -> Result<(), Error> {
    if viewer.is_admin() { Ok(()) } else { Err(Error::NotFound) }
}

/// The episodes between two days of shows this person may open, by day. `followed`: only of shows they follow.
fn between(
    c: &Connection,
    viewer: &Viewer,
    (from, to): (Date, Date),
    followed: bool,
    hush: bool,
) -> Result<Vec<Coming>, Error> {
    let mut q = c.prepare_cached(
        "SELECT l.show_id, l.season, l.number, l.title, l.aired FROM listed_episodes l
         JOIN items i ON i.id = l.show_id AND i.kind = 'show' AND i.missing = 0 AND i.hidden = 0
         WHERE l.season > 0 AND l.aired BETWEEN ?1 AND ?2 AND (?3 = 0 OR EXISTS (
             SELECT 1 FROM item_reactions r WHERE r.account_id = ?4 AND r.item_id = l.show_id AND r.value = 1)
           OR EXISTS (SELECT 1 FROM progress p JOIN items e ON e.id = p.item_id LEFT JOIN items s ON s.id = e.parent_id
             WHERE p.account_id = ?4 AND p.updated_at > ?5 AND e.kind = 'episode'
               AND (e.parent_id = l.show_id OR s.parent_id = l.show_id)))
         ORDER BY l.aired, l.show_id, l.season, l.number LIMIT 2000",
    )?;
    let since = now() - FOLLOWED;
    let rows: Vec<(i64, i64, i64, String, String)> = q
        .query_map(params![from.to_string(), to.to_string(), followed, viewer.account.id, since], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<Result<_, _>>()?;
    // One look at each show's limits, and its name as this person sees it.
    let mut open: HashMap<i64, Option<String>> = HashMap::new();
    let mut out = Vec::new();
    for (show, season, number, title, aired) in rows {
        let name = match open.get(&show) {
            Some(name) => name.clone(),
            None => {
                let name = match items::get(c, viewer, show) {
                    Ok(item) => Some(item.title),
                    Err(Error::NotFound) => None,
                    Err(error) => return Err(error),
                };
                open.insert(show, name.clone());
                name
            }
        };
        let (Some(show_title), Ok(day)) = (name, aired.parse::<Date>()) else { continue };
        let title = if hush { String::new() } else { title };
        out.push(Coming { show, show_title, season, number, title, day });
    }
    Ok(out)
}

impl Library {
    async fn hush(&self, viewer: &Viewer) -> Result<bool, Error> {
        Ok(self.core.my_preferences(viewer).await?.spoilers == Spoilers::NamesToo)
    }

    /// What comes from today on, of the shows this person may open.
    pub async fn coming(&self, viewer: &Viewer, followed: bool) -> Result<Vec<Coming>, Error> {
        let (viewer, hush) = (viewer.clone(), self.hush(viewer).await?);
        let days = (today(), days_from(today(), DAYS_AHEAD));
        self.db.read(move |c| between(c, &viewer, days, followed, hush)).await
    }

    /// What comes of one show; nothing when the person may not open it.
    pub async fn coming_of(&self, viewer: &Viewer, show: i64) -> Result<Vec<Coming>, Error> {
        let mut all = self.coming(viewer, false).await?;
        all.retain(|c| c.show == show);
        Ok(all)
    }

    /// The day the next episode of a show comes, when the person may open the show and there is one.
    pub async fn next_of(&self, viewer: &Viewer, show: i64) -> Result<Option<Date>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                items::get(c, &viewer, show)?;
                let day: Option<String> = c
                    .query_row(
                        "SELECT min(aired) FROM listed_episodes WHERE show_id = ?1 AND season > 0 AND aired >= ?2",
                        params![show, today().to_string()],
                        |r| r.get(0),
                    )
                    .optional()?
                    .flatten();
                Ok(day.and_then(|d| d.parse().ok()))
            })
            .await
    }

    /// What has come out and isn't here, show by show, for an administrator. A show whose files are numbered otherwise
    /// than the service numbers them says nothing: all of it would look missing.
    pub async fn missing_episodes(&self, viewer: &Viewer) -> Result<Vec<MissingOf>, Error> {
        self.missing_among(viewer, None).await
    }

    /// The same of one show; `None` when nothing is missing of it, or it can't be told.
    pub async fn missing_of(&self, viewer: &Viewer, show: i64) -> Result<Option<MissingOf>, Error> {
        Ok(self.missing_among(viewer, Some(show)).await?.pop())
    }

    async fn missing_among(&self, viewer: &Viewer, only: Option<i64>) -> Result<Vec<MissingOf>, Error> {
        only_admins(viewer)?;
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let mut listed: BTreeMap<i64, Vec<MissingEpisode>> = BTreeMap::new();
                let mut q = c.prepare_cached(
                    "SELECT show_id, season, number, title, aired FROM listed_episodes
                     WHERE season > 0 AND (?1 IS NULL OR show_id = ?1) ORDER BY show_id, season, number",
                )?;
                let mut rows = q.query([only])?;
                while let Some(r) = rows.next()? {
                    let aired: String = r.get(4)?;
                    let Ok(day) = aired.parse() else { continue };
                    let one = MissingEpisode { season: r.get(1)?, number: r.get(2)?, title: r.get(3)?, day };
                    listed.entry(r.get(0)?).or_default().push(one);
                }
                let mut out = Vec::new();
                for (show, mut episodes) in listed {
                    let here = held(c, show)?;
                    let known: HashSet<(i64, i64)> = episodes.iter().map(|e| (e.season, e.number)).collect();
                    let regular = here.iter().filter(|(season, _)| *season > 0).count();
                    let same = here.iter().filter(|n| known.contains(n)).count();
                    if regular == 0 || same * 4 < regular * 3 {
                        continue;
                    }
                    // One that comes out today is given the day.
                    let mut q =
                        c.prepare_cached("SELECT season FROM skipped_seasons WHERE show_id = ?1 ORDER BY season")?;
                    let skipped: Vec<i64> = q.query_map([show], |r| r.get(0))?.collect::<Result<_, _>>()?;
                    episodes.retain(|e| e.day < today() && !skipped.contains(&e.season));
                    let out_by_now = episodes.len();
                    episodes.retain(|e| !here.contains(&(e.season, e.number)));
                    if episodes.is_empty() && skipped.is_empty() {
                        continue;
                    }
                    let item = match items::get(c, &viewer, show) {
                        Ok(item) => item,
                        Err(Error::NotFound) => continue,
                        Err(error) => return Err(error),
                    };
                    let (source, quiet) =
                        c.query_row("SELECT source, quiet FROM listed_shows WHERE show_id = ?1", [show], |r| {
                            Ok((r.get(0)?, r.get(1)?))
                        })?;
                    let held = out_by_now - episodes.len();
                    out.push(MissingOf {
                        show,
                        title: item.title,
                        source,
                        quiet,
                        episodes,
                        here: held,
                        out: out_by_now,
                        skipped,
                    });
                }
                // The nearly complete first: those are the ones worth finishing.
                out.sort_by_cached_key(|m| {
                    let lacking = m.episodes.len() * 10_000 / m.out.max(1);
                    (m.quiet, m.episodes.is_empty(), lacking, m.title.to_lowercase())
                });
                Ok(out)
            })
            .await
    }

    /// How far looking for missing episodes has got: the shows here, those matched with a service, and those whose
    /// episodes have been asked for and answered.
    pub async fn listing_state(&self, viewer: &Viewer) -> Result<(i64, i64, i64), Error> {
        only_admins(viewer)?;
        self.db
            .read(|c| {
                Ok(c.query_row(
                    "SELECT count(*), count(*) FILTER (WHERE m.provider <> '' AND m.provider_id <> ''),
                            count(*) FILTER (WHERE l.source <> '')
                     FROM items i LEFT JOIN item_meta m ON m.item_id = i.id LEFT JOIN listed_shows l ON l.show_id = i.id
                     WHERE i.kind = 'show' AND i.missing = 0 AND i.hidden = 0",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?)
            })
            .await
    }

    /// The shows this person follows (liked, or watched lately) that they may open, by name.
    pub async fn followed_shows(&self, viewer: &Viewer) -> Result<Vec<(i64, String)>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let mut q = c.prepare_cached(
                    "SELECT i.id FROM items i WHERE i.kind = 'show' AND i.missing = 0 AND i.hidden = 0 AND (EXISTS (
                         SELECT 1 FROM item_reactions r WHERE r.account_id = ?1 AND r.item_id = i.id AND r.value = 1)
                       OR EXISTS (SELECT 1 FROM progress p JOIN items e ON e.id = p.item_id
                         LEFT JOIN items s ON s.id = e.parent_id
                         WHERE p.account_id = ?1 AND p.updated_at > ?2 AND e.kind = 'episode'
                           AND (e.parent_id = i.id OR s.parent_id = i.id)))
                     ORDER BY i.title COLLATE NOCASE LIMIT 100",
                )?;
                let ids: Vec<i64> = q
                    .query_map(params![viewer.account.id, now() - FOLLOWED], |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                let mut out = Vec::new();
                for id in ids {
                    match items::get(c, &viewer, id) {
                        Ok(item) => out.push((id, item.title)),
                        Err(Error::NotFound) => {}
                        Err(error) => return Err(error),
                    }
                }
                Ok(out)
            })
            .await
    }

    /// Whether a season is collected: what one that isn't lacks is not missing.
    pub async fn collect_season(&self, viewer: &Viewer, show: i64, season: i64, collect: bool) -> Result<(), Error> {
        only_admins(viewer)?;
        self.db
            .write(move |tx| {
                let listed: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM listed_episodes WHERE show_id = ?1 AND season = ?2)",
                    params![show, season],
                    |r| r.get(0),
                )?;
                if !listed {
                    return Err(Error::NotFound);
                }
                let sql = match collect {
                    true => "DELETE FROM skipped_seasons WHERE show_id = ?1 AND season = ?2",
                    false => "INSERT OR IGNORE INTO skipped_seasons (show_id, season) VALUES (?1, ?2)",
                };
                tx.execute(sql, params![show, season])?;
                Ok(())
            })
            .await
    }

    /// Whether an administrator wants to hear what is missing of a show.
    pub async fn hush_missing(&self, viewer: &Viewer, show: i64, quiet: bool) -> Result<(), Error> {
        only_admins(viewer)?;
        self.db
            .write(move |tx| {
                let done = tx.execute("UPDATE listed_shows SET quiet = ?2 WHERE show_id = ?1", params![show, quiet])?;
                if done == 0 { Err(Error::NotFound) } else { Ok(()) }
            })
            .await
    }

    /// The next show whose episodes are to be asked for again, if any. Those with something new come round every day.
    pub async fn show_to_ask(&self) -> Result<Option<i64>, Error> {
        self.db
            .read(|c| {
                let lately = days_from(today(), -60).to_string();
                let found = c.query_row(
                    "SELECT i.id FROM items i JOIN item_meta m ON m.item_id = i.id AND m.provider <> '' AND m.provider_id <> ''
                     LEFT JOIN listed_shows l ON l.show_id = i.id
                     WHERE i.kind = 'show' AND i.missing = 0 AND i.hidden = 0 AND (l.show_id IS NULL OR l.asked_at < ?1
                       OR l.asked_at < ?2 AND EXISTS (SELECT 1 FROM listed_episodes e WHERE e.show_id = i.id AND e.aired > ?3))
                     ORDER BY l.asked_at IS NOT NULL, l.asked_at, i.id LIMIT 1",
                    params![now() - RESTING, now() - LIVELY, lately],
                    |r| r.get(0),
                );
                Ok(found.optional()?)
            })
            .await
    }

    /// Asks the service a show is matched with for its episodes, and keeps their numbers, names and days. One that
    /// can't answer now keeps what was known, and is asked again on its next turn.
    pub async fn ask_episodes(&self, show: i64, s: &Sources) -> Result<(), Error> {
        let inp = self.db.read(move |c| read_inputs(c, show)).await?;
        let provider = match (&inp.title.state.kind, &inp.title.state.provider) {
            (TitleKind::Show, Some((source, id))) if !id.is_empty() && !matches!(source, Source::Agent(_)) => {
                Some((source.clone(), id.clone()))
            }
            _ => None,
        };
        let mut found = None;
        let mut label = String::new();
        if let Some((source, id)) = provider.filter(|(source, _)| s.meta.is_available(source)) {
            label = source.label();
            match Box::pin(s.meta.series_episodes(inp.lib.lib, Some(&source), &id)).await {
                Ok(list) => found = Some(list),
                Err(error) => tracing::debug!(show, %error, "a show's episodes couldn't be asked for"),
            }
        }
        self.db
            .write(move |tx| {
                let there: bool =
                    tx.query_row("SELECT EXISTS (SELECT 1 FROM items WHERE id = ?1)", [show], |r| r.get(0))?;
                if !there {
                    return Ok(());
                }
                tx.execute(
                    "INSERT INTO listed_shows (show_id, source, asked_at) VALUES (?1, ?2, ?3)
                     ON CONFLICT (show_id) DO UPDATE SET asked_at = excluded.asked_at,
                       source = CASE WHEN excluded.source = '' THEN source ELSE excluded.source END",
                    params![show, label, now()],
                )?;
                let Some(list) = found else { return Ok(()) };
                tx.execute("DELETE FROM listed_episodes WHERE show_id = ?1", [show])?;
                let mut add = tx.prepare_cached(
                    "INSERT OR REPLACE INTO listed_episodes (show_id, season, number, title, aired) VALUES (?1, ?2, ?3, ?4, ?5)",
                )?;
                for ((season, number), e) in list.iter().take(MOST_EPISODES) {
                    // Without a day it is neither coming nor late.
                    let Ok(day) = e.aired.trim().parse::<Date>() else { continue };
                    let title = wms_scan::sidecars::clean::line(&e.title, 200);
                    add.execute(params![show, season, number, title, day.to_string()])?;
                }
                Ok(())
            })
            .await
    }

    /// The person's calendar address, when they have one.
    pub async fn calendar_link(&self, viewer: &Viewer) -> Result<Option<CalendarLink>, Error> {
        let account = viewer.account.id;
        self.db
            .read(move |c| {
                let sql = "SELECT base, secret FROM calendar_links WHERE account_id = ?1";
                Ok(c.query_row(sql, [account], |r| Ok(CalendarLink { base: r.get(0)?, secret: r.get(1)? }))
                    .optional()?)
            })
            .await
    }

    /// Makes the person a calendar address, in place of the one they had: that one opens nothing from now on. Guests,
    /// whose profile is for anyone passing through, have none.
    pub async fn make_calendar(&self, viewer: &Viewer, base: String) -> Result<(), Error> {
        if viewer.account.role == Role::Guest {
            return Err(Error::NotFound);
        }
        let mut random = [0u8; 32];
        getrandom::fill(&mut random).map_err(|e| Error::Conflict(e.to_string()))?;
        let secret = base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, random);
        let account = viewer.account.id;
        self.db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO calendar_links (account_id, secret, secret_hash, base) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (account_id) DO UPDATE SET secret = excluded.secret, secret_hash = excluded.secret_hash,
                       base = excluded.base, created_at = unixepoch()",
                    params![account, secret, hash(&secret), base],
                )?;
                Ok(())
            })
            .await
    }

    /// Ends the person's calendar address.
    pub async fn end_calendar(&self, viewer: &Viewer) -> Result<(), Error> {
        let account = viewer.account.id;
        self.db
            .write(move |tx| {
                tx.execute("DELETE FROM calendar_links WHERE account_id = ?1", [account])?;
                Ok(())
            })
            .await
    }

    /// The calendar a secret opens, as an iCalendar file: the shows its owner follows, as their limits are now. An
    /// account that is gone, has ended or is a guest's opens nothing.
    pub async fn calendar(&self, secret: &str) -> Result<String, Error> {
        // Only the length a secret has: nothing longer is hashed.
        if secret.len() != SECRET {
            return Err(Error::NotFound);
        }
        // Looked up by the hash, so how long it takes says nothing about the secret.
        let hashed = hash(secret);
        let found = self
            .db
            .read(move |c| {
                let sql = "SELECT account_id FROM calendar_links WHERE secret_hash = ?1";
                Ok::<_, Error>(c.query_row(sql, [hashed], |r| r.get::<_, i64>(0)).optional()?)
            })
            .await?;
        let account = found.ok_or(Error::NotFound)?;
        let viewer = self.core.viewer_for(account).await?.ok_or(Error::NotFound)?;
        if viewer.account.role == Role::Guest {
            return Err(Error::NotFound);
        }
        let hush = self.hush(&viewer).await?;
        let name = self.core.settings().await?.server_name;
        let days = (days_from(today(), -DAYS_BACK), days_from(today(), DAYS_AHEAD));
        let list = self.db.read(move |c| between(c, &viewer, days, true, hush)).await?;
        Ok(written(&name, &list))
    }
}

/// A text of a calendar file: its own signs written so that they stay text.
fn text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' | ';' | ',' => out.extend(['\\', ch]),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Adds a line, broken at 75 bytes as the format asks, never inside a letter.
fn line(out: &mut String, whole: &str) {
    let mut width = 0;
    for ch in whole.chars() {
        if width + ch.len_utf8() > 74 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(ch);
        width += ch.len_utf8();
    }
    out.push_str("\r\n");
}

fn written(name: &str, list: &[Coming]) -> String {
    let mut out = String::new();
    let stamp = jiff::Timestamp::now().strftime("%Y%m%dT%H%M%SZ").to_string();
    for fixed in ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//WittyMediaServer//Coming up//EN", "CALSCALE:GREGORIAN"] {
        line(&mut out, fixed);
    }
    line(&mut out, &format!("X-WR-CALNAME:{}", text(name)));
    line(&mut out, "REFRESH-INTERVAL;VALUE=DURATION:PT12H");
    line(&mut out, "X-PUBLISHED-TTL:PT12H");
    for e in list {
        let numbers = format!("S{} E{}", e.season, e.number);
        let title = if e.title.is_empty() { String::new() } else { format!(" \u{b7} {}", e.title) };
        line(&mut out, "BEGIN:VEVENT");
        line(&mut out, &format!("UID:{}-{}-{}@wittymediaserver", e.show, e.season, e.number));
        line(&mut out, &format!("DTSTAMP:{stamp}"));
        line(&mut out, &format!("DTSTART;VALUE=DATE:{}", e.day.strftime("%Y%m%d")));
        line(&mut out, &format!("DTEND;VALUE=DATE:{}", days_from(e.day, 1).strftime("%Y%m%d")));
        line(&mut out, &format!("SUMMARY:{}", text(&format!("{} {numbers}{title}", e.show_title))));
        line(&mut out, "TRANSP:TRANSPARENT");
        line(&mut out, "END:VEVENT");
    }
    line(&mut out, "END:VCALENDAR");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_calendar_is_written_as_the_format_asks() {
        let long = "Every, word; of a\nvery long name, with \u{e9}\u{e9}\u{e9} and more words than one line can ever hold here";
        let one = Coming {
            show: 4,
            show_title: "Moon Garden".into(),
            season: 2,
            number: 5,
            title: long.into(),
            day: jiff::civil::date(2026, 12, 31),
        };
        let file = written("Home", &[one]);
        assert!(file.split("\r\n").all(|l| l.len() <= 75), "{file}");
        assert!(!file.replace("\r\n", "").contains('\n'));
        let whole = file.replace("\r\n ", "");
        assert!(whole.contains("DTSTART;VALUE=DATE:20261231\r\nDTEND;VALUE=DATE:20270101\r\n"));
        assert!(whole.contains("SUMMARY:Moon Garden S2 E5 \u{b7} Every\\, word\\; of a\\nvery long name\\, with"));
    }
}
