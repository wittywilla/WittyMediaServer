// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The setup steps the installed modules declare.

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
}

impl Modules {
    /// The setup steps every installed module declares.
    pub async fn setup_steps(&self) -> Result<Vec<DeclaredStep>, Error> {
        let rows = self.0.db.read(|c| rows(c, None)).await?;
        let mut steps = Vec::new();
        for row in rows {
            // One that can't be read declares nothing that could be shown.
            let Ok(manifest) = self.manifest(&row.id, &row.version) else { continue };
            steps.extend(manifest.extends.setup.iter().map(|s| DeclaredStep {
                module: row.id.clone(),
                module_name: manifest.name.clone(),
                step: s.id.clone(),
                label: s.label.clone(),
                later: s.later.clone(),
                version: s.version.max(1),
            }));
        }
        Ok(steps)
    }
}
