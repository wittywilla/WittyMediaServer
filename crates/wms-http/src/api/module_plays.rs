// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the app's own player plays for a module without a page.

use axum::response::{IntoResponse, Response};
use http::StatusCode;
use serde::Serialize;
use witty_client_api::types::{ModulePlay, ModulePlayProgress};
use wms_api::{Outcome, Problem, server::ModulePlaysApi};
use wms_core::Change;
use wms_modules::{Asker, Modules, PlayRef, PlayReport};

use super::modules::{acting, said};
use crate::{App, Caller};

/// What was found, as JSON; 204 when there is nothing.
fn answer(found: Option<impl Serialize>) -> Outcome<Response> {
    let Some(found) = found else { return Ok(StatusCode::NO_CONTENT.into_response().into()) };
    let json = serde_json::to_vec(&found).map_err(|e| Problem::internal(&e))?;
    // It has tickets in it.
    let headers = [(http::header::CONTENT_TYPE, "application/json"), (http::header::CACHE_CONTROL, "no-store")];
    Ok((headers, json).into_response().into())
}

impl App {
    fn player_of(&self, caller: &Caller) -> Result<Asker, Problem> {
        let locale = wms_words::chosen(self.core.ui_language(), caller.languages.as_deref().unwrap_or_default());
        Ok(Asker { person: acting(caller.viewer()?), came: caller.came(), locale: locale.into() })
    }

    async fn play_on(&self, caller: &Caller, session: &str, forward: bool) -> Outcome<Response> {
        let who = self.player_of(caller)?;
        answer(self.running_modules()?.play_on(session, &who, forward).await.map_err(said)?)
    }

    /// Ends what a module plays in this person's app. Whether the id was one of those.
    pub(super) fn stop_module_play(&self, caller: &Caller, session: &str) -> Result<bool, Problem> {
        let account = caller.viewer()?.account.id;
        let stopped = self.modules.as_ref().is_some_and(|m: &Modules| m.stop_open(session, account));
        if stopped {
            self.player_did(wms_notify::Heard::ModuleStops { id: session.to_owned() });
        }
        Ok(stopped)
    }
}

impl ModulePlaysApi for App {
    async fn open_module_play(&self, caller: Caller, body: ModulePlay) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        self.may_use_module(viewer, &body.module).await?;
        let modules = self.modules_for(viewer, &body.module)?;
        let what = PlayRef { item: body.item, key: body.key, title: None };
        let who = self.player_of(&caller)?;
        let action = modules.open_play(&body.module, &who, &what, body.at).await.map_err(said)?;
        if let Some(id) = action.params.get("session").and_then(serde_json::Value::as_str) {
            self.module_play_goes(viewer.session, id);
        }
        answer(Some(action))
    }

    async fn renew_module_play(&self, caller: Caller, playback_id: String) -> Outcome<Response> {
        let account = caller.viewer()?.account.id;
        answer(Some(self.running_modules()?.renew_play(&playback_id, account).await.map_err(said)?))
    }

    async fn get_module_play_now(&self, caller: Caller, playback_id: String) -> Outcome<Response> {
        let account = caller.viewer()?.account.id;
        answer(self.running_modules()?.play_shows(&playback_id, account).await.map_err(said)?)
    }

    async fn next_module_play(&self, caller: Caller, playback_id: String) -> Outcome<Response> {
        self.play_on(&caller, &playback_id, true).await
    }

    async fn previous_module_play(&self, caller: Caller, playback_id: String) -> Outcome<Response> {
        self.play_on(&caller, &playback_id, false).await
    }

    async fn save_module_play_progress(
        &self,
        caller: Caller,
        playback_id: String,
        body: ModulePlayProgress,
    ) -> Outcome<()> {
        let account = caller.viewer()?.account.id;
        let report = PlayReport {
            position: body.position,
            watched: body.watched,
            paused: body.paused == Some(true),
            place: body.place.and_then(|n| usize::try_from(n).ok()),
        };
        self.running_modules()?.play_moved(&playback_id, account, report).await.map_err(said)?;
        self.module_play_goes(caller.viewer()?.session, &playback_id);
        self.core.tell(Change::Progress { account });
        Ok(().into())
    }
}
