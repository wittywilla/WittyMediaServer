// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The modules' part of the pages: their own pages, sections, sources, commands and menu entries.

use std::{
    collections::HashMap,
    sync::{Arc, PoisonError},
};

use serde_json::json;
use witty_screens as ws;
use wms_core::{Feature, Viewer};

use crate::{Ask, BoxFuture, Screens, SourceError, SourceRequest, SourceResult, looks};

/// What a module that is on brings.
#[derive(Debug, Clone, Default)]
pub struct Brought {
    /// The module's id.
    pub module: String,
    /// Its screens files.
    pub screens: Vec<ws::ModuleUi>,
    /// Its views: each one's name and title.
    pub views: Vec<(String, String)>,
    /// Its categories.
    pub categories: Vec<String>,
}

/// The words of the features a profile is kept from.
fn kept_from(viewer: &Viewer) -> Vec<&'static str> {
    Feature::ALL.into_iter().filter(|f| !viewer.limits.can(*f)).map(Feature::word).collect()
}

/// Whether a profile is kept from a module: one of the module's categories is a feature that is off for it, as a module
/// for `games` is where games are.
pub fn kept_from_module(viewer: &Viewer, categories: &[String]) -> bool {
    kept_from(viewer).iter().any(|f| categories.iter().any(|c| c == f))
}

/// A module's step in setting the server up that is still to do.
#[derive(Debug, Clone, Default)]
pub struct SetupStep {
    /// The module's id.
    pub module: String,
    /// Its name.
    pub name: String,
    /// The step's id.
    pub id: String,
    /// What it is called.
    pub label: String,
    /// The page that goes through it.
    pub page: String,
}

/// The modules, as the pages see them.
pub trait Modules: Send + Sync {
    /// A number that changes whenever a module is turned on or off.
    fn generation(&self) -> u64;
    /// What every module that is on brings. Called on a blocking thread.
    fn brought(&self) -> Vec<Brought>;
    /// One question to a data source of a module's, `name` being the source's without the module's.
    fn items<'a>(
        &'a self,
        ask: &'a Ask,
        module: &'a str,
        name: &'a str,
        req: SourceRequest,
    ) -> BoxFuture<'a, Result<SourceResult, SourceError>>;
    /// The setup steps nobody has finished or put off.
    fn setup_steps(&self) -> BoxFuture<'_, Vec<SetupStep>>;
}

/// What the server's areas and the modules that are on bring.
pub(crate) struct InUse {
    pub set: ws::ModuleSet,
    /// The modules that are on, whatever they bring.
    pub on: Vec<String>,
}

impl std::ops::Deref for InUse {
    type Target = ws::ModuleSet;

    fn deref(&self) -> &ws::ModuleSet {
        &self.set
    }
}

/// What was made of the modules that were on at a generation.
#[derive(Default)]
pub(crate) struct Made {
    generation: u64,
    /// By the features that are off for whoever asks.
    sets: HashMap<Vec<&'static str>, Arc<InUse>>,
}

impl Screens {
    /// Lets the installed modules bring their pages. Given once: later ones are passed over.
    pub fn set_modules(&self, modules: Arc<dyn Modules>) {
        let _ = self.0.modules.set(modules);
    }

    /// Lets the installed modules' settings be drawn. Given once, as the modules are.
    pub fn set_settings(&self, settings: Arc<dyn crate::Settings>) {
        let _ = self.0.settings.set(settings);
    }

    /// What the server's areas and the modules that are on bring, for the page editor.
    pub(crate) async fn ui(&self) -> Result<Arc<InUse>, crate::Error> {
        self.ui_without(Vec::new()).await
    }

    /// The same, without the modules this person is kept from.
    pub(crate) async fn ui_for(&self, viewer: &Viewer) -> Result<Arc<InUse>, crate::Error> {
        self.ui_without(kept_from(viewer)).await
    }

    /// It is made when a page first needs it, and again once a module was turned on or off.
    async fn ui_without(&self, off: Vec<&'static str>) -> Result<Arc<InUse>, crate::Error> {
        let generation = self.0.modules.get().map_or(0, |m| m.generation());
        {
            let made = self.0.made.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(set) = made.sets.get(&off).filter(|_| made.generation == generation) {
                return Ok(set.clone());
            }
        }
        let inner = self.0.clone();
        let make = move || {
            let mut brought = inner.modules.get().map(|m| m.brought()).unwrap_or_default();
            brought.retain(|b| !b.categories.iter().any(|c| off.contains(&c.as_str())));
            let mut uis = inner.declared.clone();
            for b in &brought {
                uis.extend(b.screens.iter().filter(|ui| ui.module == b.module && b.module != crate::SERVER).cloned());
            }
            let mut set = ws::ModuleSet::new(uis).with_server_commands(inner.commands.values().cloned());
            for b in &brought {
                set = set.with_views(&b.module, b.views.iter().map(|(n, t)| (n, t)));
            }
            let set = Arc::new(InUse { set, on: brought.into_iter().map(|b| b.module).collect() });
            let mut made = inner.made.lock().unwrap_or_else(PoisonError::into_inner);
            if made.generation != generation {
                *made = Made { generation, sets: HashMap::new() };
            }
            made.sets.insert(off, set.clone());
            set
        };
        tokio::task::spawn_blocking(make).await.map_err(looks::failed)
    }

    /// The command of a module that is on, when the module itself runs it: one with an address of its own is called
    /// there by the app.
    pub async fn module_command(&self, op: &str) -> Result<bool, crate::Error> {
        Ok(self.ui().await?.command(op).is_some_and(|c| !c.module.is_empty() && c.ui_command()))
    }

    /// The module whose page this is, if it is one's.
    pub async fn page_module(&self, id: &str) -> Result<Option<String>, crate::Error> {
        if let Some(module) = crate::module_settings::module_of(id) {
            return Ok(Some(module.to_owned()));
        }
        Ok(self.ui().await?.page_module(id).map(str::to_owned))
    }

    /// The feature a module's page needs and this person is kept from: what the page's menu entry asks for
    /// (`when: {can: "games"}`). The page can't be opened by its address either. A module that is about such a feature
    /// altogether isn't in `ui`.
    pub(crate) fn kept_from(ask: &Ask, ui: &InUse, page: &str) -> Option<Feature> {
        let entries: Vec<&ws::NavItem> = ui.navigation().filter(|n| n.page == page).collect();
        let off = |n: &&ws::NavItem| n.when.as_ref().and_then(|c| needs(c, &ask.viewer.limits));
        let kept: Vec<Feature> = entries.iter().filter_map(off).collect();
        // Another entry that opens it for this person is a way in.
        (!kept.is_empty() && kept.len() == entries.len()).then(|| kept[0])
    }

    /// Puts the modules' setup steps still to do at the top of Home, for an administrator.
    pub(crate) async fn add_setup_steps(&self, ask: &Ask, page: &mut ws::Page) -> Result<(), crate::Error> {
        let Some(modules) = self.0.modules.get().filter(|_| page.kind == "home" && ask.viewer.is_admin()) else {
            return Ok(());
        };
        let steps = modules.setup_steps().await;
        if steps.is_empty() {
            return Ok(());
        }
        let ui = self.ui().await?;
        let notices: Vec<ws::Section> = steps
            .into_iter()
            .filter(|s| ui.page_module(&s.page) == Some(s.module.as_str()))
            .filter_map(|s| {
                let props = json!({
                    "tone": "info",
                    "title": format!("Finish setting up {}", s.name),
                    "text": format!("{} is ready to set up.", s.label),
                    "buttonLabel": "Set up",
                    "to": format!("/page/{}", s.page),
                    "dismissLabel": "Dismiss",
                    "dismissOp": "setup.skip",
                    "dismissParams": {"module": s.module, "step": s.id},
                });
                Some(ws::Section {
                    id: format!("module-setup-{}-{}", s.module, s.id),
                    component: "Notice".into(),
                    props: props.as_object()?.clone(),
                    ..ws::Section::default()
                })
            })
            .collect();
        for variant in &mut page.variants {
            variant.sections.splice(0..0, notices.iter().cloned());
        }
        page.sections.splice(0..0, notices);
        Ok(())
    }
}

/// The feature a condition can't do without and these limits turn off.
fn needs(c: &ws::Condition, limits: &wms_core::Limits) -> Option<Feature> {
    let own = Feature::ALL.into_iter().find(|f| f.word() == c.can && !limits.can(*f));
    own.or_else(|| c.all.iter().find_map(|c| needs(c, limits)))
}

/// The menu with the modules' entries, before Settings when it is there. One whose id is taken stays out, and so do
/// those to pages this person is kept from, an administrator's own entries included.
pub(crate) fn with_entries(mut nav: ws::Navigation, ui: &InUse, ask: &Ask) -> ws::Navigation {
    nav.items.retain(|i| i.page.is_empty() || Screens::kept_from(ask, ui, &i.page).is_none());
    for item in ui.navigation() {
        if !item.page.is_empty() && Screens::kept_from(ask, ui, &item.page).is_some() {
            continue;
        }
        if nav.items.iter().any(|i| i.id == item.id) {
            continue;
        }
        let at = nav.items.iter().position(|i| i.kind == "native" && i.screen == "settings");
        nav.items.insert(at.unwrap_or(nav.items.len()), item.clone());
    }
    nav
}
