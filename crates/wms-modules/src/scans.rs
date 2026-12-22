// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Scans that modules start, follow and stop through the Host API. The rules are here; the server does the scanning,
//! through [`Scans`].

use std::sync::Arc;

use witty_api::{
    Problem,
    host::{LibraryScan, ScanStarted},
};

use crate::{
    Inner, Modules,
    host::Call,
    server_calls::{Answer, account},
};

/// Who asked for a scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanAsker {
    /// The module's id.
    pub module: String,
    /// The module's name, for people.
    pub name: String,
    /// The account of the person it asked for, when it asked for one.
    pub person: Option<i64>,
}

/// The server's scans, as modules start and follow them: the server gives them with [`Modules::set_scans`].
pub trait Scans: Send + Sync + 'static {
    /// Starts a scan of a library for what changed, and gives the number of its task. When the library is being scanned
    /// already, that scan's.
    fn start(&self, library: i64, asker: ScanAsker) -> Answer<'_, i64>;

    /// How a library's scan is going.
    fn now(&self, library: i64) -> LibraryScan;

    /// Ends a library's scan. What it did stays. False: there was none.
    fn cancel(&self, library: i64) -> bool;
}

fn no_library(id: &str) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", format!("there is no library {id:?}"))
}

impl Inner {
    fn scans(&self) -> Result<&Arc<dyn Scans>, Problem> {
        self.scans.get().ok_or_else(|| {
            Problem::new(503, "WM5004", "The server is starting", "it can't scan libraries yet")
                .fix("Ask again in a little while.")
        })
    }

    /// A library's number, when whoever the call acts for may open it.
    async fn library_seen(&self, c: &Call, id: &str) -> Result<i64, Problem> {
        let number = id.parse::<i64>().ok().filter(|n| *n > 0).ok_or_else(|| no_library(id))?;
        let person = c.person.as_ref().map(|p| account(&p.id)).transpose()?;
        let there = self.server().await?.libraries(person).await?;
        if there.iter().any(|l| l.id == id) { Ok(number) } else { Err(no_library(id)) }
    }

    /// `rescanLibrary`. Who the call acts for has been settled: `library.write` is only there for an administrator or
    /// for the module itself.
    pub(crate) async fn rescan_library(&self, c: &Call, id: &str) -> Result<ScanStarted, Problem> {
        let library = self.library_seen(c, id).await?;
        let name = self.module_of(c)?.manifest.name.clone();
        let person = c.person.as_ref().map(|p| account(&p.id)).transpose()?;
        let asker = ScanAsker { module: c.module.clone(), name, person };
        let task = self.scans()?.start(library, asker).await?;
        tracing::info!(module = c.module, library, task, "a module asked for a scan");
        Ok(ScanStarted { task: task.to_string() })
    }

    /// `getLibraryScan`.
    pub(crate) async fn library_scan(&self, c: &Call, id: &str) -> Result<LibraryScan, Problem> {
        let library = self.library_seen(c, id).await?;
        Ok(self.scans()?.now(library))
    }

    /// `cancelLibraryScan`: only for a library the module holds.
    pub(crate) async fn cancel_library_scan(&self, c: &Call, id: &str) -> Result<(), Problem> {
        self.check_holds(c, id).await?;
        let library = id.parse().map_err(|_| no_library(id))?;
        if !self.scans()?.cancel(library) {
            return Err(Problem::new(404, "WM4001", "It isn't there", "the library isn't being scanned"));
        }
        tracing::info!(module = c.module, library, "a module cancelled a scan");
        Ok(())
    }
}

impl Modules {
    /// Lets modules start, follow and stop scans. Given once.
    pub fn set_scans(&self, s: Arc<dyn Scans>) -> Result<(), crate::Error> {
        self.0.scans.set(s).map_err(|_| crate::Error::Invalid("the scans were given already".into()))
    }
}
