// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Whether the server could answer on a port.

use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::ChecksApi};

use crate::{App, Caller};

impl ChecksApi for App {
    async fn check_port(&self, _: Caller, body: PortCheckRequest) -> Outcome<PortCheck> {
        let network = self.network.clone();
        let encrypted = self.remote.as_ref().map(|remote| {
            let now = remote.state();
            (now.cfg.https_port, now.on && now.cfg.https_mode != "off")
        });
        // Trying the port is a bind, which may wait on the system.
        let (problems, warnings) = tokio::task::spawn_blocking(move || network.examine(body.port, encrypted))
            .await
            .map_err(|e| Problem::internal(&e))?;
        Ok(PortCheck { problems, warnings }.into())
    }
}
