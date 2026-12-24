// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A stand-in for the server modules ask, for tests of who may have what.

use std::sync::Arc;
use witty_api::host;
use wms_modules::Answer;

/// The server as modules ask it. Here they only ask about people: who someone is, with their limits as they are now,
/// and whether they have screen time left or may see a kind of channel.
pub struct People(pub wms_core::Core);

fn not_here() -> witty_api::Problem {
    witty_api::Problem::not_answered("anything but a person")
}

impl wms_modules::Server for People {
    fn person(&self, id: i64) -> Answer<'_, witty_api::module::Person> {
        Box::pin(async move {
            let (account, limits) = self.0.account_for_server(id).await.map_err(|_| not_here())?;
            Ok(wms_http::module_person(&account, &limits))
        })
    }

    fn libraries(&self, _: Option<i64>) -> Answer<'_, Vec<host::Library>> {
        Box::pin(async { Err(not_here()) })
    }

    fn users(&self) -> Answer<'_, Vec<host::User>> {
        Box::pin(async { Err(not_here()) })
    }

    fn info(&self) -> Answer<'_, host::ServerInfo> {
        Box::pin(async { Err(not_here()) })
    }

    fn items_allowed(&self, _: i64, _: Vec<String>) -> Answer<'_, Vec<bool>> {
        Box::pin(async { Err(not_here()) })
    }

    fn ratings_allowed(&self, _: i64, _: Vec<host::RatingValue>) -> Answer<'_, Vec<bool>> {
        Box::pin(async { Err(not_here()) })
    }

    fn unrated_allowed(&self, _: i64, _: host::PlayStartKind) -> Answer<'_, bool> {
        Box::pin(async { Err(not_here()) })
    }

    fn channel_allowed(&self, id: i64, channel: wms_modules::ChannelKind) -> Answer<'_, bool> {
        Box::pin(async move {
            let (_, limits) = self.0.account_for_server(id).await.map_err(|_| not_here())?;
            Ok(limits.allows_channels(channel == wms_modules::ChannelKind::Tuner))
        })
    }

    fn time_left(&self, id: i64) -> Answer<'_, ()> {
        Box::pin(async move {
            let (account, limits) = self.0.account_for_server(id).await.map_err(|_| not_here())?;
            match self.0.may_play_for(account.id, &limits).await {
                Ok(()) => Ok(()),
                Err(wms_core::Error::ScreenTime(v)) => {
                    Err(witty_api::Problem::new(403, "WM4012", "Screen time is used up", v.message()))
                }
                Err(_) => Err(not_here()),
            }
        })
    }

    fn library_folders(&self) -> Answer<'_, Vec<wms_modules::LibraryFolders>> {
        Box::pin(async { Err(not_here()) })
    }

    fn play(&self, _: i64, _: host::PlayStartKind) -> Answer<'_, Arc<dyn wms_modules::Play>> {
        Box::pin(async { Err(not_here()) })
    }

    fn stats_access(&self, _: i64) -> Answer<'_, host::StatsAccess> {
        Box::pin(async { Err(not_here()) })
    }

    fn stats_catalog(&self, _: bool) -> Answer<'_, host::StatsCatalog> {
        Box::pin(async { Err(not_here()) })
    }

    fn stats_now(&self, _: bool, _: Vec<String>) -> Answer<'_, host::StatsNow> {
        Box::pin(async { Err(not_here()) })
    }

    fn stats_history(&self, _: String, _: Vec<String>) -> Answer<'_, host::StatsHistory> {
        Box::pin(async { Err(not_here()) })
    }

    fn stats_drives(&self) -> Answer<'_, host::StatsDrives> {
        Box::pin(async { Err(not_here()) })
    }

    fn stats_report(&self, _: i64, _: bool) -> Answer<'_, host::StatsReport> {
        Box::pin(async { Err(not_here()) })
    }

    fn playing(&self) -> usize {
        0
    }

    fn activity(&self, _: &str, _: &str, _: Option<host::ActivityPut>) {}

    fn activity_failed(&self, _: &str, _: &str, _: &str) {}
}
