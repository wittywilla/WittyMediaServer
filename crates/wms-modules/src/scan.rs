// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Modules that scan kinds of library (`extends.scan` with `identify`): which one scans a kind, and asking it what a
//! file is.

use crate::{
    Error, Folders, Modules, Running, asked,
    failure::{Failure, explain},
    rows,
};
use serde_json::json;
use std::{
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};
use witty_api::{
    Problem,
    module::{Described, Identified, Identify, ModuleClient, SCAN_DESCRIBE},
};
use witty_hostkit::process::{Process, State};

/// The module that scans a kind of library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedBy {
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Whether it can be asked: turned on, and neither stopped for crashing too often nor waiting for a permission an
    /// administrator refused. One whose process starts with the next call can.
    pub on: bool,
}

/// A module that takes files inside libraries the server scans itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claims {
    /// The module, which can be asked.
    pub by: ScannedBy,
    /// The name endings its manifest lists (`extends.scan.extensions`), in lower case and without the dot.
    pub endings: Vec<String>,
}

/// Why a module didn't say what a file is.
#[derive(Debug, Clone, PartialEq)]
pub enum Unidentified {
    /// It can't be asked now: it is off, or was stopped for crashing too often. Asking about another file is no use.
    Off(Problem),
    /// It gave no answer: it took too long, didn't start, or stopped while it was asked.
    Silent(Problem),
    /// It answered with a problem of its own, or with what isn't an answer.
    Refused(Problem),
}

impl Unidentified {
    /// What went wrong, in words.
    pub fn problem(&self) -> &Problem {
        match self {
            Unidentified::Off(p) | Unidentified::Silent(p) | Unidentified::Refused(p) => p,
        }
    }
}

impl Running {
    /// The process that answers for the module's scan hook.
    fn scanner(&self) -> Option<(&str, &Process)> {
        let named = self.manifest.extends.scan.as_ref()?.process.as_str();
        let name = if named.is_empty() { self.manifest.main().unwrap_or("main") } else { named };
        self.processes.get_key_value(name).map(|(name, p)| (name.as_str(), p))
    }

    /// Whether the scan hook can be asked.
    fn scans(&self) -> bool {
        self.scanner().is_some_and(|(name, p)| {
            let needs = self.manifest.processes.get(name).map_or("", |p| p.opt_in.as_str());
            p.state() != State::Disabled && (needs.is_empty() || self.grants.iter().any(|g| g == needs))
        })
    }
}

impl Modules {
    /// The installed modules whose manifests say they identify the files of this kind of library, by id, each with
    /// the name endings it lists.
    async fn identifying(&self, kind: &str) -> Result<Vec<(ScannedBy, Vec<String>)>, Error> {
        let mut found = Vec::new();
        for row in self.0.db.read(|c| rows(c, None)).await? {
            let manifest = match self.manifest(&row.id, &row.version) {
                Ok(m) => m,
                Err(error) => {
                    tracing::warn!(module = row.id, %error, "an installed module's manifest can't be read");
                    continue;
                }
            };
            let Some(scan) = manifest.extends.scan else { continue };
            if scan.identify && scan.library_kinds.iter().any(|k| k == kind) {
                let on = self.running(&row.id).is_some_and(|m| m.scans());
                found.push((ScannedBy { id: row.id, name: manifest.name, on }, scan.extensions));
            }
        }
        Ok(found)
    }

    /// Whether this installed module's manifest says it identifies the files of this kind of library, on or off.
    pub async fn scans(&self, id: &str, kind: &str) -> Result<bool, Error> {
        Ok(self.identifying(kind).await?.iter().any(|(by, _)| by.id == id))
    }

    /// The installed module whose manifest says it identifies the files of this kind of library. Of several, the first
    /// by id that can be asked, else the first by id.
    pub async fn scanned_by(&self, kind: &str) -> Result<Option<ScannedBy>, Error> {
        let mut found: Vec<ScannedBy> = self.identifying(kind).await?.into_iter().map(|(by, _)| by).collect();
        let at = found.iter().position(|by| by.on).unwrap_or(0);
        Ok((!found.is_empty()).then(|| found.swap_remove(at)))
    }

    /// The modules to offer files of a kind of library the server scans itself: those that can be asked and list name
    /// endings for it, by id. One that lists none is offered nothing.
    pub async fn claims(&self, kind: &str) -> Result<Vec<Claims>, Error> {
        let found = self.identifying(kind).await?.into_iter().filter(|(by, _)| by.on);
        let found = found.map(|(by, endings)| {
            let endings = endings.iter().map(|e| e.trim().trim_start_matches('.').to_lowercase());
            Claims { by, endings: endings.filter(|e| !e.is_empty()).collect() }
        });
        Ok(found.filter(|c| !c.endings.is_empty()).collect())
    }

    /// Asks a module what a file is (`scanIdentify`), and waits no longer than `within`, starting its process
    /// included. From then on the module may read the file, and those beside it, until [`Modules::scan_ended`] or
    /// for ten minutes (`readScanFile`).
    pub async fn identify(
        &self,
        id: &str,
        file: &Identify,
        at: Folders<'_>,
        within: Duration,
    ) -> Result<Identified, Unidentified> {
        let off = || {
            let why = format!("{id} isn't installed, or is turned off");
            Unidentified::Off(Problem::new(404, "WM5004", "The module is off", why))
        };
        let m = self.running(id).ok_or_else(off)?;
        let (process, p) = m.scanner().ok_or_else(off)?;
        let ask = async {
            let l = p.acquire().await.map_err(|e| match Failure::of(&e) {
                Failure::NotAllowed | Failure::GaveUp | Failure::Off => Unidentified::Off(e),
                _ => Unidentified::Silent(e),
            })?;
            let asked = asked(&self.0, id, &m, None, None, process, within);
            let c = ModuleClient(l.client(&asked).map_err(Unidentified::Refused)?.0.within(within));
            self.0.scan_files.send(id, &file.library, &file.path, at);
            let began = Instant::now();
            match c.scan_identify(file).await {
                Ok(said) => Ok(said),
                // The connection broke, or the time was up.
                Err(e) if e.code == "WM3005" => Err(Unidentified::Silent(explain(p, began, within, e).await)),
                Err(e) => Err(Unidentified::Refused(e)),
            }
        };
        let late = |_| Unidentified::Silent(Problem::unreachable(format!("{id} took more than {within:?}")));
        tokio::time::timeout(within, ask).await.map_err(late)?
    }

    /// The libraries modules made: each with the module that holds it, and whether that module is running.
    pub async fn holders(&self) -> Result<Vec<(i64, String, bool)>, Error> {
        let read = self.0.db.read(|c| {
            let mut q = c.prepare("SELECT library, module FROM module_libraries")?;
            Ok::<_, Error>(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<(i64, String)>, _>>()?)
        });
        let held = read.await?;
        Ok(held
            .into_iter()
            .map(|(library, module)| {
                let running = self.running(&module).is_some();
                (library, module, running)
            })
            .collect())
    }

    /// The modules that can be asked to describe items of this kind of library, by id.
    pub fn describers(&self, kind: &str) -> Vec<String> {
        let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
        let mut found: Vec<String> = running
            .iter()
            .filter(|(_, m)| {
                let scan = m.manifest.extends.scan.as_ref();
                scan.is_some_and(|s| s.describe && s.library_kinds.iter().any(|k| k == kind)) && m.scans()
            })
            .map(|(id, _)| id.clone())
            .collect();
        found.sort_unstable();
        found
    }

    /// Asks the module to say what an item is (`scan.describe`). `None` when the module isn't one that can be asked:
    /// off, gone, or not describing. `path` is where the item is in its library.
    ///
    /// # Errors
    /// The module didn't answer in time, or answered with something else.
    pub async fn describe(
        &self,
        id: &str,
        item: &str,
        library: &str,
        kind: &str,
        path: &str,
        within: Duration,
    ) -> Result<Option<Described>, Problem> {
        let Some(m) = self.running(id) else { return Ok(None) };
        if !m.manifest.extends.scan.as_ref().is_some_and(|s| s.describe) || !m.scans() {
            return Ok(None);
        }
        let Some((process, p)) = m.scanner() else { return Ok(None) };
        let ask = async {
            let l = p.acquire().await?;
            let asked = asked(&self.0, id, &m, None, None, process, within);
            // `path` is in Module API 7's final shape; a module built before it leaves it unread.
            let body = json!({"item": item, "library": library, "kind": kind, "path": path});
            let c = l.client(&asked)?.0.within(within);
            let began = Instant::now();
            match c.call(&SCAN_DESCRIBE, &[]).json::<_, Described>(Some(&body)).await {
                Ok(said) => Ok(Some(said)),
                Err(e) => Err(explain(p, began, within, e).await),
            }
        };
        let late = |_| Problem::unreachable(format!("{id} took more than {within:?}"));
        tokio::time::timeout(within, ask).await.map_err(late)?
    }

    /// A library's scan ended: the files modules were asked about in it can't be read any more.
    pub fn scan_ended(&self, library: &str) {
        self.0.scan_files.ended(library);
    }

    fn running(&self, id: &str) -> Option<Arc<Running>> {
        self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned()
    }
}
