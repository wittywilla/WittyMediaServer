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
use sha2::{Digest, Sha256};
use tower_http::services::ServeFile;
use witty_client_api::{BASE_PATH, Secret, types::*};
use wms_api::{Auth, Outcome, Problem, server::ScreensApi};
use wms_core::Viewer;
use wms_modules::{self as modules, BookPart, Pass, Use, Want};

use super::{
    modules::{acting, said, trouble},
    problem, reader,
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

fn module_views(v: modules::Views, can: &[String]) -> ModuleViews {
    let m = v.manifest;
    let player = |o: witty_manifest::Opens| ViewPlayer {
        view: o.view,
        media_kinds: o.media_kinds,
        open: o.open.then_some(true),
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
        can: can.to_vec(),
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

/// Changes when a person's limits or role do, so also whenever the sockets of their open views end ([`told_else`]).
fn mark(v: &Viewer) -> Result<String, Problem> {
    let told = modules::Person { name: String::new(), ..acting(v) };
    let sum = Sha256::digest(serde_json::to_vec(&(told, &v.limits)).map_err(|e| Problem::internal(&e))?);
    Ok(sum.iter().take(12).map(|b| format!("{b:02x}")).collect())
}

/// Whether modules are told something else of a person than they were, their name apart.
fn told_else(now: &modules::Person, was: &modules::Person) -> bool {
    *now != modules::Person { name: now.name.clone(), ..was.clone() }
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
        let modules = self.running_modules()?;
        let mut all = modules.views(&acting(viewer)).await.map_err(trouble)?;
        // One that is no longer on by now isn't listed: nobody can tell what it is about.
        all.retain(|m| {
            let about = modules.categories(&m.manifest.id);
            about.is_some_and(|about| !wms_screens::kept_from_views(viewer, &m.manifest.id, &about))
        });
        let can = self.running_modules()?.can().await;
        Ok(ViewList { modules: all.into_iter().map(|v| module_views(v, &can)).collect(), mark: mark(viewer)? }.into())
    }

    pub(super) async fn sign_view(
        &self,
        caller: &Caller,
        module: &str,
        view: &str,
        body: ViewSignRequest,
    ) -> Outcome<SignedAddress> {
        let v = caller.viewer()?;
        self.may_use_module(v, module).await?;
        let path = || body.path.clone().ok_or_else(|| bad("path says which of the module's routes."));
        let what = match body.kind {
            ViewSignKind::Files => Use::Files,
            ViewSignKind::Socket => Use::Socket(path()?),
            ViewSignKind::Media => Use::Media(path()?),
            ViewSignKind::Stream => {
                let path = path()?;
                let stream = modules::Modules::stream_named(&path)
                    .ok_or_else(|| bad("path is the address the module gave for its stream."))?;
                // Told as when it's played: a stream made for someone else isn't there.
                let who = modules::Watcher::Session { account: v.account.id, session: v.session };
                self.running_modules()?.transcode_for(stream, who).map_err(said)?;
                Use::Stream(stream.to_owned())
            }
            ViewSignKind::Page | ViewSignKind::Chapter | ViewSignKind::File => {
                self.book_use(v, module, view, &body).await?
            }
            ViewSignKind::Image => {
                let item = body.item.as_deref().ok_or_else(|| bad("item says whose picture."))?;
                let item = super::number(item)?;
                // Only of a title this person may see.
                self.library.item(v, item).await.map_err(super::library_problem)?;
                let role = match body.picture.unwrap_or(ViewPicture::Poster) {
                    ViewPicture::Backdrop => "backdrop",
                    ViewPicture::Logo => "logo",
                    ViewPicture::Thumbnail => "thumbnail",
                    ViewPicture::Motion => {
                        if self.library.item_motion(v, item).await.map_err(super::library_problem)?.is_none() {
                            let title = "It has no motion clip";
                            return Err(Problem::new(StatusCode::NOT_FOUND, "WM4008", title));
                        }
                        "motion"
                    }
                    _ => "poster",
                };
                Use::Picture { item, role: role.into(), width: body.width.unwrap_or(0) }
            }
            _ => return Err(bad("This server doesn't make that kind of address.")),
        };
        let made = self.views_for(v, module)?.sign_view(module, view, v.session, &acting(v), &what).map_err(said)?;
        let url = Secret::new(format!("{BASE_PATH}/modules/{module}{}", made.path));
        Ok(SignedAddress { url, expires_at: made.expires.to_string() }.into())
    }

    /// The part of a book an address is asked for, when this person may open the book and the view reads it.
    async fn book_use(&self, v: &Viewer, module: &str, view: &str, body: &ViewSignRequest) -> Result<Use, Problem> {
        let item = body.item.as_deref().ok_or_else(|| bad("item says which book."))?;
        let book = self.book(v, item).await?;
        self.reads_it(&book, module, view)?;
        let path = || body.path.as_deref().ok_or_else(|| bad("path says which page or chapter."));
        let part = match body.kind {
            ViewSignKind::Page => {
                book.takes_apart()?;
                BookPart::Page(path()?.parse().map_err(|_| bad("A page is a number, from 0."))?)
            }
            ViewSignKind::Chapter => {
                book.takes_apart()?;
                let path = path()?;
                if !reader::inside(path) {
                    return Err(bad("A chapter's path stays inside its book."));
                }
                BookPart::Chapter(path.to_owned())
            }
            _ => BookPart::File,
        };
        let item = item.parse().map_err(|_| Problem::not_found())?;
        Ok(Use::Book { item, part })
    }

    /// Only the module that reads a book is given it, and only its view that lists the format.
    fn reads_it(&self, book: &reader::Book<'_>, module: &str, view: &str) -> Result<(), Problem> {
        if book.reader.module == module
            && self.running_modules()?.reads_format(module, view, &book.format, &book.person)
        {
            return Ok(());
        }
        let why = format!("This view doesn't read .{} books", book.format);
        Err(Problem::new(StatusCode::BAD_REQUEST, "WM4019", "Not a book this view reads").detail(why))
    }

    /// `views/~book/{signed}` of a module: a page, a chapter or the file of one book, for the person it was made for,
    /// whose right to the book is looked at again.
    pub(super) async fn book_address(&self, module: &str, ticket: &str, request: Request) -> Result<Response, Problem> {
        let preflight = request.method() == http::Method::OPTIONS;
        if !preflight && !matches!(*request.method(), http::Method::GET | http::Method::HEAD) {
            return Err(Problem::not_found());
        }
        let pass = self.running_modules()?.view_pass(module, ticket).map_err(said)?;
        let Use::Book { item, part } = &pass.what else { return Err(Problem::forbidden()) };
        let viewer = self.holder(&pass).await?;
        self.may_view(&viewer, module, &pass.view).await?;
        let (parts, body) = request.into_parts();
        self.presented_by(&parts, module, &pass.view).await?;
        let request = Request::from_parts(parts, body);
        let book = self.book(&viewer, &item.to_string()).await?;
        self.reads_it(&book, module, &pass.view)?;
        let tag = request.headers().get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let mut answer = if preflight {
            let allow = [
                (header::ACCESS_CONTROL_ALLOW_METHODS, "GET, HEAD"),
                (header::ACCESS_CONTROL_ALLOW_HEADERS, "range, if-none-match"),
            ];
            (StatusCode::NO_CONTENT, allow).into_response()
        } else {
            match part {
                BookPart::Page(n) => book.page(*n, tag.as_deref()).await?,
                BookPart::Chapter(path) => book.chapter(path, tag.as_deref()).await?,
                BookPart::File => file_of(&book, request).await?,
            }
        };
        let headers = answer.headers_mut();
        open_to_frames(headers);
        let read = HeaderValue::from_static("content-range, accept-ranges, content-length, etag");
        headers.insert(header::ACCESS_CONTROL_EXPOSE_HEADERS, read);
        Ok(answer)
    }

    /// `views/~picture/{signed}` of a module: a title's picture or motion clip, for the person it was made for, whose
    /// right to the title is looked at again.
    pub(super) async fn picture_address(
        &self,
        module: &str,
        ticket: &str,
        request: Request,
    ) -> Result<Response, Problem> {
        if !matches!(*request.method(), http::Method::GET | http::Method::HEAD) {
            return Err(Problem::not_found());
        }
        let pass = self.running_modules()?.view_pass(module, ticket).map_err(said)?;
        let Use::Picture { item, role, width } = &pass.what else { return Err(Problem::forbidden()) };
        let viewer = self.holder(&pass).await?;
        self.may_view(&viewer, module, &pass.view).await?;
        let (parts, _) = request.into_parts();
        self.presented_by(&parts, module, &pass.view).await?;
        let mut caller = self.caller(&parts, Auth::Public).await?;
        let answer = if role == "motion" {
            self.motion_clip(&viewer, *item, caller.range.as_deref()).await?
        } else {
            caller.viewer = Some(viewer);
            let asked = GetPictureQuery { w: Some(*width).filter(|w| *w > 0), h: None, strict: None };
            self.get_picture(caller, format!("{item}-{role}"), asked).await?
        };
        let mut answer = answer.into_value();
        open_to_frames(answer.headers_mut());
        Ok(answer)
    }

    /// `views/~stream/{signed}/{file}` of a module: a file of the one stream it was made for, which the module started
    /// for this person. Everything that holds for the stream with a sign-in holds here too.
    pub(super) async fn stream_address(&self, module: &str, rest: &str, request: Request) -> Response {
        let (parts, _) = request.into_parts();
        let answer = async {
            let (ticket, file) = rest.split_once('/').ok_or_else(Problem::not_found)?;
            if parts.method != http::Method::GET {
                return Err(Problem::not_found());
            }
            let modules = self.running_modules()?;
            let pass = modules.view_pass(module, ticket).map_err(said)?;
            let Use::Stream(stream) = &pass.what else { return Err(Problem::forbidden()) };
            modules.streams_own(module, stream).map_err(said)?;
            let viewer = self.holder(&pass).await?;
            self.may_view(&viewer, module, &pass.view).await?;
            self.presented_by(&parts, module, &pass.view).await?;
            let home = self.caller(&parts, Auth::Public).await?.origin.home;
            self.stream_file(&viewer, home, stream, file).await
        };
        // A refusal is read by the frame too: a player tells from it whether to ask again.
        let mut answer = answer.await.unwrap_or_else(IntoResponse::into_response);
        open_to_frames(answer.headers_mut());
        answer
    }

    pub(super) async fn module_sheet(&self, c: &Caller, id: &str, of: ModuleSettingsScope) -> Outcome<ModuleSettings> {
        let viewer = c.viewer()?;
        let account = whose(viewer, of)?;
        Ok(sheet(self.modules_for(viewer, id)?.sheet(id, account, &acting(viewer)).await.map_err(said)?)?.into())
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
        Ok(sheet(
            self.modules_for(viewer, id)?.change_sheet(id, account, values, by, &acting(viewer)).await.map_err(said)?,
        )?
        .into())
    }

    /// Who an address was made for, as they are now.
    async fn holder(&self, pass: &Pass) -> Result<Viewer, Problem> {
        self.core.viewer_of(pass.session).await.map_err(problem)?.ok_or_else(Problem::signed_out)
    }

    /// Whether a person may have a view now: nothing keeps them from the module or from its views, and this one isn't
    /// turned off for them.
    async fn may_view(&self, viewer: &Viewer, module: &str, view: &str) -> Result<(), Problem> {
        self.may_use_module(viewer, module).await?;
        self.views_for(viewer, module)?.may_use(module, &acting(viewer), Want::View(view)).map_err(said)
    }

    /// A frame sends no sign-in. When a signed address comes with one all the same, that person has to be allowed the
    /// view too, so an address made for a grown-up opens nothing from a child's sign-in.
    async fn presented_by(&self, parts: &Parts, module: &str, view: &str) -> Result<(), Problem> {
        if let Ok(caller) = self.caller(parts, Auth::Public).await
            && let Some(viewer) = &caller.viewer
        {
            self.may_view(viewer, module, view).await?;
        }
        Ok(())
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
        // Looked at again for every file: the view may have been turned off since the address was made.
        let viewer = self.holder(&pass).await?;
        self.may_view(&viewer, module, view).await?;
        let (parts, body) = request.into_parts();
        self.presented_by(&parts, module, view).await?;
        let request = Request::from_parts(parts, body);
        let folder = modules.view_folder(module, view, &acting(&viewer)).map_err(said)?;
        let file = if file.is_empty() { "index.html" } else { file };
        let name = plain(file).ok_or_else(Problem::not_found)?;
        let reader = modules.is_reader(module, view);
        let images = modules.view_pictures(module, view).await.map_err(said)?;
        let rules = rules(&authority(request.uri(), request.headers())?, module, view, ticket, &images, reader)?;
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
        let (Use::Socket(made) | Use::Media(made) | Use::Image(made)) = &pass.what else {
            return Err(Problem::forbidden());
        };
        if made != target {
            return Err(Problem::forbidden());
        }
        let viewer = self.holder(&pass).await?;
        self.may_view(&viewer, module, &pass.view).await?;
        self.presented_by(&parts, module, &pass.view).await?;
        let came = self.came_signed(&parts, pass.session).await?;
        if matches!(pass.what, Use::Media(_) | Use::Image(_)) {
            if parts.method != http::Method::GET {
                return Err(Problem::not_found());
            }
            parts.uri = target.parse::<Uri>().map_err(|_| Problem::not_found())?;
            let request = Request::from_parts(parts, body);
            let who = acting(&viewer);
            let mut answer = if matches!(pass.what, Use::Image(_)) {
                modules.picture_request(module, who, came, request).await.map_err(said)?
            } else {
                modules.signed_request(module, who, came, request).await.map_err(said)?
            };
            super::modules::only_data(answer.headers_mut());
            open_to_frames(answer.headers_mut());
            return Ok(answer);
        }
        let upgrade = match WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
            Ok(upgrade) => upgrade,
            Err(why) => return Ok(why.into_response()),
        };
        let then = acting(&viewer);
        let opened = modules.open_socket(module, then.clone(), came, &pass, ticket).await.map_err(said)?;
        let (core, session) = (self.core.clone(), pass.session);
        let upgrade = witty_hostkit::socket::hold(upgrade, &witty_hostkit::socket::Limits::default());
        Ok(upgrade.on_upgrade(move |socket| async move {
            // It ends with the sign-in it was opened in, and with the server. It ends too once the person's limits or
            // role aren't what the module was told when it opened: the app sees another mark in the list of views, and
            // opens the view again, whose sockets are told the new ones.
            let changed = |v: &Viewer| told_else(&acting(v), &then);
            tokio::select! {
                () = opened.relay(socket) => {}
                () = core.session_over_or(session, changed) => {}
            }
        }))
    }
}

/// A book's file, or the ranges of it asked for. Never as a page: it comes from the server's own origin.
async fn file_of(book: &reader::Book<'_>, request: Request) -> Result<Response, Problem> {
    let path = book.files.first().ok_or_else(Problem::not_found)?;
    let mut answer = ServeFile::new(path).try_call(request).await.map_err(|e| Problem::internal(&e))?.map(Body::new);
    let kind = if book.format == "pdf" { "application/pdf" } else { "application/octet-stream" };
    let headers = answer.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    Ok(answer)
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
fn rules(
    host: &str,
    module: &str,
    view: &str,
    ticket: &str,
    images: &[String],
    reader: bool,
) -> Result<HeaderValue, Problem> {
    // `http` in a rule covers https too, and `ws` covers wss: the server may be behind a proxy that adds TLS.
    let routes = format!("{host}{BASE_PATH}/modules/{module}/");
    let own = format!("http://{routes}views/{view}/{ticket}/");
    let outside: String = images.iter().map(|o| format!(" {o}")).collect();
    // A reader fetches chapters and the file; what each address opens is in its signature.
    let books = if reader { format!(" http://{routes}views/{}/", modules::BOOKS) } else { String::new() };
    let streams = format!(" http://{routes}views/{}/", modules::STREAMS);
    let text = format!(
        "sandbox allow-scripts; default-src 'none'; script-src {own} http://{host}/api/kit/ 'wasm-unsafe-eval'; \
         style-src {own} 'unsafe-inline'; font-src {own} data:; img-src http://{routes} blob: data:{outside}; \
         media-src http://{routes} blob:; connect-src {own} ws://{routes}{books}{streams}; worker-src {own} blob:; \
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
