// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Running a module's setup step.

use axum::{body::Body, extract::Request};
use http::StatusCode;
use http_body_util::{BodyExt, Limited};
use serde_json::{Map, Value};
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::ModuleStepsApi};
use wms_modules::{Asker, Came, ModuleCommand, StepRun};

use super::modules::{acting, said, trouble};
use crate::{App, Caller};

/// The most a module may answer a step with.
const MOST: usize = 1 << 20;

impl ModuleStepsApi for App {
    async fn run_module_step(&self, caller: Caller, module_id: String, step_id: String) -> Outcome<ModuleStepRan> {
        let viewer = caller.viewer()?;
        let modules = self.running_modules()?;
        let declared = modules.setup_steps().await.map_err(trouble)?;
        let step = declared.into_iter().find(|s| s.module == module_id && s.step == step_id);
        let step = step.ok_or_else(Problem::not_found)?;
        if !step.on {
            return Err(Problem::new(StatusCode::CONFLICT, "module_off", "That module is off"));
        }
        let to = |to: String| Ok(ModuleStepRan { to: Some(to), answer: None }.into());
        let operation = match step.run {
            StepRun::Page(page) => return to(format!("/page/{page}")),
            StepRun::View(view) => return to(format!("/views/{module_id}/{view}")),
            StepRun::Call(operation) => operation,
            StepRun::Nothing => return Err(Problem::not_found().detail("This step has nothing to run.")),
        };
        let locale = wms_words::chosen(self.core.ui_language(), caller.languages.as_deref().unwrap_or_default());
        let who = Asker { person: acting(viewer), session: viewer.session, locale: locale.into() };
        let came = Came { session: Some(viewer.session), away: Some(!caller.origin.home), confirmed: false };
        let answer = match modules.step_call(&module_id, &operation).map_err(said)? {
            (Some(command), ..) => {
                let body =
                    ModuleCommand { screen: "setup".into(), section: None, item: None, params: Default::default() };
                let answer = modules.step_command(&module_id, &command, &who, body).await.map_err(said)?;
                serde_json::to_value(answer).map_err(|e| Problem::internal(&e))?
            }
            (None, method, path) => {
                let method: http::Method = method.to_ascii_uppercase().parse().map_err(|_| Problem::not_found())?;
                let mut request = Request::new(Body::empty());
                *request.method_mut() = method;
                *request.uri_mut() = path.parse::<http::Uri>().map_err(|_| Problem::not_found())?;
                let answer = modules.request(&module_id, Some(who.person), came, request).await.map_err(said)?;
                let status = answer.status();
                let body = Limited::new(answer.into_body(), MOST).collect().await;
                let body = body.map_err(|e| Problem::internal(&e))?.to_bytes();
                if !status.is_success() {
                    let title = "The module couldn't run this step";
                    return Err(Problem::new(StatusCode::BAD_GATEWAY, "step_failed", title));
                }
                serde_json::from_slice(&body).unwrap_or(Value::Null)
            }
        };
        let mut answer = match answer {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        let mut whole = Value::Object(std::mem::take(&mut answer));
        self.signed.sign_plays(super::signed::Holder::of(viewer), &mut whole, &[]);
        let answer = match whole {
            Value::Object(map) if !map.is_empty() => Some(map.into_iter().collect()),
            _ => None,
        };
        Ok(ModuleStepRan { to: None, answer }.into())
    }
}
