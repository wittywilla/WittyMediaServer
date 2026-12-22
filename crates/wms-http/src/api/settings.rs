// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's settings.

use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::SettingsApi};
use wms_core as core;
use wms_media::hw;
use wms_metadata::agents::Agent;

use super::{name::*, *};
use crate::{App, Caller};

fn settings(s: core::Settings) -> Result<Settings, Problem> {
    let sign_in_screen = match s.sign_in_screen {
        core::SignInScreen::Profiles => SignInScreen::Profiles,
        core::SignInScreen::Names => SignInScreen::Names,
    };
    Ok(Settings {
        playback: same(&s.playback).ok_or_else(|| Problem::internal(&"the playback settings can't be shown"))?,
        metadata: metadata(s.metadata).ok_or_else(|| Problem::internal(&"the metadata settings can't be shown"))?,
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
        library_grouping: match s.library_grouping {
            core::LibraryGrouping::Combine => LibraryGrouping::Combine,
            core::LibraryGrouping::Separate => LibraryGrouping::Separate,
        },
        syncplay_create: match s.syncplay_create {
            core::SyncplayCreate::Everyone => SyncplayCreate::Everyone,
            core::SyncplayCreate::Adults => SyncplayCreate::Adults,
            core::SyncplayCreate::Admins => SyncplayCreate::Admins,
        },
        lyrics_online: s.lyrics_online,
        lyrics_lrclib: s.lyrics_lrclib,
        lyrics_mirror: s.lyrics_mirror,
        lyrics_musixmatch_key_set: s.lyrics_musixmatch_key_set,
    })
}

fn metadata(m: core::MetadataSettings) -> Option<MetadataSettings> {
    let agents = m.agents.into_iter().map(|a| {
        let kinds = same(&a.kinds)?;
        Some(MetadataAgent {
            id: a.id,
            name: a.name,
            url: a.url,
            header_name: a.header_name,
            kinds,
            enabled: a.enabled,
        })
    });
    Some(MetadataSettings {
        tvmaze: m.tvmaze,
        wikidata: m.wikidata,
        anime_titles: same(&m.anime_titles)?,
        agents: agents.collect::<Option<_>>()?,
    })
}

/// An agent someone sent, checked and tidied by the code that asks agents. `at` is where it is in the request.
fn agent_change(sent: MetadataAgentInput, at: &str) -> Result<core::MetadataAgentChange, Problem> {
    let refuse = |message: String| problem(core::Error::Invalid { field: at.to_owned(), message });
    let header = sent.header.map(text);
    let mut agent = Agent {
        id: sent.id,
        name: sent.name,
        url: sent.url,
        header: header.clone().unwrap_or_default(),
        kinds: same(&sent.kinds).ok_or_else(|| refuse("Choose which libraries it is for.".into()))?,
        enabled: sent.enabled,
    };
    agent.validate().map_err(|e| refuse(format!("{e}.")))?;
    Ok(core::MetadataAgentChange {
        header: header.map(|_| agent.header),
        id: agent.id,
        name: agent.name,
        url: agent.url,
        kinds: agent.kinds,
        enabled: agent.enabled,
    })
}

fn metadata_change(body: MetadataSettingsChange) -> Result<core::MetadataSettingsChange, Problem> {
    let agents = body.agents.map(|list| {
        let each = list.into_iter().enumerate();
        each.map(|(i, a)| agent_change(a, &format!("/metadata/agents/{i}"))).collect::<Result<_, _>>()
    });
    Ok(core::MetadataSettingsChange {
        tvmaze: body.tvmaze,
        wikidata: body.wikidata,
        anime_titles: body.anime_titles.as_ref().and_then(same),
        agents: agents.transpose()?,
    })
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

/// The contract's value for a word the rules keep.
fn from_word<T: serde::de::DeserializeOwned>(word: &str, otherwise: T) -> T {
    serde_json::from_value(word.into()).unwrap_or(otherwise)
}

/// The word the rules keep for a contract's value.
fn to_word<T: serde::Serialize>(value: T) -> String {
    serde_json::to_value(value).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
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
        Ok(settings(self.core.settings().await.map_err(problem)?)?.into())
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
        if let Some(address) = &body.lyrics_mirror {
            wms_lyrics::settings::check_mirror(address).map_err(|words| {
                Problem::new(http::StatusCode::BAD_REQUEST, "invalid", "The request isn't right")
                    .detail(words)
                    .field("/lyricsMirror")
            })?;
        }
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
            library_grouping: body.library_grouping.map(grouping),
            playback: body.playback.as_ref().map(playback_change).transpose()?,
            lyrics_online: body.lyrics_online,
            lyrics_lrclib: body.lyrics_lrclib,
            lyrics_mirror: body.lyrics_mirror,
            lyrics_musixmatch_key: body.lyrics_musixmatch_key.map(text),
            karaoke_auto: body.karaoke_auto.map(to_word),
            karaoke_cache_mb: body.karaoke_cache_mb.and_then(|mb| u32::try_from(mb).ok()),
            karaoke_library: body.karaoke_library.map(to_word),
            karaoke_device: body.karaoke_device.map(to_word),
            metadata: body.metadata.map(metadata_change).transpose()?,
        };
        let changed = self.core.change_settings(change).await.map_err(problem)?;
        self.karaoke_settings_changed();
        Ok(settings(changed)?.into())
    }

    async fn try_metadata_agent(&self, _: Caller, body: MetadataAgentTry) -> Outcome<MetadataAgentAnswer> {
        let change = agent_change(body.agent, "/agent")?;
        let header = self.core.agent_header(change.clone()).await.map_err(problem)?;
        let kind = change.kinds.first().cloned().unwrap_or_default();
        let agent =
            Agent { id: change.id, name: change.name, url: change.url, header, kinds: change.kinds, enabled: true };
        let title = body.title.trim();
        if title.is_empty() {
            let message = "Type a title to look up.".into();
            return Err(problem(core::Error::Invalid { field: "/title".into(), message }));
        }
        let failed = |words: String| library_problem(wms_library::Error::Source(words));
        let sources = self.scan.sources().await.map_err(problem)?;
        let found = match sources.meta.ask_agent(&agent, title, body.year, &kind).await {
            Ok(found) => found,
            Err(wms_metadata::Error::NotFound) => {
                return Err(failed("The agent found nothing for that title.".into()));
            }
            Err(e) => return Err(failed(e.to_string())),
        };
        Ok(MetadataAgentAnswer {
            id: found.id,
            title: found.title,
            year: (found.year != 0).then_some(found.year),
            overview: found.overview,
            tagline: found.tagline,
            genres: found.genres,
            rating: (found.rating != 0.0).then_some(found.rating),
            content_rating: found.content_rating,
            studio: found.studio,
            runtime_minutes: (found.runtime_minutes != 0).then_some(found.runtime_minutes),
            poster: found.poster,
            backdrop: found.backdrop,
        }
        .into())
    }
}
