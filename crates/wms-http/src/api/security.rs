// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who has to use two-factor sign-in, what an administrator should look at, and letting one of those who wait after
//! wrong passwords try again.

use wms_api::{Auth, Operation, Outcome, server::SecurityApi};

use super::*;
use crate::{App, Caller};

/// What someone may do while the server asks them for two-factor sign-in they don't have: set it up, or sign this
/// device out. `path` is the request's own, under the API's base.
pub(crate) fn sets_up(operation: &Operation, path: &str) -> bool {
    match operation.id {
        "getMe" | "getMySecurity" | "confirmMe" | "getTwoFactor" | "startTwoFactor" | "turnOnTwoFactor"
        | "keepInBrowser" => operation.auth != Auth::Admin,
        // This device's own sign-in only: an administrator may end anyone's.
        "deleteSession" => path == "/sessions/current",
        _ => false,
    }
}

fn rules(r: core::TwoFactorRules) -> TwoFactorRules {
    TwoFactorRules { admins: r.admins, away: r.away }
}

fn finding(f: core::Finding) -> SecurityFinding {
    let about =
        |kind, id: i64, name| SecurityFinding { kind, account_id: Some(id.to_string()), account_name: Some(name) };
    let server = |kind| SecurityFinding { kind, account_id: None, account_name: None };
    match f {
        core::Finding::NoPassword { id, name } => about(SecurityFindingKind::NoPassword, id, name),
        core::Finding::AdminWithoutTwoFactor { id, name } => {
            about(SecurityFindingKind::AdminWithoutTwoFactor, id, name)
        }
        core::Finding::OpenAway => server(SecurityFindingKind::OpenAway),
        core::Finding::NoParentsPin => server(SecurityFindingKind::NoParentsPin),
    }
}

impl App {
    /// Whether anyone away from home can reach the sign-in page: over remote access, or a private connection.
    async fn open_away(&self) -> Result<bool, Problem> {
        if self.remote.as_ref().is_some_and(|r| r.state().on) {
            return Ok(true);
        }
        match &self.p2p {
            Some(p2p) => Ok(p2p.settings().await.map_err(|e| Problem::internal(&e))?.enabled),
            None => Ok(false),
        }
    }
}

impl SecurityApi for App {
    async fn get_my_security(&self, caller: Caller) -> Outcome<MySecurity> {
        let viewer = caller.viewer()?;
        let setup_needed = matches!(viewer.two_factor_met(&caller.origin), Err(core::Error::TwoFactorSetup));
        Ok(MySecurity { setup_needed, two_factor_asked: viewer.two_factor_asked(&caller.origin) }.into())
    }

    async fn get_two_factor_rules(&self, caller: Caller) -> Outcome<TwoFactorRules> {
        Ok(rules(self.core.two_factor_rules(caller.viewer()?).await.map_err(problem)?).into())
    }

    async fn change_two_factor_rules(&self, caller: Caller, body: TwoFactorRulesChange) -> Outcome<TwoFactorRules> {
        let change = core::TwoFactorRulesChange { admins: body.admins, away: body.away };
        Ok(rules(self.core.change_two_factor_rules(caller.viewer()?, change).await.map_err(problem)?).into())
    }

    async fn list_security_findings(&self, caller: Caller) -> Outcome<SecurityFindingList> {
        let viewer = caller.viewer()?;
        let found = self.core.security_findings(viewer, self.open_away().await?).await.map_err(problem)?;
        Ok(SecurityFindingList { findings: found.into_iter().map(finding).collect() }.into())
    }

    async fn clear_lockout(&self, caller: Caller, body: LockoutChoice) -> Outcome<()> {
        let who = match (body.address, body.name) {
            (Some(address), None) => {
                core::Waiting::Address(address.parse().map_err(|_| Invalid::new("/address", "isn't an address"))?)
            }
            (None, Some(name)) => core::Waiting::Name(name),
            _ => return Err(Invalid::new("/address", "or a name is needed, and only one of them").into()),
        };
        self.core.let_try_again(caller.viewer()?, who).await.map_err(problem)?;
        Ok(().into())
    }
}
