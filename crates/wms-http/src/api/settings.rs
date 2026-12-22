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
        parents_pin_set: s.parents_pin_set,
        rating_country: s.rating_country.into(),
        save_metadata: s.save_metadata,
        save_wittyinfo: s.save_wittyinfo,
        offline_cache_gb: i32::try_from(s.offline_cache_gb).unwrap_or(i32::MAX),
        no_poster: match s.no_poster {
            "title" => NoPosterChoice::Title,
            "none" => NoPosterChoice::None,
            _ => NoPosterChoice::Frame,
        },
        tmdb_key_set: s.tmdb_key_set,
        tvdb_key_set: s.tvdb_key_set,
        tvdb_pin_set: s.tvdb_pin_set,
        guide_key_set: s.guide_key_set,
        karaoke_auto: from_word(s.karaoke_auto, KaraokeAutoChoice::Auto),
        karaoke_cache_mb: i32::try_from(s.karaoke_cache_mb).unwrap_or(i32::MAX),
        karaoke_library: from_word(s.karaoke_library, KaraokeLibraryChoice::Off),
        karaoke_device: from_word(s.karaoke_device, KaraokeDeviceChoice::Auto),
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

/// The contract's value for a word the rules keep.
fn from_word<T: serde::de::DeserializeOwned>(word: &str, otherwise: T) -> T {
    serde_json::from_value(word.into()).unwrap_or(otherwise)
}

/// The word the rules keep for a contract's value.
fn to_word<T: serde::Serialize>(value: T) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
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
            parents_pin: body.parents_pin.map(text),
            rating_country: body.rating_country,
            save_metadata: body.save_metadata,
            save_wittyinfo: body.save_wittyinfo,
            offline_cache_gb: body.offline_cache_gb.and_then(|gb| u32::try_from(gb).ok()),
            no_poster: body.no_poster.map(|n| {
                match n {
                    NoPosterChoice::Title => "title",
                    NoPosterChoice::None => "none",
                    NoPosterChoice::Frame | NoPosterChoice::Unknown => "frame",
                }
                .to_owned()
            }),
            tmdb_key: body.tmdb_key.map(text),
            tvdb_key: body.tvdb_key.map(text),
            tvdb_pin: body.tvdb_pin.map(text),
            guide_key: body.guide_key.map(text),
            update_check: body.update_check,
            hw_encoders: body.hw_encoders,
            remote_control: body.remote_control,
            remote_streaming,
            syncplay_create,
            karaoke_auto: body.karaoke_auto.map(to_word),
            karaoke_cache_mb: body.karaoke_cache_mb.and_then(|mb| u32::try_from(mb).ok()),
            karaoke_library: body.karaoke_library.map(to_word),
            karaoke_device: body.karaoke_device.map(to_word),
        };
        let changed = self.core.change_settings(change).await.map_err(problem)?;
        self.karaoke_settings_changed();
        Ok(settings(changed).into())
    }
}
