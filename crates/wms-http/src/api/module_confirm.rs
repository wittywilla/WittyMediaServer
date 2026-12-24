// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module only does for someone who has just given their password: a route of its that says so, and a command of
//! its pages. The server checks the password and the module hears only that it was right. Wrong ones are
//! counted for the account, apart from wrong sign-ins, so neither can keep anyone from the other.

use http::{HeaderMap, HeaderValue, StatusCode};
use serde_json::Value;
use witty_client_api::types::CommandRequest;
use witty_hostkit::routes::{self, CONFIRM_CODE, CONFIRM_PASSWORD};
use wms_api::Problem;
use wms_modules::CONFIRM;

use super::modules::said;
use crate::{App, Caller};

/// The password that came with a request, and the code of two-factor sign-in. Never shown, logged or passed on.
pub(super) struct Given {
    password: String,
    code: Option<String>,
}

impl Given {
    /// What came beside a request to a module's route.
    pub(super) fn in_headers(headers: &HeaderMap) -> Option<Self> {
        // Header values are bytes: one that isn't text is no password either.
        let text = |v: &HeaderValue| String::from_utf8_lossy(v.as_bytes()).into_owned();
        let password = headers.get(CONFIRM_PASSWORD).map(text)?;
        Some(Given { password, code: headers.get(CONFIRM_CODE).map(text) })
    }

    /// Takes what came with a command, `params.confirm`, out of it.
    pub(super) fn taken(body: &mut CommandRequest) -> Option<Self> {
        Self::read(&body.params.as_mut()?.remove(CONFIRM)?)
    }

    /// What came with one of the server's own commands, `params.confirm`.
    pub(super) fn read(given: &Value) -> Option<Self> {
        let text = |name: &str| given.get(name).and_then(Value::as_str).map(str::to_owned);
        Some(Given { password: text("password")?, code: text("code") })
    }
}

impl App {
    /// Whether the person confirmed a request that `needs` their password. When it does and none came, or a wrong one,
    /// or it's too soon to try again, it is refused here. What came isn't even looked at when nothing needs it.
    pub(super) async fn confirmed(
        &self,
        caller: &Caller,
        needs: bool,
        given: impl FnOnce() -> Option<Given>,
    ) -> Result<bool, Problem> {
        if !needs {
            return Ok(false);
        }
        let (Some(viewer), Some(given)) = (&caller.viewer, given()) else { return Err(said(routes::unconfirmed())) };
        let checked = self.core.check_password(viewer, given.password, given.code, caller.origin.address);
        match checked.await {
            Ok(()) => Ok(true),
            Err(wms_core::Error::WrongPassword | wms_core::Error::CodeWrong) => {
                routes::confirmed(true, Some(false)).map_err(said)
            }
            // Not a try: the app asks for both, and sends them together.
            Err(wms_core::Error::CodeNeeded) => {
                Err(said(routes::unconfirmed().detail("it takes the code of two-factor sign-in with the password")))
            }
            Err(wms_core::Error::TooManyTries { wait }) => {
                Err(Problem::new(StatusCode::TOO_MANY_REQUESTS, "WM2013", "Too many wrong passwords")
                    .detail("Wait a little and try again.")
                    .retry_after(wait))
            }
            Err(other) => Err(super::problem(other)),
        }
    }

    /// Whether the person confirmed a command of a module's page. The password is taken out of the command, also when
    /// nothing needs it.
    pub(super) async fn confirmed_command(
        &self,
        caller: &Caller,
        module: &str,
        op: &str,
        body: &mut CommandRequest,
    ) -> Result<bool, Problem> {
        let given = Given::taken(body);
        let name = self.command_of(caller, module, op).await?;
        let needs = self.modules_for(caller.viewer()?, module)?.command_asks_password(module, name).map_err(said)?;
        self.confirmed(caller, needs, || given).await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_password_is_taken_out_of_a_command_whatever_it_looks_like() {
        let command = |confirm: Value| -> CommandRequest {
            serde_json::from_value(json!({"screen": "echo", "params": {"n": 4, "confirm": confirm}})).unwrap()
        };
        let mut body = command(json!({"password": "made up", "code": "123456"}));
        let given = Given::taken(&mut body).unwrap();
        assert_eq!((given.password.as_str(), given.code.as_deref()), ("made up", Some("123456")));
        assert_eq!(serde_json::to_value(&body).unwrap(), json!({"screen": "echo", "params": {"n": 4}}));
        for odd in [json!("made up"), json!({"password": 5}), json!({"code": "1"}), json!(null)] {
            let mut body = command(odd);
            assert!(Given::taken(&mut body).is_none(), "that is none");
            assert_eq!(serde_json::to_value(&body).unwrap()["params"], json!({"n": 4}));
        }
    }
}
