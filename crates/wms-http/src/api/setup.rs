// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! First-run setup, modules' setup steps, and the setup after an update.

use http::{HeaderMap, StatusCode, header};
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::SetupApi};
use wms_core as core;
use wms_modules::{self as modules, NeedsChoice, NoCatalogue};
use wms_update::post_update::Situation;

use super::{modules::trouble, *};
use crate::{App, Caller};

/// The server's version, which first run and updates are recorded by.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The server's address as a request named it. A name with anything odd in it is not repeated.
pub(crate) fn site(headers: &HeaderMap) -> Option<String> {
    let host = headers.get(header::HOST)?.to_str().ok()?;
    let plain = |c: char| c.is_ascii_alphanumeric() || ".-_:[]".contains(c);
    if host.is_empty() || host.len() > 260 || !host.chars().all(plain) {
        return None;
    }
    let proto = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok());
    let scheme = if proto.is_some_and(|p| p.eq_ignore_ascii_case("https")) { "https" } else { "http" };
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

fn situation(s: Situation) -> PostUpdateSituation {
    match s {
        Situation::NeedsUpdate => PostUpdateSituation::NeedsUpdate,
        Situation::NotReady => PostUpdateSituation::NotReady,
        Situation::Withdrawn => PostUpdateSituation::Withdrawn,
        Situation::Refused => PostUpdateSituation::Refused,
        Situation::Offline => PostUpdateSituation::Offline,
    }
}

/// A module with nothing to update it to may be kept turned off instead of removed. One with an update waits for it,
/// and a withdrawn one was taken back for a reason.
fn can_keep_off(s: Situation) -> bool {
    matches!(s, Situation::NotReady | Situation::Offline | Situation::Refused)
}

fn not_listed() -> Problem {
    Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now")
        .detail("This module doesn't need a choice.")
}

impl App {
    /// The modules that need a choice, and whether each is kept turned off. A catalogue of modules, once the server
    /// has one, is asked here.
    async fn choices(&self) -> Result<Vec<(NeedsChoice, bool)>, Problem> {
        let list = self.running_modules()?.needing_choice(&NoCatalogue).await.map_err(trouble)?;
        let off = self.core.kept_off().await.map_err(problem)?;
        Ok(list
            .into_iter()
            .map(|m| {
                let kept = can_keep_off(m.choice.situation) && off.contains(&m.choice.id);
                (m, kept)
            })
            .collect())
    }

    async fn one_choice(&self, id: &str) -> Result<NeedsChoice, Problem> {
        let list = self.choices().await?.into_iter();
        list.map(|(m, _)| m).find(|m| m.choice.id == id).ok_or_else(not_listed)
    }

    async fn post_update(&self) -> Result<PostUpdate, Problem> {
        let from = self.core.post_update_from(VERSION).await.map_err(problem)?;
        let choices = self.choices().await?;
        let left = choices.iter().filter(|(_, kept)| !kept).count();
        let modules = choices.into_iter().map(|(m, kept_off)| PostUpdateModule {
            id: m.choice.id,
            name: m.name,
            version: m.choice.version,
            situation: situation(m.choice.situation),
            offer: m.choice.offer,
            why: m.choice.why,
            kept_off,
        });
        Ok(PostUpdate {
            pending: from.is_some(),
            from,
            version: VERSION.into(),
            server: self.core.settings().await.map_err(problem)?.server_name,
            modules: modules.collect(),
            left: i32::try_from(left).unwrap_or(i32::MAX),
        })
    }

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
            ModuleStep {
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

    async fn get_post_update(&self, _: Caller) -> Outcome<PostUpdate> {
        Ok(self.post_update().await?.into())
    }

    async fn finish_post_update(&self, caller: Caller) -> Outcome<PostUpdate> {
        let waiting: Vec<_> = self.choices().await?.into_iter().filter(|(_, kept)| !kept).map(|(m, _)| m).collect();
        if !self.core.finish_post_update(VERSION, waiting.len()).await.map_err(problem)? {
            let names = waiting.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ");
            let words = match waiting.len() {
                1 => format!("1 module still needs a choice: {names}."),
                n => format!("{n} modules still need a choice: {names}."),
            };
            return Err(Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now").detail(words));
        }
        tracing::info!(by = caller.viewer()?.account.id, "the setup after an update is finished");
        Ok(self.post_update().await?.into())
    }

    async fn remove_module_after_update(&self, caller: Caller, module_id: String) -> Outcome<PostUpdate> {
        let listed = self.one_choice(&module_id).await?;
        self.running_modules()?.remove(&listed.choice.id).await.map_err(trouble)?;
        self.core.keep_off(&listed.choice.id, false).await.map_err(problem)?;
        tracing::info!(module = listed.choice.id, by = caller.viewer()?.account.id, "a module was removed");
        Ok(self.post_update().await?.into())
    }

    async fn keep_module_off(&self, caller: Caller, module_id: String) -> Outcome<PostUpdate> {
        let listed = self.one_choice(&module_id).await?;
        if !can_keep_off(listed.choice.situation) {
            return Err(Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now")
                .detail("This module has a version to change to: update it or remove it."));
        }
        self.running_modules()?.turn_off(&listed.choice.id).await.map_err(trouble)?;
        self.core.keep_off(&listed.choice.id, true).await.map_err(problem)?;
        tracing::info!(module = listed.choice.id, by = caller.viewer()?.account.id, "a module is kept turned off");
        Ok(self.post_update().await?.into())
    }
}
