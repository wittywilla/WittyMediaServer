// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server is, live events, the contract, and its port.

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, header};
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::ServerApi};

use super::{name::*, *};
use crate::{App, Caller, events};

impl ServerApi for App {
    async fn get_health(&self, caller: Caller) -> Outcome<Health> {
        // The app on this computer says in its menu that there's a newer version. Nobody else is told.
        let update = self.updater.as_ref().filter(|_| caller.origin.here).and_then(wms_update::Updater::available);
        Ok(Health { ok: true, instance: self.instance.clone(), update }.into())
    }

    async fn get_about(&self, _: Caller) -> Outcome<About> {
        let installed = match &self.modules {
            Some(modules) => modules.list().await.map_err(|e| Problem::internal(&e))?,
            None => Vec::new(),
        };
        Ok(About { version: env!("CARGO_PKG_VERSION").into(), modules: in_use(installed) }.into())
    }

    async fn get_server(&self, caller: Caller) -> Outcome<ServerInfo> {
        let settings = self.core.settings().await.map_err(problem)?;
        let info = ServerInfo {
            product: "WittyMediaServer".into(),
            name_parts: settings.name_parts().into_iter().map(name_part).collect(),
            mark: NameBadge {
                kind: mark_kind(settings.name_mark.kind),
                shown: settings.name_mark.shown(&settings.server_name),
            },
            name: settings.server_name,
            id: self.core.server_id().into(),
            api: CONTRACT_VERSION.into(),
            version: caller.viewer.map(|_| env!("CARGO_PKG_VERSION").into()),
            setup_required: self.core.setup_required().await.map_err(problem)?,
        };
        Ok(info.into())
    }

    async fn get_contract(&self, _: Caller) -> Outcome<Response> {
        let json = [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))];
        Ok((json, wms_api::CONTRACT).into_response().into())
    }

    async fn stream_events(&self, caller: Caller) -> Outcome<Response> {
        let events = self.core.events(caller.viewer()?, caller.last_event.as_deref()).map_err(problem)?;
        Ok(events::answer(events).into())
    }

    async fn get_network(&self, _: Caller) -> Outcome<Network> {
        Ok(self.network_now().into())
    }

    async fn change_port(&self, _: Caller, body: PortChange) -> Outcome<Network> {
        // The contract has kept it from 1 to 65535.
        self.network.choose(u16::try_from(body.port).unwrap_or(0))?;
        Ok(self.network_now().into())
    }

    async fn restart_server(&self, caller: Caller) -> Outcome<()> {
        tracing::warn!(by = caller.viewer()?.account.id, "the server is restarting, as an administrator asked");
        self.network.ask_restart();
        Ok(().into())
    }
}

/// The modules that are on, as `getAbout` lists them.
fn in_use(installed: Vec<wms_modules::Installed>) -> Vec<AboutModule> {
    installed
        .into_iter()
        .filter(|m| m.enabled)
        .map(|m| AboutModule { id: m.id, name: m.name, version: m.version, summary: m.summary })
        .collect()
}

impl App {
    fn network_now(&self) -> Network {
        let (port, set_by, next) = self.network.now();
        let set_by = match set_by {
            wms_config::SetBy::Default => PortSetBy::Default,
            wms_config::SetBy::File => PortSetBy::File,
            wms_config::SetBy::Command => PortSetBy::Command,
        };
        Network { port: port.into(), set_by, next_port: next.into() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_modules_that_are_on_are_in_use() {
        let module = |id: &str, enabled| wms_modules::Installed {
            id: id.into(),
            version: "1.0.0".into(),
            name: "Echo".into(),
            summary: "Says hello.".into(),
            enabled,
            asks: Vec::new(),
            grants: Vec::new(),
            state: None,
        };
        let listed = in_use(vec![module("on", true), module("off", false)]);
        assert_eq!(listed.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["on"]);
        assert_eq!((listed[0].version.as_str(), listed[0].summary.as_str()), ("1.0.0", "Says hello."));
    }
}
