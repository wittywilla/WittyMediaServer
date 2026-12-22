// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! New recovery codes, and leaving a profile that is kept on its device.

use wms_api::{Outcome, server::MeExtraApi};

use super::*;
use crate::{App, Caller};

impl MeExtraApi for App {
    async fn renew_recovery_codes(&self, caller: Caller, body: RecoveryCodesRequest) -> Outcome<RecoveryCodes> {
        let password = body.password.ok_or_else(|| Invalid::new("/password", "is needed"))?;
        let code = body.code.ok_or_else(|| Invalid::new("/code", "is needed"))?;
        let viewer = caller.viewer()?;
        let codes = self.core.renew_recovery_codes(viewer, text(password), code, caller.origin.address).await;
        Ok(RecoveryCodes { codes: codes.map_err(problem)? }.into())
    }

    async fn leave_kept_profile(&self, caller: Caller, body: LeaveProfile) -> Outcome<()> {
        let viewer = caller.viewer()?;
        self.core.leave_kept(viewer, text(body.parents_pin), caller.origin.address).await.map_err(problem)?;
        self.screens.forget(viewer.session);
        Ok(().into())
    }
}
