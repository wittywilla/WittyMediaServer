// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Stations: a play queue made from one song.

use witty_client_api::types::*;
use wms_api::{Outcome, server::StationsApi};
use wms_library::QueueStart as Start;

use super::{library_problem, number, queue};
use crate::{App, Caller};

/// How many songs a station has when nobody says.
const USUAL: u32 = 50;

impl StationsApi for App {
    async fn start_station(&self, caller: Caller, query: StartStationQuery, body: StationStart) -> Outcome<Queue> {
        let viewer = caller.viewer()?;
        let wanted = queue::version(query.version)?;
        let limit = body.limit.and_then(|n| u32::try_from(n).ok()).unwrap_or(USUAL);
        let songs = self.library.radio(viewer, number(&body.song_id)?, limit).await.map_err(library_problem)?;
        let start = Start::Items { items: songs.into_iter().map(|s| s.id).collect(), start: None, shuffle: false };
        Ok(queue::queue(self.library.queue_start(viewer, wanted, start).await.map_err(library_problem)?).into())
    }
}
