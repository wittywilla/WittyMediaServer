// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Core, Error, clean_name, events::Change};

const SERVER_NAME: &str = "server-name";
const ADULTS_MANAGE_KIDS: &str = "adults-manage-kids";
const SIGN_IN_SCREEN: &str = "sign-in-screen";
const PROFILES_AWAY: &str = "profiles-away";
/// The parents' PIN, hashed as a password is.
pub(crate) const PARENTS_PIN: &str = "parents-pin";

/// What the sign-in screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInScreen {
    /// Pictures to pick from: "Who's watching?".
    Profiles,
    /// A form for a name and password.
    Names,
}

/// The server's settings. What it must know before it opens the database is in its config file instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The name its owner gave it.
    pub server_name: String,
    /// Whether adults without limits look after kids' accounts, or only administrators do.
    pub adults_manage_kids: bool,
    /// What the sign-in screen shows.
    pub sign_in_screen: SignInScreen,
    /// Whether it shows profiles away from home too. There, every profile needs its password.
    pub profiles_away: bool,
    /// Whether there's a parents' PIN.
    pub parents_pin_set: bool,
}

/// Settings to change. What's `None` stays.
#[derive(Debug, Clone, Default)]
pub struct SettingsChange {
    /// See [`Settings::server_name`].
    pub server_name: Option<String>,
    /// See [`Settings::adults_manage_kids`].
    pub adults_manage_kids: Option<bool>,
    /// See [`Settings::sign_in_screen`].
    pub sign_in_screen: Option<SignInScreen>,
    /// See [`Settings::profiles_away`].
    pub profiles_away: Option<bool>,
    /// Four to twelve digits, or empty to take it away.
    pub parents_pin: Option<String>,
}

fn get(c: &Connection, key: &str) -> Result<Option<String>, Error> {
    let mut query = c.prepare_cached("SELECT value FROM settings WHERE key = ?1")?;
    Ok(query.query_row([key], |r| r.get(0)).optional()?)
}

fn set(c: &Connection, key: &str, value: &str) -> Result<(), Error> {
    let sql = "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
    c.execute(sql, params![key, value])?;
    Ok(())
}

impl Settings {
    pub(crate) fn read(c: &Connection) -> Result<Settings, Error> {
        Ok(Settings {
            server_name: get(c, SERVER_NAME)?.unwrap_or_else(|| "WittyMediaServer".into()),
            adults_manage_kids: get(c, ADULTS_MANAGE_KIDS)?.is_none_or(|v| v == "true"),
            sign_in_screen: match get(c, SIGN_IN_SCREEN)?.as_deref() {
                Some("names") => SignInScreen::Names,
                _ => SignInScreen::Profiles,
            },
            profiles_away: get(c, PROFILES_AWAY)?.is_some_and(|v| v == "true"),
            parents_pin_set: get(c, PARENTS_PIN)?.is_some_and(|v| !v.is_empty()),
        })
    }

    /// Whether the sign-in screen shows profiles to someone there.
    pub fn shows_profiles(&self, home: bool) -> bool {
        self.sign_in_screen == SignInScreen::Profiles && (home || self.profiles_away)
    }
}

/// The parents' PIN, as it's kept, when there is one.
pub(crate) fn parents_pin(c: &Connection) -> Result<Option<String>, Error> {
    Ok(get(c, PARENTS_PIN)?.filter(|v| !v.is_empty()))
}

fn yes(on: bool) -> &'static str {
    if on { "true" } else { "false" }
}

impl Core {
    /// Every setting.
    pub async fn settings(&self) -> Result<Settings, Error> {
        self.inner.db.read(Settings::read).await
    }

    /// Changes all of these settings, or none when one can't be used.
    pub async fn change_settings(&self, change: SettingsChange) -> Result<Settings, Error> {
        let pin = match change.parents_pin {
            Some(pin) if pin.is_empty() => Some(String::new()),
            Some(pin) if (4..=12).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit()) => {
                Some(self.inner.passwords.hash(pin).await?)
            }
            Some(_) => return Err(Error::invalid("/parentsPin", "The PIN is four to twelve digits.")),
            None => None,
        };
        let write = self.inner.db.write(move |tx| {
            if let Some(name) = change.server_name {
                set(tx, SERVER_NAME, &clean_name(&name, "/serverName")?)?;
            }
            if let Some(on) = change.adults_manage_kids {
                set(tx, ADULTS_MANAGE_KIDS, yes(on))?;
            }
            if let Some(screen) = change.sign_in_screen {
                set(tx, SIGN_IN_SCREEN, if screen == SignInScreen::Names { "names" } else { "profiles" })?;
            }
            if let Some(on) = change.profiles_away {
                set(tx, PROFILES_AWAY, yes(on))?;
            }
            if let Some(pin) = pin {
                set(tx, PARENTS_PIN, &pin)?;
            }
            Settings::read(tx)
        });
        let settings = write.await?;
        self.tell(Change::Server);
        Ok(settings)
    }
}
