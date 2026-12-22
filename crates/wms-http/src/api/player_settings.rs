// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A profile's player and music settings.

use axum::response::Response;
use serde_json::{Map, Value};
use witty_client_api::types::PlayerSettingsInput;
use wms_api::{Outcome, server::PlayerApi};

use crate::api::problem;
use crate::api::screens::{json_answer, screen_problem};
use crate::{App, Caller};

impl PlayerApi for App {
    async fn get_player_settings(&self, caller: Caller) -> Outcome<Response> {
        let settings = self.screens.player_settings(caller.viewer()?).await.map_err(screen_problem)?;
        Ok(json_answer(&settings)?.into())
    }

    async fn set_player_settings(&self, caller: Caller, body: PlayerSettingsInput) -> Outcome<()> {
        let parts = [("player", body.player), ("music", body.music)];
        let sent: Map<String, Value> =
            parts.into_iter().filter_map(|(k, v)| v.map(|v| (k.to_owned(), Value::Object(v)))).collect();
        self.screens.set_player_settings(caller.viewer()?, sent).await.map_err(screen_problem)?;
        Ok(().into())
    }

    async fn reset_player_settings(&self, caller: Caller) -> Outcome<()> {
        self.core.keep_player_settings(caller.viewer()?, None).await.map_err(problem)?;
        Ok(().into())
    }
}
