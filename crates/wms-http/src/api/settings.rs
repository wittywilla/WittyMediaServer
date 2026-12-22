// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's settings.

use witty_client_api::types::*;
use wms_api::{Outcome, server::SettingsApi};
use wms_core as core;

use super::{name::*, *};
use crate::{App, Caller};

fn settings(s: core::Settings) -> Settings {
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
        Ok(settings(self.core.settings().await.map_err(problem)?).into())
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
        };
        Ok(settings(self.core.change_settings(change).await.map_err(problem)?).into())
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
