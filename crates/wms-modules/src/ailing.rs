// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The installed modules something is wrong with, for the health page.

use std::sync::PoisonError;

use witty_hostkit::process::State;

use crate::{Error, Modules, rows};

/// A module something is wrong with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ailing {
    /// Its id.
    pub id: String,
    /// Its name, or its id when its files can't be read.
    pub name: String,
    /// What is wrong, in words.
    pub why: String,
    /// Whether a newer version can be installed.
    pub newer: bool,
}

impl Modules {
    /// The installed modules whose files are damaged, and those that are on and don't run as they should: made for
    /// another version of the server, held back or stopped by it, or not started. One that is off on purpose isn't
    /// listed.
    pub async fn ailing(&self) -> Result<Vec<Ailing>, Error> {
        let newer: Vec<(String, bool)> =
            self.managed().await?.into_iter().map(|(id, m)| (id, m.latest.is_some())).collect();
        let mut all = Vec::new();
        for row in self.0.db.read(|c| rows(c, None)).await? {
            let newer = newer.iter().any(|(id, newer)| *id == row.id && *newer);
            let manifest = match self.manifest(&row.id, &row.version) {
                Ok(m) => m,
                Err(_) => {
                    let why = "Its files are damaged or missing. Install it again.".into();
                    all.push(Ailing { name: row.id.clone(), id: row.id, why, newer });
                    continue;
                }
            };
            if !row.enabled {
                continue;
            }
            let why = if !self.runs_here(&manifest, &self.accepted(&row.id).await?) {
                Some(format!("Version {} isn't made for this server. It needs an update to run.", row.version))
            } else if let Some(why) = self.held(&row.id).or_else(|| self.refused(&row.id)) {
                Some(why)
            } else {
                let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
                match running.get(&row.id).map(|m| m.main().map(|p| (p.state(), p.why()))) {
                    Some(Some((State::Disabled, why))) => {
                        Some(format!("The server stopped it: it kept failing. {why}"))
                    }
                    None if !self.0.still => Some("It didn't start. WittyLog says why.".into()),
                    _ => None,
                }
            };
            if let Some(why) = why {
                all.push(Ailing { id: row.id, name: manifest.name, why: why.trim_end().into(), newer });
            }
        }
        Ok(all)
    }
}
