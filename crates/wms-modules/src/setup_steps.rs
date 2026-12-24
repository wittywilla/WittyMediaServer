// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The setup steps the installed modules declare.

use std::sync::PoisonError;

use witty_api::{Problem, module::CommandRequest};
use witty_screens as ws;

use crate::{Asker, Error, Modules, rows};

/// What a setup step does when it is pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepRun {
    /// Opens a page of the module's.
    Page(String),
    /// Opens a view of the module's.
    View(String),
    /// Calls an operation of the module's.
    Call(String),
    /// Nothing that can be run.
    Nothing,
}

/// A setup step an installed module declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredStep {
    /// The module's id.
    pub module: String,
    /// The module's name.
    pub module_name: String,
    /// The step's id.
    pub step: String,
    /// What it is called.
    pub label: String,
    /// Where to find it once it is put off; empty when the module doesn't say.
    pub later: String,
    /// A step with a new version is to be gone through again.
    pub version: u32,
    /// The module's page that takes an administrator through it; empty when it opens something else.
    pub page: String,
    /// Whether the module is on, so that its page is there.
    pub on: bool,
    /// What pressing it does.
    pub run: StepRun,
}

impl Modules {
    /// The setup steps every installed module declares, each after the one it says it comes after.
    pub async fn setup_steps(&self) -> Result<Vec<DeclaredStep>, Error> {
        let rows = self.0.db.read(|c| rows(c, None)).await?;
        let mut steps = Vec::new();
        for row in rows {
            // One that can't be read declares nothing that could be shown.
            let Ok(manifest) = self.manifest(&row.id, &row.version) else { continue };
            let on = self.0.running.read().unwrap_or_else(PoisonError::into_inner).contains_key(&row.id);
            let setup = &manifest.extends.setup;
            let order = in_order(&setup.iter().map(|s| (s.id.as_str(), s.after.as_str())).collect::<Vec<_>>());
            steps.extend(order.into_iter().map(|at| &setup[at]).map(|s| DeclaredStep {
                module: row.id.clone(),
                module_name: manifest.name.clone(),
                step: s.id.clone(),
                label: s.label.clone(),
                later: s.later.clone(),
                version: s.version.max(1),
                page: s.run.page.clone().unwrap_or_default(),
                on,
                run: if let Some(view) = s.run.view.clone().filter(|v| manifest.views.contains_key(v)) {
                    StepRun::View(view)
                } else if let Some(page) = s.run.page.clone() {
                    StepRun::Page(page)
                } else {
                    s.run.call.clone().map_or(StepRun::Nothing, StepRun::Call)
                },
            }));
        }
        Ok(steps)
    }

    /// How an operation a setup step calls is run: the command that calls it when the module declares one, else its
    /// method and path. An operation whose path needs filling in can't be a step's.
    pub fn step_call(&self, id: &str, operation: &str) -> Result<(Option<String>, String, String), Problem> {
        let module = self.on(id)?;
        let none = || Problem::new(404, "WM3007", "There is no such operation", operation.to_owned());
        let command = crate::ui::screens(id, &module, &crate::PartsOff::default()).1.get(operation).cloned();
        if let Some(command) = command {
            let name = command.split_once(':').map_or(command.as_str(), |(_, name)| name).to_owned();
            return Ok((Some(name), String::new(), String::new()));
        }
        let routes = module.routes.as_ref().ok_or_else(none)?;
        let op = routes.all().iter().find(|o| o.id == operation && !o.path.contains('{')).ok_or_else(none)?;
        Ok((None, op.method.clone(), op.path.clone()))
    }

    /// Runs the command a setup step calls, for an administrator.
    pub async fn step_command(
        &self,
        id: &str,
        command: &str,
        who: &Asker,
        body: CommandRequest,
    ) -> Result<ws::Answer, Problem> {
        self.command(id, command, who, &body).await
    }
}

/// The places of these steps, `(id, after)`, each after the one it names. The rest stay as they were listed, and one
/// that can't be placed goes last.
fn in_order(steps: &[(&str, &str)]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    while out.len() < steps.len() {
        let ready = |i: &usize| {
            let (_, after) = steps[*i];
            after.is_empty() || out.iter().any(|o| steps[*o].0 == after)
        };
        let waiting: Vec<usize> = (0..steps.len()).filter(|i| !out.contains(i)).collect();
        out.push(waiting.iter().copied().find(ready).unwrap_or(waiting[0]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::in_order;

    #[test]
    fn setup_steps_come_after_the_ones_they_name() {
        assert_eq!(in_order(&[("c", "b"), ("a", ""), ("b", "a")]), [1, 2, 0]);
        assert_eq!(in_order(&[("a", ""), ("b", "")]), [0, 1]);
        // Two that wait for each other are still shown.
        assert_eq!(in_order(&[("a", "b"), ("b", "a")]), [0, 1]);
    }
}
