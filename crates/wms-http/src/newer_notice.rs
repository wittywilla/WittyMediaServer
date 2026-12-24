// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Home's notice of a newer server, for administrators (CLI-190, CLI-191): which version to tell of, and putting it
//! off until the next one.

use std::sync::{Arc, OnceLock};

use serde_json::{Value, json};
use witty_client_api::types::CommandRequest;
use wms_api::Problem;
use wms_core::{Core, StepOutcome};

use crate::{App, Caller};

/// Under which "module" what was put off is kept. No module can have this id.
const OWNER: &str = "server";

/// The updater's newest version, unless it was put off.
#[derive(Debug)]
pub(crate) struct Newer {
    pub(crate) updater: Arc<OnceLock<wms_update::Updater>>,
    pub(crate) core: Core,
}

impl wms_screens::NewerServer for Newer {
    fn newer(&self) -> wms_screens::BoxFuture<'_, Option<String>> {
        Box::pin(async move {
            let updater = self.updater.get()?.clone();
            // It may look at the program's own folder.
            let status = tokio::task::spawn_blocking(move || updater.status()).await.ok()?;
            let version = status.latest?.version.to_string();
            // Not knowing what was put off, the notice is shown.
            let put_off = self.core.module_steps().await.unwrap_or_default();
            (!put_off.contains_key(&(OWNER.to_owned(), version.clone()))).then_some(version)
        })
    }
}

impl App {
    /// `update.later`: an administrator puts off one version's notice.
    pub(crate) async fn put_off_update(&self, caller: &Caller, body: &CommandRequest) -> Result<Value, Problem> {
        if !caller.viewer()?.is_admin() {
            return Err(Problem::forbidden());
        }
        let version = body
            .params
            .as_ref()
            .and_then(|p| p.get("version"))
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty() && v.len() <= 64 && !v.contains('/'))
            .ok_or_else(Problem::not_found)?;
        self.core.set_module_step(OWNER, version, 1, StepOutcome::Later).await.map_err(|e| Problem::internal(&e))?;
        Ok(json!({"refresh": true}))
    }
}
