// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What of the server's own waits for an administrator (CLI-190, CLI-191): the legal notice to read, modules that need a
//! choice after an update, and a newer server, which can be put off until the next one.

use std::sync::{Arc, OnceLock};

use serde_json::{Value, json};
use wms_api::Problem;
use wms_core::{Core, StepOutcome};
use wms_diag::legal;
use wms_screens::Matter;
use wms_words::{counted, isolate};
use witty_client_api::types::CommandRequest;

use crate::{App, Caller};

/// Under which "module" what was put off is kept. No module can have this id.
const OWNER: &str = "server";

/// Where to look for what waits.
#[derive(Debug)]
pub(crate) struct Waiting {
    pub(crate) updater: Arc<OnceLock<wms_update::Updater>>,
    pub(crate) after: Arc<OnceLock<wms_modules::AfterUpdate>>,
    pub(crate) core: Core,
}

impl wms_screens::Matters for Waiting {
    fn matters(&self) -> wms_screens::BoxFuture<'_, Vec<Matter>> {
        Box::pin(async move {
            [self.legal().await, self.modules().await, self.newer().await].into_iter().flatten().collect()
        })
    }
}

impl Waiting {
    /// The legal notice, until this wording of it was read. Its words stand above the button that says so.
    async fn legal(&self) -> Option<Matter> {
        let notices = legal::short();
        // Not knowing whether it was read, it is asked again.
        let read = self.core.legal_acknowledged().await.map_or(0, |a| a.version);
        (read < notices.ack_version).then(|| Matter {
            id: "legal".into(),
            name: "Legal notice".into(),
            notice: json!({
                "tone": "info",
                "title": "Before you share this server",
                "text": notices.ack,
                "buttonLabel": "Read the legal page",
                "to": "/legal",
                "dismissLabel": "I've read this",
                "dismissOp": "admin.legal.read",
                "dismissParams": {"version": notices.ack_version},
            }),
        })
    }

    /// The modules an administrator has to decide about since the update.
    async fn modules(&self) -> Option<Matter> {
        let standing = match self.after.get()?.standing().await {
            Ok(standing) => standing,
            Err(error) => {
                tracing::warn!(%error, "what waits after the update couldn't be read");
                return None;
            }
        };
        let left = standing.left().count() as u64;
        let text = if standing.from.is_some() {
            "Only administrators can use the server until this is settled."
        } else {
            "They don't run on this version of the server. Everyone can use everything else."
        };
        (left > 0).then(|| Matter {
            id: "after-update".into(),
            name: "Module updates".into(),
            notice: json!({
                "tone": "warning",
                "title": counted("{count} module needs your choice", "{count} modules need your choice", left),
                "text": text,
                "buttonLabel": "Choose",
                "to": "/page/admin%2Fafter-update",
            }),
        })
    }

    /// The updater's newest version, unless it was put off.
    async fn newer(&self) -> Option<Matter> {
        let updater = self.updater.get()?.clone();
        // It may look at the program's own folder.
        let status = tokio::task::spawn_blocking(move || updater.status()).await.ok()?;
        let version = status.latest?.version.to_string();
        // Not knowing what was put off, the notice is shown.
        let put_off = self.core.module_steps().await.unwrap_or_default();
        (!put_off.contains_key(&(OWNER.to_owned(), version.clone()))).then(|| Matter {
            id: "newer-server".into(),
            name: "Server update".into(),
            notice: json!({
                "tone": "info",
                "title": "A newer server is ready",
                "text": format!("Version {} of the server is ready to install.", isolate(&version)),
                "buttonLabel": "How to update",
                "to": "/settings/updates",
                "dismissLabel": "Later",
                "dismissOp": "update.later",
                "dismissParams": {"version": version},
            }),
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
