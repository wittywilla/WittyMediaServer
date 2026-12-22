// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules have to do with copies of their data: being told that a backup is about to be made, and giving all they
//! keep as a file someone can take away. That a restore brought data back is told in `lifecycle.rs`.

use std::{
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};

use axum::{
    body::Body,
    http::{HeaderMap, Response},
};
use futures_util::StreamExt;
use witty_api::{Problem, module::ModuleClient};

use crate::{Modules, Running, failure::explain};

/// How long a backup waits for a module to write what it holds, and an export for its first bytes.
const READY: Duration = Duration::from_secs(30);

/// A module that was told that a backup is about to be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    /// The module.
    pub module: String,
    /// What to copy besides its `db` and `files` folders, from its data folder.
    pub also: Vec<String>,
}

impl Modules {
    /// Tells every module that is on, and whose data is for backups, that one is about to be made. Those that can't be
    /// told are copied as they are: the log has why.
    pub async fn before_backup(&self) -> Vec<Prepared> {
        let running: Vec<(String, Arc<Running>)> = {
            let all = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
            all.iter().map(|(id, m)| (id.clone(), m.clone())).collect()
        };
        let wanted = running.into_iter().filter(|(_, m)| m.manifest.data.as_ref().is_none_or(|d| d.backup != "none"));
        let told = wanted.map(|(id, m)| async move {
            let answer = tokio::time::timeout(READY, self.prepare(&id, &m)).await;
            match answer.unwrap_or_else(|_| Err(Problem::unreachable(format!("{id} took more than {READY:?}")))) {
                Ok(also) => Some(Prepared { module: id, also }),
                Err(p) if p.code == "WM3001" => None,
                Err(p) => {
                    let why = p.detail;
                    tracing::warn!(module = id, code = p.code, why, "a module couldn't be told of a backup");
                    None
                }
            }
        });
        futures_util::future::join_all(told).await.into_iter().flatten().collect()
    }

    async fn prepare(&self, id: &str, m: &Arc<Running>) -> Result<Vec<String>, Problem> {
        let Some((name, p)) = m.manifest.main().and_then(|n| m.processes.get(n).map(|p| (n, p))) else {
            return Ok(Vec::new());
        };
        let asked = crate::asked(&self.0, id, m, None, None, name, READY);
        let lease = p.acquire().await?;
        let client = ModuleClient(lease.client(&asked)?.0.within(READY));
        let began = Instant::now();
        match client.lifecycle_backup().await {
            Ok(ready) => Ok(ready.extra),
            Err(e) => Err(explain(p, began, READY, e).await),
        }
    }

    /// All a module keeps, as the ZIP it makes of it, when its manifest says that it can (`data.export`). For an
    /// administrator: it is everyone's.
    pub async fn export(&self, id: &str) -> Result<Response<Body>, Problem> {
        let off =
            || Problem::new(404, "WM5004", "The module is off", format!("{id} isn't installed, or is turned off"));
        let m = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned().ok_or_else(off)?;
        if !m.manifest.data.as_ref().is_some_and(|d| d.export) {
            let why = format!("{id} doesn't give its data as a file");
            return Err(Problem::new(404, "WM3007", "There is no such operation", why));
        }
        let name = m.manifest.main().unwrap_or("main").to_owned();
        let p = m.processes.get(&name).ok_or_else(off)?;
        let asked = crate::asked(&self.0, id, &m, None, None, &name, READY);
        let lease = p.acquire().await?;
        let client = ModuleClient(lease.client(&asked)?.0.within(READY));
        let began = Instant::now();
        let answer = match client.lifecycle_export(HeaderMap::new()).await {
            Ok(answer) => answer,
            Err(e) => return Err(explain(p, began, READY, e).await),
        };
        // Its process counts as in use until the last byte.
        let body = answer.into_body().into_data_stream().map(move |part| {
            let _in_use = &lease;
            part
        });
        Ok(Response::new(Body::from_stream(body)))
    }
}
