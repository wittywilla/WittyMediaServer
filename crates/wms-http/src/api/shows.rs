// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an administrator chooses about one show.

use witty_client_api::types::*;
use wms_api::{Outcome, server::ShowsApi};
use wms_core as core;

use super::*;
use crate::{App, Caller};

/// A layout, as the contract says it.
pub(crate) fn episode_layout(l: core::EpisodeLayout) -> EpisodeLayout {
    match l {
        core::EpisodeLayout::Cards => EpisodeLayout::Cards,
        core::EpisodeLayout::List => EpisodeLayout::List,
    }
}

/// A layout, as the rules say it.
pub(crate) fn episode_layout_of(l: EpisodeLayout) -> core::EpisodeLayout {
    match l {
        EpisodeLayout::List => core::EpisodeLayout::List,
        // The contract's checks have refused `Unknown` already.
        EpisodeLayout::Cards | EpisodeLayout::Unknown => core::EpisodeLayout::Cards,
    }
}

impl ShowsApi for App {
    async fn get_show_episode_layout(&self, _: Caller, show_id: String) -> Outcome<ShowEpisodeLayout> {
        let own = self.core.show_layout(number(&show_id)?).await.map_err(problem)?;
        let usual = self.core.settings().await.map_err(problem)?.episode_layout;
        Ok(ShowEpisodeLayout { own: own.map(episode_layout), server_default: episode_layout(usual) }.into())
    }

    async fn set_show_episode_layout(&self, caller: Caller, show_id: String, body: EpisodeLayoutChoice) -> Outcome<()> {
        let layout = Some(episode_layout_of(body.layout));
        self.core.set_show_layout(caller.viewer()?, number(&show_id)?, layout).await.map_err(problem)?;
        Ok(().into())
    }

    async fn reset_show_episode_layout(&self, caller: Caller, show_id: String) -> Outcome<()> {
        self.core.set_show_layout(caller.viewer()?, number(&show_id)?, None).await.map_err(problem)?;
        Ok(().into())
    }
}
