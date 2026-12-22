// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! New recovery codes, and leaving a profile that is kept on its device.

use wms_api::{Outcome, server::MeExtraApi};

use super::*;
use crate::{App, Caller};

impl MeExtraApi for App {
    async fn renew_recovery_codes(&self, caller: Caller, body: RecoveryCodesRequest) -> Outcome<RecoveryCodes> {
        let proof = match (body.password, body.code) {
            (Some(password), None) => core::OwnProof::Password(text(password)),
            (None, Some(code)) => core::OwnProof::Code(code),
            _ => return Err(Invalid::new("/password", "Give your password or a code, one of the two.").into()),
        };
        let codes = self.core.renew_recovery_codes(caller.viewer()?, proof, caller.origin.address).await;
        Ok(RecoveryCodes { codes: codes.map_err(problem)? }.into())
    }

    async fn leave_kept_profile(&self, caller: Caller, body: LeaveProfile) -> Outcome<()> {
        let viewer = caller.viewer()?;
        self.core.leave_kept(viewer, text(body.parents_pin), caller.origin.address).await.map_err(problem)?;
        self.screens.forget(viewer.session);
        Ok(().into())
    }
}
