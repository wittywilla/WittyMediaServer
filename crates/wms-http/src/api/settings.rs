// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's settings.

use serde_json::{Map, Value};
use wms_api::{Outcome, Problem, server::SettingsApi};
use wms_core as core;
use wms_media::hw;
use wms_scan::sidecars::health::FILM_KEY_WAY;

use super::{name::*, shows::*, *};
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
    (jiff::Timestamp::now().to_zoned_datetime(zone).to_string(), computer_name)
}

async fn table(core: &core::Core) -> Result<Table, core::Error> {
    let keys = wms_settings::TABLE.iter().map(|d| d.key.to_owned()).collect();
    let (values, secrets_set) = wms_settings::show_all(&core.stored(keys).await?);
    Ok(Table { values, secrets_set })
}

/// The house's usual region choices, as they are kept. With none kept, or what can't be read, each device's own.
pub(super) async fn house_region(core: &core::Core) -> Result<RegionChoices, core::Error> {
    let kept = core.stored(vec![REGION.to_owned()]).await?;
    let choice = kept.get(REGION).and_then(|text| serde_json::from_str(text).ok());
    Ok(choice.unwrap_or_else(|| RegionChoices {
        r#match: true,
        region: String::new(),
        date: String::new(),
        hours: String::new(),
        week_start: 0,
        numbers: String::new(),
        size: String::new(),
        time_zone: String::new(),
    }))
}

/// The name the house's region choices are kept under.
const REGION: &str = "region";

async fn view(core: &core::Core) -> Result<Settings, Problem> {
    let s = core.settings().await.map_err(problem)?;
    let table = table(core).await.map_err(problem)?;
    let chosen = table.values.get("timeZone").and_then(Value::as_str).unwrap_or("").to_owned();
    let (now, computer) = zone_facts(&chosen);
    let region = house_region(core).await.map_err(problem)?;
    settings(s, region, table, now, computer)
}

fn settings(
    s: core::Settings,
    region: RegionChoices,
    table: Table,
    time_zone_now: String,
    time_zone_computer: String,
) -> Result<Settings, Problem> {
    let sign_in_screen = match s.sign_in_screen {
        core::SignInScreen::Profiles => SignInScreen::Profiles,
        core::SignInScreen::Names => SignInScreen::Names,
    };
    Ok(Settings {
        playback: same(&s.playback).ok_or_else(|| Problem::internal(&"the playback settings can't be shown"))?,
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
        music_info_online: s.music_info_online,
        save_metadata: s.save_metadata,
        save_wittyinfo: s.save_wittyinfo,
        lyrics_online: s.lyrics_online,
        find_credits: s.find_credits,
        offline_cache_gb: i32::try_from(s.offline_cache_gb).unwrap_or(i32::MAX),
        no_poster: match s.no_poster {
            "title" => NoPosterChoice::Title,
            "none" => NoPosterChoice::None,
            _ => NoPosterChoice::Frame,
        },
        tmdb_key_set: s.tmdb_key_set,
        film_poster_note: (!s.tmdb_key_set).then(|| FILM_KEY_WAY.to_owned()),
        tvdb_key_set: s.tvdb_key_set,
        tvdb_pin_set: s.tvdb_pin_set,
        guide_key_set: s.guide_key_set,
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
        activity_viewers: match s.activity_viewers {
            core::ActivityViewers::Admins => ActivityViewers::Admins,
            core::ActivityViewers::Adults => ActivityViewers::Adults,
            core::ActivityViewers::Everyone => ActivityViewers::Everyone,
        },
        lan_discovery: s.lan_discovery,
        ui_language: s.ui_language.into(),
        region,
        owner_notice: s.owner_notice,
        owner_contact: s.owner_contact,
        page_personalisation: s.page_personalisation,
        episode_layout: episode_layout(s.episode_layout),
        values: table.values,
        secrets_set: table.secrets_set,
        time_zone_now,
        time_zone_computer,
        time_zone_restart: false,
    })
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

/// The playback settings to change, with the parts only FFmpeg's side knows checked: its options are held to the list
/// of those that tune an encoder and nothing else, and the chip's paths to those there are.
fn playback_change(body: &PlaybackSettingsChange) -> Result<core::PlaybackSettingsChange, Problem> {
    let refuse =
        |name: &str, message: String| problem(core::Error::Invalid { field: format!("/playback/{name}"), message });
    for (name, args) in [("videoArgs", &body.video_args), ("outputArgs", &body.output_args)] {
        if let Some(args) = args {
            hw::check_expert_args(&hw::split_args(args)).map_err(|e| refuse(name, format!("{e}.")))?;
        }
    }
    if let Some(off) = &body.gpu_paths_off {
        let known = wms_play::hw::path_list();
        if let Some(id) = off.iter().find(|id| known.iter().all(|p| p.id != id.as_str())) {
            return Err(refuse("gpuPathsOff", format!("There is no way of using the graphics chip called {id:?}.")));
        }
    }
    same(body).ok_or_else(|| Problem::internal(&"the playback settings can't be read"))
}

/// What happens to a folder of a kind there is a library of already.
pub(super) fn grouping(g: LibraryGrouping) -> core::LibraryGrouping {
    match g {
        LibraryGrouping::Separate => core::LibraryGrouping::Separate,
        LibraryGrouping::Combine | LibraryGrouping::Unknown => core::LibraryGrouping::Combine,
    }
}

impl SettingsApi for App {
    async fn get_settings(&self, _: Caller) -> Outcome<Settings> {
        Ok(view(&self.core).await?.into())
    }

    async fn get_app_choices(&self, _: Caller) -> Outcome<AppChoices> {
        let s = self.core.settings().await.map_err(problem)?;
        let kept = self.core.stored(vec!["insertFx".into(), "insertSound".into()]).await.map_err(problem)?;
        let on = |key: &str| {
            let kept = kept.get(key).map(String::as_str);
            wms_settings::find(key).is_some_and(|d| d.show(kept) == Value::Bool(true))
        };
        Ok(AppChoices {
            insert_fx: on("insertFx"),
            insert_sound: on("insertSound"),
            max_speed_percent: i32::try_from(s.playback.max_speed_percent).unwrap_or(i32::MAX),
            share_links: s.share_links,
            uploads: s.uploads,
            upload_max_mb: i32::try_from(s.upload_max_mb).unwrap_or(i32::MAX),
            client_logs: self.diag.as_ref().is_some_and(wms_diag::service::Diag::keeps_client_reports),
        }
        .into())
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
            let wrong = |message| problem(core::Error::Invalid { field: field.clone(), message });
            let text = def.check(value).map_err(wrong)?;
            if def.key == "lyricsMirror" {
                wms_lyrics::settings::check_mirror(&text).map_err(|words| wrong(words.to_owned()))?;
            }
            stored.push((def.key.to_owned(), text));
        }
        if let Some(choice) = &body.region {
            let choice = serde_json::to_value(choice).map_err(|e| Problem::internal(&e))?;
            let text = wms_settings::check_region(&choice).map_err(|(field, message)| {
                problem(core::Error::Invalid { field: format!("/region/{field}"), message })
            })?;
            stored.push((REGION.to_owned(), text));
        }
        let activity_viewers = body.activity_viewers.map(|s| match s {
            ActivityViewers::Adults => core::ActivityViewers::Adults,
            ActivityViewers::Everyone => core::ActivityViewers::Everyone,
            ActivityViewers::Admins | ActivityViewers::Unknown => core::ActivityViewers::Admins,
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
            music_info_online: body.music_info_online,
            save_metadata: body.save_metadata,
            save_wittyinfo: body.save_wittyinfo,
            lyrics_online: body.lyrics_online,
            find_credits: body.find_credits,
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
            activity_viewers,
            lan_discovery: body.lan_discovery,
            ui_language: body.ui_language,
            owner_notice: body.owner_notice,
            owner_contact: body.owner_contact,
            page_personalisation: body.page_personalisation,
            episode_layout: body.episode_layout.map(episode_layout_of),
            stored,
            playback: body.playback.as_ref().map(playback_change).transpose()?,
        };
        let zoned = body.values.iter().flatten().any(|(key, _)| key == "timeZone");
        let new_key = change.tmdb_key.as_ref().is_some_and(|key| !key.trim().is_empty());
        self.core.change_settings(change).await.map_err(problem)?;
        if new_key {
            self.ask_posters_again().await;
        }
        if let Some(backups) = self.backup.as_ref().filter(|_| zoned) {
            backups.clock_changed();
        }
        Ok(view(&self.core).await?.into())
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
