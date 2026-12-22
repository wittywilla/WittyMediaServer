// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The channel the server's own new versions come from, once an administrator has chosen one.

use wms_update::version::{Channel, channel_named};

use crate::{
    Core, Error, Viewer,
    settings::{get, set},
};

const UPDATE_CHANNEL: &str = "updateChannel";

impl Core {
    /// The channel chosen for the server's own updates. Nothing until someone chooses.
    pub async fn update_channel(&self) -> Result<Option<Channel>, Error> {
        let kept = self.inner.db.read(|c| get(c, UPDATE_CHANNEL)).await?;
        Ok(kept.and_then(|w| channel_named(&w)))
    }

    /// Chooses it, or without one goes back to the running version's own. For administrators only.
    pub async fn set_update_channel(&self, viewer: &Viewer, channel: Option<Channel>) -> Result<(), Error> {
        if !viewer.is_admin() {
            return Err(Error::NotAllowed("Only administrators choose where the server's updates come from."));
        }
        let word = channel.map_or("", Channel::as_str);
        self.inner.db.write(move |tx| set(tx, UPDATE_CHANNEL, word)).await
    }
}
