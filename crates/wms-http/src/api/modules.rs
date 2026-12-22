// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Installed modules: listing them, turning them on and off, installing a package, and a module's own routes.

use axum::{
    extract::{Path, Request},
    http::{StatusCode, Uri},
    response::{IntoResponse, Response},
};
use http_body_util::BodyExt;
use std::io::Write;
use witty_client_api::types::*;
use wms_api::{Auth, Operation, Outcome, Problem, server::ModulesApi};
use wms_core::{Feature, KindAges, Viewer};
use wms_modules as modules;

use crate::{App, Caller};

/// The largest package an administrator may upload.
const MAX_PACKAGE: usize = 512 << 20;

impl ModulesApi for App {
    async fn list_modules(&self, _: Caller) -> Outcome<ModuleList> {
        let list = self.running_modules()?.list().await.map_err(trouble)?;
        Ok(ModuleList { modules: list.into_iter().map(module).collect() }.into())
    }

    async fn set_module(&self, _: Caller, module_id: String, body: ModuleChange) -> Outcome<Module> {
        let m = self.running_modules()?.set(&module_id, body.enabled, body.grants).await.map_err(trouble)?;
        Ok(module(m).into())
    }
}

impl App {
    fn running_modules(&self) -> Result<&modules::Modules, Problem> {
        self.modules.as_ref().ok_or_else(|| {
            Problem::new(StatusCode::SERVICE_UNAVAILABLE, "modules_off", "Modules aren't running on this server")
        })
    }

    /// Who is calling a route that isn't in the contract, by the same rules as one that is.
    async fn caller(&self, request: &http::request::Parts, auth: Auth) -> Result<Caller, Problem> {
        // Built here, as the contract can't describe these routes.
        static OPEN: Operation = Operation {
            id: "moduleRoute",
            method: "*",
            path: "/modules/{moduleId}/{path}",
            auth: Auth::Public,
            planned: false,
            max_body: None,
        };
        static ADMIN: Operation = Operation {
            id: "installModule",
            method: "POST",
            path: "/modules/install",
            auth: Auth::Admin,
            planned: false,
            max_body: Some(MAX_PACKAGE),
        };
        let operation = if auth == Auth::Admin { &ADMIN } else { &OPEN };
        wms_api::Host::authorize(self, operation, request).await
    }

    /// `POST /modules/install`: a package in the body, from an administrator. It's installed off.
    pub(crate) async fn install_module(self, request: Request) -> Response {
        let (parts, body) = request.into_parts();
        let answer = async {
            self.caller(&parts, Auth::Admin).await?;
            let modules = self.running_modules()?;
            // Written to the data folder, not kept in memory: a package can be large.
            let mut file = tempfile::NamedTempFile::new_in(modules.incoming()).map_err(|e| Problem::internal(&e))?;
            let (mut body, mut size) = (body, 0usize);
            while let Some(frame) = body.frame().await {
                let frame = frame.map_err(|e| {
                    Problem::new(StatusCode::BAD_REQUEST, "invalid", "The package didn't arrive whole")
                        .detail(e.to_string())
                })?;
                if let Some(bytes) = frame.data_ref() {
                    size += bytes.len();
                    if size > MAX_PACKAGE {
                        return Err(Problem::new(
                            StatusCode::PAYLOAD_TOO_LARGE,
                            "too_large",
                            "The package is too large",
                        ));
                    }
                    file.write_all(bytes).map_err(|e| Problem::internal(&e))?;
                }
            }
            file.flush().map_err(|e| Problem::internal(&e))?;
            let m = modules.install(file.path()).await.map_err(trouble)?;
            let json = serde_json::to_vec(&module(m)).map_err(|e| Problem::internal(&e))?;
            Ok::<_, Problem>(([(http::header::CONTENT_TYPE, "application/json")], json))
        };
        answer.await.into_response()
    }

    /// `/modules/{moduleId}/{path}`: the module's own route, acting for whoever is signed in.
    pub(crate) async fn module_route(self, Path((id, path)): Path<(String, String)>, request: Request) -> Response {
        let (parts, body) = request.into_parts();
        let answer = async {
            let caller = self.caller(&parts, Auth::Public).await?;
            // A module that scans games is games: with those off for a profile, none of its routes answer.
            if caller.viewer.as_ref().is_some_and(|v| !v.limits.can(Feature::Games))
                && self.running_modules()?.scans(&id, "games").await.map_err(trouble)?
            {
                return Err(super::problem(wms_core::Error::FeatureOff(Feature::Games)));
            }
            let person = caller.viewer.as_ref().map(person);
            let query = parts.uri.query().map(|q| format!("?{q}")).unwrap_or_default();
            let uri: Uri = format!("/{path}{query}").parse().map_err(|_| Problem::not_found())?;
            let mut request = Request::from_parts(parts, body);
            *request.uri_mut() = uri;
            let session = caller.viewer.as_ref().map(|v| v.session);
            self.running_modules()?.request(&id, person, session, request).await.map_err(said)
        };
        answer.await.unwrap_or_else(IntoResponse::into_response)
    }

    /// `GET /module-transcodes/{session}/{file}`: a stream a module started, only for the app session it was started
    /// for. Anyone else, and nobody signed in, is told it isn't there.
    pub(crate) async fn module_stream(
        self,
        Path((stream, file)): Path<(String, String)>,
        request: Request,
    ) -> Response {
        let (parts, _) = request.into_parts();
        let answer = async {
            let caller = self.caller(&parts, Auth::Public).await?;
            let v = caller.viewer.as_ref().ok_or_else(Problem::not_found)?;
            let who = modules::Watcher::Session { account: v.account.id, session: v.session };
            let no_store = (http::header::CACHE_CONTROL, "no-store");
            match self.running_modules()?.transcode_file(&stream, &file, who).await.map_err(said)? {
                modules::Served::Playlist(p) => Ok::<Response, Problem>(
                    ([(http::header::CONTENT_TYPE, "application/vnd.apple.mpegurl"), no_store], p).into_response(),
                ),
                modules::Served::File(path) => {
                    let bytes = tokio::fs::read(&path).await.map_err(|e| Problem::internal(&e))?;
                    let kind = if file.ends_with(".m4s") { "video/iso.segment" } else { "video/mp4" };
                    Ok(([(http::header::CONTENT_TYPE, kind), no_store], bytes).into_response())
                }
            }
        };
        answer.await.unwrap_or_else(IntoResponse::into_response)
    }
}

/// Who a module is told it acts for.
fn person(v: &Viewer) -> modules::Person {
    let limited = !v.account.role.is_adult();
    modules::Person {
        id: v.account.id,
        name: v.account.display_name.clone().unwrap_or_else(|| v.account.name.clone()),
        admin: v.is_admin(),
        profile: limited.then(|| v.account.role.word().to_owned()),
        // A module's own parental switches (`<module id>.<id>`) come with module settings (RS5c); the server's own
        // features aren't the module's to see.
        limits: Vec::new(),
        limited: v.limits.ages.is_some() || v.limits.kinds != KindAges::default() || !v.limits.off.is_empty(),
    }
}

fn module(m: modules::Installed) -> Module {
    use modules::State;
    let state = m.state.as_ref().map(|(s, _)| match s {
        State::Stopped => ModuleState::Stopped,
        State::Starting => ModuleState::Starting,
        State::Running => ModuleState::Running,
        State::Waiting => ModuleState::Waiting,
        State::Disabled => ModuleState::Disabled,
    });
    let why = m.state.map(|(_, why)| why).filter(|w| !w.is_empty());
    let asks = m.asks.into_iter().map(|a| ModuleAsk { capability: a.capability, why: a.why, optional: a.optional });
    Module {
        id: m.id,
        version: m.version,
        name: m.name,
        summary: m.summary,
        enabled: m.enabled,
        asks: asks.collect(),
        grants: m.grants,
        state,
        why,
    }
}

fn trouble(e: modules::Error) -> Problem {
    match e {
        modules::Error::NotFound(_) => Problem::not_found(),
        modules::Error::Invalid(words) => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That can't be done").detail(words)
        }
        modules::Error::Package(words) => {
            Problem::new(StatusCode::BAD_REQUEST, "package", "The package can't be installed").detail(words)
        }
        other => Problem::internal(&other),
    }
}

/// A module host's problem, as this server says one.
fn said(p: modules::ModuleProblem) -> Problem {
    let status = StatusCode::from_u16(p.status).unwrap_or(StatusCode::BAD_GATEWAY);
    let problem = Problem::new(status, &p.code, &p.title);
    if p.detail.is_empty() { problem } else { problem.detail(p.detail) }
}
