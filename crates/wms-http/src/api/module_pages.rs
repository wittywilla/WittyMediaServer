// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Installed modules on the server's pages: what they bring, their data sources, their commands, their settings and
//! their setup steps.

use std::collections::{BTreeMap, BTreeSet};

use axum::{body::Body, extract::Request};
use http::{HeaderValue, Method, StatusCode, header};
use http_body_util::{BodyExt, Limited};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Map, Value, json};
use witty_client_api::types::CommandRequest;
use witty_screens::{Action, Programme};
use wms_api::Problem;
use wms_core::{
    Core, Feature, Limits, MediaKind, StepOutcome, Viewer,
    ratings::{age_for, is_unrated},
};
use wms_modules::{Asker, Came, ModuleCommand, Modules, PartsOff, Reached, Want};
use wms_screens::{
    Ask, BoxFuture, Brought, Item, ItemOffer, SetupStep, Sheet, SheetPage, SourceError, SourceRequest, SourceResult,
    kept_from_module, kept_from_views, views_for_grown_ups,
};

use crate::{
    App, Caller,
    api::{
        module_confirm::Given,
        modules::{acting, said, trouble},
        problem,
    },
};

/// The most a module's route may answer a command with.
const MOST: usize = 1 << 20;

/// What a value put into a path keeps as it is.
const IN_PATH: AsciiSet = NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

/// The fields of an answer to a command, the only ones taken from what a route says.
const ANSWER: [&str; 8] = ["errors", "set", "replace", "refresh", "go", "close", "message", "tone"];

/// A value as text, when it is text or a number.
fn plain(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// A route's path with each `{name}` filled from the parameter of that name, which is then spent; `{item}` also from
/// the item pressed. `None` when one can't be filled.
fn filled(path: &str, item: Option<&str>, params: &mut Map<String, Value>) -> Option<String> {
    let segments = path.split('/').map(|segment| {
        let Some(name) = segment.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
            return Some(segment.to_owned());
        };
        let value = params.remove(name).as_ref().and_then(plain);
        let value = value.or_else(|| item.filter(|_| name == "item").map(str::to_owned))?;
        (!matches!(value.as_str(), "" | "." | "..")).then(|| utf8_percent_encode(&value, &IN_PATH).to_string())
    });
    Some(segments.collect::<Option<Vec<_>>>()?.join("/"))
}

/// What a route answered, as an answer to a command: its answer's fields, else that there is nothing more to say.
fn answered(value: Value) -> Value {
    let said: Map<String, Value> = match value {
        Value::Object(map) => map.into_iter().filter(|(k, _)| ANSWER.contains(&k.as_str())).collect(),
        _ => Map::new(),
    };
    if said.is_empty() { json!({"refresh": true}) } else { Value::Object(said) }
}

/// The modules, as the pages see them.
pub(crate) struct ModulePages(pub Modules, pub Core, pub wms_library::Library);

/// Whoever asks for a page, as the modules on it are told of them.
fn asker(ask: &Ask) -> Asker {
    let came = Came {
        session: Some(ask.viewer.session),
        away: ask.away,
        reached: ask.reached.clone().map(|(host, port)| Reached { host, port: port.into() }),
        confirmed: false,
        zone: ask.clock.zone.clone(),
        clock: ask.clock.hours.as_deref().and_then(crate::hours),
    };
    Asker { person: acting(&ask.viewer), came, locale: ask.locale.clone() }
}

/// The library's title an address in the app leads to, or shows a picture of.
fn title_at(address: &str) -> Option<i64> {
    let path = address.split(['?', '#']).next()?;
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let id = match parts.as_slice() {
        ["play", "disc", _, id, ..] | ["api", "v2", "items", id, ..] => id,
        ["api", "v2", "pictures", picture, ..] => picture.split('-').next()?,
        ["item" | "show" | "play" | "read" | "listen" | "photo", id, ..] => id,
        _ => return None,
    };
    id.parse().ok()
}

fn led_to(action: Option<&Action>) -> Option<i64> {
    let a = action?;
    if a.kind == "play" { a.item.parse().ok() } else { title_at(&a.to) }
}

/// The library's titles something in a list leads to: it names them, whatever kind it says it is.
fn leads_to(item: &Item) -> Vec<i64> {
    let ids = [&item.play_id, &item.next_id].into_iter().filter_map(|id| id.parse().ok());
    let places = [&item.route, &item.play_route].into_iter().filter_map(|to| title_at(to));
    let buttons = item.actions.iter().filter_map(|a| led_to(a.action.as_ref()));
    ids.chain(places).chain(buttons).chain(led_to(item.action.as_ref())).collect()
}

fn programme_leads_to(p: &Programme) -> impl Iterator<Item = i64> {
    p.actions.iter().map(|a| a.action.as_ref()).chain([p.action.as_ref()]).filter_map(led_to)
}

impl ModulePages {
    /// Takes out what leads to a title of the library's that this person may not see, and what is on a channel when it
    /// is one, and pictures of such titles. The module may have asked the host; this holds for one that didn't. A title
    /// that isn't there counts as one they may not see.
    async fn without_kept(&self, limits: &Limits, items: &mut Vec<Item>) -> Result<(), SourceError> {
        if *limits == Limits::default() {
            return Ok(());
        }
        let on = |i: &Item| i.now.iter().chain(&i.next).chain(&i.schedule).flat_map(programme_leads_to).collect();
        let mut ids: BTreeSet<i64> = BTreeSet::new();
        for i in &*items {
            ids.extend(leads_to(i));
            ids.extend::<Vec<i64>>(on(i));
            ids.extend(i.images.values().filter_map(|at| title_at(at)));
        }
        if ids.is_empty() {
            return Ok(());
        }
        let ids: Vec<i64> = ids.into_iter().collect();
        let allowed = self.2.allowed(limits, ids.clone()).await.map_err(|e| SourceError::Failed(e.to_string()))?;
        let kept: BTreeSet<i64> = ids.into_iter().zip(allowed).filter(|(_, may)| !may).map(|(id, _)| id).collect();
        items.retain(|i| !leads_to(i).iter().any(|id| kept.contains(id)));
        let shown = |p: &Programme| !programme_leads_to(p).any(|id| kept.contains(&id));
        for i in items {
            i.now = i.now.take().filter(shown);
            i.next = i.next.take().filter(shown);
            i.schedule.retain(shown);
            i.images.retain(|_, at| title_at(at).is_none_or(|id| !kept.contains(&id)));
        }
        Ok(())
    }
}

impl wms_screens::Modules for ModulePages {
    fn generation(&self) -> u64 {
        self.0.generation()
    }

    fn brought(&self, off: &[String], features: &[&str]) -> Vec<Brought> {
        let offer = |o: wms_modules::ItemOffer, grown_ups: bool| ItemOffer {
            grown_ups: grown_ups && o.action.to.starts_with("/views/"),
            id: o.id,
            label: o.label,
            admin: o.admin,
            media_kinds: o.media_kinds,
            library_kinds: o.library_kinds,
            action: o.action,
        };
        let one = |b: wms_modules::Brought| {
            let grown_ups = views_for_grown_ups(&b.categories);
            Brought {
                module: b.module,
                name: b.name,
                screens: b.screens,
                views: b.views,
                library_kinds: b.library_kinds,
                reads: b.reads,
                categories: b.categories,
                actions: b.actions.into_iter().map(|o| offer(o, grown_ups)).collect(),
                library_actions: b.library_actions.into_iter().map(|o| offer(o, grown_ups)).collect(),
            }
        };
        // As `person` says it of someone.
        let games = features.contains(&Feature::Games.word());
        let kinds_off = games.then(|| "game".to_owned()).into_iter().collect();
        self.0.brought(&PartsOff { switches: off.to_vec(), kinds_off }).into_iter().map(one).collect()
    }

    fn items<'a>(
        &'a self,
        ask: &'a Ask,
        module: &'a str,
        name: &'a str,
        req: SourceRequest,
    ) -> BoxFuture<'a, Result<SourceResult, SourceError>> {
        Box::pin(async move {
            // A section of a module this person is kept from, on another page, stays empty.
            if kept_from_module(&ask.viewer, module, &self.0.categories(module).unwrap_or_default()) {
                return Ok(SourceResult::default());
            }
            // What the page's source asks for, and the filters it follows. Its own values come first.
            let filters = req.filter.into_iter().map(|(k, v)| (k, Value::String(v)));
            let own = req.source.into_iter().filter(|(k, _)| k != "type" && k != "filterable");
            let params: BTreeMap<String, Value> = filters.chain(own).collect();
            let who = asker(ask);
            let found = self.0.source(module, name, &who, params, (req.offset, req.limit)).await;
            let found = found.map_err(|e| SourceError::Said(e.to_string()))?;
            let country = self.1.settings().await.map(|s| s.rating_country).ok();
            let sent = found.items.len();
            // One item that can't be read costs that item, not the section.
            let read: Vec<Item> = found
                .items
                .into_iter()
                .filter_map(|item| {
                    serde_json::from_value(item)
                        .inspect_err(|error| {
                            tracing::warn!(module, source = name, %error, "a module gave what isn't an item");
                        })
                        .ok()
                })
                .collect();
            if read.is_empty() && sent > 0 {
                return Err(SourceError::Said("This module answered what can't be shown.".into()));
            }
            let mut items = read;
            items.retain(|item| may_see(&ask.viewer.limits, item, country));
            self.without_kept(&ask.viewer.limits, &mut items).await?;
            items.iter_mut().for_each(|item| opens_disc_player(module, item));
            // How many there are counts the ones left out, so it isn't said once any were.
            let total = found.total.filter(|_| items.len() == sent);
            let total = total.and_then(|t| usize::try_from(t).ok()).unwrap_or(0);
            let options = found.options.into_iter().collect();
            let refresh_sec = found.refresh_sec;
            Ok(SourceResult { items, more: found.more, total, options, refresh_sec, ..SourceResult::default() })
        })
    }

    fn setup_steps(&self) -> BoxFuture<'_, Vec<SetupStep>> {
        Box::pin(async move {
            let mut steps = self.0.setup_steps().await.unwrap_or_else(|error| {
                tracing::error!(%error, "the modules' setup steps can't be read");
                Vec::new()
            });
            steps.retain(|s| s.on && !s.page.is_empty());
            if steps.is_empty() {
                return Vec::new();
            }
            let decided = self.1.module_steps().await.unwrap_or_else(|error| {
                tracing::error!(%error, "what became of the modules' setup steps can't be read");
                BTreeMap::new()
            });
            let waiting = |s: &wms_modules::DeclaredStep| {
                decided.get(&(s.module.clone(), s.step.clone())).is_none_or(|(_, version)| *version < s.version)
            };
            let one = |s: wms_modules::DeclaredStep| SetupStep {
                module: s.module,
                name: s.module_name,
                id: s.step,
                label: s.label,
                page: s.page,
            };
            steps.into_iter().filter(waiting).map(one).collect()
        })
    }
}

impl wms_screens::Settings for ModulePages {
    fn named(&self, ask: &Ask) -> Vec<(String, String)> {
        let all = self.0.named().into_iter();
        all.filter(|(id, _, about)| !kept_from_module(&ask.viewer, id, about)).map(|(id, name, _)| (id, name)).collect()
    }

    fn sheet<'a>(&'a self, ask: &'a Ask, module: &'a str, own: bool) -> BoxFuture<'a, Result<Sheet, String>> {
        Box::pin(async move {
            let account = own.then_some(ask.viewer.account.id);
            let s = self.0.sheet(module, account, &acting(&ask.viewer)).await.map_err(|p| p.to_string())?;
            let page = |p: witty_manifest::SettingsPage| SheetPage {
                id: p.id,
                title: p.title,
                notes: p.notes.into_iter().map(|n| (n.label, n.text)).collect(),
            };
            let pages = s.pages.into_iter().map(page).collect();
            Ok(Sheet { schema: s.schema, pages, values: s.values, set: s.set })
        })
    }
}

/// A link to the module's own disc player, made the item's action. The disc player is a screen of the apps', which the
/// shared table of pages doesn't list, so the renderer would take the `route` for a mistake and draw a card that can't
/// be pressed.
fn opens_disc_player(module: &str, item: &mut Item) {
    let own = item.route.strip_prefix("/play/disc/").and_then(|rest| rest.strip_prefix(module));
    if item.action.is_none() && own.is_some_and(|rest| rest.starts_with('/')) {
        item.action = Some(Action::navigate(&item.route));
    }
}

/// Which age limit an item of a module's is under, by its kind; none for what isn't a title. A kind nobody here knows
/// counts as a title.
fn media_kind(kind: &str) -> Option<MediaKind> {
    match kind {
        "person" | "channel" | "view" | "library" | "genre" | "collection" | "status" => None,
        "podcast" => Some(MediaKind::Music),
        "audiobook" => Some(MediaKind::Book),
        _ => Some(MediaKind::of(kind)),
    }
}

/// Whether this person's limits let them see what a module shows. The module was told that they have limits, and may
/// have asked the host what they allow; this holds for one that didn't.
fn may_see(limits: &Limits, item: &Item, country: Option<&str>) -> bool {
    let genres: Vec<&str> = item.genres.iter().map(String::as_str).collect();
    // A channel that says what is on it is rated is held to what a show of that rating is, and so is a collection or
    // anything else that isn't a title itself.
    let rated = !item.content_rating.is_empty();
    let age = age_for(&item.content_rating, country);
    // A rating nobody here knows isn't the same as none: a limit keeps it out.
    let unknown = age.is_none() && !is_unrated(&item.content_rating);
    media_kind(&item.kind)
        .or_else(|| rated.then(|| MediaKind::of("show")))
        .is_none_or(|kind| limits.allows_outside(kind, age, &genres) && !(unknown && limits.ages_for(kind).is_some()))
}

/// A text a command has to be given.
fn needed<'a>(params: &'a Map<String, Value>, name: &str) -> Result<&'a str, Problem> {
    params.get(name).and_then(Value::as_str).filter(|v| !v.is_empty()).ok_or_else(|| {
        Problem::new(StatusCode::BAD_REQUEST, "invalid", "That command isn't complete")
            .detail(format!("It has to say params.{name}."))
    })
}

impl App {
    fn installed(&self) -> Result<&Modules, Problem> {
        self.modules.as_ref().ok_or_else(Problem::not_found)
    }

    /// The modules, to answer this person about one of them. A module they are kept from isn't there.
    pub(super) fn modules_for(&self, viewer: &Viewer, module: &str) -> Result<&Modules, Problem> {
        let modules = self.running_modules()?;
        let about = modules.categories(module).unwrap_or_default();
        if kept_from_module(viewer, module, &about) { Err(Problem::not_found()) } else { Ok(modules) }
    }

    /// Whether a person may run a module's command, `<module>:<name>`. Asked before anything of theirs, a file they sent
    /// for it too, goes near the module.
    pub(crate) async fn may_command(&self, viewer: &Viewer, op: &str) -> Result<(), Problem> {
        let Some((module, name)) = op.split_once(':') else { return Ok(()) };
        self.may_use_module(viewer, module).await?;
        self.modules_for(viewer, module)?.may_use(module, &acting(viewer), Want::Command(name)).map_err(said)
    }

    /// The modules, for someone opening or signing a view of `module`: one they are kept from isn't there.
    pub(super) fn views_for(&self, viewer: &Viewer, module: &str) -> Result<&Modules, Problem> {
        let modules = self.running_modules()?;
        let about = modules.categories(module).unwrap_or_default();
        if kept_from_views(viewer, module, &about) { Err(Problem::not_found()) } else { Ok(modules) }
    }

    /// The name a module knows a command of its by, when this person may run it.
    pub(super) async fn command_of<'a>(&self, caller: &Caller, module: &str, op: &'a str) -> Result<&'a str, Problem> {
        // A command is answered by the module's uiCommand, or by the route it names.
        let routed = self.screens.module_command_route(op).await.map_err(|e| Problem::internal(&e))?.is_some();
        if !routed && !self.screens.module_command(op).await.map_err(|e| Problem::internal(&e))? {
            return Err(Problem::not_found().detail("There's no such command."));
        }
        self.modules_for(caller.viewer()?, module)?;
        Ok(op.split_once(':').map_or(op, |(_, name)| name))
    }

    /// Passes a module's command to it, for whoever pressed the button. `confirmed` is whether they gave their password
    /// for it just now.
    pub(crate) async fn module_command(
        &self,
        caller: &Caller,
        module: &str,
        op: &str,
        confirmed: bool,
        body: CommandRequest,
    ) -> Result<Value, Problem> {
        let viewer = caller.viewer()?;
        let name = self.command_of(caller, module, op).await?;
        let CommandRequest { screen, section, item, params } = body;
        let mut params = params.unwrap_or_default();
        self.about_library(caller, op, &mut params).await?;
        let body = ModuleCommand { screen, section, item, params: params.into_iter().collect() };
        let locale = wms_words::chosen(self.core.ui_language(), caller.languages.as_deref().unwrap_or_default());
        let came = Came { confirmed, ..caller.came() };
        let who = Asker { person: acting(viewer), came, locale: locale.into() };
        let answer = self.modules_for(viewer, module)?.command(module, name, &who, &body).await.map_err(said)?;
        serde_json::to_value(answer).map_err(|e| Problem::internal(&e))
    }

    /// Runs a command that names one of the module's routes: the route is asked as the person, by the same way as a
    /// request to it. The command's parameters fill the names in its path; the rest are its query (GET and DELETE) or
    /// its JSON body. `confirm` is the person's password, for a command or a route that asks for it.
    pub(super) async fn routed_command(
        &self,
        caller: &Caller,
        module: &str,
        op: &str,
        (method, address): (&str, &str),
        mut body: CommandRequest,
    ) -> Result<Value, Problem> {
        // Taken out first: no module gets it.
        let given = Given::taken(&mut body);
        let name = self.command_of(caller, module, op).await?;
        let reauth = self.modules_for(caller.viewer()?, module)?.command_asks_password(module, name).map_err(said)?;
        let CommandRequest { item, params, .. } = body;
        let mut params = params.unwrap_or_default();
        self.about_library(caller, op, &mut params).await?;
        let refused = |why: &str| {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
                .detail(why.to_owned())
        };
        if params.get("upload").is_some_and(|u| !u.is_null()) {
            return Err(refused("This command takes no file."));
        }
        let own = address.strip_prefix(&format!("/api/v2/modules/{module}")).ok_or_else(Problem::not_found)?;
        let path = filled(own, item.as_deref(), &mut params)
            .ok_or_else(|| refused("This command needs a parameter it wasn't given."))?;
        let method: Method = method.to_ascii_uppercase().parse().map_err(|_| Problem::not_found())?;
        let in_query = matches!(method, Method::GET | Method::DELETE);
        let mut address = path;
        if in_query && !params.is_empty() {
            let pairs = params.iter().map(|(k, v)| (k.as_str(), plain(v).unwrap_or_else(|| v.to_string())));
            let query = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish();
            address = format!("{address}?{query}");
        }
        let mut request = Request::new(Body::empty());
        if !in_query && !params.is_empty() {
            let body = serde_json::to_vec(&params).map_err(|e| Problem::internal(&e))?;
            request = Request::new(Body::from(body));
            request.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        }
        *request.method_mut() = method;
        *request.uri_mut() = address.parse::<http::Uri>().map_err(|_| Problem::not_found())?;
        let answer = self.ask_route(caller, module, request, reauth, || given).await?;
        let status = answer.status();
        let body = Limited::new(answer.into_body(), MOST).collect().await;
        let body = body.map_err(|e| Problem::internal(&e))?.to_bytes();
        let value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        if !status.is_success() {
            // The module's own refusal, with its code: the app asks for a password by it.
            let text = |key: &str| value.get(key).and_then(Value::as_str);
            let code = text("code").unwrap_or("module_failed");
            let problem = Problem::new(status, code, text("title").unwrap_or("The module couldn't do this"));
            return Err(match text("detail") {
                Some(detail) => problem.detail(detail.to_owned()),
                None => problem,
            });
        }
        Ok(answered(value))
    }

    /// The module a command of the server's is about. A page of a module's speaks for that module alone.
    async fn about<'a>(&self, body: &CommandRequest, params: &'a Map<String, Value>) -> Result<&'a str, Problem> {
        let module = needed(params, "module")?;
        let of = self.screens.page_module(&body.screen).await.map_err(|e| Problem::internal(&e))?;
        if of.is_some_and(|m| m != module) {
            return Err(Problem::forbidden().detail("A module's page can only do this for its own module."));
        }
        Ok(module)
    }

    /// Whether a command of the server's is for a module: it names one, or it comes from a module's page.
    pub(crate) async fn for_a_module(&self, body: &CommandRequest) -> Result<bool, Problem> {
        let named = body.params.as_ref().and_then(|p| p.get("module")).is_some_and(|m| !m.is_null());
        Ok(named || self.screens.page_module(&body.screen).await.map_err(|e| Problem::internal(&e))?.is_some())
    }

    /// `setup.done` and `setup.skip`: an administrator finished a module's setup step, or put it off.
    pub(crate) async fn end_setup_step(
        &self,
        caller: &Caller,
        body: &CommandRequest,
        skipped: bool,
    ) -> Result<Value, Problem> {
        if !caller.viewer()?.is_admin() {
            return Err(Problem::forbidden());
        }
        let params = body.params.clone().unwrap_or_default();
        let (module, step) = (self.about(body, &params).await?, needed(&params, "step")?);
        let steps = self.installed()?.setup_steps().await.map_err(trouble)?;
        let found =
            steps.into_iter().find(|s| s.on && s.module == module && s.step == step).ok_or_else(Problem::not_found)?;
        let outcome = if skipped { StepOutcome::Later } else { StepOutcome::Done };
        self.core.set_module_step(module, step, found.version, outcome).await.map_err(problem)?;
        let later = found.later;
        let who = caller.viewer()?.account.id;
        tracing::info!(module, step, skipped, account = who, "a module's setup step is over");
        Ok(match (skipped, later.is_empty()) {
            (false, _) => json!({"go": witty_screens::Action::navigate("/")}),
            (true, true) => json!({"refresh": true}),
            (true, false) => json!({"refresh": true, "message": later}),
        })
    }

    /// `settings.save`: values of a module's settings, the server's (administrators) or the person's own.
    pub(crate) async fn save_module_settings(&self, caller: &Caller, body: &CommandRequest) -> Result<Value, Problem> {
        let viewer = caller.viewer()?;
        let params = body.params.clone().unwrap_or_default();
        let module = self.about(body, &params).await?;
        let scope = needed(&params, "scope")?;
        let values: BTreeMap<String, Value> = match params.get("values") {
            Some(Value::Object(v)) if !v.is_empty() => v.clone().into_iter().collect(),
            _ => {
                return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "That command isn't complete")
                    .detail("It has to say params.values, by name."));
            }
        };
        let names: Vec<String> = values.keys().cloned().collect();
        let modules = self.modules_for(viewer, module)?;
        if !modules.get(module).await.map_err(trouble)?.enabled {
            return Err(Problem::not_found());
        }
        let account = match scope {
            "server" if !viewer.is_admin() => return Err(Problem::forbidden()),
            "server" => None,
            "profile" => Some(viewer.account.id),
            _ => {
                return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "That command isn't right")
                    .detail("params.scope is server or profile."));
            }
        };
        let schema = modules.sheet(module, account, &acting(viewer)).await.map_err(said)?.schema;
        let values = wms_screens::read_back(&schema, values);
        let by = super::store::actor(caller)?;
        match modules.change_sheet(module, account, values, by, &acting(viewer)).await {
            Ok(_) => Ok(json!({"refresh": true})),
            // A value the module's schema refuses is told at its field, and the form stays open.
            Err(p) => match field(&p.detail, &names) {
                Some((name, said)) => Ok(json!({"errors": {name: said}})),
                None => Err(said(p)),
            },
        }
    }
}

/// The setting a refusal is about, when it starts with its JSON Pointer (`/port: …`), and what is wrong with it.
fn field<'a>(why: &'a str, names: &[String]) -> Option<(String, &'a str)> {
    let (at, said) = why.strip_prefix('/')?.split_once(": ")?;
    let name = at.split('/').next()?.replace("~1", "/").replace("~0", "~");
    names.contains(&name).then_some((name, said))
}

#[cfg(test)]
mod tests {
    use super::{Item, Limits, field, leads_to, may_see, title_at};

    #[test]
    fn what_leads_to_a_title_is_known_by_its_address() {
        for at in ["/item/7", "/show/7?season=2", "/play/7", "/play/disc/discs/7?t=5", "/read/7/2"] {
            assert_eq!(title_at(at), Some(7), "{at}");
            assert_eq!(leads_to(&Item { route: at.into(), ..Item::default() }), [7], "{at}");
        }
        assert_eq!(title_at("/api/v2/pictures/7-poster?w=300"), Some(7));
        for at in ["", "/", "/m/echo/7", "/person/7", "/api/v2/pictures/person-7", "https://media.invalid/item/7"] {
            assert_eq!(title_at(at), None, "{at}");
        }
        assert_eq!(leads_to(&Item { next_id: "7".into(), play_id: "8".into(), ..Item::default() }), [8, 7]);
    }

    #[test]
    fn a_child_sees_no_channel_rated_over_their_age() {
        let ages = Some(wms_core::AgeLimit { age: 7, unrated: true });
        let limits = Limits { ages, ..Limits::default() };
        let channel = |rating: &str| Item { kind: "channel".into(), content_rating: rating.into(), ..Item::default() };
        assert!(may_see(&limits, &channel(""), Some("US")));
        assert!(may_see(&limits, &channel("TV-Y"), Some("US")));
        assert!(!may_see(&limits, &channel("TV-MA"), Some("US")));
        assert!(may_see(&limits, &channel("Not Rated"), Some("US")), "that is no rating");
        assert!(!may_see(&limits, &channel("Moonlight"), Some("US")), "one nobody knows");
        assert!(may_see(&Limits::default(), &channel("Moonlight"), Some("US")));
    }

    #[test]
    fn a_refused_value_is_told_at_its_field() {
        let names = ["port".to_owned(), "list".to_owned()];
        assert_eq!(field("/port: is too big", &names), Some(("port".into(), "is too big")));
        assert_eq!(field("/list/2: isn't a text", &names), Some(("list".into(), "isn't a text")));
        assert_eq!(field("/other: is too big", &names), None);
        assert_eq!(field("port isn't one of the module's settings", &names), None);
    }
}

#[cfg(test)]
mod routed {
    use super::{answered, filled};
    use serde_json::{Map, Value, json};

    #[test]
    fn a_path_takes_its_parameters_and_the_item_and_no_way_out() {
        let mut params: Map<String, Value> = [("library".to_owned(), json!(3))].into_iter().collect();
        assert_eq!(filled("/shelf/{library}/{item}", Some("a/b"), &mut params).as_deref(), Some("/shelf/3/a%2Fb"));
        assert!(params.is_empty());
        assert_eq!(filled("/shelf/{item}", Some(".."), &mut params), None);
        assert_eq!(filled("/shelf/{library}", None, &mut params), None);
    }

    #[test]
    fn only_an_answers_fields_are_taken_from_a_route() {
        assert_eq!(answered(json!({"times": 2})), json!({"refresh": true}));
        assert_eq!(answered(json!({"message": "Done", "times": 2})), json!({"message": "Done"}));
    }
}

#[cfg(test)]
mod disc_link_tests {
    use super::*;

    #[test]
    fn a_link_to_the_modules_own_disc_player_is_the_cards_action() {
        let pressed = |module: &str, route: &str| {
            let mut item = Item { route: route.to_owned(), ..Item::default() };
            opens_disc_player(module, &mut item);
            item.action.map(|a| (a.kind, a.to))
        };
        let route = "/play/disc/discs/7?mode=title&ttn=0&chapter=2";
        assert_eq!(pressed("discs", route), Some(("navigate".to_owned(), route.to_owned())));
        // Another module's player, another address and no address are left to the renderer.
        assert_eq!(pressed("disc", route), None);
        assert_eq!(pressed("discs", "/item/7"), None);
        assert_eq!(pressed("discs", ""), None);
    }
}
