// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Changing a theme made in the theme maker.

use witty_client_api::types::{ThemeSummary, ThemeUpdate};
use wms_api::Outcome;
use wms_api::server::ThemeEditingApi;

use crate::api::looks::summary;
use crate::api::problem;
use crate::api::screens::screen_problem;
use crate::{App, Caller};

impl ThemeEditingApi for App {
    async fn update_theme(&self, caller: Caller, theme_id: String, body: ThemeUpdate) -> Outcome<ThemeSummary> {
        let viewer = caller.viewer()?;
        let scale = wms_core::theme_scale(body.scale).map_err(problem)?;
        let kept = self.screens.update_theme(viewer, &theme_id, body.theme, scale).await.map_err(screen_problem)?;
        Ok(summary(kept, scale)?.into())
    }
}
