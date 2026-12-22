// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's statistics, for modules that draw them (`stats.read`). They are answered for a person, and only one
//! the server's owner lets see them; the whole machine is for administrators.

use crate::{
    Inner,
    host::Call,
    server_calls::{Server, account},
};
use std::sync::Arc;
use witty_api::{
    Problem,
    host::{StatsAccess, StatsCatalog, StatsDrives, StatsHistory, StatsNow, StatsReport},
    module::Person,
};

fn not_for(why: &str) -> Problem {
    Problem::new(403, "WM4007", "Statistics aren't for this call", why)
        .fix("Call it from a route a person called, and let that person see statistics in the server's settings.")
}

fn list(asked: Option<String>) -> Vec<String> {
    asked.unwrap_or_default().split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// Whom statistics are for, and how much of them.
struct Viewer {
    server: Arc<dyn Server>,
    person: Person,
    access: StatsAccess,
}

impl Inner {
    async fn stats_viewer(&self, c: &Call) -> Result<Viewer, Problem> {
        let person =
            c.person.clone().ok_or_else(|| not_for("this call acts for nobody, and statistics are for a person"))?;
        let server = self.server().await?;
        let access = server.stats_access(account(&person.id)?).await?;
        Ok(Viewer { server, person, access })
    }

    /// Whoever may see at least their own.
    async fn stats_for(&self, c: &Call) -> Result<Viewer, Problem> {
        let v = self.stats_viewer(c).await?;
        if v.access.visible { Ok(v) } else { Err(not_for("the server's owner doesn't let this person see statistics")) }
    }

    /// Whoever may see the whole machine.
    async fn stats_for_machine(&self, c: &Call) -> Result<Viewer, Problem> {
        let v = self.stats_for(c).await?;
        if v.access.full {
            return Ok(v);
        }
        Err(Problem::new(403, "WM4004", "Only for administrators", "this is about the whole machine")
            .fix("Call it for an administrator, from a route marked x-witty-auth admin."))
    }

    /// `getStatsCatalog`: someone who may see none is told just that.
    pub(crate) async fn stats_catalog(&self, c: &Call) -> Result<StatsCatalog, Problem> {
        let v = self.stats_viewer(c).await?;
        if !v.access.visible {
            return Ok(StatsCatalog { access: v.access, every_sec: 2, ..Default::default() });
        }
        let catalog = v.server.stats_catalog(v.access.full).await?;
        Ok(StatsCatalog { access: v.access, ..catalog })
    }

    /// `getStatsNow`.
    pub(crate) async fn stats_now(&self, c: &Call, sections: Option<String>) -> Result<StatsNow, Problem> {
        let v = self.stats_for(c).await?;
        v.server.stats_now(v.access.full, list(sections)).await
    }

    /// `getStatsHistory`.
    pub(crate) async fn stats_history(
        &self,
        c: &Call,
        range: String,
        series: Option<String>,
    ) -> Result<StatsHistory, Problem> {
        self.stats_for_machine(c).await?.server.stats_history(range, list(series)).await
    }

    /// `getStatsDrives`.
    pub(crate) async fn stats_drives(&self, c: &Call) -> Result<StatsDrives, Problem> {
        self.stats_for_machine(c).await?.server.stats_drives().await
    }

    /// `getStatsReport`: the libraries are those the person may open.
    pub(crate) async fn stats_report(&self, c: &Call) -> Result<StatsReport, Problem> {
        let v = self.stats_for(c).await?;
        v.server.stats_report(account(&v.person.id)?, v.access.full).await
    }
}
