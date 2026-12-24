// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The box modules run in: which parts of it this system has, and which an administrator lets modules run without.

use witty_client_api::types::*;
use wms_api::{Outcome, server::ModuleBoxApi};
use wms_modules::BoxState;

use super::{modules::trouble, problem, store::actor};
use crate::{App, Caller};

fn state(s: BoxState) -> ModuleBox {
    let (state, starts, any) = (s.state(), s.starts(), s.any);
    let part = |p: wms_modules::BoxPart| ModuleBoxPart {
        name: p.name.into(),
        there: p.there,
        without: p.could.into(),
        waived: p.waived,
    };
    ModuleBox {
        state,
        parts: s.parts.into_iter().map(part).collect(),
        any,
        starts,
        test_key: wms_modules::trusts_test_key().then_some(true),
    }
}

impl ModuleBoxApi for App {
    async fn get_module_box(&self, _: Caller) -> Outcome<ModuleBox> {
        Ok(state(self.running_modules()?.box_state().await.map_err(trouble)?).into())
    }

    async fn set_module_box_waiver(&self, caller: Caller, body: ModuleBoxWaiver) -> Outcome<ModuleBox> {
        let m = self.running_modules()?;
        // To take some back is always safe. To let go of more isn't, so that takes the password again.
        let now = m.box_state().await.map_err(trouble)?;
        if body.without.iter().any(|w| !now.parts.iter().any(|p| p.name == w && p.waived)) {
            caller.viewer()?.confirmed().map_err(problem)?;
        }
        Ok(state(m.waive_seen(&body.without, body.state.as_deref(), &actor(&caller)?).await.map_err(trouble)?).into())
    }
}
