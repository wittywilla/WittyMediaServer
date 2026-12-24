// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Installed modules: listing them, turning them on and off, installing a package, and a module's own routes.

use axum::{
    body::{Body, HttpBody},
    extract::{Path, Request},
    http::{StatusCode, Uri},
    response::{IntoResponse, Response},
};
use http_body_util::BodyExt;
use std::{
    io::Write,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;
use witty_client_api::types::*;
use wms_api::{Auth, Operation, Outcome, Problem, server::ModulesApi};
use wms_core::{Account, Feature, Limits, Role, Viewer};
use wms_modules as modules;
use wms_play::hls::HlsError;

use super::module_confirm::Given;
use crate::{
    App, Caller,
    watching::{self, Shown},
};

/// The largest package an administrator may upload.
const MAX_PACKAGE: usize = 512 << 20;

/// How much of a package arrives before the room left is looked at again.
const LOOK_AGAIN: usize = 32 << 20;

/// Refuses a package that would leave the disk of the data folder too little free.
async fn room(folder: &std::path::Path, more: usize) -> Result<(), Problem> {
    let (folder, more) = (folder.to_path_buf(), u64::try_from(more).unwrap_or(u64::MAX));
    let fits = tokio::task::spawn_blocking(move || modules::room_for(&folder, more));
    if fits.await.map_err(|e| Problem::internal(&e))? {
        return Ok(());
    }
    let full = Problem::new(StatusCode::INSUFFICIENT_STORAGE, "no_room", "There is no room for the package");
    Err(full.detail("It would leave the server's disk too little free space. Free some, then upload it again."))
}

impl ModulesApi for App {
    async fn list_modules(&self, _: Caller) -> Outcome<ModuleList> {
        let list = self.running_modules()?.list().await.map_err(trouble)?;
        let unprotected = self.running_modules()?.unprotected().await.into_iter().map(Into::into).collect();
        let waived = self.running_modules()?.box_state().await.map_err(trouble)?.waived();
        let waived = waived.into_iter().map(Into::into).collect();
        let modules = self.related(list.into_iter().map(module).collect()).await?;
        let test_key = modules::trusts_test_key().then_some(true);
        Ok(ModuleList { modules, unprotected, waived, test_key }.into())
    }

    async fn list_views(&self, caller: Caller) -> Outcome<ViewList> {
        self.views(&caller).await
    }

    async fn list_module_routes(&self, caller: Caller, query: ListModuleRoutesQuery) -> Outcome<Response> {
        self.module_routes(&caller, query).await
    }

    async fn sign_view_address(
        &self,
        caller: Caller,
        module_id: String,
        view_name: String,
        body: ViewSignRequest,
    ) -> Outcome<SignedAddress> {
        self.sign_view(&caller, &module_id, &view_name, body).await
    }

    async fn list_module_storage(&self, caller: Caller, module_id: String) -> Outcome<StorageKeys> {
        let viewer = caller.viewer()?;
        let (keys, bytes) =
            self.modules_for(viewer, &module_id)?.kept_keys(&module_id, viewer.account.id).await.map_err(said)?;
        Ok(StorageKeys { keys, bytes }.into())
    }

    async fn get_module_storage(&self, caller: Caller, module_id: String, key: String) -> Outcome<StorageValue> {
        let viewer = caller.viewer()?;
        let json = self
            .modules_for(viewer, &module_id)?
            .kept_value(&module_id, viewer.account.id, &key)
            .await
            .map_err(said)?;
        Ok(StorageValue { json }.into())
    }

    async fn put_module_storage(
        &self,
        caller: Caller,
        module_id: String,
        key: String,
        body: StorageValue,
    ) -> Outcome<()> {
        let viewer = caller.viewer()?;
        self.modules_for(viewer, &module_id)?
            .keep_value(&module_id, viewer.account.id, &key, &body.json)
            .await
            .map_err(said)?;
        Ok(().into())
    }

    async fn remove_module_storage(&self, caller: Caller, module_id: String, key: String) -> Outcome<()> {
        let viewer = caller.viewer()?;
        self.modules_for(viewer, &module_id)?.drop_value(&module_id, viewer.account.id, &key).await.map_err(said)?;
        Ok(().into())
    }

    async fn get_module_settings(
        &self,
        caller: Caller,
        module_id: String,
        query: GetModuleSettingsQuery,
    ) -> Outcome<ModuleSettings> {
        self.module_sheet(&caller, &module_id, query.scope).await
    }

    async fn save_module_settings(
        &self,
        caller: Caller,
        module_id: String,
        query: SaveModuleSettingsQuery,
        body: ModuleSettingsChange,
    ) -> Outcome<ModuleSettings> {
        self.change_module_sheet(&caller, &module_id, query.scope, body).await
    }

    async fn set_module(&self, caller: Caller, module_id: String, body: ModuleChange) -> Outcome<Module> {
        let by = super::store::actor(&caller)?;
        let m = self
            .running_modules()?
            .set_seen(&module_id, body.enabled, body.grants, &body.version, &by)
            .await
            .map_err(trouble)?;
        Ok(self.related_one(module(m)).await?.into())
    }
}

impl App {
    /// Puts someone who was sent a piece of a module's stream among what is being watched, as for a film.
    async fn show_watched(
        &self,
        (viewer, home): (&wms_core::Viewer, bool),
        modules: &modules::Modules,
        stream: &str,
        sent: usize,
    ) {
        let Some((title, live)) = modules.stream_shown(stream) else { return };
        let method = if live { watching::LIVE } else { watching::TRANSCODE };
        let account = viewer.account.id;
        let row = self.module_watching.row(stream, viewer.session, || {
            let used = Arc::new(Mutex::new(Instant::now()));
            self.playbacks.watching.start(account, None, method, std::path::Path::new(""), used)
        });
        let Some(row) = row else { return };
        if !row.known() {
            let sessions = self.core.sessions(viewer).await.unwrap_or_default();
            let device = sessions.into_iter().find(|s| s.id == viewer.session).map(|s| s.device).unwrap_or_default();
            row.show(Shown { method, device, home, ..Shown::default() });
        }
        row.retitle(title);
        watching::Counting::new(&row).sent(sent);
    }

    /// How many watch a module's stream now.
    pub(crate) fn module_streams(&self) -> usize {
        self.modules.as_ref().map_or(0, |m| self.module_watching.count(m))
    }

    pub(crate) fn running_modules(&self) -> Result<&modules::Modules, Problem> {
        self.modules.as_ref().ok_or_else(|| {
            Problem::new(StatusCode::SERVICE_UNAVAILABLE, "modules_off", "Modules aren't running on this server")
        })
    }

    /// The modules with what each is built on, and what is built on it.
    pub(super) async fn related(&self, mut list: Vec<Module>) -> Result<Vec<Module>, Problem> {
        let all = self.running_modules()?.related().await.map_err(trouble)?;
        for m in &mut list {
            if let Some(r) = all.get(&m.id) {
                m.built_on.clone_from(&r.built_on);
                m.used_by.clone_from(&r.used_by);
            }
        }
        Ok(list)
    }

    /// The same for one.
    pub(super) async fn related_one(&self, one: Module) -> Result<Module, Problem> {
        let mut list = self.related(vec![one]).await?;
        list.pop().ok_or_else(|| Problem::internal(&"a module"))
    }

    /// Who is calling a route that isn't in the contract, by the same rules as one that is.
    pub(super) async fn caller(&self, request: &http::request::Parts, auth: Auth) -> Result<Caller, Problem> {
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
            max_body: Some(MAX_PACKAGE as u64),
        };
        let operation = if auth == Auth::Admin { &ADMIN } else { &OPEN };
        wms_api::Host::authorize(self, operation, request).await
    }

    /// `POST /modules/install`: a package in the body, from an administrator. It's installed off. `?accept=publisher`
    /// says that its publisher, whom the server doesn't know, was accepted: that takes the password, as in the module
    /// manager.
    pub(crate) async fn install_module(self, request: Request) -> Response {
        let (parts, body) = request.into_parts();
        let answer = async {
            let caller = self.caller(&parts, Auth::Admin).await?;
            let by = super::store::actor(&caller)?;
            let query = parts.uri.query().unwrap_or_default();
            let publisher = query.split('&').any(|p| p == "accept=publisher").then(|| vec![ModuleRisk::Publisher]);
            let accept = super::store::accepted(&caller, publisher)?;
            let modules = self.running_modules()?;
            let file = receive(modules, body).await?;
            let m = modules.install(file.path(), accept, &by).await.map_err(trouble)?;
            let m = self.related_one(module(m)).await?;
            let json = serde_json::to_vec(&m).map_err(|e| Problem::internal(&e))?;
            Ok::<_, Problem>(([(http::header::CONTENT_TYPE, "application/json")], json))
        };
        answer.await.into_response()
    }

    /// A module that scans games is games: with those off for a profile, none of its routes answer, signed or not. One
    /// that isn't on is asked for by its manifest.
    pub(super) async fn may_use_module(&self, viewer: &wms_core::Viewer, id: &str) -> Result<(), Problem> {
        let games = [Feature::Games.word().to_owned()];
        if viewer.limits.keeps_from(id, &games)
            && self.running_modules()?.scans(id, &games[0]).await.map_err(trouble)?
        {
            return Err(super::problem(wms_core::Error::FeatureOff(Feature::Games)));
        }
        Ok(())
    }

    /// `/modules/{moduleId}/{path}`: the module's own route, acting for whoever is signed in, or for whom the address
    /// was signed; or a file of one of its views.
    pub(crate) async fn module_route(self, Path((id, _)): Path<(String, String)>, request: Request) -> Response {
        let answer = async {
            // As it was written: a name in a route may hold what only its written form keeps apart.
            let path = request.uri().path().strip_prefix("/modules/").and_then(|p| p.split_once('/'));
            let path = path.map(|(_, rest)| rest.to_owned()).ok_or_else(Problem::not_found)?;
            if let Some(ticket) = path.strip_prefix("views/~book/") {
                return self.book_address(&id, ticket, request).await;
            }
            if let Some(ticket) = path.strip_prefix("views/~picture/") {
                return self.picture_address(&id, ticket, request).await;
            }
            if let Some(rest) = path.strip_prefix("views/~stream/") {
                return Ok(self.stream_address(&id, rest, request).await);
            }
            if let Some(rest) = path.strip_prefix("views/") {
                return self.view_file(&id, rest, request).await;
            }
            let (parts, body) = request.into_parts();
            // The signature is always last.
            // A page asks for a picture at the width it draws it, after the signature.
            let asked = parts.uri.query().map(|q| {
                let width = q.rsplit_once("&w=").filter(|(_, w)| w.bytes().all(|b| b.is_ascii_digit()));
                width.map_or(q, |(before, _)| before)
            });
            let signed = asked.and_then(|q| match q.strip_prefix("signed=") {
                Some(ticket) => Some((String::new(), ticket.to_owned())),
                None => q.rsplit_once("&signed=").map(|(q, ticket)| (format!("?{q}"), ticket.to_owned())),
            });
            if let Some((query, ticket)) = signed {
                return self.signed_route(&id, &format!("/{path}{query}"), &ticket, parts, body).await;
            }
            let caller = self.caller(&parts, Auth::Public).await?;
            let query = parts.uri.query().map(|q| format!("?{q}")).unwrap_or_default();
            let uri: Uri = format!("/{path}{query}").parse().map_err(|_| Problem::not_found())?;
            let headers = parts.headers.clone();
            let mut request = Request::from_parts(parts, body);
            *request.uri_mut() = uri;
            let mut answer = self.ask_route(&caller, &id, request, false, || Given::in_headers(&headers)).await?;
            only_data(answer.headers_mut());
            Ok(answer)
        };
        answer.await.unwrap_or_else(IntoResponse::into_response)
    }

    /// Asks a module's own route as whoever is calling: everything that decides whether they may is here, for a
    /// request to the route and for a command that names it. `reauth` is that the command asks for the password
    /// whether or not the route does. The request's address is the route's own, without `/api/v2/modules/<id>`.
    pub(super) async fn ask_route(
        &self,
        caller: &Caller,
        id: &str,
        request: Request,
        reauth: bool,
        given: impl FnOnce() -> Option<Given>,
    ) -> Result<Response, Problem> {
        let person = caller.viewer.as_ref().map(acting);
        let running = match &caller.viewer {
            Some(v) => {
                self.may_use_module(v, id).await?;
                self.modules_for(v, id)?
            }
            None => self.running_modules()?,
        };
        let (method, uri) = (request.method().as_str(), request.uri());
        let needs = running.asks_password(id, person.as_ref(), method, uri).map_err(said)?;
        let confirmed = self.confirmed(caller, needs || reauth, given).await?;
        let came = modules::Came { confirmed, ..caller.came() };
        running.request(id, person, came, request).await.map_err(said)
    }

    /// How a request came whose address was signed in the app session `session`.
    pub(super) async fn came_signed(
        &self,
        parts: &http::request::Parts,
        session: i64,
    ) -> Result<modules::Came, Problem> {
        Ok(modules::Came { session: Some(session), ..self.caller(parts, Auth::Public).await?.came() })
    }

    /// `GET /module-transcodes/{session}/{file}`: a stream a module started, only for the app session it was started
    /// for. Anyone else, and nobody signed in, is told it isn't there. It takes screen time as a film does: every file of
    /// it is refused once the person's time is up, or when that can't be told, and what they fetch to watch is counted.
    pub(crate) async fn module_stream(
        self,
        Path((stream, file)): Path<(String, String)>,
        request: Request,
    ) -> Response {
        let (parts, _) = request.into_parts();
        let answer = async {
            let caller = self.caller(&parts, Auth::Public).await?;
            let v = caller.viewer.as_ref().ok_or_else(Problem::not_found)?;
            self.stream_file(v, caller.origin.home, &stream, &file).await
        };
        answer.await.unwrap_or_else(IntoResponse::into_response)
    }

    /// A file of a stream a module started, for someone in their app session, who may be at home.
    pub(super) async fn stream_file(
        &self,
        v: &wms_core::Viewer,
        home: bool,
        stream: &str,
        file: &str,
    ) -> Result<Response, Problem> {
        let who = modules::Watcher::Session { account: v.account.id, session: v.session };
        let modules = self.running_modules()?;
        modules.transcode_for(stream, who).map_err(said)?;
        modules.stream_allowed(stream, v.session, &acting(v)).map_err(said)?;
        // Asked for every file, so a limit set while they watch holds from the next one.
        if modules.channel_of(stream).is_some_and(|c| !v.limits.allows_channels(c == modules::ChannelKind::Tuner)) {
            return Err(super::problem(wms_core::Error::NotAllowed("These channels are turned off for you.")));
        }
        let no_store = (http::header::CACHE_CONTROL, "no-store");
        // A player asks for the playlist while it is paused too, so only the pieces count.
        let watched = !matches!(file, modules::PLAYLIST | modules::WORK | modules::STILL);
        let playing = if watched {
            Some(self.module_watching.start(&self.core, modules, stream, v).await)
        } else {
            self.module_watching.look(&self.core, stream, v).await
        };
        let playing = playing.transpose().map_err(super::problem)?;
        let over = || super::playback::hls_problem(HlsError::NotAllowed);
        let served = modules.transcode_file(stream, file, who);
        let served = match &playing {
            Some(p) => tokio::select! {
                served = served => served,
                () = p.ended() => return Err(over()),
            },
            None => served.await,
        };
        let served = served.map_err(said)?;
        if watched && !playing.as_ref().is_some_and(wms_core::Playing::sent) {
            return Err(over());
        }
        match served {
            modules::Served::Playlist(p) => Ok::<Response, Problem>(
                ([(http::header::CONTENT_TYPE, "application/vnd.apple.mpegurl"), no_store], p).into_response(),
            ),
            modules::Served::Work(w) => {
                let json = serde_json::to_vec(&super::playback::encoder(w)).map_err(|e| Problem::internal(&e))?;
                Ok(([(http::header::CONTENT_TYPE, "application/json"), no_store], json).into_response())
            }
            modules::Served::File(path) => {
                let bytes = tokio::fs::read(&path).await.map_err(|e| Problem::internal(&e))?;
                if watched {
                    self.show_watched((v, home), modules, stream, bytes.len()).await;
                }
                let kind = match () {
                    () if file == modules::STILL => "image/jpeg",
                    () if file.ends_with(".m4s") => "video/iso.segment",
                    () => "video/mp4",
                };
                Ok(([(http::header::CONTENT_TYPE, kind), no_store], bytes).into_response())
            }
        }
    }
}

/// Keeps what a module's route answers from being a page of this server's. The route shares the server's origin, so a page
/// it answered would act as whoever opened it; in a sandbox it has no origin and runs nothing. A module's own pages are
/// its views, which have an origin of their own. Pictures, media and JSON are not touched by this.
pub(super) fn only_data(headers: &mut http::HeaderMap) {
    let rules = http::HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'; sandbox");
    headers.insert(http::header::CONTENT_SECURITY_POLICY, rules);
    headers.remove("clear-site-data");
    headers.remove("service-worker-allowed");
}

/// Writes a package that is sent to the data folder: it can be too large to keep in memory.
pub(super) async fn receive(modules: &modules::Modules, mut body: Body) -> Result<NamedTempFile, Problem> {
    let folder = modules.incoming();
    // What the upload says it is, before any of it is kept.
    let announced = usize::try_from(HttpBody::size_hint(&body).lower()).unwrap_or(usize::MAX);
    if announced > MAX_PACKAGE {
        return Err(Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "The package is too large"));
    }
    room(folder.as_ref(), announced).await?;
    let mut file = NamedTempFile::new_in(&folder).map_err(|e| Problem::internal(&e))?;
    let (mut size, mut look) = (0, 0);
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "The package didn't arrive whole").detail(e.to_string())
        })?;
        if let Some(bytes) = frame.data_ref() {
            size += bytes.len();
            if size > MAX_PACKAGE {
                return Err(Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "The package is too large"));
            }
            if size > look {
                // One that didn't say how long it is is held to the room as it arrives.
                look = size + LOOK_AGAIN;
                room(folder.as_ref(), bytes.len()).await?;
            }
            file.write_all(bytes).map_err(|e| Problem::internal(&e))?;
        }
    }
    file.flush().map_err(|e| Problem::internal(&e))?;
    Ok(file)
}

/// Whoever asks, as a module is told of them.
pub(super) fn acting(v: &Viewer) -> modules::Person {
    person(&v.account, &v.limits)
}

/// Who a module is told it acts for. `limits` holds every module's switches that are off, and the words of the features
/// that are, for the rule that keeps someone from a module: what tells one module of the person leaves only its own
/// switches.
pub fn person(account: &Account, limits: &Limits) -> modules::Person {
    let limited = !account.role.is_adult();
    let mut kinds_off = Vec::new();
    if !limits.can(Feature::Games) {
        kinds_off.push(modules::PersonKindsOff::Game);
    }
    let mut channels_off = Vec::new();
    if !limits.allows_channels(false) {
        channels_off.push(modules::PersonChannelsOff::Library);
    }
    if !limits.allows_channels(true) {
        channels_off.push(modules::PersonChannelsOff::Tuner);
    }
    modules::Person {
        id: account.id.to_string(),
        name: account.shown_name().to_owned(),
        admin: account.role == Role::Admin,
        profile: limited.then(|| account.role.word().to_owned()),
        // The server's own features aren't a module's to see: `wms_modules` takes them out of what it tells one.
        limits: limits
            .modules_off
            .iter()
            .cloned()
            .chain(limits.off.iter().filter(|f| **f != Feature::SeePlaces).map(|f| f.word().to_owned()))
            .collect(),
        limited: limits.is_limited(),
        max_age: limits.ages.map(|a| i64::from(a.age)),
        kinds_off,
        channels_off,
        sees_places: limits.can(Feature::SeePlaces).then_some(true),
    }
}

pub(super) fn ask(a: modules::Ask) -> ModuleAsk {
    ModuleAsk { means: modules::means(&a.capability), capability: a.capability, why: a.why, optional: a.optional }
}

pub(super) fn module(m: modules::Installed) -> Module {
    use modules::State;
    let state = m.state.as_ref().map(|(s, _)| match s {
        State::Stopped => ModuleState::Stopped,
        State::Starting => ModuleState::Starting,
        State::Running => ModuleState::Running,
        State::Waiting => ModuleState::Waiting,
        State::Disabled => ModuleState::Disabled,
    });
    let why = m.state.map(|(_, why)| why).filter(|w| !w.is_empty());
    Module {
        id: m.id,
        version: m.version,
        name: m.name,
        summary: m.summary,
        enabled: m.enabled,
        asks: m.asks.into_iter().map(ask).collect(),
        grants: m.grants,
        state,
        why,
        built_on: Vec::new(),
        used_by: Vec::new(),
        exports_data: m.exports_data,
    }
}

pub(crate) fn trouble(e: modules::Error) -> Problem {
    // What happened, and what to do about it.
    let told = e.told();
    match e {
        modules::Error::NotFound(_) => Problem::not_found(),
        modules::Error::Invalid(words) => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That can't be done").detail(words)
        }
        modules::Error::Package(words) => {
            let problem = Problem::new(StatusCode::BAD_REQUEST, "package", "The package can't be installed");
            problem.detail(told.unwrap_or(words))
        }
        modules::Error::Network(words) => {
            Problem::new(StatusCode::BAD_GATEWAY, "store", "The store can't be used").detail(told.unwrap_or(words))
        }
        e @ modules::Error::Needs { .. } => {
            Problem::new(StatusCode::CONFLICT, "needs_modules", "It needs other modules").detail(e.to_string())
        }
        modules::Error::Changed(words) => {
            Problem::new(StatusCode::CONFLICT, "changed", "It has changed meanwhile").detail(words)
        }
        modules::Error::Unboxed(words) => {
            Problem::new(StatusCode::CONFLICT, "unboxed", "Modules can't be kept in their box here").detail(words)
        }
        modules::Error::Damaged(words) => {
            let problem = Problem::new(StatusCode::CONFLICT, "damaged", "The module is damaged");
            problem.detail(told.unwrap_or(words))
        }
        modules::Error::Older(words) => {
            Problem::new(StatusCode::BAD_GATEWAY, "store", "The store can't be used").detail(words)
        }
        modules::Error::Needed(words) => {
            Problem::new(StatusCode::CONFLICT, "needed", "It's still needed").detail(words)
        }
        modules::Error::Risky(warnings) => {
            let words: Vec<_> = warnings.iter().map(|w| w.words.as_str()).collect();
            let problem = Problem::new(StatusCode::CONFLICT, "risky", "There's something to accept first");
            let problem = problem.detail(words.join(" "));
            warnings.iter().fold(problem, |p, w| p.wrong(format!("/accept/{}", w.risk.word()), &w.words))
        }
        other => match told {
            Some(words) => {
                tracing::error!(error = %other, "a module's files can't be used");
                Problem::new(StatusCode::INSUFFICIENT_STORAGE, "storage", "The server's disk is in the way")
                    .detail(words)
            }
            None => Problem::internal(&other),
        },
    }
}

/// A module host's problem, as this server says one.
pub(super) fn said(p: modules::ModuleProblem) -> Problem {
    let status = StatusCode::from_u16(p.status).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut problem = Problem::new(status, &p.code, &p.title);
    if let Some(seconds) = p.retry_after {
        problem = problem.retry_after(Duration::from_secs(seconds.get().into()));
    }
    if !p.fix.is_empty() {
        problem = problem.fix(p.fix);
    }
    if p.detail.is_empty() { problem } else { problem.detail(p.detail) }
}

#[cfg(test)]
mod person_tests {
    use super::*;
    use wms_core::Role as Kind;

    #[test]
    fn a_module_hears_of_places_only_for_who_may_see_them() {
        let account = |role| Account {
            id: 2,
            name: "sam".into(),
            display_name: None,
            role,
            picture: None,
            has_password: true,
            two_factor: false,
            show_username: false,
            created_at: 0,
        };
        for (role, told) in
            [(Kind::Admin, Some(true)), (Kind::Adult, Some(true)), (Kind::Kids, None), (Kind::Guest, None)]
        {
            assert_eq!(person(&account(role), &Limits::of_role(role)).sees_places, told, "{role:?}");
        }
        // Switched off, an adult is told of as before, but for that word.
        let off = Limits { off: [Feature::SeePlaces].into(), ..Limits::default() };
        let adult = person(&account(Kind::Adult), &off);
        assert_eq!((adult.sees_places, adult.limited, adult.limits.len()), (None, false, 0));
    }
}
