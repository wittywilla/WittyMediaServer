// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Modules' views (docs/plans/VIEW-HOST.md): which there are, the addresses their frames load without a session, what
//! each person keeps for a module, and a module's settings.
//!
//! A view runs in a sandboxed frame with an origin of its own, so nothing it loads comes with the person's cookie. Each
//! address it is given is signed instead, and every use of one looks at the sign-in it was made in again.

use axum::{
    body::Body,
    extract::{FromRequestParts, Request, ws::WebSocketUpgrade},
    response::{IntoResponse, Response},
};
use http::{HeaderMap, HeaderValue, StatusCode, Uri, header, request::Parts};
use serde_json::{Map, Value};
use tower_http::services::ServeFile;
use witty_client_api::{BASE_PATH, Secret, types::*};
use wms_api::{Outcome, Problem};
use wms_core::Viewer;
use wms_modules::{self as modules, Pass, Use};

use super::{
    modules::{acting, said, trouble},
    problem,
};
use crate::{App, Caller};

/// The most the settings of one change may take, written out.
const MOST_SETTINGS: usize = 64 << 10;

fn bad(words: &str) -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "invalid", "That can't be done").detail(words)
}

fn view(name: String, v: witty_manifest::View) -> View {
    let feature = |f: String| serde_json::from_value(Value::String(f)).ok().filter(|f| *f != ViewFeature::Unknown);
    View {
        name,
        title: Some(v.title).filter(|t| !t.is_empty()),
        display: if v.display == "dialog" { ViewDisplay::Dialog } else { ViewDisplay::Page },
        gives: (v.gives == "folders").then_some(ViewGives::Folders),
        fallback: v.fallback.as_str().map(str::to_owned),
        features: v.features.into_iter().filter_map(feature).collect(),
    }
}

fn module_views(v: modules::Views) -> ModuleViews {
    let m = v.manifest;
    let player = |o: witty_manifest::Opens| ViewPlayer {
        view: o.view,
        media_kinds: o.media_kinds,
        stream: Some(o.stream).filter(|s| !s.is_empty()),
    };
    let reader = |o: witty_manifest::Opens| ViewReader {
        view: o.view,
        formats: o.formats.iter().map(|f| f.trim_start_matches('.').to_lowercase()).collect(),
    };
    let operation = |o: witty_doc::Op| ViewOperation {
        bytes_body: o.raw_body,
        socket: witty_hostkit::socket::is_socket(&o),
        id: o.id,
        method: o.method,
        path: o.path,
    };
    ModuleViews {
        module: m.id,
        name: m.name,
        api: m.api,
        views: m.views.into_iter().map(|(name, v)| view(name, v)).collect(),
        players: m.extends.players.into_iter().map(player).collect(),
        readers: m.extends.readers.into_iter().map(reader).collect(),
        operations: v.operations.into_iter().map(operation).collect(),
    }
}

fn sheet(s: modules::Sheet) -> Result<ModuleSettings, Problem> {
    let pages = serde_json::to_value(s.pages).map_err(|e| Problem::internal(&e))?;
    let page = Map::from_iter([("schema".to_owned(), s.schema), ("pages".to_owned(), pages)]);
    Ok(ModuleSettings { page, values: s.values.into_iter().collect(), set: s.set })
}

/// Whose settings are meant. The server's are for administrators.
fn whose(v: &Viewer, scope: ModuleSettingsScope) -> Result<Option<i64>, Problem> {
    match scope {
        ModuleSettingsScope::Person => Ok(Some(v.account.id)),
        _ if v.is_admin() => Ok(None),
        _ => Err(Problem::forbidden()),
    }
}

impl App {
    pub(super) async fn views(&self, caller: &Caller) -> Outcome<ViewList> {
        let viewer = caller.viewer()?;
        let mut all = self.running_modules()?.views(&acting(viewer)).await.map_err(trouble)?;
        all.retain(|m| !wms_screens::kept_from_module(viewer, &m.manifest.categories));
        Ok(ViewList { modules: all.into_iter().map(module_views).collect() }.into())
    }

    pub(super) fn sign_view(
        &self,
        caller: &Caller,
        module: &str,
        view: &str,
        body: ViewSignRequest,
    ) -> Outcome<SignedAddress> {
        let v = caller.viewer()?;
        let path = || body.path.clone().ok_or_else(|| bad("path says which of the module's routes."));
        let what = match body.kind {
            ViewSignKind::Files => Use::Files,
            ViewSignKind::Socket => Use::Socket(path()?),
            ViewSignKind::Media => Use::Media(path()?),
            _ => {
                let words = "This version of the server has no pictures of items to give to a view yet.";
                let title = "There's no picture to show";
                return Err(Problem::new(StatusCode::SERVICE_UNAVAILABLE, "no_pictures", title).detail(words));
            }
        };
        let made = self.modules_for(v, module)?.sign_view(module, view, v.session, &acting(v), &what).map_err(said)?;
        let url = Secret::new(format!("{BASE_PATH}/modules/{module}{}", made.path));
        Ok(SignedAddress { url, expires_at: made.expires.to_string() }.into())
    }

    pub(super) async fn module_sheet(&self, c: &Caller, id: &str, of: ModuleSettingsScope) -> Outcome<ModuleSettings> {
        let viewer = c.viewer()?;
        let account = whose(viewer, of)?;
        Ok(sheet(self.modules_for(viewer, id)?.sheet(id, account).await.map_err(said)?)?.into())
    }

    pub(super) async fn change_module_sheet(
        &self,
        caller: &Caller,
        id: &str,
        of: ModuleSettingsScope,
        change: ModuleSettingsChange,
    ) -> Outcome<ModuleSettings> {
        let viewer = caller.viewer()?;
        let account = whose(viewer, of)?;
        if serde_json::to_vec(&change.values).map_err(|e| Problem::internal(&e))?.len() > MOST_SETTINGS {
            let title = "The settings are too large";
            return Err(Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", title));
        }
        let (values, by) = (change.values.into_iter().collect(), super::store::actor(caller)?);
        Ok(sheet(self.modules_for(viewer, id)?.change_sheet(id, account, values, by).await.map_err(said)?)?.into())
    }

    /// Who an address was made for, as they are now.
    async fn holder(&self, pass: &Pass) -> Result<Viewer, Problem> {
        self.core.viewer_of(pass.session).await.map_err(problem)?.ok_or_else(Problem::signed_out)
    }

    /// `views/{view}/{signed}/{file}` of a module: one of the view's files, for its frame.
    pub(super) async fn view_file(&self, module: &str, rest: &str, request: Request) -> Result<Response, Problem> {
        let mut parts = rest.splitn(3, '/');
        let (Some(view), Some(ticket), Some(file)) = (parts.next(), parts.next(), parts.next()) else {
            return Err(Problem::not_found());
        };
        if !matches!(*request.method(), http::Method::GET | http::Method::HEAD) {
            return Err(Problem::not_found());
        }
        let modules = self.running_modules()?;
        let pass = modules.view_pass(module, ticket).map_err(said)?;
        if pass.what != Use::Files || pass.view != view {
            return Err(Problem::forbidden());
        }
        self.modules_for(&self.holder(&pass).await?, module)?;
        let (folder, images) = modules.view_folder(module, view).map_err(said)?;
        let file = if file.is_empty() { "index.html" } else { file };
        let name = plain(file).ok_or_else(Problem::not_found)?;
        let rules = rules(&authority(request.uri(), request.headers())?, module, view, ticket, &images)?;
        // A package holds no links, but what's opened is still looked at: it has to be in the view's folder.
        let inside = tokio::task::spawn_blocking(move || {
            let (root, path) = (folder.canonicalize().ok()?, folder.join(name).canonicalize().ok()?);
            (path.starts_with(&root) && path.is_file()).then_some(path)
        });
        let path = inside.await.map_err(|e| Problem::internal(&e))?.ok_or_else(Problem::not_found)?;
        let mut answer =
            ServeFile::new(path).try_call(request).await.map_err(|e| Problem::internal(&e))?.map(Body::new);
        let headers = answer.headers_mut();
        headers.insert(header::CONTENT_SECURITY_POLICY, rules);
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=3600"));
        open_to_frames(headers);
        Ok(answer)
    }

    /// A request to one of a module's routes with a signed address, made by [`sign_view`](Self::sign_view).
    pub(super) async fn signed_route(
        &self,
        module: &str,
        target: &str,
        ticket: &str,
        mut parts: Parts,
        body: Body,
    ) -> Result<Response, Problem> {
        let modules = self.running_modules()?;
        let pass = modules.view_pass(module, ticket).map_err(said)?;
        let (Use::Socket(made) | Use::Media(made)) = &pass.what else { return Err(Problem::forbidden()) };
        if made != target {
            return Err(Problem::forbidden());
        }
        let viewer = self.holder(&pass).await?;
        self.modules_for(&viewer, module)?;
        let away = self.came_from_away(&parts).await?;
        let came = modules::Came { session: Some(pass.session), away: Some(away), confirmed: false };
        if matches!(pass.what, Use::Media(_)) {
            if parts.method != http::Method::GET {
                return Err(Problem::not_found());
            }
            parts.uri = target.parse::<Uri>().map_err(|_| Problem::not_found())?;
            let request = Request::from_parts(parts, body);
            let mut answer = modules.signed_request(module, acting(&viewer), came, request).await.map_err(said)?;
            super::modules::only_data(answer.headers_mut());
            open_to_frames(answer.headers_mut());
            return Ok(answer);
        }
        let upgrade = match WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
            Ok(upgrade) => upgrade,
            Err(why) => return Ok(why.into_response()),
        };
        let opened = modules.open_socket(module, acting(&viewer), came, &pass, ticket).await.map_err(said)?;
        let (core, session) = (self.core.clone(), pass.session);
        let upgrade = witty_hostkit::socket::hold(upgrade, &witty_hostkit::socket::Limits::default());
        Ok(upgrade.on_upgrade(move |socket| async move {
            // It ends with the sign-in it was opened in, and with the server.
            tokio::select! {
                () = opened.relay(socket) => {}
                () = core.session_over(session) => {}
            }
        }))
    }
}

/// Lets a view's frame read an answer. The frame has an origin of its own, and module scripts and fonts are asked for
/// across origins; the address itself is what gives access.
fn open_to_frames(headers: &mut HeaderMap) {
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
}

/// The name of a file in a view's folder, or nothing for what may lead out of it.
fn plain(file: &str) -> Option<std::path::PathBuf> {
    let text = percent_encoding::percent_decode_str(file).decode_utf8().ok()?;
    let fits = |part: &str| !part.is_empty() && !part.starts_with('.') && !part.contains(['\\', ':', '\0']);
    text.split('/').all(fits).then(|| text.split('/').collect())
}

/// The name and port the app asked for this server by. It goes into the content rules, so it may hold nothing that
/// ends one.
fn authority(uri: &Uri, headers: &HeaderMap) -> Result<String, Problem> {
    let name = headers.get(header::HOST).and_then(|h| h.to_str().ok()).or_else(|| uri.authority().map(|a| a.as_str()));
    let fits = |n: &&str| {
        !n.is_empty()
            && n.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b':' | b'[' | b']'))
    };
    name.filter(fits).map(str::to_owned).ok_or_else(|| bad("The server's name can't be read from the request."))
}

/// What a view's page may do: load its own files, the shared scripts, and what this server signed for it.
fn rules(host: &str, module: &str, view: &str, ticket: &str, images: &[String]) -> Result<HeaderValue, Problem> {
    // `http` in a rule covers https too, and `ws` covers wss: the server may be behind a proxy that adds TLS.
    let routes = format!("{host}{BASE_PATH}/modules/{module}/");
    let own = format!("http://{routes}views/{view}/{ticket}/");
    let outside: String = images.iter().map(|o| format!(" {o}")).collect();
    let text = format!(
        "sandbox allow-scripts; default-src 'none'; script-src {own} http://{host}/api/kit/ 'wasm-unsafe-eval'; \
         style-src {own} 'unsafe-inline'; font-src {own} data:; img-src http://{routes} blob: data:{outside}; \
         media-src http://{routes} blob:; connect-src {own} ws://{routes}; worker-src {own} blob:; \
         frame-src 'none'; object-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'"
    );
    HeaderValue::from_str(&text).map_err(|e| Problem::internal(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_views_file_stays_in_its_folder() {
        assert_eq!(plain("assets/a%20b.js"), Some("assets/a b.js".into()));
        for bad in ["../x", "a/../b", "a//b", ".git", "%2e%2e/x", "a%2f..%2fb", "a\\b", "c:/x", "a%00", "%ff"] {
            assert_eq!(plain(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_name_that_would_change_the_rules_is_refused() {
        let named = |h: &'static str| {
            let headers = HeaderMap::from_iter([(header::HOST, HeaderValue::from_static(h))]);
            authority(&Uri::from_static("/"), &headers).ok()
        };
        assert_eq!(named("[::1]:9797").as_deref(), Some("[::1]:9797"));
        assert_eq!(named("a.example; script-src *"), None);
        assert_eq!(named("a b"), None);
    }
}
