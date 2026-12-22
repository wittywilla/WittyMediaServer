// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which channel the server's own updates come from.

use witty_client_api::types::*;
use wms_api::{Outcome, server::UpdateChannelApi};

use super::{problem, store::channel_in, update::refused};
use crate::{App, Caller};

impl UpdateChannelApi for App {
    async fn set_update_channel(&self, caller: Caller, body: UpdateChannelChoice) -> Outcome<UpdateStatus> {
        let updater = self.updating()?;
        if updater.status().phase.working() {
            return Err(refused("An update is being installed."));
        }
        let (viewer, channel) = (caller.viewer()?, body.channel.map(channel_in).transpose()?);
        self.core.set_update_channel(viewer, channel).await.map_err(problem)?;
        updater.follow(channel);
        let to = updater.channel();
        tracing::info!(
            cat = "update",
            by = viewer.account.id,
            channel = to.as_str(),
            "the server's channel was chosen"
        );
        Ok(self.update_status(updater.status()).await.into())
    }
}
