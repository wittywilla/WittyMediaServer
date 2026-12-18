// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::{collections::BTreeMap, sync::atomic::Ordering};

use serde_json::{Map, Value};

use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{
    Core, Error, clean_name,
    events::Change,
    name::{self, MAX_NAME, Mark, Part, Span},
    setting_table,
};

const SERVER_NAME: &str = "server-name";
const NAME_COLOURING: &str = "name-colouring";
const NAME_SPANS: &str = "name-spans";
const NAME_MARK: &str = "name-mark";
const ADULTS_MANAGE_KIDS: &str = "adults-manage-kids";
const RATING_COUNTRY: &str = "rating-country";
const SIGN_IN_SCREEN: &str = "sign-in-screen";
const PROFILES_AWAY: &str = "profiles-away";
// These five are kept under the names and texts the settings table has always had for them (`1` or `0`, and words),
// so that the crates that read the table directly (the updater's scheduler, the remote-control and watch-party hub, the
// encoder code) need nothing translated.
const UPDATE_CHECK: &str = "updateCheck";
const HW_ENCODERS: &str = "hwEncoders";
const REMOTE_CONTROL: &str = "remoteControl";
const REMOTE_STREAMING: &str = "remoteStreaming";
const SYNCPLAY_CREATE: &str = "syncplayCreate";
/// The most hardware encoders a list can name.
const MAX_ENCODERS: usize = 16;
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

/// How remote streams are sent to viewers away from home.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteStreaming {
    /// The usual way.
    Standard,
    /// A way that copes better with a poor connection.
    Robust,
}

/// Who may start a watch party. Anyone signed in may join with a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncplayCreate {
    /// Every profile.
    Everyone,
    /// Adults and administrators.
    Adults,
    /// Administrators only.
    Admins,
}

/// The server's settings. What it must know before it opens the database is in its config file instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The name its owner gave it.
    pub server_name: String,
    /// The quick way to colour the name: `auto`, `one`, or `pick:` and ranges. Used when there are no spans.
    pub name_colouring: String,
    /// The name's colours part by part.
    pub name_spans: Vec<Span>,
    /// The badge beside the name.
    pub name_mark: Mark,
    /// Whether adults without limits look after kids' accounts, or only administrators do.
    pub adults_manage_kids: bool,
    /// What the sign-in screen shows.
    pub sign_in_screen: SignInScreen,
    /// Whether it shows profiles away from home too. There, every profile needs its password.
    pub profiles_away: bool,
    /// Whether there's a parents' PIN.
    pub parents_pin_set: bool,
    /// Whose age certificates titles use, and how letters such as M are read: one of
    /// [`crate::ratings::RATING_COUNTRIES`]' codes.
    pub rating_country: &'static str,
    /// Whether the server looks for new releases by itself, twice a day.
    pub update_check: bool,
    /// Which hardware encoders may be used: `auto` for every working one, a comma-separated list of encoder names, or
    /// empty for none. The encoder code decides which names exist.
    pub hw_encoders: String,
    /// Whether this server may play on and steer other devices.
    pub remote_control: bool,
    /// How streams are sent to viewers away from home.
    pub remote_streaming: RemoteStreaming,
    /// Who may start a watch party.
    pub syncplay_create: SyncplayCreate,
    /// Every setting in [`setting_table::TABLE`] that isn't a secret, by name, with its default filled in.
    pub values: Map<String, Value>,
    /// The names of the secrets in the table that have been saved. Their values are never given out.
    pub secrets_set: Vec<String>,
}

/// Settings to change. What's `None` stays.
#[derive(Debug, Clone, Default)]
pub struct SettingsChange {
    /// See [`Settings::server_name`].
    pub server_name: Option<String>,
    /// See [`Settings::name_colouring`].
    pub name_colouring: Option<String>,
    /// See [`Settings::name_spans`].
    pub name_spans: Option<Vec<Span>>,
    /// See [`Settings::name_mark`].
    pub name_mark: Option<Mark>,
    /// See [`Settings::adults_manage_kids`].
    pub adults_manage_kids: Option<bool>,
    /// See [`Settings::sign_in_screen`].
    pub sign_in_screen: Option<SignInScreen>,
    /// See [`Settings::profiles_away`].
    pub profiles_away: Option<bool>,
    /// Four to twelve digits, or empty to take it away.
    pub parents_pin: Option<String>,
    /// See [`Settings::rating_country`].
    pub rating_country: Option<String>,
    /// See [`Settings::update_check`].
    pub update_check: Option<bool>,
    /// See [`Settings::hw_encoders`].
    pub hw_encoders: Option<String>,
    /// See [`Settings::remote_control`].
    pub remote_control: Option<bool>,
    /// See [`Settings::remote_streaming`].
    pub remote_streaming: Option<RemoteStreaming>,
    /// See [`Settings::syncplay_create`].
    pub syncplay_create: Option<SyncplayCreate>,
    /// Settings from [`setting_table::TABLE`] to change, by name. A secret's empty text takes it away. Every value is
    /// checked first, and a name that isn't in the table is refused.
    pub values: Option<Map<String, Value>>,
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

/// What is kept for the settings in the table.
fn read_table(c: &Connection) -> Result<BTreeMap<String, String>, Error> {
    let mut query = c.prepare_cached("SELECT key, value FROM settings")?;
    let rows = query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut kept = BTreeMap::new();
    for row in rows {
        let (key, value) = row?;
        if setting_table::find(&key).is_some() {
            kept.insert(key, value);
        }
    }
    Ok(kept)
}

impl Settings {
    pub(crate) fn read(c: &Connection) -> Result<Settings, Error> {
        let (values, secrets_set) = setting_table::show_all(&read_table(c)?);
        Ok(Settings {
            values,
            secrets_set,
            server_name: get(c, SERVER_NAME)?.unwrap_or_else(|| "WittyMediaServer".into()),
            name_colouring: get(c, NAME_COLOURING)?.unwrap_or_else(|| "auto".into()),
            // Kept as JSON. What can't be read is drawn as if there were none, never stops the server.
            name_spans: get(c, NAME_SPANS)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default(),
            name_mark: get(c, NAME_MARK)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default(),
            adults_manage_kids: get(c, ADULTS_MANAGE_KIDS)?.is_none_or(|v| v == "true"),
            sign_in_screen: match get(c, SIGN_IN_SCREEN)?.as_deref() {
                Some("names") => SignInScreen::Names,
                _ => SignInScreen::Profiles,
            },
            profiles_away: get(c, PROFILES_AWAY)?.is_some_and(|v| v == "true"),
            parents_pin_set: get(c, PARENTS_PIN)?.is_some_and(|v| !v.is_empty()),
            rating_country: crate::ratings::rating_country(get(c, RATING_COUNTRY)?.as_deref()),
            update_check: get(c, UPDATE_CHECK)?.is_none_or(|v| v != "0"),
            hw_encoders: get(c, HW_ENCODERS)?.unwrap_or_else(|| "auto".into()),
            remote_control: get(c, REMOTE_CONTROL)?.is_none_or(|v| v != "0"),
            remote_streaming: match get(c, REMOTE_STREAMING)?.as_deref() {
                Some("robust") => RemoteStreaming::Robust,
                _ => RemoteStreaming::Standard,
            },
            syncplay_create: match get(c, SYNCPLAY_CREATE)?.as_deref() {
                Some("adults") => SyncplayCreate::Adults,
                Some("admins") => SyncplayCreate::Admins,
                _ => SyncplayCreate::Everyone,
            },
        })
    }

    /// The name as it's drawn.
    pub fn name_parts(&self) -> Vec<Part> {
        name::parts(&self.server_name, &self.name_colouring, &self.name_spans)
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

fn one(on: bool) -> &'static str {
    if on { "1" } else { "0" }
}

/// `auto`, nothing, or encoder names (letters, digits and underscores) with commas between them.
fn valid_encoders(list: &str) -> bool {
    let list = list.trim();
    if list.is_empty() || list == "auto" {
        return true;
    }
    let names: Vec<&str> = list.split(',').map(str::trim).collect();
    names.len() <= MAX_ENCODERS
        && names.iter().all(|n| {
            (1..=40).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

fn yes(on: bool) -> &'static str {
    if on { "true" } else { "false" }
}

impl Core {
    /// Whether the server looks for new releases by itself. A flag the settings change keeps up to date, so asking
    /// costs nothing and nothing reads the database.
    pub fn update_check_enabled(&self) -> bool {
        self.inner.update_check.load(Ordering::Relaxed)
    }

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
            let was = Settings::read(tx)?;
            let name = match change.server_name {
                Some(name) => {
                    let name = clean_name(&name, "/serverName")?;
                    if name.chars().count() > MAX_NAME {
                        return Err(Error::invalid("/serverName", format!("A name is at most {MAX_NAME} characters.")));
                    }
                    // Colours picked letter by letter were for the old letters.
                    let by_hand = !was.name_spans.is_empty() || was.name_colouring.starts_with("pick:");
                    let recoloured = change.name_spans.is_some() || change.name_colouring.is_some();
                    if name != was.server_name && by_hand && !recoloured {
                        return Err(Error::invalid("/nameSpans", "A new name needs its colours chosen again."));
                    }
                    set(tx, SERVER_NAME, &name)?;
                    name
                }
                None => was.server_name,
            };
            if let Some(colouring) = change.name_colouring {
                if !name::valid_colouring(&colouring) {
                    return Err(Error::invalid(
                        "/nameColouring",
                        "The colouring is auto, one, or pick: and ranges such as pick:5-10.",
                    ));
                }
                set(tx, NAME_COLOURING, &colouring)?;
            }
            if let Some(spans) = change.name_spans {
                name::check_spans(&spans, &name, "/nameSpans")?;
                set(tx, NAME_SPANS, &serde_json::to_string(&spans).map_err(|e| Error::Kept(e.to_string()))?)?;
            } else if !was.name_spans.is_empty() && name::check_spans(&was.name_spans, &name, "").is_err() {
                // A shorter name would leave them reaching past its end.
                set(tx, NAME_SPANS, "[]")?;
            }
            if let Some(mark) = change.name_mark {
                let mark = name::check_mark(mark, "/nameMark")?;
                set(tx, NAME_MARK, &serde_json::to_string(&mark).map_err(|e| Error::Kept(e.to_string()))?)?;
            }
            if let Some(country) = change.rating_country {
                if !crate::ratings::valid_rating_country(&country) {
                    return Err(Error::invalid("/ratingCountry", "Choose one of the countries offered."));
                }
                set(tx, RATING_COUNTRY, &country)?;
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
            if let Some(on) = change.update_check {
                set(tx, UPDATE_CHECK, one(on))?;
            }
            if let Some(list) = change.hw_encoders {
                if !valid_encoders(&list) {
                    return Err(Error::invalid(
                        "/hwEncoders",
                        "Use auto, nothing at all, or encoder names with commas between them, such as h264_nvenc,h264_qsv.",
                    ));
                }
                let list = list.split(',').map(str::trim).collect::<Vec<_>>().join(",");
                set(tx, HW_ENCODERS, &list)?;
            }
            if let Some(on) = change.remote_control {
                set(tx, REMOTE_CONTROL, one(on))?;
            }
            if let Some(mode) = change.remote_streaming {
                set(tx, REMOTE_STREAMING, if mode == RemoteStreaming::Robust { "robust" } else { "standard" })?;
            }
            if let Some(who) = change.syncplay_create {
                let who = match who {
                    SyncplayCreate::Everyone => "everyone",
                    SyncplayCreate::Adults => "adults",
                    SyncplayCreate::Admins => "admins",
                };
                set(tx, SYNCPLAY_CREATE, who)?;
            }
            if let Some(pin) = pin {
                set(tx, PARENTS_PIN, &pin)?;
            }
            if let Some(values) = change.values {
                // All are checked before the first is kept, so a refused one leaves nothing half done.
                let mut checked = Vec::with_capacity(values.len());
                for (key, value) in &values {
                    let field = format!("/values/{key}");
                    let Some(def) = setting_table::find(key) else {
                        return Err(Error::invalid(field, "There is no setting by that name."));
                    };
                    let text = def.check(value).map_err(|message| Error::invalid(field, message))?;
                    checked.push((def.key, text));
                }
                for (key, text) in checked {
                    set(tx, key, &text)?;
                }
            }
            Settings::read(tx)
        });
        let settings = write.await?;
        self.inner.update_check.store(settings.update_check, Ordering::Relaxed);
        self.tell(Change::Server);
        Ok(settings)
    }
}
