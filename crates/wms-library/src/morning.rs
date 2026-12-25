// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Music that starts by itself at a time, on a device a person picked: what each person chose, and what plays. The
//! server starts it.

use jiff::civil::{DateTime, Weekday};
use wms_core::{Feature, Viewer};
use wms_db::rusqlite::{OptionalExtension, Row, params};

use crate::browse_music::{SongQuery, SongSort, SongView};
use crate::queue::expand;
use crate::{Error, Library, collections};

/// How late it may still begin, in minutes: a server that starts at noon plays no morning music.
const LATE: i64 = 10;
/// The most songs it plays.
const MOST_SONGS: usize = 200;
/// The most albums offered.
const MOST_ALBUMS: usize = 12;
const DAY: i64 = 24 * 60;

/// On which days it plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MorningDays {
    /// Every day.
    Every,
    /// Monday to Friday.
    Week,
    /// Saturday and Sunday.
    Weekend,
}

impl MorningDays {
    /// Its name where it is kept and sent.
    pub fn as_str(self) -> &'static str {
        match self {
            MorningDays::Every => "every",
            MorningDays::Week => "week",
            MorningDays::Weekend => "weekend",
        }
    }

    /// The days of that name.
    pub fn named(name: &str) -> Option<MorningDays> {
        [MorningDays::Every, MorningDays::Week, MorningDays::Weekend].into_iter().find(|d| d.as_str() == name)
    }

    fn has(self, day: Weekday) -> bool {
        let free = matches!(day, Weekday::Saturday | Weekday::Sunday);
        match self {
            MorningDays::Every => true,
            MorningDays::Week => !free,
            MorningDays::Weekend => free,
        }
    }
}

/// One person's morning music.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Morning {
    /// It plays.
    pub on: bool,
    /// Minutes after midnight, on the server's clock.
    pub at: i64,
    /// On which days.
    pub days: MorningDays,
    /// The device's id in remote control, and what it was called when it was picked.
    pub device: String,
    /// See `device`.
    pub device_name: String,
    /// What plays: `liked`, `list:<collection>` or `title:<album>`.
    pub play: String,
    /// How loud it gets, in hundredths.
    pub loud: i64,
    /// In how many minutes. 0: at once.
    pub grows: i64,
}

impl Default for Morning {
    fn default() -> Morning {
        Morning {
            on: false,
            at: 7 * 60,
            days: MorningDays::Week,
            device: String::new(),
            device_name: String::new(),
            play: String::new(),
            loud: 50,
            grows: 10,
        }
    }
}

const COLUMNS: &str = "on_now, at, days, device, device_name, play, loud, grows";

fn read(r: &Row<'_>) -> wms_db::rusqlite::Result<Morning> {
    let days: String = r.get(2)?;
    Ok(Morning {
        on: r.get(0)?,
        at: r.get(1)?,
        days: MorningDays::named(&days).unwrap_or(MorningDays::Every),
        device: r.get(3)?,
        device_name: r.get(4)?,
        play: r.get(5)?,
        loud: r.get(6)?,
        grows: r.get(7)?,
    })
}

fn wrong(field: &str, message: &str) -> Error {
    Error::Invalid { field: field.into(), message: message.into() }
}

/// Whether this person may have it: whoever may play on other devices, and isn't a guest.
pub fn may_have_morning(viewer: &Viewer) -> bool {
    viewer.account.role != wms_core::Role::Guest && viewer.may(Feature::RemoteControl).is_ok()
}

impl Library {
    /// What this person chose, or what is offered before they did.
    pub async fn morning(&self, viewer: &Viewer) -> Result<Morning, Error> {
        let account = viewer.account.id;
        let sql = format!("SELECT {COLUMNS} FROM morning_music WHERE account_id = ?1");
        let kept = self.db.read(move |c| Ok::<_, Error>(c.query_row(&sql, [account], read).optional()?)).await?;
        Ok(kept.unwrap_or_default())
    }

    /// Keeps this person's choice. A time that has passed today is for the next day it plays.
    pub async fn keep_morning(&self, viewer: &Viewer, new: Morning, now: DateTime) -> Result<(), Error> {
        if !may_have_morning(viewer) {
            return Err(Error::NotFound);
        }
        if !(0..DAY).contains(&new.at) {
            return Err(wrong("at", "Choose a time."));
        }
        if !(5..=100).contains(&new.loud) || !(0..=60).contains(&new.grows) {
            return Err(wrong("loud", "Choose how loud it gets."));
        }
        if new.on && new.device.is_empty() {
            return Err(wrong("device", "Choose a device."));
        }
        if new.on && self.morning_songs(viewer, &new.play).await?.is_empty() {
            return Err(wrong("play", "Choose something with songs in it."));
        }
        let passed = i64::from(now.hour()) * 60 + i64::from(now.minute()) >= new.at;
        let last = if passed { now.date().to_string() } else { String::new() };
        let account = viewer.account.id;
        self.db
            .write(move |tx| {
                tx.execute(
                    &format!(
                        "INSERT OR REPLACE INTO morning_music (account_id, {COLUMNS}, last_day)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"
                    ),
                    params![
                        account,
                        new.on,
                        new.at,
                        new.days.as_str(),
                        new.device,
                        new.device_name,
                        new.play,
                        new.loud,
                        new.grows,
                        last
                    ],
                )?;
                Ok(())
            })
            .await
    }

    /// Whose music begins now, each told once a day.
    pub async fn mornings_due(&self, now: DateTime) -> Result<Vec<(i64, Morning)>, Error> {
        let (day, minute) = (now.date().to_string(), i64::from(now.hour()) * 60 + i64::from(now.minute()));
        let sql = format!(
            "SELECT {COLUMNS}, account_id FROM morning_music
             WHERE on_now = 1 AND at <= ?1 AND at > ?1 - {LATE} AND last_day <> ?2"
        );
        let today = day.clone();
        let found: Vec<(i64, Morning)> = self
            .db
            .read(move |c| {
                let mut q = c.prepare_cached(&sql)?;
                let rows = q.query_map(params![minute, today], |r| Ok((r.get(8)?, read(r)?)))?;
                Ok::<_, Error>(rows.collect::<Result<_, _>>()?)
            })
            .await?;
        let due: Vec<_> = found.into_iter().filter(|(_, m)| m.days.has(now.date().weekday())).collect();
        if due.is_empty() {
            return Ok(due);
        }
        let accounts: Vec<i64> = due.iter().map(|(account, _)| *account).collect();
        self.db
            .write(move |tx| {
                for account in accounts {
                    tx.execute("UPDATE morning_music SET last_day = ?1 WHERE account_id = ?2", params![day, account])?;
                }
                Ok::<_, Error>(())
            })
            .await?;
        Ok(due)
    }

    /// The songs of a choice that this person may play, in order. The liked ones are mixed anew each time.
    pub async fn morning_songs(&self, viewer: &Viewer, play: &str) -> Result<Vec<i64>, Error> {
        let mut songs: Vec<i64> = if play == "liked" {
            let query = SongQuery {
                view: SongView::Liked,
                sort: Some(SongSort::Random),
                limit: Some(MOST_SONGS as u32),
                ..SongQuery::default()
            };
            self.songs(viewer, query).await?.rows.into_iter().map(|s| s.id).collect()
        } else {
            let Some((kind, id)) = play.split_once(':') else { return Ok(Vec::new()) };
            let Ok(id) = id.parse::<i64>() else { return Ok(Vec::new()) };
            let (viewer, list) = (viewer.clone(), kind == "list");
            let found = self.db.read(move |c| {
                let wanted = if list { collections::all_titles(c, &viewer, id)? } else { vec![id] };
                let mut songs = Vec::new();
                for id in expand::fill(c, &viewer, &wanted)? {
                    if crate::items::get(c, &viewer, id).is_ok_and(|i| i.kind == crate::ItemKind::Track) {
                        songs.push(id);
                    }
                }
                Ok(songs)
            });
            match found.await {
                // A list or an album that is gone has no songs.
                Err(Error::NotFound) => Vec::new(),
                other => other?,
            }
        };
        songs.truncate(MOST_SONGS);
        Ok(songs)
    }

    /// What can be chosen, as `play` keeps it, each with its name: the liked songs, the person's lists, and the albums
    /// they play most.
    pub async fn morning_choices(&self, viewer: &Viewer) -> Result<Vec<(String, String)>, Error> {
        let mut out = Vec::new();
        if !self.liked_songs(viewer, None).await?.is_empty() {
            out.push(("liked".to_owned(), "Songs you like".to_owned()));
        }
        let libraries: Vec<i64> = self.core.libraries(viewer).await?.iter().map(|l| l.id).collect();
        let lists = self.playlists(viewer, &libraries).await?;
        out.extend(lists.into_iter().map(|l| (format!("list:{}", l.id), l.name)));
        let home = self.music_home(viewer, None).await?;
        let mut albums = home.quick;
        for new in home.newest {
            if !albums.iter().any(|a| a.id == new.id) {
                albums.push(new);
            }
        }
        out.extend(albums.into_iter().take(MOST_ALBUMS).map(|a| (format!("title:{}", a.id), a.title)));
        Ok(out)
    }
}
