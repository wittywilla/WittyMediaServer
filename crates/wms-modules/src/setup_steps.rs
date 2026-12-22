// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The setup steps the installed modules declare.

use std::sync::PoisonError;

use crate::{Error, Modules, rows};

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
            }));
        }
        Ok(steps)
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
