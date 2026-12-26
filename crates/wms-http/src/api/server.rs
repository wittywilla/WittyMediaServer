// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server is, live events, the contract, and its port.

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, header};
use wms_api::{Outcome, rt::Upload, server::ServerApi};

use super::{name::*, *};
use crate::{App, Caller, events};

/// The oldest version of the apps this server works with, told in [`ServerInfo`]. Raise it here, and only here, when
/// a change to the contract leaves older apps unable to work.
const OLDEST_APP: &str = "0.10.0-alpha";

impl App {
    /// What this server can do now, for its pages.
    pub(super) async fn server_can(&self) -> Result<wms_screens::ServerCan, Problem> {
        let settings = self.core.settings().await.map_err(problem)?;
        let tools = self.engine.get().map(|_| "ffmpeg".to_owned()).into_iter().collect();
        Ok(wms_screens::ServerCan { features: self.features(settings.share_links).await, tools })
    }

    /// What this server can do now, by what is installed, switched on and at hand. Anyone may ask: it says nothing of
    /// what is in the libraries or who has an account.
    async fn features(&self, share_links: bool) -> Vec<String> {
        // By what the modules that are on declare. Modules that can't be read add nothing.
        let gives = self.screens.modules_give().await.unwrap_or_default();
        let together = match &self.together {
            Some(service) => Some(service.settings().await),
            None => None,
        };
        [
            ("liveTv", gives.contains("channel")),
            ("recordings", gives.contains("recording")),
            ("games", gives.contains("game")),
            // Keeping a file as it is needs nothing more than the server.
            ("downloads", true),
            ("sharing", share_links && self.shares.is_some()),
            ("watchParties", together.as_ref().is_some_and(|s| s.syncplay)),
            ("remote", together.as_ref().is_some_and(|s| s.remote_control)),
            ("karaoke", self.karaoke.get().is_some()),
            ("lyrics", self.lyrics.is_some()),
            ("midi", self.midi.get().is_some()),
        ]
        .into_iter()
        .filter(|&(_, can)| can)
        .map(|(name, _)| name.to_owned())
        .collect()
    }
}

impl ServerApi for App {
    async fn get_health(&self, caller: Caller) -> Outcome<Health> {
        // Which version a server lacks is nobody's business on the network.
        let update = self.updater.as_ref().filter(|_| caller.origin.here).and_then(wms_update::Updater::available);
        Ok(Health { ok: true, instance: self.instance.clone(), update }.into())
    }

    async fn get_time(&self, _: Caller) -> Outcome<ServerTime> {
        Ok(ServerTime { ms: jiff::Timestamp::now().as_millisecond() }.into())
    }

    async fn get_server(&self, caller: Caller) -> Outcome<ServerInfo> {
        let settings = self.core.settings().await.map_err(problem)?;
        let setup_required = self.core.setup_required().await.map_err(problem)?;
        let region = super::settings::house_region(&self.core).await.map_err(problem)?;
        let admin = caller.viewer.as_ref().is_some_and(wms_core::Viewer::is_admin);
        let open = admin
            && self.remote.as_ref().is_some_and(|remote| {
                let state = remote.state();
                state.on && state.cfg.allow_plain_away
            });
        let picture = match settings.name_mark.kind {
            wms_core::MarkKind::Image => self.brand_address().await?,
            _ => None,
        };
        let held_up = self.held_up().await;
        let features = if setup_required || held_up { Vec::new() } else { self.features(settings.share_links).await };
        let info = ServerInfo {
            product: "WittyMediaServer".into(),
            name_parts: settings.name_parts().into_iter().map(name_part).collect(),
            mark: NameBadge {
                kind: mark_kind(settings.name_mark.kind),
                shown: settings.name_mark.shown(&settings.server_name),
                picture,
            },
            name: settings.server_name,
            id: self.core.server_id().into(),
            fingerprint: Some(self.core.fingerprint()),
            api: CONTRACT_VERSION.into(),
            version: caller.viewer.as_ref().map(|_| env!("CARGO_PKG_VERSION").into()),
            oldest_app: Some(OLDEST_APP.into()),
            setup_required,
            setup_code_required: (setup_required && !self.sets_up_freely(&caller)).then_some(true),
            unencrypted: caller.origin.plain_away().then_some(true),
            open_unencrypted: open.then_some(true),
            ui_language: settings.ui_language.into(),
            region: (!region.r#match).then_some(region),
            after_update: held_up.then_some(true),
            features,
        };
        Ok(info.into())
    }

    async fn get_server_logo(&self, _: Caller, _: GetServerLogoQuery) -> Outcome<Response> {
        Ok(self.brand_picture().await?.into())
    }

    async fn upload_server_logo(&self, _: Caller, body: Upload) -> Outcome<()> {
        self.set_brand_picture(body.all().await?.to_vec()).await?;
        Ok(().into())
    }

    async fn remove_server_logo(&self, _: Caller) -> Outcome<()> {
        self.remove_brand_picture().await?;
        Ok(().into())
    }

    async fn get_about(&self, _: Caller) -> Outcome<About> {
        let installed = match &self.modules {
            Some(modules) => modules.list().await.map_err(|e| wms_api::Problem::internal(&e))?,
            None => Vec::new(),
        };
        let modules = installed.into_iter().filter(|m| m.enabled).map(|m| AboutModule {
            id: m.id,
            name: m.name,
            version: m.version,
            summary: m.summary,
        });
        Ok(About { version: env!("CARGO_PKG_VERSION").into(), modules: modules.collect() }.into())
    }

    async fn prove_identity(&self, caller: Caller, body: IdentityChallenge) -> Outcome<IdentityProof> {
        if !self.asks.allow(caller.origin.address) {
            return Err(wms_api::Problem::new(
                http::StatusCode::TOO_MANY_REQUESTS,
                "too_many",
                "Too many asks. Wait a minute.",
            ));
        }
        let signature = self.core.prove(&body.nonce).ok_or_else(|| {
            wms_api::Problem::new(
                http::StatusCode::BAD_REQUEST,
                "invalid",
                "The nonce must be base64 of 16 to 64 bytes",
            )
            .field("/nonce")
        })?;
        Ok(IdentityProof {
            server_id: self.core.server_id().into(),
            public_key: self.core.public_key(),
            fingerprint: self.core.fingerprint(),
            signature,
        }
        .into())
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
        self.network.ask_restart(wms_instance::StopReason::Api, "asked for in Settings");
        Ok(().into())
    }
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
