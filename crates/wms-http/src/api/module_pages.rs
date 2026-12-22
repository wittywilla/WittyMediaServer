// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Installed modules on the server's pages: what they bring, their data sources, their commands, their settings and
//! their setup steps.

use std::collections::BTreeMap;

use http::StatusCode;
use serde_json::{Map, Value, json};
use witty_client_api::types::CommandRequest;
use wms_api::Problem;
use wms_core::{Core, Limits, MediaKind, StepOutcome, Viewer, ratings::age_for};
use wms_modules::{Asker, Came, ModuleCommand, Modules, Reached};
use wms_screens::{
    Ask, BoxFuture, Brought, Item, ItemOffer, SetupStep, Sheet, SheetPage, SourceError, SourceRequest, SourceResult,
    kept_from_channels, kept_from_module, kept_from_views, views_for_grown_ups,
};

use crate::{
    App, Caller,
    api::{
        modules::{acting, said, trouble},
        problem,
    },
};

/// The modules, as the pages see them.
pub(crate) struct ModulePages(pub Modules, pub Core);

/// Whoever asks for a page, as the modules on it are told of them.
fn asker(ask: &Ask) -> Asker {
    let came = Came {
        session: Some(ask.viewer.session),
        away: ask.away,
        reached: ask.reached.clone().map(|(host, port)| Reached { host, port: port.into() }),
        confirmed: false,
    };
    Asker { person: acting(&ask.viewer), came, locale: ask.locale.clone() }
}

impl wms_screens::Modules for ModulePages {
    fn generation(&self) -> u64 {
        self.0.generation()
    }

    fn brought(&self) -> Vec<Brought> {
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
                screens: b.screens,
                views: b.views,
                library_kinds: b.library_kinds,
                categories: b.categories,
                actions: b.actions.into_iter().map(|o| offer(o, grown_ups)).collect(),
                library_actions: b.library_actions.into_iter().map(|o| offer(o, grown_ups)).collect(),
            }
        };
        self.0.brought().into_iter().map(one).collect()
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
            if kept_from_channels(&ask.viewer, module)
                || self.0.categories(module).is_some_and(|c| kept_from_module(&ask.viewer, &c))
            {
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
        all.filter(|(id, _, categories)| {
            !kept_from_channels(&ask.viewer, id) && !kept_from_module(&ask.viewer, categories)
        })
        .map(|(id, name, _)| (id, name))
        .collect()
    }

    fn sheet<'a>(&'a self, ask: &'a Ask, module: &'a str, own: bool) -> BoxFuture<'a, Result<Sheet, String>> {
        Box::pin(async move {
            let account = own.then_some(ask.viewer.account.id);
            let s = self.0.sheet(module, account).await.map_err(|p| p.to_string())?;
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
    // A channel that says what is on it is rated is held to what a show of that rating is.
    let rated = item.kind == "channel" && !item.content_rating.is_empty();
    media_kind(&item.kind)
        .or_else(|| rated.then(|| MediaKind::of("show")))
        .is_none_or(|kind| limits.allows_outside(kind, age_for(&item.content_rating, country), &genres))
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
        if kept_from_channels(viewer, module) {
            return Err(Problem::not_found());
        }
        match modules.categories(module) {
            Some(c) if kept_from_module(viewer, &c) => Err(Problem::not_found()),
            _ => Ok(modules),
        }
    }

    /// The modules, for someone opening or signing a view of `module`: one they are kept from isn't there.
    pub(super) fn views_for(&self, viewer: &Viewer, module: &str) -> Result<&Modules, Problem> {
        let modules = self.running_modules()?;
        if kept_from_channels(viewer, module) {
            return Err(Problem::not_found());
        }
        match modules.categories(module) {
            Some(c) if kept_from_views(viewer, &c) => Err(Problem::not_found()),
            _ => Ok(modules),
        }
    }

    /// The name a module knows a command of its by, when this person may run it.
    pub(super) async fn command_of<'a>(&self, caller: &Caller, module: &str, op: &'a str) -> Result<&'a str, Problem> {
        if !self.screens.module_command(op).await.map_err(|e| Problem::internal(&e))? {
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
        let body = ModuleCommand { screen, section, item, params: params.unwrap_or_default().into_iter().collect() };
        let locale = wms_words::chosen(self.core.ui_language(), caller.languages.as_deref().unwrap_or_default());
        let came = Came { confirmed, ..caller.came() };
        let who = Asker { person: acting(viewer), came, locale: locale.into() };
        let answer = self.modules_for(viewer, module)?.command(module, name, &who, &body).await.map_err(said)?;
        serde_json::to_value(answer).map_err(|e| Problem::internal(&e))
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
            (false, _) => json!({"go": "/"}),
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
        let schema = modules.sheet(module, account).await.map_err(said)?.schema;
        let values = wms_screens::read_back(&schema, values);
        match modules.change_sheet(module, account, values, super::store::actor(caller)?).await {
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
    use super::{Item, Limits, field, may_see};

    #[test]
    fn a_child_sees_no_channel_rated_over_their_age() {
        let ages = Some(wms_core::AgeLimit { age: 7, unrated: true });
        let limits = Limits { ages, ..Limits::default() };
        let channel = |rating: &str| Item { kind: "channel".into(), content_rating: rating.into(), ..Item::default() };
        assert!(may_see(&limits, &channel(""), Some("US")));
        assert!(may_see(&limits, &channel("TV-Y"), Some("US")));
        assert!(!may_see(&limits, &channel("TV-MA"), Some("US")));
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
