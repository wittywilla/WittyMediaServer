// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's settings.

use serde_json::{Map, Value};
use witty_client_api::types::*;
use wms_api::{Outcome, server::SettingsApi};
use wms_core as core;

use super::{name::*, *};
use crate::{App, Caller};

/// The plain stored settings, as the settings page lists them, with their secrets left out.
struct Table {
    values: Map<String, Value>,
    secrets_set: Vec<String>,
}

/// The zone the server's times are shown in, and the computer's own.
fn zone_facts(chosen: &str) -> (String, String) {
    let computer = jiff::tz::TimeZone::system();
    let computer_name = computer.iana_name().unwrap_or("UTC").to_owned();
    let zone = if chosen.is_empty() { computer } else { jiff::tz::TimeZone::get(chosen).unwrap_or(computer) };
    (jiff::Timestamp::now().to_zoned(zone).to_string(), computer_name)
}

async fn table(core: &core::Core) -> Result<Table, core::Error> {
    let keys = wms_settings::TABLE.iter().map(|d| d.key.to_owned()).collect();
    let (mut values, secrets_set) = wms_settings::show_all(&core.stored(keys).await?);
    // Nobody has chosen a look for the server: it wears the default one.
    if values.get("theme").and_then(Value::as_str) == Some("") {
        values.insert("theme".into(), "default".into());
    }
    Ok(Table { values, secrets_set })
}

async fn view(core: &core::Core) -> Result<Settings, core::Error> {
    let s = core.settings().await?;
    let table = table(core).await?;
    let chosen = table.values.get("timeZone").and_then(Value::as_str).unwrap_or("").to_owned();
    let (now, computer) = zone_facts(&chosen);
    Ok(settings(s, table, now, computer))
}

fn settings(s: core::Settings, table: Table, time_zone_now: String, time_zone_computer: String) -> Settings {
    let sign_in_screen = match s.sign_in_screen {
        core::SignInScreen::Profiles => SignInScreen::Profiles,
        core::SignInScreen::Names => SignInScreen::Names,
    };
    Settings {
        name_colouring: s.name_colouring,
        name_spans: s.name_spans.into_iter().map(span).collect(),
        name_mark: NameMark { kind: mark_kind(s.name_mark.kind), text: s.name_mark.text },
        server_name: s.server_name,
        adults_manage_kids: s.adults_manage_kids,
        sign_in_screen,
        profiles_away: s.profiles_away,
        pairing_pin: s.pairing_pin,
        parents_pin_set: s.parents_pin_set,
        rating_country: s.rating_country.into(),
        update_check: s.update_check,
        hw_encoders: s.hw_encoders,
        remote_control: s.remote_control,
        remote_streaming: match s.remote_streaming {
            core::RemoteStreaming::Standard => RemoteStreaming::Standard,
            core::RemoteStreaming::Robust => RemoteStreaming::Robust,
        },
        syncplay_create: match s.syncplay_create {
            core::SyncplayCreate::Everyone => SyncplayCreate::Everyone,
            core::SyncplayCreate::Adults => SyncplayCreate::Adults,
            core::SyncplayCreate::Admins => SyncplayCreate::Admins,
        },
        lan_discovery: s.lan_discovery,
        ui_language: s.ui_language.into(),
        owner_notice: s.owner_notice,
        owner_contact: s.owner_contact,
        values: table.values,
        secrets_set: table.secrets_set,
        time_zone_now,
        time_zone_computer,
        time_zone_restart: false,
    }
}

fn rated_kind(kind: &str) -> RatedKind {
    use core::ratings;
    match kind {
        ratings::KIND_FILM => RatedKind::Film,
        ratings::KIND_TV => RatedKind::Tv,
        ratings::KIND_GAME => RatedKind::Game,
        ratings::KIND_MUSIC => RatedKind::Music,
        ratings::KIND_BOOK => RatedKind::Book,
        _ => RatedKind::Unknown,
    }
}

impl SettingsApi for App {
    async fn get_settings(&self, _: Caller) -> Outcome<Settings> {
        Ok(view(&self.core).await.map_err(problem)?.into())
    }

    async fn change_settings(&self, _: Caller, body: SettingsChange) -> Outcome<Settings> {
        let sign_in_screen = body.sign_in_screen.map(|s| match s {
            SignInScreen::Names => core::SignInScreen::Names,
            // The contract's checks have refused `Unknown` already.
            SignInScreen::Profiles | SignInScreen::Unknown => core::SignInScreen::Profiles,
        });
        let remote_streaming = body.remote_streaming.map(|s| match s {
            RemoteStreaming::Robust => core::RemoteStreaming::Robust,
            RemoteStreaming::Standard | RemoteStreaming::Unknown => core::RemoteStreaming::Standard,
        });
        let syncplay_create = body.syncplay_create.map(|s| match s {
            SyncplayCreate::Adults => core::SyncplayCreate::Adults,
            SyncplayCreate::Admins => core::SyncplayCreate::Admins,
            SyncplayCreate::Everyone | SyncplayCreate::Unknown => core::SyncplayCreate::Everyone,
        });
        // Every plain setting is checked before anything is saved, so one refused leaves the rest unsaved.
        let mut stored = Vec::new();
        for (key, value) in body.values.iter().flatten() {
            let field = format!("/values/{key}");
            let Some(def) = wms_settings::find(key) else {
                let message = "There is no setting by that name.".to_owned();
                return Err(problem(core::Error::Invalid { field, message }));
            };
            let text = def.check(value).map_err(|message| problem(core::Error::Invalid { field, message }))?;
            stored.push((def.key.to_owned(), text));
        }
        let change = core::SettingsChange {
            server_name: body.server_name,
            name_colouring: body.name_colouring,
            name_spans: body.name_spans.map(|spans| spans.into_iter().map(span_of).collect()),
            name_mark: body.name_mark.map(mark_of),
            adults_manage_kids: body.adults_manage_kids,
            sign_in_screen,
            profiles_away: body.profiles_away,
            pairing_pin: body.pairing_pin,
            parents_pin: body.parents_pin.map(text),
            rating_country: body.rating_country,
            update_check: body.update_check,
            hw_encoders: body.hw_encoders,
            remote_control: body.remote_control,
            remote_streaming,
            syncplay_create,
            lan_discovery: body.lan_discovery,
            ui_language: body.ui_language,
            owner_notice: body.owner_notice,
            owner_contact: body.owner_contact,
            stored,
        };
        let zoned = body.values.iter().flatten().any(|(key, _)| key == "timeZone");
        self.core.change_settings(change).await.map_err(problem)?;
        if let Some(backups) = self.backup.as_ref().filter(|_| zoned) {
            backups.clock_changed();
        }
        Ok(view(&self.core).await.map_err(problem)?.into())
    }

    async fn get_ratings(&self, _: Caller) -> Outcome<RatingGuide> {
        use core::ratings;
        let countries = ratings::RATING_COUNTRIES;
        let systems = ratings::SYSTEMS.iter().map(|s| RatingSystem {
            id: s.id.into(),
            name: s.name.into(),
            country: (!s.country.is_empty()).then(|| s.country.into()),
            kinds: s.kinds.iter().map(|k| rated_kind(k)).collect(),
            ratings: s.ratings.iter().map(|r| RatingStep { label: r.label.into(), age: r.age.into() }).collect(),
        });
        let guide = RatingGuide {
            country: self.core.settings().await.map_err(problem)?.rating_country.into(),
            countries: countries.iter().map(|c| RatingCountry { code: c.code.into(), name: c.name.into() }).collect(),
            systems: systems.collect(),
        };
        Ok(guide.into())
    }
}
