// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Remote access: the way in from away from home, and how it stands.

use http::StatusCode;
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::RemoteApi};
use wms_core as core;
use wms_remote as remote;
use wms_remote::{
    service::{self, RouteKind, StepState},
    settings::RemoteSettings as Kept,
    words::{Level, WayState},
};

use super::*;
use crate::{App, Caller};

fn service(app: &App) -> Result<&service::Service, Problem> {
    app.remote.as_ref().ok_or_else(|| unavailable("Remote access isn't available on this server."))
}

/// An error from the rules, as the contract says it.
fn fail(error: service::Error) -> Problem {
    let words = error.to_string();
    match error {
        service::Error::Settings(_) => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "Those settings can't be used").detail(words)
        }
        service::Error::NoAddress => Problem::new(StatusCode::BAD_REQUEST, "no_address", "There's nothing to test yet")
            .detail("There's no outside address to test yet. Give the outside address, or turn on HTTPS with a domain, first.")
            .field("/address"),
        service::Error::NotAcme => Problem::new(StatusCode::BAD_REQUEST, "not_acme", "HTTPS with Let's Encrypt is off")
            .detail(words)
            .fix("Choose Let's Encrypt for HTTPS in the remote access settings."),
        service::Error::Db(_) | service::Error::Sqlite(_) | service::Error::Random(_) | service::Error::Https(_) => Problem::internal(&words),
    }
}

fn https_mode(word: &str) -> HttpsMode {
    match word {
        "acme" => HttpsMode::Acme,
        "cert" => HttpsMode::Cert,
        _ => HttpsMode::Off,
    }
}

fn mode_word(mode: HttpsMode) -> Result<&'static str, Problem> {
    match mode {
        HttpsMode::Off => Ok("off"),
        HttpsMode::Acme => Ok("acme"),
        HttpsMode::Cert => Ok("cert"),
        // The contract's checks have refused it already.
        HttpsMode::Unknown => {
            Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "Unknown HTTPS mode").field("/httpsMode"))
        }
    }
}

fn int(n: u32) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

fn settings(k: Kept) -> RemoteSettings {
    RemoteSettings {
        enabled: k.enabled,
        method: k.method,
        public_url: k.public_url,
        trusted_proxies: k.trusted_proxies,
        home_nets: k.home_nets,
        away_nets: k.away_nets,
        max_height: int(k.max_height),
        max_bitrate: k.max_bitrate,
        https_mode: https_mode(&k.https_mode),
        https_port: int(k.https_port),
        domain: k.domain,
        email: k.email,
        accept_terms: k.accept_terms,
        cert_file: k.cert_file,
        key_file: k.key_file,
        port_mapping: k.port_mapping,
        external_port: int(k.external_port),
        allow_plain_away: k.allow_plain_away,
    }
}

fn some(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

fn standing(s: remote::words::Standing) -> RemoteStanding {
    RemoteStanding {
        level: match s.level {
            Level::Good => StandingLevel::Good,
            Level::Waiting => StandingLevel::Waiting,
            Level::Fault => StandingLevel::Fault,
        },
        subject: s.subject,
        summary: s.summary,
        home: s.home,
        away: s.away,
        checked: s.checked,
        warning: some(s.warning),
    }
}

fn place(word: &str) -> ClientPlace {
    match word {
        "machine" => ClientPlace::Machine,
        "home" => ClientPlace::Home,
        "vpn" => ClientPlace::Vpn,
        _ => ClientPlace::Internet,
    }
}

/// Where a request came from, as far as this server can tell.
pub(crate) fn place_of(origin: &core::Origin) -> &'static str {
    if origin.here {
        "machine"
    } else if origin.home {
        "home"
    } else {
        "internet"
    }
}

fn hit(h: service::Hit) -> RemoteHit {
    RemoteHit { at: when(h.at), place: place(&h.place), via: h.via, ip: h.ip, proof: h.proof }
}

fn route(r: service::Route) -> RemoteRoute {
    RemoteRoute {
        kind: match r.kind {
            RouteKind::Home => RemoteRouteKind::Home,
            RouteKind::Vpn => RemoteRouteKind::Vpn,
            RouteKind::Https => RemoteRouteKind::Https,
            RouteKind::Plain => RemoteRouteKind::Plain,
            RouteKind::Proxy => RemoteRouteKind::Proxy,
        },
        label: r.label,
        state: match r.state {
            WayState::Ok => RouteState::Ok,
            WayState::Waiting => RouteState::Waiting,
            WayState::Problem => RouteState::Problem,
        },
        urls: r.urls,
        detail: some(r.detail),
    }
}

fn router(p: remote::portmap::Probe) -> RemoteRouter {
    RemoteRouter {
        found: p.found,
        protocol: some(p.protocol),
        external_ip: some(p.external_ip),
        shared: p.shared,
        error: some(p.error),
        checked_at: when(p.at),
    }
}

impl App {
    /// The settings and how they stand, for `caller`.
    async fn remote_view(&self, caller: &Caller, error: &str, ended: Option<i32>) -> Result<RemoteView, Problem> {
        let s = service(self)?.status().await;
        let https = RemoteHttps {
            mode: https_mode(s.https.mode),
            running: s.https.running,
            port: i32::from(s.https.port),
            error: some(s.https.error),
            obtaining: s.https.obtaining,
            certificate: s.https.cert.map(|c| RemoteCertificate {
                names: c.names,
                issuer: c.issuer,
                expires_at: when(c.not_after),
                days_left: c.days_left,
                self_signed: c.self_signed,
            }),
        };
        let working = s.mapping.usable();
        let mapping = RemoteMapping {
            on: s.mapping.on,
            protocol: some(s.mapping.protocol),
            external_ip: some(s.mapping.external_ip),
            shared: s.mapping.shared,
            working,
            error: some(s.mapping.error),
        };
        Ok(RemoteView {
            settings: settings(s.settings),
            forced: s.forced,
            standing: standing(s.standing),
            public_url: s.public_url,
            routes: s.routes.into_iter().map(route).collect(),
            notices: s
                .notices
                .into_iter()
                .map(|n| RemoteNotice {
                    level: if n.warn { NoticeLevel::Warn } else { NoticeLevel::Info },
                    text: n.text,
                    link: None,
                })
                .collect(),
            you: RemoteYou {
                place: place(place_of(&caller.origin)),
                via: if caller.secure { "https" } else { "http" }.into(),
                ip: caller.origin.address.to_string(),
            },
            vpns: s.vpns.into_iter().map(|v| RemoteVpn { kind: v.kind, ip: v.ip }).collect(),
            https,
            mapping,
            router: s.router.map(router),
            test: s.test.map(|t| RemoteTest { url: t.url, expires_at: when(t.expires_at), hit: t.hit.map(hit) }),
            last_proof: s.last_proof.map(hit),
            addresses: s.addresses,
            home_port: s.home_port,
            error: some(error.to_owned()),
            plain_sessions: i32::try_from(self.core.plain_sessions().await.map_err(super::problem)?)
                .unwrap_or(i32::MAX),
            ended,
        })
    }
}

impl RemoteApi for App {
    async fn get_remote(&self, ctx: Caller) -> Outcome<RemoteView> {
        Ok(self.remote_view(&ctx, "", None).await?.into())
    }

    async fn change_remote(&self, ctx: Caller, body: RemoteChange) -> Outcome<RemoteView> {
        let viewer = ctx.viewer()?;
        let service = service(self)?;
        let before = service.settings();
        let mut now = before.clone();
        if let Some(v) = body.enabled {
            now.enabled = v;
        }
        if let Some(v) = body.method {
            now.method = v;
        }
        if let Some(v) = body.public_url {
            now.public_url = v;
        }
        if let Some(v) = body.trusted_proxies {
            now.trusted_proxies = v;
        }
        if let Some(v) = body.home_nets {
            now.home_nets = v;
        }
        if let Some(v) = body.away_nets {
            now.away_nets = v;
        }
        if let Some(v) = body.max_height {
            now.max_height = u32::try_from(v).unwrap_or(u32::MAX);
        }
        if let Some(v) = body.max_bitrate {
            now.max_bitrate = v;
        }
        if let Some(v) = body.https_mode {
            now.https_mode = mode_word(v)?.into();
        }
        if let Some(v) = body.https_port {
            now.https_port = u32::try_from(v).unwrap_or(u32::MAX);
        }
        if let Some(v) = body.domain {
            now.domain = v;
        }
        if let Some(v) = body.email {
            now.email = v;
        }
        if let Some(v) = body.accept_terms {
            now.accept_terms = v;
        }
        if let Some(v) = body.cert_file {
            now.cert_file = v;
        }
        if let Some(v) = body.key_file {
            now.key_file = v;
        }
        if let Some(v) = body.port_mapping {
            now.port_mapping = v;
        }
        if let Some(v) = body.external_port {
            now.external_port = u32::try_from(v).unwrap_or(u32::MAX);
        }
        if let Some(v) = body.allow_plain_away {
            now.allow_plain_away = v;
        }
        let plain_on = now.allow_plain_away && !before.allow_plain_away;
        let plain_off = before.allow_plain_away && !now.allow_plain_away;
        // Letting the internet in without encryption takes both: the warning accepted, and the password confirmed.
        if plain_on {
            if !body.accept_plain_away.unwrap_or(false) {
                return Err(Problem::new(
                    StatusCode::BAD_REQUEST,
                    "accept_needed",
                    "You need to accept what unencrypted connections risk first",
                )
                .detail("Unencrypted connections away from home let anyone on the way read or change passwords and what is watched.")
                .field("/acceptPlainAway"));
            }
            viewer.confirmed().map_err(problem)?;
        }
        let saved = service.save(now.clone()).await.map_err(fail)?;
        let by = &viewer.account.name;
        tracing::info!(
            cat = "remote", by = %by, enabled = now.enabled, method = %now.method, https = %now.https_mode,
            mapping = now.port_mapping, plain_away = now.allow_plain_away, "remote access settings changed"
        );
        if plain_on {
            tracing::warn!(cat = "remote", by = %by, "unencrypted connections from away are now allowed: passwords, sign-ins and what is watched can be read or changed on the way");
        }
        let mut ended = None;
        if plain_off {
            // Their tokens crossed the internet in the clear, so refusing the connections isn't enough.
            let count = self.core.end_plain_away(viewer).await.map_err(super::problem)?;
            tracing::info!(cat = "remote", by = %by, count, "unencrypted connections from away are refused again, and their sessions ended");
            ended = Some(i32::try_from(count).unwrap_or(i32::MAX));
        }
        if !saved.error.is_empty() {
            tracing::warn!(cat = "remote", error = %saved.error, "could not apply the remote access settings");
        }
        Ok(self.remote_view(&ctx, &saved.error, ended).await?.into())
    }

    async fn get_remote_status(&self, ctx: Caller) -> Outcome<RemoteStatus> {
        let service = service(self)?;
        let admin = ctx.viewer.as_ref().is_some_and(core::Viewer::is_admin);
        // The tray asks from the server's own computer, without an account.
        if ctx.viewer.is_none() && !ctx.origin.here {
            return Err(Problem::signed_out());
        }
        let s = service.status().await;
        let mut said = standing(s.standing);
        if said.level == StandingLevel::Fault && !admin {
            // What is wrong can name files on this computer: that is for administrators.
            said.summary = "A phone on mobile data can't connect: something is in the way. An administrator can see what in Settings, Remote Access.".into();
        }
        Ok(RemoteStatus { standing: said, public_url: s.public_url }.into())
    }

    async fn check_remote(&self, _: Caller) -> Outcome<RemoteCheck> {
        let steps = service(self)?.check().await;
        let steps = steps
            .into_iter()
            .map(|s| RemoteStep {
                name: s.name,
                state: match s.state {
                    StepState::Ok => RemoteStepState::Ok,
                    StepState::Warn => RemoteStepState::Warn,
                    StepState::Fail => RemoteStepState::Fail,
                },
                detail: s.detail,
            })
            .collect();
        Ok(RemoteCheck { steps }.into())
    }

    async fn look_for_router(&self, _: Caller) -> Outcome<RemoteRouter> {
        Ok(router(service(self)?.look_for_router().await).into())
    }

    async fn obtain_certificate(&self, ctx: Caller) -> Outcome<RemoteView> {
        service(self)?.obtain().await.map_err(fail)?;
        Ok(self.remote_view(&ctx, "", None).await?.into())
    }

    async fn clear_remote_lockouts(&self, ctx: Caller) -> Outcome<()> {
        self.core.forget_guessing();
        tracing::info!(cat = "remote", by = %ctx.viewer()?.account.name, "sign-in lockouts cleared");
        Ok(().into())
    }

    async fn end_plain_sessions(&self, ctx: Caller) -> Outcome<RemoteEnded> {
        let viewer = ctx.viewer()?;
        let ended = self.core.end_plain_away(viewer).await.map_err(super::problem)?;
        tracing::info!(cat = "remote", by = %viewer.account.name, count = ended, "sessions made without encryption ended");
        Ok(RemoteEnded { ended: i32::try_from(ended).unwrap_or(i32::MAX) }.into())
    }

    async fn start_remote_test(&self, _: Caller, body: RemoteTestStart) -> Outcome<RemoteTest> {
        let t = service(self)?.start_test(&body.address).await.map_err(fail)?;
        Ok(RemoteTest { url: t.url, expires_at: when(t.expires_at), hit: t.hit.map(hit) }.into())
    }
}
