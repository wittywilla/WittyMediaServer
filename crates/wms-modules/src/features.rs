// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Shared features: one module calls what another offers (`getFeature`, `callFeature`), checked against the feature's
//! contract on the way in and out, so neither has to trust the other.

use crate::{Inner, Running, host::Call, registry::fits};
use serde_json::Value;
use std::{
    sync::{Arc, PoisonError},
    time::Duration,
};
use witty_api::{Problem, host::Feature};
use witty_manifest::Provide;

/// How long a feature's provider may take to answer.
const FEATURE_TIME: Duration = Duration::from_secs(30);

fn missing(what: impl std::fmt::Display) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", format!("there is no {what}"))
}

/// The feature as a module offers it, if it does and was allowed to.
fn offered<'a>(m: &'a Running, name: &str) -> Option<&'a Provide> {
    crate::registry::offered(&m.manifest, &m.grants, name)
}

/// The first place where a value and a schema disagree.
fn wrong(schema: &Value, v: &Value) -> Result<Option<String>, Problem> {
    let schema = witty_schemas::compile(schema).map_err(Problem::mismatch)?;
    Ok(witty_schemas::mismatches(&schema, v).first().map(|m| format!("{}: {}", m.pointer, m.message)))
}

impl Inner {
    /// The module that is on and offers a feature to the one that calls, in a version it can use. Only one that runs
    /// offers it (registry.rs).
    fn provider(&self, c: &Call, name: &str) -> Result<Arc<Running>, Problem> {
        let all = self.running.read().unwrap_or_else(PoisonError::into_inner);
        let caller = all.get(&c.module).ok_or_else(|| missing(format!("module {}", c.module)))?;
        if !caller.manifest.permission("features.use").is_some_and(|p| p.features.iter().any(|f| f == name)) {
            let why = format!("{name} isn't one of the features its features.use names");
            return Err(Problem::new(403, "WM2003", "The module may not do this", why)
                .fix("Name it in the features of features.use in witty.json's permissions."));
        }
        let range = caller.manifest.uses.iter().find(|u| u.name == name).map(|u| u.range.as_str());
        let usable = |by: &Running, p: &Provide| range.is_none_or(|r| fits(r, &by.manifest, p));
        let found = all.values().find(|m| offered(m, name).is_some_and(|p| usable(m, p))).cloned();
        found.ok_or_else(|| match range {
            Some(r) if all.values().any(|m| offered(m, name).is_some()) => {
                missing(format!("shared feature {name:?} here in a version that fits {r}"))
            }
            _ => missing(format!("shared feature {name:?} here")),
        })
    }

    /// `getFeature`.
    pub(crate) fn get_feature(&self, c: &Call, name: String) -> Result<Feature, Problem> {
        let m = self.provider(c, &name)?;
        let version = offered(&m, &name).map(|p| p.version.clone()).unwrap_or_default();
        Ok(Feature { name, version, provider: m.manifest.id.clone() })
    }

    /// `callFeature`: the provider answers for whoever the caller acts for.
    pub(crate) async fn call_feature(&self, c: &Call, name: &str, call: &str, body: &Value) -> Result<Value, Problem> {
        let m = self.provider(c, name)?;
        let p = offered(&m, name).ok_or_else(|| missing(format!("shared feature {name:?} here")))?;
        let contract = crate::host::read(&m.dir, &p.contract)?;
        let (request, response) = witty_schemas::feature_call(&contract, call)
            .ok_or_else(|| missing(format!("call {call:?} of the feature {name}")))?;
        if let Some(w) = wrong(request, body)? {
            let why = format!("the request of {name}.{call} doesn't match its contract at {w}");
            return Err(Problem::mismatch(why));
        }
        let process = if p.process.is_empty() { m.manifest.main().unwrap_or("main") } else { &p.process };
        let run = m.processes.get(process).ok_or_else(|| missing(format!("process {process:?} of the provider")))?;
        let person = self.person_now(c).await?;
        // Another module can't be asked for what its person is kept from.
        if person.as_ref().is_some_and(|p| crate::guard::kept_out(&m.manifest, p)) {
            return Err(missing(format!("shared feature {name:?} here")));
        }
        let lease = run.acquire().await?;
        let asked = crate::asked(self, &m.manifest.id, &m, person, c.session, process, FEATURE_TIME);
        if let Some(token) = crate::host::token_now() {
            self.made_on(&asked, &token);
        }
        let client = witty_api::module::ModuleClient(lease.client(&asked)?.0.within(FEATURE_TIME));
        let began = std::time::Instant::now();
        let answer = match client.answer_feature(name, call, body).await {
            Ok(answer) => answer,
            Err(e) => return Err(crate::failure::explain(run, began, FEATURE_TIME, e).await),
        };
        if let Some(w) = wrong(response, &answer)? {
            let why = format!("{name}.{call} at {w}");
            return Err(Problem::new(502, "WM3006", "The answer doesn't match the contract", why));
        }
        Ok(answer)
    }
}
