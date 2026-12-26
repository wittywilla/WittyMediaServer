// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How loud a notification is on one device: the person's quiet hours and locked screen, and that device's own choices.

use jiff::{Timestamp, civil::Time, tz::TimeZone};
use serde::{Deserialize, Serialize};
use witty_client_api::Secret;
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Error, Kind, Note, Notifications};

/// When a person doesn't want to be disturbed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quiet {
    /// Whether they are kept.
    pub on: bool,
    /// When they begin, `HH:MM`.
    pub from: String,
    /// When they end, `HH:MM`. Before `from` or the same: on the next day.
    pub to: String,
    /// The time zone's name, such as `Europe/Berlin`.
    pub zone: String,
    /// The days they begin on, 1 for Monday. Empty: every day.
    #[serde(default)]
    pub days: Vec<i8>,
    /// Whether what is urgent still makes a sound.
    #[serde(default)]
    pub let_urgent: bool,
}

impl Quiet {
    /// Says what's wrong with them, if anything.
    pub fn check(&self) -> Result<(), Error> {
        clock_time(&self.from).ok_or_else(|| Error::bad("quiet hours begin and end at a time such as 22:00"))?;
        clock_time(&self.to).ok_or_else(|| Error::bad("quiet hours begin and end at a time such as 22:00"))?;
        TimeZone::get(&self.zone).map_err(|_| Error::bad("this server doesn't know that time zone"))?;
        if self.days.iter().any(|d| !(1..=7).contains(d)) {
            return Err(Error::bad("a day is from 1 for Monday to 7 for Sunday"));
        }
        Ok(())
    }

    /// When they end, in Unix seconds, if they last at `now`.
    pub fn ends(&self, now: i64) -> Option<i64> {
        if !self.on {
            return None;
        }
        let (from, to) = (clock_time(&self.from)?, clock_time(&self.to)?);
        let zone = TimeZone::get(&self.zone).ok()?;
        let now = Timestamp::from_second(now).ok()?;
        let today = now.to_zoned_datetime(zone.clone()).date();
        // Those that began yesterday may last until today.
        for day in [today, today.yesterday().ok()?] {
            if !self.days.is_empty() && !self.days.contains(&day.weekday().to_monday_one_offset()) {
                continue;
            }
            let last = if to <= from { day.tomorrow().ok()? } else { day };
            let start = day.to_datetime(from).to_zoned_datetime(zone.clone()).ok()?.timestamp();
            let end = last.to_datetime(to).to_zoned_datetime(zone.clone()).ok()?.timestamp();
            if (start..end).contains(&now) {
                return Some(end.as_second());
            }
        }
        None
    }
}

/// `HH:MM`, and nothing else.
fn clock_time(text: &str) -> Option<Time> {
    let (h, m) = text.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    Time::new(h.parse().ok()?, m.parse().ok()?, 0, 0).ok()
}

/// What a locked screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LockScreen {
    /// Everything.
    #[default]
    All,
    /// Only what it is about.
    Kind,
    /// Nothing.
    Nothing,
}

impl LockScreen {
    fn as_str(self) -> &'static str {
        match self {
            LockScreen::All => "all",
            LockScreen::Kind => "kind",
            LockScreen::Nothing => "nothing",
        }
    }
}

/// What a person chose for all their devices.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Person {
    /// Their quiet hours, once they have set any.
    pub quiet: Option<Quiet>,
    /// What a locked screen shows.
    pub lock_screen: LockScreen,
}

/// What a device's system says of its notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Permission {
    /// Its person was never asked.
    #[default]
    NotAsked,
    /// They may be shown.
    Allowed,
    /// They may not.
    Denied,
}

/// How a sleeping device is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushKind {
    /// A browser's Web Push.
    Web,
    /// UnifiedPush.
    Unified,
}

/// Where a sleeping device is reached. The endpoint and the secret let their holder send to it, so neither is logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushAddress {
    /// How.
    pub kind: PushKind,
    /// The push service's address for this device.
    pub endpoint: Secret,
    /// The device's public key, base64url.
    pub p256dh: String,
    /// The device's secret, base64url.
    pub auth: Secret,
}

/// One sign-in's device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// Whether it shows notifications.
    pub on: bool,
    /// What its system says.
    pub permission: Permission,
    /// Kinds that stay in the list.
    pub muted: Vec<Kind>,
    /// The languages it asks for, as it wrote them.
    pub languages: String,
    /// Where it is reached while it sleeps.
    pub push: Option<PushAddress>,
}

impl Default for Device {
    fn default() -> Device {
        Device { on: true, permission: Permission::NotAsked, muted: Vec::new(), languages: String::new(), push: None }
    }
}

/// How a device is to show one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    /// As something new.
    Alert,
    /// Without a sound.
    Quiet,
    /// Only in the list.
    List,
}

/// How `note` is shown at `now` on the device of the sign-in `session`.
pub fn show(note: &Note, person: &Person, device: &Device, session: i64, now: i64) -> Show {
    if !device.on || device.muted.contains(&note.kind) || (note.from_session != 0 && note.from_session == session) {
        return Show::List;
    }
    match person.quiet.as_ref().filter(|q| q.ends(now).is_some()) {
        Some(quiet) if !(note.urgent && quiet.let_urgent) => Show::Quiet,
        _ => Show::Alert,
    }
}

const DEVICE: &str = "device_on, permission, muted, languages, push_kind, endpoint, p256dh, auth";

fn read_device(r: &wms_db::rusqlite::Row<'_>) -> Result<Device, wms_db::rusqlite::Error> {
    let kind = match r.get::<_, String>(4)?.as_str() {
        "web" => Some(PushKind::Web),
        "unified" => Some(PushKind::Unified),
        _ => None,
    };
    let muted: Vec<String> = serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default();
    let push = match kind {
        Some(kind) => Some(PushAddress {
            kind,
            endpoint: Secret::new(r.get::<_, String>(5)?),
            p256dh: r.get(6)?,
            auth: Secret::new(r.get::<_, String>(7)?),
        }),
        None => None,
    };
    Ok(Device {
        on: r.get(0)?,
        permission: match r.get::<_, String>(1)?.as_str() {
            "allowed" => Permission::Allowed,
            "denied" => Permission::Denied,
            _ => Permission::NotAsked,
        },
        muted: muted.iter().filter_map(|k| Kind::parse(k)).collect(),
        languages: r.get(3)?,
        push,
    })
}

fn device_of(c: &Connection, session: i64) -> Result<Device, Error> {
    let sql = format!("SELECT {DEVICE} FROM notify_devices WHERE session_id = ?1");
    Ok(c.prepare_cached(&sql)?.query_row([session], read_device).optional()?.unwrap_or_default())
}

impl Notifications {
    /// What a person chose for all their devices.
    pub async fn person(&self, uid: i64) -> Result<Person, Error> {
        self.db
            .read(move |c| -> Result<Person, Error> {
                let row = c
                    .query_row("SELECT quiet, lock_screen FROM notify_people WHERE account_id = ?1", [uid], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                    })
                    .optional()?;
                let Some((quiet, lock)) = row else { return Ok(Person::default()) };
                Ok(Person {
                    quiet: serde_json::from_str(&quiet).ok(),
                    lock_screen: match lock.as_str() {
                        "all" => LockScreen::All,
                        "kind" => LockScreen::Kind,
                        _ => LockScreen::Nothing,
                    },
                })
            })
            .await
    }

    /// Saves what of a person's choices is given.
    pub async fn set_person(&self, uid: i64, quiet: Option<Quiet>, lock: Option<LockScreen>) -> Result<(), Error> {
        if let Some(quiet) = &quiet {
            quiet.check()?;
        }
        self.db
            .write(move |tx| -> Result<(), Error> {
                tx.execute("INSERT OR IGNORE INTO notify_people (account_id) VALUES (?1)", [uid])?;
                if let Some(quiet) = quiet {
                    let quiet = serde_json::to_string(&quiet).unwrap_or_default();
                    tx.execute("UPDATE notify_people SET quiet = ?2 WHERE account_id = ?1", params![uid, quiet])?;
                }
                if let Some(lock) = lock {
                    let sql = "UPDATE notify_people SET lock_screen = ?2 WHERE account_id = ?1";
                    tx.execute(sql, params![uid, lock.as_str()])?;
                }
                Ok(())
            })
            .await
    }

    /// A sign-in's device.
    pub async fn device(&self, session: i64) -> Result<Device, Error> {
        self.db.read(move |c| device_of(c, session)).await
    }

    /// Changes a sign-in's device, and gives it as it is now.
    pub async fn change_device(
        &self,
        session: i64,
        change: impl FnOnce(&mut Device) + Send + 'static,
    ) -> Result<Device, Error> {
        self.db
            .write(move |tx| -> Result<Device, Error> {
                let mut d = device_of(tx, session)?;
                change(&mut d);
                let muted: Vec<&str> = d.muted.iter().map(|k| k.as_str()).collect();
                let permission = match d.permission {
                    Permission::NotAsked => "notAsked",
                    Permission::Allowed => "allowed",
                    Permission::Denied => "denied",
                };
                let (kind, endpoint, key, auth) = match &d.push {
                    Some(p) => {
                        let kind = if p.kind == PushKind::Web { "web" } else { "unified" };
                        (kind, p.endpoint.expose(), p.p256dh.as_str(), p.auth.expose())
                    }
                    None => ("", "", "", ""),
                };
                if !endpoint.is_empty() {
                    // One address is one device. Whoever signed in on it before isn't told there any more.
                    let sql = "UPDATE notify_devices SET push_kind = '', endpoint = '', p256dh = '', auth = ''
                               WHERE endpoint = ?1 AND session_id <> ?2
                                 AND (SELECT account_id FROM sessions WHERE id = session_id)
                                   = (SELECT account_id FROM sessions WHERE id = ?2)";
                    tx.execute(sql, params![endpoint, session])?;
                }
                tx.execute(
                    &format!(
                        "INSERT INTO notify_devices (session_id, {DEVICE}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                         ON CONFLICT (session_id) DO UPDATE SET device_on = excluded.device_on,
                           permission = excluded.permission, muted = excluded.muted, languages = excluded.languages,
                           push_kind = excluded.push_kind, endpoint = excluded.endpoint, p256dh = excluded.p256dh,
                           auth = excluded.auth"
                    ),
                    params![
                        session,
                        d.on,
                        permission,
                        serde_json::json!(muted).to_string(),
                        d.languages,
                        kind,
                        endpoint,
                        key,
                        auth
                    ],
                )?;
                Ok(d)
            })
            .await
    }

    /// The sign-ins of a person whose devices can be reached while they sleep.
    pub(crate) async fn reachable(&self, uid: i64) -> Result<Vec<(i64, Device)>, Error> {
        self.db
            .read(move |c| -> Result<Vec<(i64, Device)>, Error> {
                let sql = format!(
                    "SELECT {DEVICE}, session_id FROM notify_devices
                     WHERE push_kind <> '' AND device_on = 1
                       AND session_id IN (SELECT id FROM sessions WHERE account_id = ?1)"
                );
                let mut stmt = c.prepare_cached(&sql)?;
                Ok(stmt.query_map([uid], |r| Ok((r.get(8)?, read_device(r)?)))?.collect::<Result<_, _>>()?)
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> i64 {
        text.parse::<Timestamp>().expect("a time").as_second()
    }

    #[test]
    fn quiet_hours_last_past_midnight_from_the_days_chosen() {
        // The 24th of December 2026 is a Thursday.
        let quiet = Quiet {
            on: true,
            from: "22:00".into(),
            to: "07:30".into(),
            zone: "Europe/Berlin".into(),
            days: vec![4],
            let_urgent: true,
        };
        quiet.check().expect("quiet hours");
        assert_eq!(quiet.ends(at("2026-12-24T20:59:00Z")), None);
        assert_eq!(quiet.ends(at("2026-12-24T21:00:00Z")), Some(at("2026-12-25T06:30:00Z")));
        assert_eq!(quiet.ends(at("2026-12-25T06:29:00Z")), Some(at("2026-12-25T06:30:00Z")));
        assert_eq!(quiet.ends(at("2026-12-25T06:30:00Z")), None);
        assert_eq!(quiet.ends(at("2026-12-25T22:00:00Z")), None, "not on a Friday");
        let person = Person { quiet: Some(quiet), lock_screen: LockScreen::All };
        let now = at("2026-12-24T22:00:00Z");
        let mut note = Note::new(Kind::Invites, "x");
        assert_eq!(show(&note, &person, &Device::default(), 1, now), Show::Quiet);
        note.urgent = true;
        assert_eq!(show(&note, &person, &Device::default(), 1, now), Show::Alert);
        let muted = Device { muted: vec![Kind::Invites], ..Device::default() };
        assert_eq!(show(&note, &person, &muted, 1, now), Show::List);
        note.from_session = 1;
        assert_eq!(show(&note, &person, &Device::default(), 1, now), Show::List);
    }
}
