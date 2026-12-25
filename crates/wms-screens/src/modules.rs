// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The modules' part of the pages: their own pages, sections, sources, commands and menu entries.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, PoisonError},
};

use serde_json::json;
use witty_screens as ws;
use wms_core::{Channels, Feature, Limits, Viewer};
use wms_words::{Words, counted};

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
    /// A child's profile never gets it, such as a disc's settings.
    pub grown_ups: bool,
    /// The kinds of title it is for; empty for any.
    pub media_kinds: Vec<String>,
    /// The kinds of library it is for; empty for any.
    pub library_kinds: Vec<String>,
    /// What it does, before it is told which title.
    pub action: ws::Action,
}

impl ItemOffer {
    /// The button for this title, when it is for it and for who asks.
    fn button(&self, about: &Subject, admin: bool, child: bool) -> Option<ws::ItemAction> {
        let any = |wanted: &[String], is: &[&str]| wanted.is_empty() || wanted.iter().any(|w| is.contains(&w.as_str()));
        let mut kinds = vec![about.media_kind.as_str(), about.item.kind.as_str()];
        kinds.extend(about.kinds.iter().map(String::as_str));
        let kept = self.admin && !admin || self.grown_ups && child;
        if kept || !any(&self.media_kinds, &kinds) || !any(&self.library_kinds, &[&about.library_kind]) {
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

/// Puts the buttons modules add to a library's page above what is on it.
pub(crate) fn with_library_buttons(
    page: &mut ws::Page,
    offers: &[ItemOffer],
    (library, kind): (i64, &str),
    (admin, child): (bool, bool),
) {
    let fits = |o: &&ItemOffer| {
        (admin || !o.admin)
            && !(o.grown_ups && child)
            && (o.library_kinds.is_empty() || o.library_kinds.iter().any(|k| k == kind))
    };
    let buttons: Vec<ws::Section> = offers
        .iter()
        .filter(fits)
        .map(|o| {
            let mut props = serde_json::Map::new();
            props.insert("label".into(), o.label.clone().into());
            if o.action.kind == "navigate" {
                props.insert("to".into(), format!("{}?library={library}", o.action.to).into());
            } else {
                props.insert("op".into(), o.action.op.clone().into());
                props.insert("item".into(), library.to_string().into());
                props.insert("confirm".into(), o.action.confirm.clone().into());
            }
            let id = format!("module-{}", o.id.replace('.', "-"));
            ws::Section { id, component: "Button".into(), props, ..ws::Section::default() }
        })
        .collect();
    page.sections.splice(0..0, buttons);
}

/// The files that the readers of the modules looking after a kind of library open.
pub(crate) fn reads_of(ui: &InUse, kind: &str) -> BTreeSet<String> {
    let after = ui.looks_after.iter().filter(|(_, kinds)| kinds.iter().any(|k| k == kind));
    after.filter_map(|(module, _)| ui.reads.get(module)).flatten().cloned().collect()
}

/// Puts, above what is on a library's page, a button to the page of each module that has more for such libraries, such as
/// someone's notes in a book: a page that is about this kind of library, whatever the library is called, and one whose
/// menu entry the library stands for ([`library_stands_for_module`]). One for each module; `kept` says which pages this
/// person is kept from. `holds` is which files of [`reads_of`] this person finds in the library: a module that reads none
/// of them would show an empty page. When it isn't known, nothing is left out for it.
pub(crate) fn with_ways_to_modules(
    page: &mut ws::Page,
    ui: &InUse,
    kept: impl Fn(&str) -> bool,
    holds: Option<&BTreeSet<String>>,
    (library, kind, name): (i64, &str, &str),
) {
    let draws = ui.library_page(kind).and_then(|p| ui.page_module(&p.id));
    let mut led = BTreeSet::new();
    let leads = |entry: &&ws::NavItem| {
        let label = if entry.label.is_empty() {
            ui.page(&entry.page).map(|p| p.title.as_str())
        } else {
            Some(entry.label.as_str())
        };
        let Some(module) = ui.page_module(&entry.page).filter(|m| draws != Some(m)) else { return false };
        // A page for looking after the libraries is no more of what is in them.
        let about = entry.when.as_ref().is_some_and(|w| w.has_library == kind && w.admin != Some(true));
        let named = label.is_some_and(|l| l.to_lowercase() == name.to_lowercase());
        ui.looks_after.get(module).is_some_and(|kinds| kinds.iter().any(|k| k == kind))
            && (about || named)
            && !kept(&entry.page)
            && ui.reads.get(module).zip(holds).is_none_or(|(reads, held)| reads.iter().any(|f| held.contains(f)))
            && led.insert(module.to_owned())
    };
    let buttons: Vec<ws::Section> = ui
        .navigation()
        .filter(leads)
        .filter_map(|entry| {
            let module = ui.names.get(ui.page_module(&entry.page)?)?;
            let props = json!({
                "label": format!("More in {module}"),
                "icon": "modules",
                "variant": "secondary",
                "to": format!("/page/{}?of={library}", entry.page),
            });
            Some(ws::Section {
                id: format!("way-{}", entry.id.replace('.', "-")),
                component: "Button".into(),
                props: props.as_object()?.clone(),
                ..ws::Section::default()
            })
        })
        .collect();
    for variant in &mut page.variants {
        variant.sections.splice(0..0, buttons.iter().cloned());
    }
    page.sections.splice(0..0, buttons);
}

/// The title with the buttons modules add to its page after its own.
pub(crate) fn with_buttons(mut about: Subject, offers: &[ItemOffer], admin: bool, child: bool) -> ws::Item {
    let buttons: Vec<_> = offers.iter().filter_map(|o| o.button(&about, admin, child)).collect();
    about.item.actions.extend(buttons);
    about.item
}

/// What a module that is on brings.
#[derive(Debug, Clone, Default)]
pub struct Brought {
    /// The module's id.
    pub module: String,
    /// What it calls itself.
    pub name: String,
    /// Its screens files.
    pub screens: Vec<ws::ModuleUi>,
    /// Its views: each one's name and title.
    pub views: Vec<(String, String)>,
    /// The kinds of library it looks after, the server's own among them.
    pub library_kinds: Vec<String>,
    /// The files its readers open: their endings, in lower case and without the dot.
    pub reads: Vec<String>,
    /// What it is about: its categories, and `games` when it scans games.
    pub categories: Vec<String>,
    /// What it adds to titles' pages.
    pub actions: Vec<ItemOffer>,
    /// What it adds to libraries' pages.
    pub library_actions: Vec<ItemOffer>,
}

/// Whether a profile is kept from a module that is about `about` ([`wms_core::Limits::keeps_from`]).
pub fn kept_from_module(viewer: &Viewer, module: &str, about: &[String]) -> bool {
    viewer.limits.keeps_from(module, about)
}

/// The menu to render: the published one, or the built-in one. A television lists the libraries in its bar as a
/// computer does. Signing out stands in no bar: it is under You and in Settings.
pub(crate) fn menu_for(published: Option<ws::Navigation>, form_factor: &str) -> ws::Navigation {
    let built_in = published.is_none();
    let mut nav = published.unwrap_or_else(|| ws::Navigation::clone(&ws::catalogue::catalogue().stock_navigation));
    if built_in && form_factor == "tv" {
        nav.items.retain(|i| i.page != "libraries");
        for i in nav.items.iter_mut().filter(|i| i.kind == "libraries") {
            i.placement.insert("tv".into(), "primary".into());
        }
    }
    if form_factor != "phone" {
        nav.items.retain(|i| i.kind != "native" || i.screen != "signOut");
    }
    nav
}

/// A library and a module's page of the same name are one entry where the module draws that library: the module's,
/// where the library's stood. Where it looks after such libraries without drawing them, the library's is the one. Other
/// entries of one name stay apart: a library keeps the plain name and each module's entry says whose it is.
pub(crate) fn one_of_each(menu: &mut ws::Menu, ui: &InUse, libraries: &[ws::MenuLibrary], words: &Words) {
    // The modules' entries that stand for a library, which are named as it was.
    let mut as_libraries = BTreeSet::new();
    let mut at = 0;
    while at < menu.items.len() {
        let entry = &menu.items[at];
        let library = entry.params.get("library").filter(|_| entry.page == "library");
        let Some(library) = library.and_then(|id| libraries.iter().find(|l| l.id.to_string() == *id)) else {
            at += 1;
            continue;
        };
        let name = entry.label.to_lowercase();
        let drawn_by = ui.library_page(&library.kind).and_then(|p| ui.page_module(&p.id));
        let twin = drawn_by.and_then(|module| {
            menu.items.iter().position(|e| {
                e.page != "library" && e.label.to_lowercase() == name && ui.page_module(&e.page) == Some(module)
            })
        });
        let Some(twin) = twin else {
            at += 1;
            continue;
        };
        let mut module = menu.items[twin].clone();
        module.placement.clone_from(&menu.items[at].placement);
        module.group.clone_from(&menu.items[at].group);
        as_libraries.insert(module.id.clone());
        let gone = std::mem::replace(&mut menu.items[at], module).id;
        menu.items.remove(twin);
        if twin > at {
            at += 1;
        }
        if let Some(p) = menu.personal.as_mut() {
            p.sections.retain(|s| s.id != gone);
        }
    }
    library_stands_for_module(menu, ui, libraries, &as_libraries);
    say_whose(menu, ui, &as_libraries, words);
}

/// Takes a module's entry away where a library of the same name, of a kind the module looks after, is in the menu too.
fn library_stands_for_module(
    menu: &mut ws::Menu,
    ui: &InUse,
    libraries: &[ws::MenuLibrary],
    as_libraries: &BTreeSet<String>,
) {
    let named: Vec<(String, &str)> = menu
        .items
        .iter()
        .filter(|e| e.page == "library")
        .filter_map(|e| {
            let library = libraries.iter().find(|l| e.params.get("library") == Some(&l.id.to_string()))?;
            Some((e.label.to_lowercase(), library.kind.as_str()))
        })
        .collect();
    let mut gone = BTreeSet::new();
    menu.items.retain(|e| {
        let kinds = ui.page_module(&e.page).and_then(|m| ui.looks_after.get(m));
        let name = e.label.to_lowercase();
        let doubled = e.page != "library"
            && !as_libraries.contains(&e.id)
            && kinds.is_some_and(|k| named.iter().any(|(n, kind)| *n == name && k.iter().any(|k| k == kind)));
        if doubled {
            gone.insert(e.id.clone());
        }
        !doubled
    });
    if let Some(p) = menu.personal.as_mut() {
        p.sections.retain(|s| !gone.contains(&s.id));
    }
}

/// Adds its module's name to each module's entry whose name another entry has too.
fn say_whose(menu: &mut ws::Menu, ui: &InUse, as_libraries: &BTreeSet<String>, words: &Words) {
    let mut named: BTreeMap<String, usize> = BTreeMap::new();
    for e in &menu.items {
        *named.entry(e.label.to_lowercase()).or_default() += 1;
    }
    for e in &mut menu.items {
        if e.page == "library" || as_libraries.contains(&e.id) || named[&e.label.to_lowercase()] < 2 {
            continue;
        }
        let Some(module) = ui.page_module(&e.page).and_then(|id| ui.names.get(id)) else { continue };
        // Said in the person's language first: the two names together are in no list of words.
        words.put(&mut e.label);
        e.label = format!("{} ({module})", e.label);
        if let Some(p) = menu.personal.as_mut() {
            p.sections.iter_mut().filter(|s| s.id == e.id).for_each(|s| s.title.clone_from(&e.label));
        }
    }
}

/// Takes off a page what shows a source of a module's that whoever `ui` was made for is kept from: `all` has it, and
/// `ui` doesn't. An empty row would still say that there is something.
pub(crate) fn without_kept(page: &mut ws::Page, ui: &InUse, all: &InUse) {
    fn prune(sections: &mut Vec<ws::Section>, kept: &impl Fn(&str) -> bool) {
        sections.retain(|s| !kept(s.source_type()));
        sections.iter_mut().for_each(|s| prune(&mut s.children, kept));
    }
    let kept = |source: &str| !source.is_empty() && all.source(source).is_some() && ui.source(source).is_none();
    prune(&mut page.sections, &kept);
    page.variants.iter_mut().for_each(|v| prune(&mut v.sections, &kept));
}

/// The kinds of item these modules say they give: what their sources yield, and games for a module about games.
fn gives(brought: &[Brought]) -> BTreeSet<String> {
    let sources = brought.iter().flat_map(|b| b.screens.iter().filter(|ui| ui.module == b.module));
    let mut kinds: BTreeSet<String> = sources.flat_map(|ui| &ui.sources).flat_map(|s| s.yields.clone()).collect();
    if brought.iter().any(|b| b.categories.iter().any(|c| c == "games")) {
        kinds.insert("game".into());
    }
    kinds
}

/// The parental switches that these modules' sources, pages and worlds' menus are behind, as `<module>.<switch>`, less
/// the ones that are `off`.
fn switches_on(brought: &[Brought], off: &[String]) -> Vec<String> {
    let screens = brought.iter().flat_map(|b| b.screens.iter().filter(|ui| ui.module == b.module));
    let behind = screens.flat_map(|ui| {
        let sources = ui.sources.iter().map(|s| &s.parental);
        let entries = ui.worlds.iter().flat_map(|w| &w.menu).map(|e| &e.parental);
        sources.chain(ui.pages.iter().map(|p| &p.parental)).chain(entries).map(move |switch| (&ui.module, switch))
    });
    let named = behind.filter(|(_, switch)| !switch.is_empty()).map(|(module, switch)| format!("{module}.{switch}"));
    named.filter(|s| !off.contains(s)).collect::<BTreeSet<_>>().into_iter().collect()
}

/// Whether a module's views, and the buttons that open them, are for grown-ups alone: the dialogs of a module about
/// discs, such as a disc's settings.
pub fn views_for_grown_ups(categories: &[String]) -> bool {
    categories.iter().any(|c| c == "discs")
}

/// Whether a profile is a child's.
pub(crate) fn is_child(viewer: &Viewer) -> bool {
    viewer.account.role == wms_core::Role::Kids
}

/// Whether a profile is kept from a module's views: it is kept from the module, or the views are for grown-ups and it
/// is a child's. The module's other routes, which play a disc, are not views.
pub fn kept_from_views(viewer: &Viewer, module: &str, about: &[String]) -> bool {
    kept_from_module(viewer, module, about) || is_child(viewer) && views_for_grown_ups(about)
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
    /// What every module that is on brings, for someone with these modules' parental switches and these features off
    /// (none: all of it). Called on a blocking thread.
    fn brought(&self, off: &[String], features: &[&str]) -> Vec<Brought>;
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
#[derive(Default)]
pub(crate) struct InUse {
    pub set: ws::ModuleSet,
    /// What each module that is on calls itself, by its id.
    pub names: BTreeMap<String, String>,
    /// The kinds of library each module that is on looks after, by its id.
    pub looks_after: BTreeMap<String, Vec<String>>,
    /// The files the readers of each module that has some open, by its id.
    pub reads: BTreeMap<String, Vec<String>>,
    /// The modules that are about live TV.
    pub live_tv: BTreeSet<String>,
    /// The modules that are on, whatever they bring.
    pub on: Vec<String>,
    /// The modules' own parental switches that are on for whoever this was made for, each as `<module>.<switch>`.
    pub switches_on: Vec<String>,
    /// What modules add to titles' pages, by module.
    pub actions: Vec<ItemOffer>,
    /// The kinds of item the modules say they give.
    pub gives: BTreeSet<String>,
    /// What modules add to libraries' pages, by module.
    pub library_actions: Vec<ItemOffer>,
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
    /// By what is off for whoever asks.
    sets: HashMap<Off, Arc<InUse>>,
}

/// The most ways of having things off that are kept made. Past it they are made anew.
const MOST_SETS: usize = 32;

/// What keeps someone from modules, or from parts of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
struct Off {
    /// The features that are off.
    features: BTreeSet<Feature>,
    /// Whether channels made from the libraries are off, and those from tuners.
    channels: (bool, bool),
    /// The modules' own parental switches that are off.
    switches: Vec<String>,
}

impl Off {
    /// The same as limits, for the one rule that keeps someone from a module.
    fn limits(&self) -> Limits {
        let channels = Channels { library: !self.channels.0, tuner: !self.channels.1 };
        Limits { off: self.features.clone(), channels: Some(channels), ..Limits::default() }
    }
}

impl InUse {
    /// Whether a page is a module's that whoever this was made for is kept from: `all` has it, and this doesn't. A page
    /// of the server's own stays, also where a module brings one by its name.
    pub(crate) fn keeps_from(&self, all: &InUse, page: &str) -> bool {
        ws::catalogue::stock_page(page).is_none() && all.page_module(page).is_some() && self.page_module(page).is_none()
    }

    /// Whether a menu entry is a module's that whoever this was made for is kept from.
    fn keeps_entry(&self, all: &InUse, entry: &ws::NavItem) -> bool {
        let same = |n: &ws::NavItem| n.id == entry.id && n.kind == entry.kind && n.page == entry.page;
        all.navigation().any(same) && !self.navigation().any(same)
    }
}

/// One thing that waits for an administrator.
#[derive(Debug, Clone, Default)]
pub struct Matter {
    /// Its section's id on the page of them.
    pub id: String,
    /// A word or two for it, for the one line on Home.
    pub name: String,
    /// What its `Notice` is given.
    pub notice: serde_json::Value,
}

/// What of the server's own waits for an administrator, in the order to go through it.
pub trait Matters: std::fmt::Debug + Send + Sync {
    /// All of it. Empty with nothing left.
    fn matters(&self) -> BoxFuture<'_, Vec<Matter>>;
}

/// The page of what waits for an administrator.
pub(crate) const TO_DO: &str = "admin/to-do";

impl Screens {
    /// Lets Home and the page of what is left to do say what of the server's own waits. Given once.
    pub fn set_matters(&self, matters: Arc<dyn Matters>) {
        let _ = self.0.matters.set(matters);
    }

    /// Lets the installed modules bring their pages. Given once: later ones are passed over.
    pub fn set_modules(&self, modules: Arc<dyn Modules>) {
        let _ = self.0.modules.set(modules);
    }

    /// Lets cards play streams from outside, by addresses of this server's. Given once, as the modules are.
    pub fn set_outside_streams(&self, outside: Arc<dyn crate::OutsideStreams>) {
        let _ = self.0.outside.set(outside);
    }

    /// Lets the installed modules' settings be drawn. Given once, as the modules are.
    pub fn set_settings(&self, settings: Arc<dyn crate::Settings>) {
        let _ = self.0.settings.set(settings);
    }

    /// What the server's areas and the modules that are on bring, for the page editor.
    pub(crate) async fn ui(&self) -> Result<Arc<InUse>, crate::Error> {
        self.ui_without(Off::default()).await
    }

    /// The same, without the modules this person is kept from, and without the parts that are off for them.
    pub(crate) async fn ui_for(&self, viewer: &Viewer) -> Result<Arc<InUse>, crate::Error> {
        let limits = &viewer.limits;
        let switches = limits.modules_off.iter().cloned().collect();
        let channels = (!limits.allows_channels(false), !limits.allows_channels(true));
        self.ui_without(Off { features: limits.off.clone(), channels, switches }).await
    }

    /// Whether a theme of one of a module's worlds has this picture behind it, for a person the module is on for.
    pub async fn names_world_picture(&self, viewer: &Viewer, module: &str, file: &str) -> Result<bool, crate::Error> {
        let ui = self.ui_for(viewer).await?;
        let of = ui.set.modules().iter().filter(|u| u.module == module);
        let mut themes = of.flat_map(|u| &u.worlds).flat_map(|w| &w.themes);
        Ok(!file.is_empty() && themes.any(|t| t.background.picture == file))
    }

    /// It is made when a page first needs it, and again once a module was turned on or off.
    async fn ui_without(&self, off: Off) -> Result<Arc<InUse>, crate::Error> {
        let generation = self.0.modules.get().map_or(0, |m| m.generation());
        {
            let made = self.0.made.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(set) = made.sets.get(&off).filter(|_| made.generation == generation) {
                return Ok(set.clone());
            }
        }
        let inner = self.0.clone();
        let make = move || {
            let features: Vec<&str> = off.features.iter().map(|f| f.word()).collect();
            let mut brought = inner.modules.get().map(|m| m.brought(&off.switches, &features)).unwrap_or_default();
            let limits = off.limits();
            brought.retain(|b| !limits.keeps_from(&b.module, &b.categories));
            brought.sort_by(|a, b| a.module.cmp(&b.module));
            let mut uis = inner.declared.clone();
            for b in &brought {
                uis.extend(b.screens.iter().filter(|ui| ui.module == b.module && b.module != crate::SERVER).cloned());
            }
            let mut set = ws::ModuleSet::new(uis).with_server_commands(inner.commands.values().cloned());
            for b in &brought {
                set = set
                    .with_views(&b.module, b.views.iter().map(|(n, t)| (n, t)))
                    .with_library_kinds(&b.module, &b.library_kinds);
            }
            let actions = brought.iter().flat_map(|b| b.actions.clone()).collect();
            let gives = gives(&brought);
            let switches_on = switches_on(&brought, &off.switches);
            let library_actions = brought.iter().flat_map(|b| b.library_actions.clone()).collect();
            let names = brought.iter().map(|b| (b.module.clone(), b.name.clone())).collect();
            let looks_after = brought.iter().map(|b| (b.module.clone(), b.library_kinds.clone())).collect();
            let readers = brought.iter().filter(|b| !b.reads.is_empty());
            let reads = readers.map(|b| (b.module.clone(), b.reads.clone())).collect();
            let about_tv = brought.iter().filter(|b| b.categories.iter().any(|c| c == "tv"));
            let live_tv = about_tv.map(|b| b.module.clone()).collect();
            let on = brought.into_iter().map(|b| b.module).collect();
            let set = Arc::new(InUse {
                set,
                names,
                looks_after,
                reads,
                live_tv,
                on,
                switches_on,
                actions,
                gives,
                library_actions,
            });
            let mut made = inner.made.lock().unwrap_or_else(PoisonError::into_inner);
            if made.generation != generation {
                *made = Made { generation, sets: HashMap::new() };
            }
            if made.sets.len() >= MOST_SETS {
                made.sets.clear();
            }
            made.sets.insert(off, set.clone());
            set
        };
        tokio::task::spawn_blocking(make).await.map_err(looks::failed)
    }

    /// The kinds of item (`channel`, `recording`, `game` and so on) that the modules that are on say they give, whoever
    /// asks. It is kept until a module is turned on or off.
    pub async fn modules_give(&self) -> Result<BTreeSet<String>, crate::Error> {
        Ok(self.ui().await?.gives.clone())
    }

    /// The command of a module that is on, when the module itself runs it: one with an address of its own is called
    /// there by the app.
    pub async fn module_command(&self, op: &str) -> Result<bool, crate::Error> {
        Ok(self.ui().await?.command(op).is_some_and(|c| !c.module.is_empty() && c.ui_command()))
    }

    /// The method and address of a module's command that one of its own routes answers.
    pub async fn module_command_route(&self, op: &str) -> Result<Option<(String, String)>, crate::Error> {
        let ui = self.ui().await?;
        let routed = ui.command(op).filter(|c| !c.module.is_empty() && !c.path.is_empty());
        Ok(routed.map(|c| (c.method.clone(), c.path.clone())))
    }

    /// The module whose page this is, if it is one's.
    pub async fn page_module(&self, id: &str) -> Result<Option<String>, crate::Error> {
        if let Some(module) = crate::module_settings::module_of(id) {
            return Ok(Some(module.to_owned()));
        }
        Ok(self.ui().await?.page_module(id).map(str::to_owned))
    }

    /// The places in the app that modules add, by module: those whose page this person may open, by the rule that
    /// guards opening it. A module that is off, or has none of them, isn't there.
    pub async fn module_routes(&self, ask: &Ask) -> Result<BTreeMap<String, Vec<ws::RouteSpec>>, crate::Error> {
        let ui = self.ui_for(&ask.viewer).await?;
        let mut all: BTreeMap<String, Vec<ws::RouteSpec>> = BTreeMap::new();
        let mut asked: HashMap<&str, bool> = HashMap::new();
        for route in ui.routes() {
            let Some(module) = ui.page_module(&route.page) else { continue };
            let may = match asked.get(route.page.as_str()) {
                Some(may) => *may,
                None => {
                    let may = self.may_open(ask, &route.page).await?;
                    asked.insert(&route.page, may);
                    may
                }
            };
            if may {
                all.entry(module.to_owned()).or_default().push(route.clone());
            }
        }
        Ok(all)
    }

    /// Whether a page would be drawn for whoever asks: found, not kept from them, and its own condition holds.
    async fn may_open(&self, ask: &Ask, id: &str) -> Result<bool, crate::Error> {
        let (page, vars, source) = match self.choose(ask, id).await {
            Ok(found) => found,
            Err(
                crate::Error::NotFound
                | crate::Error::Core(wms_core::Error::FeatureOff(_) | wms_core::Error::NotAllowed(_)),
            ) => return Ok(false),
            Err(e) => return Err(e),
        };
        let Some(when) = page.when else { return Ok(true) };
        let setup = self.setup(ask, id, vars, source).await?;
        self.rendering(ask.clone(), setup, move |ctx, _| Ok(ws::evaluate(&when, ctx))).await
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

    /// What waits for an administrator: the server's own things, then the modules' setup steps.
    async fn matters(&self, ask: &Ask) -> Result<Vec<Matter>, crate::Error> {
        let mut found = match self.0.matters.get() {
            Some(server) => server.matters().await,
            None => Vec::new(),
        };
        // A module's own name is in no list of words, the server's things are.
        let words = Words::of(wms_words::chosen(self.0.core.settings().await?.ui_language, &ask.locale));
        found.iter_mut().for_each(|m| words.put(&mut m.name));
        let Some(modules) = self.0.modules.get() else { return Ok(found) };
        let steps = modules.setup_steps().await;
        if steps.is_empty() {
            return Ok(found);
        }
        let ui = self.ui().await?;
        found.extend(steps.into_iter().filter(|s| ui.page_module(&s.page) == Some(s.module.as_str())).map(|s| {
            Matter {
                id: format!("module-setup-{}-{}", s.module, s.id),
                notice: json!({
                    "tone": "info",
                    "title": format!("Finish setting up {}", s.name),
                    // What the step is for, where its name says more than the title does.
                    "text": if s.label.contains(&s.name) { "" } else { s.label.as_str() },
                    "buttonLabel": "Set up",
                    "to": format!("/page/{}", s.page),
                    "dismissLabel": "Dismiss",
                    "dismissOp": "setup.skip",
                    "dismissParams": {"module": s.module, "step": s.id},
                }),
                name: s.name,
            }
        }));
        Ok(found)
    }

    /// The page of what waits for an administrator, one notice for each thing.
    pub(crate) async fn to_do_page(&self, ask: &Ask) -> Result<ws::Page, crate::Error> {
        if !ask.viewer.is_admin() {
            return Err(crate::Error::NotFound);
        }
        let mut sections: Vec<ws::Section> = self
            .matters(ask)
            .await?
            .into_iter()
            .map(|m| ws::Section {
                id: m.id,
                component: "Notice".into(),
                props: m.notice.as_object().cloned().unwrap_or_default(),
                ..ws::Section::default()
            })
            .collect();
        if sections.is_empty() {
            let props = json!({"text": "Nothing left to do", "role": "body", "format": "plain"});
            sections.push(ws::Section {
                id: "nothing".into(),
                component: "Text".into(),
                props: props.as_object().cloned().unwrap_or_default(),
                ..ws::Section::default()
            });
        }
        Ok(ws::Page {
            id: "admin-to-do".into(),
            kind: "custom".into(),
            title: "Things to finish".into(),
            icon: "check".into(),
            description: "An administrator's screen".into(),
            sections,
            ..ws::Page::default()
        })
    }

    /// Says on an administrator's Home how many things wait for them: on the greeting's line, or on a line of its own
    /// where the page has no such line. Not where there is no comfortable
    /// way to go through them: a television and a headset.
    pub(crate) async fn add_to_do(&self, ask: &Ask, page: &mut ws::Page) -> Result<(), crate::Error> {
        if page.kind != "home" || !ask.viewer.is_admin() || matches!(ask.form_factor.as_str(), "tv" | "headset") {
            return Ok(());
        }
        let waiting = self.matters(ask).await?;
        if waiting.is_empty() {
            return Ok(());
        }
        let count = waiting.len() as u64;
        // Two steps of one module are one name.
        let mut names: Vec<String> = waiting.into_iter().map(|m| m.name).collect();
        names.dedup();
        let title = counted("{count} thing to finish", "{count} things to finish", count);
        let to = "/page/admin%2Fto-do";
        let button = json!({"label": title, "icon": "check", "variant": "secondary", "to": to});
        let button = ws::Section {
            id: "to-do".into(),
            component: "Button".into(),
            props: button.as_object().cloned().unwrap_or_default(),
            ..ws::Section::default()
        };
        let props = json!({
            "tone": "info",
            "title": title,
            "text": names.join(", "),
            "buttonLabel": "Show",
            "to": to,
        });
        let notice = ws::Section {
            id: "to-do".into(),
            component: "Notice".into(),
            props: props.as_object().cloned().unwrap_or_default(),
            ..ws::Section::default()
        };
        // The big title stays at the very top.
        let below = |sections: &[ws::Section]| sections.iter().position(|s| s.component == "Hero").map_or(0, |n| n + 1);
        for sections in std::iter::once(&mut page.sections).chain(page.variants.iter_mut().map(|v| &mut v.sections)) {
            match sections.iter_mut().find(|s| s.id == "greeting" && s.component == "Stack") {
                Some(line) => line.children.push(button.clone()),
                None => sections.insert(below(sections), notice.clone()),
            }
        }
        Ok(())
    }
}

/// The feature a condition can't do without and these limits turn off.
fn needs(c: &ws::Condition, limits: &wms_core::Limits) -> Option<Feature> {
    let own = Feature::ALL.into_iter().find(|f| f.word() == c.can && !limits.can(*f));
    own.or_else(|| c.all.iter().find_map(|c| needs(c, limits)))
}

/// The menu with the modules' entries, before Settings when it is there. One whose id is taken stays out, and so do
/// those to pages this person is kept from, an administrator's own entries included. `all` is what `ui` is for someone
/// kept from nothing.
pub(crate) fn with_entries(mut nav: ws::Navigation, ui: &InUse, all: &InUse, ask: &Ask) -> ws::Navigation {
    nav.items.retain(|i| !ui.keeps_from(all, &i.page) && !ui.keeps_entry(all, i));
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

/// Whether a kind of library is one most people open every day: films, shows and music. A bar has room for a few, and
/// the menu's and Home's rows begin with them.
pub fn opened_daily(kind: &str) -> bool {
    matches!(kind, "movies" | "shows" | "music")
}

/// Stands the entries of the modules about live TV among the libraries: after the films, shows and music, and before the
/// others. `libraries` has those first. An entry an administrator put in the menu (`placed`) stays where it was put.
pub(crate) fn live_tv_among_libraries(
    nav: &mut ws::Navigation,
    ui: &InUse,
    libraries: &[ws::MenuLibrary],
    placed: &BTreeSet<String>,
    form_factor: &str,
) {
    let Some(at) = nav.items.iter().position(|i| i.kind == "libraries") else { return };
    let live =
        |i: &ws::NavItem| !placed.contains(&i.id) && ui.page_module(&i.page).is_some_and(|m| ui.live_tv.contains(m));
    if !nav.items.iter().any(live) {
        return;
    }
    let mut place = nav.items[at].placement.clone();
    // What a list of libraries has where nothing is said, which a single library's entry hasn't.
    if !place.contains_key(form_factor) && !(form_factor == "web" && place.contains_key("desktop")) {
        place.insert(form_factor.into(), "more".into());
    }
    let (first, rest) = libraries.split_at(libraries.partition_point(|l| opened_daily(&l.kind)));
    let entry = |l: &ws::MenuLibrary| ws::NavItem {
        id: format!("lib-{}", l.id),
        kind: "library".into(),
        library: l.id,
        placement: place.clone(),
        when: nav.items[at].when.clone(),
        ..ws::NavItem::default()
    };
    let mut among: Vec<ws::NavItem> = first.iter().map(entry).collect();
    let mut tv: Vec<ws::NavItem> = nav.items.iter().filter(|i| live(i)).cloned().collect();
    tv.iter_mut().for_each(|i| i.placement.clone_from(&place));
    among.extend(tv);
    among.extend(rest.iter().map(entry));
    let after: Vec<ws::NavItem> = nav.items.split_off(at).into_iter().skip(1).filter(|i| !live(i)).collect();
    nav.items.retain(|i| !live(i));
    nav.items.extend(among);
    nav.items.extend(after);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_tv_stands_after_music_and_before_the_other_libraries() {
        let page = json!({"sdui": ws::VERSION, "module": "aerial",
            "navigation": [{"id": "aerial", "type": "page", "page": "aerial", "placement": {"desktop": "more"}}],
            "pages": [{"id": "aerial", "kind": "custom", "title": "Live TV", "sections": []}]});
        let ui = InUse {
            set: ws::ModuleSet::new(vec![serde_json::from_value(page).expect("a module's screens")]),
            live_tv: ["aerial".to_owned()].into(),
            ..InUse::default()
        };
        let library = |(id, kind): (i64, &str)| ws::MenuLibrary { id, kind: kind.into(), ..ws::MenuLibrary::default() };
        let libraries = [(1, "movies"), (3, "music"), (2, "books")].map(library);
        let stock = || {
            let mut nav = ws::Navigation::clone(&ws::catalogue::catalogue().stock_navigation);
            nav.items.extend(ui.navigation().cloned());
            nav
        };
        let ids = |nav: &ws::Navigation| nav.items.iter().map(|i| i.id.clone()).collect::<Vec<_>>().join(" ");
        let mut nav = stock();
        live_tv_among_libraries(&mut nav, &ui, &libraries, &BTreeSet::new(), "desktop");
        assert!(ids(&nav).contains("lib-1 lib-3 aerial lib-2 collections"), "{}", ids(&nav));
        assert_eq!(ids(&nav).matches("aerial").count(), 1);
        let tv = nav.items.iter().find(|i| i.id == "aerial").expect("there");
        assert_eq!(tv.placement["desktop"], "primary", "where the libraries are");
        // Where an administrator put it, it stays.
        let mut nav = stock();
        live_tv_among_libraries(&mut nav, &ui, &libraries, &["aerial".to_owned()].into(), "desktop");
        assert_eq!(ids(&nav), ids(&stock()));
    }

    fn offer(id: &str, action: ws::Action) -> ItemOffer {
        ItemOffer { id: id.into(), label: id.into(), action, ..ItemOffer::default() }
    }

    #[test]
    fn what_modules_give_is_what_they_declare() {
        let brings = |module: &str, yields: &[&str], categories: &[&str]| Brought {
            module: module.into(),
            screens: vec![
                serde_json::from_value(json!({"sdui": ws::VERSION, "module": module, "sources": [
                    {"type": format!("{module}.all"), "label": "All", "yields": yields, "cardStyle": "poster"}]}))
                .expect("a module's screens"),
            ],
            categories: categories.iter().map(|c| (*c).to_owned()).collect(),
            ..Brought::default()
        };
        assert!(gives(&[]).is_empty());
        let all = gives(&[brings("aerial", &["channel"], &["tv"]), brings("arcade", &["movie"], &["games"])]);
        assert_eq!(all.iter().map(String::as_str).collect::<Vec<_>>(), ["channel", "game", "movie"]);
    }

    #[test]
    fn a_switch_is_on_only_when_it_is_not_off() {
        let ui = json!({"sdui": ws::VERSION, "module": "aerial", "sources": [
            {"type": "aerial.now", "label": "Now", "yields": ["channel"], "parental": "live", "cardStyle": "poster"},
            {"type": "aerial.kept", "label": "Kept", "yields": ["recording"], "parental": "keep", "cardStyle": "poster"},
            {"type": "aerial.all", "label": "All", "yields": ["channel"], "cardStyle": "poster"}],
            "pages": [{"id": "aerial", "kind": "custom", "title": "Aerial", "parental": "page", "sections": []}],
            "worlds": [{"id": "sky", "title": "Sky", "icon": "tv", "home": "/page/aerial", "menu": [
                {"id": "one", "label": "One", "icon": "tv", "route": "/page/aerial", "parental": "entry"}]}]});
        let brought = Brought {
            module: "aerial".into(),
            screens: vec![serde_json::from_value(ui).expect("a module's screens")],
            ..Brought::default()
        };
        let brought = [brought];
        assert_eq!(switches_on(&brought, &[]), ["aerial.entry", "aerial.keep", "aerial.live", "aerial.page"]);
        let off = ["aerial.live".to_owned(), "aerial.entry".to_owned()];
        assert_eq!(switches_on(&brought, &off), ["aerial.keep", "aerial.page"]);
    }

    #[test]
    fn a_title_gets_the_buttons_that_are_for_it_and_for_who_asks() {
        let offers = [
            ItemOffer {
                media_kinds: vec!["dvd-iso".into()],
                grown_ups: true,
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
        let all = with_buttons(film(&["dvd-iso"]), &offers, true, false);
        assert_eq!(ids(&all), ["own", "discs.view", "discs.forget"]);
        let does = |at: usize| all.actions[at].action.clone().unwrap_or_default();
        assert_eq!(does(1).to, "/views/discs/names?item=7");
        assert_eq!((does(2).op.as_str(), does(2).item.as_str()), ("discs:forget", "7"));
        assert_eq!(ids(&with_buttons(film(&["dvd-iso"]), &offers, false, false)), ["own", "discs.view"]);
        assert_eq!(ids(&with_buttons(film(&["dvd-iso"]), &offers, false, true)), ["own"], "not for a child");
        assert_eq!(ids(&with_buttons(film(&[]), &offers, false, false)), ["own"]);

        // The same on a library's page.
        let shown = |child: bool| {
            let mut page = ws::Page::default();
            with_library_buttons(&mut page, &offers[..1], (1, "movies"), (false, child));
            page.sections.len()
        };
        assert_eq!((shown(false), shown(true)), (1, 0), "nor there for a child");
    }

    #[test]
    fn entries_of_one_name_say_which_module_they_are_from() {
        let page = |module: &str, id: &str| {
            serde_json::from_value(json!({"sdui": ws::VERSION, "module": module,
                "navigation": [{"id": id, "type": "page", "page": id}],
                "pages": [{"id": id, "kind": "custom", "title": "Shelves", "sections": []}]}))
            .expect("a module's screens")
        };
        let ui = InUse {
            set: ws::ModuleSet::new(vec![page("aerial", "aerial-shelves"), page("arcade", "arcade-shelves")]),
            names: [("aerial", "Sky Reader"), ("arcade", "Game Corner")]
                .map(|(id, name)| (id.to_owned(), name.to_owned()))
                .into(),
            looks_after: [
                ("aerial".to_owned(), vec!["music".to_owned()]),
                ("arcade".to_owned(), vec!["games".to_owned()]),
            ]
            .into(),
            reads: BTreeMap::new(),
            live_tv: BTreeSet::new(),
            on: Vec::new(),
            switches_on: Vec::new(),
            actions: Vec::new(),
            gives: BTreeSet::new(),
            library_actions: Vec::new(),
        };
        let entry = |id: &str, page: &str| ws::MenuEntry {
            id: id.into(),
            label: "Shelves".into(),
            page: page.into(),
            params: [("library".to_owned(), "1".to_owned())].into(),
            ..ws::MenuEntry::default()
        };
        let labels_with = |kind: &str, entries: Vec<ws::MenuEntry>| {
            let libraries = [ws::MenuLibrary { id: 1, name: "Shelves".into(), kind: kind.into(), count: 0 }];
            let mut menu = ws::Menu { items: entries, ..ws::Menu::default() };
            one_of_each(&mut menu, &ui, &libraries, &Words::of("en"));
            menu.items.into_iter().map(|e| e.label).collect::<Vec<_>>()
        };
        let labels = |entries| labels_with("books", entries);
        let all = vec![entry("lib-1", "library"), entry("a", "aerial-shelves"), entry("b", "arcade-shelves")];
        assert_eq!(
            labels_with("games", all.clone()),
            ["Shelves", "Shelves (Sky Reader)"],
            "the library is the one entry where the module looks after its kind"
        );
        assert_eq!(labels(all), ["Shelves", "Shelves (Sky Reader)", "Shelves (Game Corner)"]);
        assert_eq!(labels(vec![entry("a", "aerial-shelves")]), ["Shelves"], "alone, it needs no telling apart");

        // Where the library is the one entry, its page leads to the module's.
        let ways = |library: (i64, &str, &str), kept: bool| {
            let mut page = ws::Page::default();
            with_ways_to_modules(&mut page, &ui, |_| kept, None, library);
            page.sections.iter().map(|s| (s.props["label"].clone(), s.props["to"].clone())).collect::<Vec<_>>()
        };
        let way = (json!("More in Game Corner"), json!("/page/arcade-shelves?of=1"));
        assert_eq!(ways((1, "games", "shelves"), false), [way]);
        assert!(ways((1, "games", "shelves"), true).is_empty(), "not to a page this person is kept from");
        // A page that is about such libraries is led to from each of them, whatever its name; the one for administrators
        // isn't, and each module has one button.
        let entry = |id: &str, when: serde_json::Value| json!({"id": id, "type": "page", "page": id, "when": when});
        let screens = json!({"sdui": ws::VERSION, "module": "folio", "navigation": [
                entry("folio-admin", json!({"admin": true, "hasLibrary": "books"})),
                entry("folio", json!({"hasLibrary": "books"})),
                entry("folio-notes", json!({"hasLibrary": "books"}))],
            "pages": [{"id": "folio-admin", "kind": "custom", "title": "Folio", "sections": []},
                {"id": "folio", "kind": "custom", "title": "Ebooks", "sections": []},
                {"id": "folio-notes", "kind": "custom", "title": "Notes", "sections": []}]});
        let folio = InUse {
            set: ws::ModuleSet::new(vec![serde_json::from_value(screens).expect("a module's screens")]),
            names: [("folio".to_owned(), "Folio".to_owned())].into(),
            looks_after: [("folio".to_owned(), vec!["books".to_owned()])].into(),
            reads: [("folio".to_owned(), vec!["epub".to_owned()])].into(),
            ..InUse::default()
        };
        assert_eq!(reads_of(&folio, "books"), ["epub".to_owned()].into());
        assert!(reads_of(&folio, "music").is_empty());
        let led_with = |kind: &str, holds: Option<&BTreeSet<String>>| {
            let mut page = ws::Page::default();
            with_ways_to_modules(&mut page, &folio, |_| false, holds, (4, kind, "More Books"));
            page.sections.iter().map(|s| s.props["to"].clone()).collect::<Vec<_>>()
        };
        let led = |kind: &str| led_with(kind, None);
        assert_eq!(led("books"), [json!("/page/folio?of=4")]);
        assert_eq!(led_with("books", Some(&["epub".to_owned()].into())).len(), 1);
        assert!(led_with("books", Some(&BTreeSet::new())).is_empty(), "not to a page with nothing on it");
        assert!(led("music").is_empty());
        assert!(ways((1, "games", "Another"), false).is_empty() && ways((1, "books", "Shelves"), false).is_empty());
    }
}
