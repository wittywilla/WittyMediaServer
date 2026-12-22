// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the doctor asks a running server: how its modules and private connections are doing. It changes modules through
//! the server too, which has them running.

use std::future::Future;

use wms_diag::doctor::{FeatureState, Features, ModuleHealth, ModuleOps, OverrideState, P2pState};
use wms_modules::{Actor, Error, Installed, Managed, Modules, Risk, State};

/// The parts of a running server the doctor asks. The doctor runs on a blocking thread, where waiting is fine.
pub struct Live {
    runtime: tokio::runtime::Handle,
    modules: Option<Modules>,
    p2p: Option<wms_p2p::Service>,
}

impl Live {
    /// Called on the server's runtime.
    pub fn new(modules: Option<Modules>, p2p: Option<wms_p2p::Service>) -> Live {
        Live { runtime: tokio::runtime::Handle::current(), modules, p2p }
    }

    fn change<T>(&self, work: impl AsyncFnOnce(&Modules) -> Result<T, Error>) -> Result<(), String> {
        let modules = self.modules.as_ref().ok_or("Modules can't run on this server.")?;
        self.runtime.block_on(work(modules)).map(drop).map_err(|error| error.to_string())
    }

    fn ask<T: Default>(&self, what: &str, work: impl Future<Output = Result<T, String>>) -> T {
        self.runtime.block_on(work).unwrap_or_else(|error| {
            tracing::warn!(error, "the doctor couldn't ask about {what}");
            T::default()
        })
    }
}

impl Features for Live {
    fn state(&self) -> FeatureState {
        let (modules, overrides) = match &self.modules {
            Some(m) => self.ask("the modules", modules(m)),
            None => Default::default(),
        };
        let p2p = self.p2p.as_ref().and_then(|p| self.ask("private connections", private(p)));
        FeatureState { p2p, overrides, modules, ..FeatureState::default() }
    }
}

impl ModuleOps for Live {
    fn rollback(&self, id: &str) -> Result<(), String> {
        self.change(async |m| m.go_back(id, &Actor::default()).await)
    }

    fn turn_off(&self, id: &str) -> Result<(), String> {
        self.change(async |m| {
            let grants = m.get(id).await?.grants;
            m.set(id, false, grants, &Actor::default()).await
        })
    }

    fn install(&self, id: &str) -> Result<(), String> {
        self.change(async |m| m.renew(id, &Actor::default()).await)
    }
}

async fn modules(m: &Modules) -> Result<(Vec<ModuleHealth>, Vec<OverrideState>), String> {
    let managed = m.managed().await.map_err(|error| error.to_string())?;
    let list = m.list().await.map_err(|error| error.to_string())?;
    let kept = |id: &str| managed.iter().find(|(k, _)| k == id).map(|(_, k)| k);
    let overrides = list.iter().filter_map(|i| skipped(i, kept(&i.id)?)).collect();
    Ok((list.iter().map(|i| health(i, kept(&i.id))).collect(), overrides))
}

/// How a module is, in the doctor's words.
fn health(i: &Installed, kept: Option<&Managed>) -> ModuleHealth {
    let unfit = i.enabled && kept.is_some_and(|k| k.needs_update);
    let state = match (i.enabled, unfit) {
        (false, _) => "disabled",
        (true, true) => "fallback",
        (true, false) => "installed",
    };
    let (process, why) = i.state.clone().unwrap_or((State::Stopped, String::new()));
    let crashed = matches!(process, State::Waiting | State::Disabled);
    ModuleHealth {
        id: i.id.clone(),
        name: i.name.clone(),
        version: i.version.clone(),
        state: state.into(),
        delivery: if i.state.is_some() { "helper" } else { "web" }.into(),
        // One that rests until it's needed is as it should be.
        running: !crashed,
        notice: if unfit { format!("{} isn't made for this server", i.version) } else { String::new() },
        last_failure: if crashed && why.is_empty() { "it kept crashing".into() } else { why },
        ..ModuleHealth::default()
    }
}

/// What an administrator accepted to have this version, when that was something.
fn skipped(i: &Installed, kept: &Managed) -> Option<OverrideState> {
    let words = |r: &Risk| match r {
        Risk::Unfinished => "its makers say it isn't finished",
        Risk::Broken => "its makers took it back",
        Risk::Failed => "it kept failing here",
        Risk::Older => "it's older than the one it replaced",
        Risk::Server => "it isn't made for this version of the server",
        Risk::Key => "it's by another maker than the one before",
    };
    (!kept.accepted.is_empty()).then(|| OverrideState {
        module: i.id.clone(),
        version: i.version.clone(),
        kinds: kept.accepted.iter().map(|r| words(r).to_owned()).collect(),
        source: kept.store.clone().unwrap_or_default(),
        ..OverrideState::default()
    })
}

async fn private(p: &wms_p2p::Service) -> Result<Option<P2pState>, String> {
    let settings = p.settings().await.map_err(|error| error.to_string())?;
    let status = p.status().await.map_err(|error| error.to_string())?;
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let s = status.state;
    Ok(Some(P2pState {
        on: settings.enabled,
        running: status.running,
        error: status.error,
        reachability: s.reachability,
        nat_udp: s.nat_udp,
        nat_tcp: s.nat_tcp,
        relays: count(s.relays.len()),
        relay_layer: settings.layers.relay,
        port_map_layer: settings.layers.port_map,
        port_mapped: s.mapping.on,
        mapping_error: s.mapping.error,
        shared_address: s.mapping.shared,
        devices: count(p.devices(0, true).len()),
        connected: count(s.devices.len()),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(enabled: bool, state: Option<(State, String)>) -> Installed {
        Installed {
            id: "one".into(),
            version: "1.0.0".into(),
            name: "One".into(),
            summary: String::new(),
            enabled,
            asks: Vec::new(),
            grants: Vec::new(),
            state,
        }
    }

    #[test]
    fn a_module_is_well_unless_it_crashed_or_doesnt_fit() {
        let said = |i: &Installed, k: Option<&Managed>| {
            let h = health(i, k);
            (h.state, h.running, h.last_failure)
        };
        let resting = module(true, Some((State::Stopped, String::new())));
        assert_eq!(said(&resting, None), ("installed".into(), true, String::new()), "it starts when it's needed");
        let crashed = module(true, Some((State::Disabled, "exit code 1".into())));
        assert_eq!(said(&crashed, None), ("installed".into(), false, "exit code 1".into()));
        assert_eq!(said(&module(false, None), None).0, "disabled");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_running_server_says_how_its_modules_and_private_connections_are() {
        let folder = tempfile::tempdir().expect("folder");
        let db = wms_db::Db::open(folder.path()).expect("database");
        let modules = Modules::open(db.clone(), folder.path(), env!("CARGO_PKG_VERSION")).await.expect("modules");
        let (events, _heard) = tokio::sync::mpsc::unbounded_channel();
        let helper = std::sync::Arc::new(wms_p2p::ProcessHelper::new(None, events));
        let p2p = wms_p2p::Service::start(db, helper).await.expect("private connections");
        let live = Live::new(Some(modules.clone()), Some(p2p));
        let ask = tokio::task::spawn_blocking(move || {
            let state = live.state();
            (state, live.rollback("one"), live.turn_off("one"), live.install("one"))
        });
        let (state, back, off, again) = ask.await.expect("the answers");
        assert!(state.p2p.is_some_and(|p| !p.on && !p.running), "off until its owner turns it on");
        assert!(state.modules.is_empty() && state.overrides.is_empty());
        assert!(back.is_err() && off.is_err() && again.is_err(), "there is no such module");
        modules.stop().await;
    }
}
