// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! First-run setup and modules' setup steps.

use http::{HeaderMap, StatusCode, header};
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::SetupApi};
use wms_core as core;
use wms_modules as modules;

use super::{modules::trouble, *};
use crate::{App, Caller};

/// The server's version, which first run and updates are recorded by.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The server's address as a request named it, `secure` when it came over the encrypted port. A name with anything odd in it is not repeated.
pub(crate) fn site(headers: &HeaderMap, secure: bool) -> Option<String> {
    let host = headers.get(header::HOST)?.to_str().ok()?;
    let plain = |c: char| c.is_ascii_alphanumeric() || ".-_:[]".contains(c);
    if host.is_empty() || host.len() > 260 || !host.chars().all(plain) {
        return None;
    }
    let proto = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok());
    let scheme = if secure || proto.is_some_and(|p| p.eq_ignore_ascii_case("https")) { "https" } else { "http" };
    Some(format!("{scheme}://{host}"))
}

fn step(s: core::SetupStep) -> SetupStep {
    match s {
        core::SetupStep::Welcome => SetupStep::Welcome,
        core::SetupStep::Account => SetupStep::Account,
        core::SetupStep::Modules => SetupStep::Modules,
        core::SetupStep::Media => SetupStep::Media,
        core::SetupStep::Look => SetupStep::Look,
        core::SetupStep::Ready => SetupStep::Ready,
    }
}

fn kept_step(s: SetupStep) -> Result<core::SetupStep, Problem> {
    Ok(match s {
        SetupStep::Welcome => core::SetupStep::Welcome,
        SetupStep::Account => core::SetupStep::Account,
        SetupStep::Modules => core::SetupStep::Modules,
        SetupStep::Media => core::SetupStep::Media,
        SetupStep::Look => core::SetupStep::Look,
        SetupStep::Ready => core::SetupStep::Ready,
        SetupStep::Unknown => return Err(unknown("/step")),
    })
}

/// A word the contract doesn't have.
fn unknown(field: &str) -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right").field(field)
}

fn first_run(state: core::FirstRun, caller: &Caller) -> FirstRun {
    FirstRun {
        complete: state.complete,
        steps: core::SetupStep::ALL.into_iter().map(step).collect(),
        step: step(state.step),
        done: state.done.into_iter().map(step).collect(),
        url: caller.site.as_ref().map(|site| format!("{site}/setup")),
    }
}

impl App {
    async fn declared_steps(&self) -> Result<Vec<modules::DeclaredStep>, Problem> {
        self.running_modules()?.setup_steps().await.map_err(trouble)
    }
}

impl SetupApi for App {
    async fn get_first_run(&self, caller: Caller) -> Outcome<FirstRun> {
        let state = self.core.first_run().await.map_err(problem)?;
        Ok(first_run(state, &caller).into())
    }

    async fn save_first_run(&self, caller: Caller, body: FirstRunSave) -> Outcome<FirstRun> {
        self.admin_or_first_run(&caller).await?;
        let done = body.done.into_iter().map(kept_step).collect::<Result<_, _>>()?;
        let state = self.core.save_first_run(kept_step(body.step)?, done).await.map_err(problem)?;
        Ok(first_run(state, &caller).into())
    }

    async fn finish_first_run(&self, caller: Caller) -> Outcome<FirstRun> {
        let state = self.core.finish_first_run(VERSION).await.map_err(problem)?;
        Ok(first_run(state, &caller).into())
    }

    async fn list_module_steps(&self, _: Caller) -> Outcome<ModuleStepList> {
        let declared = self.declared_steps().await?;
        let decided = self.core.module_steps().await.map_err(problem)?;
        let steps = declared.into_iter().map(|s| {
            let state = match decided.get(&(s.module.clone(), s.step.clone())) {
                Some((core::StepOutcome::Done, v)) if *v >= s.version => ModuleStepState::Done,
                Some((core::StepOutcome::Later, v)) if *v >= s.version => ModuleStepState::Later,
                _ => ModuleStepState::Waiting,
            };
            let action = |kind, to| Some(ModuleStepAction { kind, to });
            let run = match &s.run {
                modules::StepRun::Page(page) => action(ModuleStepKind::Page, Some(format!("/page/{page}"))),
                modules::StepRun::View(view) => {
                    action(ModuleStepKind::View, Some(format!("/views/{}/{view}", s.module)))
                }
                modules::StepRun::Call(_) => action(ModuleStepKind::Call, None),
                modules::StepRun::Nothing => None,
            };
            ModuleStep {
                run,
                module: s.module,
                module_name: s.module_name,
                step: s.step,
                label: s.label,
                later: Some(s.later).filter(|l| !l.is_empty()),
                version: i32::try_from(s.version).unwrap_or(i32::MAX),
                state,
            }
        });
        Ok(ModuleStepList { steps: steps.collect() }.into())
    }

    async fn set_module_step(
        &self,
        _: Caller,
        module_id: String,
        step_id: String,
        body: ModuleStepChange,
    ) -> Outcome<()> {
        let declared = self.declared_steps().await?;
        let found = declared.into_iter().find(|s| s.module == module_id && s.step == step_id);
        let found = found.ok_or_else(Problem::not_found)?;
        let outcome = match body.state {
            ModuleStepOutcome::Later => core::StepOutcome::Later,
            ModuleStepOutcome::Done => core::StepOutcome::Done,
            ModuleStepOutcome::Unknown => return Err(unknown("/state")),
        };
        self.core.set_module_step(&found.module, &found.step, found.version, outcome).await.map_err(problem)?;
        Ok(().into())
    }
}
