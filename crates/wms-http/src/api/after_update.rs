// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! After an update: which modules don't run on the new version, and what an administrator does about each. Until that is
//! done only administrators can use the server.

use http::StatusCode;
use witty_client_api::types::*;
use wms_api::{Operation, Outcome, Problem, server::AfterUpdateApi};
use wms_modules::{self as modules, Standing};

use super::{modules::trouble, store::actor, *};
use crate::{App, Caller};

/// What someone may ask for while the server waits for an administrator: who they are, and to sign in as someone else.
pub(crate) fn always(operation: &Operation) -> bool {
    matches!(operation.path, "/me" | "/sessions") || operation.path.starts_with("/sessions/")
}

/// The answer to everything else.
pub(crate) fn held_up() -> Problem {
    Problem::new(StatusCode::SERVICE_UNAVAILABLE, "after_update", "The server was just updated")
        .detail("An administrator needs to finish setting it up before you can use it.")
}

fn standing(now: Standing) -> AfterUpdate {
    let situation = |s| match s {
        modules::Situation::NeedsUpdate => UnfitSituation::NeedsUpdate,
        modules::Situation::NotReady => UnfitSituation::NotReady,
        modules::Situation::Withdrawn => UnfitSituation::Withdrawn,
        modules::Situation::Offline => UnfitSituation::Offline,
    };
    AfterUpdate {
        waiting: now.from.is_some(),
        version: env!("CARGO_PKG_VERSION").into(),
        left: i32::try_from(now.left().count()).unwrap_or(i32::MAX),
        from: now.from,
        modules: now
            .choices
            .into_iter()
            .map(|c| UnfitModule {
                id: c.id,
                name: c.name,
                version: c.version,
                situation: situation(c.situation),
                offer: c.offer,
                pending: c.pending,
                why: c.why,
                kept_off: c.kept_off,
            })
            .collect(),
    }
}

impl App {
    fn waiting(&self) -> Result<&modules::AfterUpdate, Problem> {
        // It goes with the modules: without them the server says why they can't run.
        self.running_modules()?;
        self.after_update.as_ref().ok_or_else(|| unavailable("What waits after an update couldn't be read."))
    }
}

impl AfterUpdateApi for App {
    async fn get_after_update(&self, _: Caller) -> Outcome<AfterUpdate> {
        Ok(standing(self.waiting()?.standing().await.map_err(trouble)?).into())
    }

    async fn finish_after_update(&self, caller: Caller) -> Outcome<AfterUpdate> {
        let now = standing(self.waiting()?.finish(&actor(&caller)?).await.map_err(trouble)?);
        if now.waiting {
            let left = u64::try_from(now.left).unwrap_or_default();
            let words = wms_words::counted(
                "{count} module still needs a choice.",
                "{count} modules still need a choice.",
                left,
            );
            return Err(Problem::new(StatusCode::CONFLICT, "modules_left", "It isn't finished").detail(words));
        }
        Ok(now.into())
    }

    async fn keep_module_off(&self, caller: Caller, module_id: String) -> Outcome<AfterUpdate> {
        let now = self.waiting()?.keep_off(&module_id, &actor(&caller)?).await;
        Ok(standing(now.map_err(trouble)?).into())
    }

    async fn remove_unfit_module(&self, caller: Caller, module_id: String) -> Outcome<RemovedModule> {
        let waiting = self.waiting()?.remove(&module_id, &actor(&caller)?).await.map_err(trouble)?;
        Ok(RemovedModule { waiting }.into())
    }
}
