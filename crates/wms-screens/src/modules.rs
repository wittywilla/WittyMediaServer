// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The modules' part of the pages: their own pages, sections, sources, commands and menu entries.

use std::sync::{Arc, PoisonError};

use serde_json::json;
use witty_screens as ws;

use crate::{Ask, BoxFuture, Screens, SourceError, SourceRequest, SourceResult, Subject, looks};

/// A button a module adds to the page of every title it is for (`extends.actions` with `on: item`).
#[derive(Debug, Clone, Default)]
pub struct ItemOffer {
    /// Its id, the module's and its own: `discs.settings`.
    pub id: String,
    /// What it says.
    pub label: String,
    /// Only an administrator gets it.
    pub admin: bool,
    /// The kinds of title it is for; empty for any.
    pub media_kinds: Vec<String>,
    /// The kinds of library it is for; empty for any.
    pub library_kinds: Vec<String>,
    /// What it does, before it is told which title.
    pub action: ws::Action,
}

impl ItemOffer {
    /// The button for this title, when it is for it and for who asks.
    fn button(&self, about: &Subject, admin: bool) -> Option<ws::ItemAction> {
        let any = |wanted: &[String], is: &[&str]| wanted.is_empty() || wanted.iter().any(|w| is.contains(&w.as_str()));
        let mut kinds = vec![about.media_kind.as_str(), about.item.kind.as_str()];
        kinds.extend(about.kinds.iter().map(String::as_str));
        if self.admin && !admin || !any(&self.media_kinds, &kinds) || !any(&self.library_kinds, &[&about.library_kind])
        {
            return None;
        }
        let mut action = self.action.clone();
        if action.kind == "navigate" {
            action.to = format!("{}?item={}", action.to, about.item.id);
        } else {
            action.item.clone_from(&about.item.id);
        }
        Some(ws::ItemAction {
            id: self.id.clone(),
            label: self.label.clone(),
            action: Some(action),
            ..ws::ItemAction::default()
        })
    }
}

/// The title with the buttons modules add to its page after its own.
pub(crate) fn with_buttons(mut about: Subject, offers: &[ItemOffer], admin: bool) -> ws::Item {
    let buttons: Vec<_> = offers.iter().filter_map(|o| o.button(&about, admin)).collect();
    about.item.actions.extend(buttons);
    about.item
}

/// What a module that is on brings.
#[derive(Debug, Clone, Default)]
pub struct Brought {
    /// The module's id.
    pub module: String,
    /// Its screens files.
    pub screens: Vec<ws::ModuleUi>,
    /// Its views: each one's name and title.
    pub views: Vec<(String, String)>,
    /// What it adds to titles' pages.
    pub actions: Vec<ItemOffer>,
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
    /// What modules add to titles' pages, by module.
    pub actions: Vec<ItemOffer>,
}

impl std::ops::Deref for InUse {
    type Target = ws::ModuleSet;

    fn deref(&self) -> &ws::ModuleSet {
        &self.set
    }
}

/// What was made of the modules that were on at a generation.
#[derive(Default)]
pub(crate) struct Made(Option<(u64, Arc<InUse>)>);

impl Screens {
    /// Lets the installed modules bring their pages. Given once: later ones are passed over.
    pub fn set_modules(&self, modules: Arc<dyn Modules>) {
        let _ = self.0.modules.set(modules);
    }

    /// What the server's areas and the modules that are on bring. It is made when a page first needs it, and again once
    /// a module was turned on or off.
    pub(crate) async fn ui(&self) -> Result<Arc<InUse>, crate::Error> {
        let generation = self.0.modules.get().map_or(0, |m| m.generation());
        if let Made(Some((at, set))) = &*self.0.made.lock().unwrap_or_else(PoisonError::into_inner)
            && *at == generation
        {
            return Ok(set.clone());
        }
        let inner = self.0.clone();
        let make = move || {
            let mut brought = inner.modules.get().map(|m| m.brought()).unwrap_or_default();
            brought.sort_by(|a, b| a.module.cmp(&b.module));
            let mut uis = inner.declared.clone();
            for b in &brought {
                uis.extend(b.screens.iter().filter(|ui| ui.module == b.module && b.module != crate::SERVER).cloned());
            }
            let mut set = ws::ModuleSet::new(uis).with_server_commands(inner.commands.values().cloned());
            for b in &brought {
                set = set.with_views(&b.module, b.views.iter().map(|(n, t)| (n, t)));
            }
            let actions = brought.iter().flat_map(|b| b.actions.clone()).collect();
            let set = Arc::new(InUse { set, on: brought.into_iter().map(|b| b.module).collect(), actions });
            *inner.made.lock().unwrap_or_else(PoisonError::into_inner) = Made(Some((generation, set.clone())));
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
        Ok(self.ui().await?.page_module(id).map(str::to_owned))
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

/// The menu with the modules' entries, before Settings when it is there. One whose id is taken stays out.
pub(crate) fn with_entries(mut nav: ws::Navigation, ui: &ws::ModuleSet) -> ws::Navigation {
    for item in ui.navigation() {
        if nav.items.iter().any(|i| i.id == item.id) {
            continue;
        }
        let at = nav.items.iter().position(|i| i.kind == "native" && i.screen == "settings");
        nav.items.insert(at.unwrap_or(nav.items.len()), item.clone());
    }
    nav
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(id: &str, action: ws::Action) -> ItemOffer {
        ItemOffer { id: id.into(), label: id.into(), action, ..ItemOffer::default() }
    }

    #[test]
    fn a_title_gets_the_buttons_that_are_for_it_and_for_who_asks() {
        let offers = [
            ItemOffer {
                media_kinds: vec!["dvd-iso".into()],
                ..offer("discs.view", ws::Action::navigate("/views/discs/names"))
            },
            ItemOffer { admin: true, ..offer("discs.forget", ws::Action::command("discs:forget", "")) },
            ItemOffer {
                library_kinds: vec!["music".into()],
                ..offer("songs.about", ws::Action::navigate("/page/songs"))
            },
        ];
        let film = |kinds: &[&str]| Subject {
            item: ws::Item {
                id: "7".into(),
                actions: vec![ws::ItemAction { id: "own".into(), ..ws::ItemAction::default() }],
                ..ws::Item::default()
            },
            library_kind: "movies".into(),
            media_kind: "film".into(),
            kinds: kinds.iter().map(|k| (*k).to_owned()).collect(),
            ..Subject::default()
        };
        let ids = |item: &ws::Item| item.actions.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
        let all = with_buttons(film(&["dvd-iso"]), &offers, true);
        assert_eq!(ids(&all), ["own", "discs.view", "discs.forget"]);
        let does = |at: usize| all.actions[at].action.clone().unwrap_or_default();
        assert_eq!(does(1).to, "/views/discs/names?item=7");
        assert_eq!((does(2).op.as_str(), does(2).item.as_str()), ("discs:forget", "7"));
        assert_eq!(ids(&with_buttons(film(&["dvd-iso"]), &offers, false)), ["own", "discs.view"]);
        assert_eq!(ids(&with_buttons(film(&[]), &offers, false)), ["own"]);
    }
}
