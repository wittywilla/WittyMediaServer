// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pages and the main menu for the apps.
//!
//! `witty-screens` renders a page for one person on one device and reads nothing itself. This crate gives it what it
//! needs: the page (a built-in one, one an administrator saved, or one an area of the server makes, such as an
//! administrator's screen), who is asking and on what, the look and colours they chose, and the answers to the page's
//! data sources, which the areas that own the data register here. It also remembers which commands each page offered
//! to each session, so a command is only run from a page that offered it to that person.
//!
//! Rendering is synchronous and holds the page in one thread, so it runs on a blocking thread. A data source is
//! asynchronous: the resolver waits for it there.

mod ask;
mod builtin;
mod episodes;
mod header;
mod look_fit;
mod looks;
mod module_settings;
mod modules;
mod offered;
mod player_settings;
mod policy;
mod resolver;
mod sample;
mod saved_looks;
mod store;
mod themes;
pub mod words;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use witty_screens as ws;
use wms_core::{Core, Viewer};
use wms_words::{Words, isolate};

pub use ask::{Ask, Jump, Kept, PersonClock, ServerCan};
pub use builtin::wish_address;
pub use looks::{InForce, LookChoice};
pub use module_settings::{Settings, Sheet, SheetPage, read_back};
pub use modules::{
    Brought, ItemOffer, Matter, Matters, Modules, SetupStep, kept_from_module, kept_from_views, opened_daily,
    views_for_grown_ups,
};
pub use policy::{LookPolicy, LookRules};
pub use resolver::OutsideStreams;
pub use store::{Listed, Listing, PageFrom, Stored, storable};
pub use themes::{MOST_OWN_THEMES, NameWarning, ThemeFile, ThemeInfo, name_warnings};
pub use ws::{Each, Facet, Item, SourceError, SourceRequest, SourceResult};

use offered::Offered;
use resolver::Bridge;

/// A future a source or page maker answers with.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Where the main menu's arrangement and stored versions are kept: no page has this ID.
pub const MENU_PAGE: &str = ":menu";
/// The flag of a library that waits for a module that isn't there or is turned off.
pub const WAITS_FOR_MODULE: &str = "waitsForModule";
/// The flag of a music library with something this person may play now.
pub const HAS_SONGS: &str = "hasSongs";
/// The flag of a library's page when what is in the library is kept off the menus: commercials.
pub const KEPT_OFF_MENUS: &str = "keptOffMenus";
/// The flag of such a library's page when nothing has been found in its folders yet.
pub const HOLDS_NOTHING: &str = "holdsNothing";
/// Where the groups people gave the menu's entries are kept: no page has this ID either.
pub const MENU_GROUPS: &str = ":menu-extras";

/// The menu's own commands are recorded under this screen.
pub const MENU: &str = "menu";

/// How long the apps may show the Top Shelf before asking again, in seconds.
const TOP_SHELF_TTL: i64 = 900;

/// How many setup previews the server draws in a minute, for everyone together: they're open to anyone.
const PREVIEWS_A_MINUTE: u32 = 60;

/// The name the server's own areas declare their sources and commands under ([`Builder::declare`]). Their sources are
/// `server.<name>`; their commands are bare, like the catalogue's.
pub const SERVER: &str = "server";

/// Answers some of the catalogue's data sources (its `type`s) for one person.
pub trait Source: Send + Sync {
    /// The source types it answers.
    fn types(&self) -> &[&'static str];
    /// Whether its rows are the server's own words, which are said in the language of whoever asks: a list of settings
    /// is, a list of films isn't. Names in such words are marked with `wms_words::isolate`.
    fn own_words(&self) -> bool {
        false
    }
    /// One question. The person's limits apply: whatever it answers is shown.
    fn items<'a>(&'a self, ask: &'a Ask, req: SourceRequest) -> BoxFuture<'a, Result<SourceResult, SourceError>>;
}

/// What a title's page is about, and the other questions only the library answers.
pub trait Titles: Send + Sync {
    /// The title (or show, collection, person or album) the page's params name.
    fn subject<'a>(&'a self, ask: &'a Ask) -> BoxFuture<'a, Result<Subject, SourceError>>;
    /// A show's seasons.
    fn seasons<'a>(&'a self, ask: &'a Ask, show: String) -> BoxFuture<'a, Result<Vec<Item>, SourceError>>;
    /// The choices of each filter for a library.
    fn facets<'a>(
        &'a self,
        ask: &'a Ask,
        library: String,
        fields: Vec<String>,
    ) -> BoxFuture<'a, Result<Vec<Facet>, SourceError>>;
    /// What a section is repeated over that only the library knows: lists, the groups of a search's results, the parts of
    /// a person's work, a library's book series and authors. `kinds` narrows to some of them, `limit` is the most.
    fn each<'a>(
        &'a self,
        ask: &'a Ask,
        over: String,
        kinds: Vec<String>,
        limit: usize,
    ) -> BoxFuture<'a, Result<Vec<ws::Each>, SourceError>>;
    /// Which of the conditions' flags that only the library knows hold for this person on this page: `scanning`, and on
    /// the search page `hasRecentSearches`.
    fn flags<'a>(&'a self, _ask: &'a Ask, _page: &'a str) -> BoxFuture<'a, Vec<&'static str>> {
        Box::pin(async { Vec::new() })
    }
    /// The libraries that are kept off the menus: commercials, unless the owner shows them with the rest.
    fn off_the_menus<'a>(&'a self, _ask: &'a Ask) -> BoxFuture<'a, Vec<i64>> {
        Box::pin(async { Vec::new() })
    }
    /// Which of these file endings the titles this person sees in a library have. Nothing when it can't be told.
    fn file_endings<'a>(
        &'a self,
        _ask: &'a Ask,
        _library: i64,
        _of: std::collections::BTreeSet<String>,
    ) -> BoxFuture<'a, Option<std::collections::BTreeSet<String>>> {
        Box::pin(async { None })
    }
    /// What an empty library's page says while it isn't known that nothing is in it, and whether a scan is under way.
    fn not_yet<'a>(&'a self, _ask: &'a Ask, _library: i64) -> BoxFuture<'a, Option<(String, bool)>> {
        Box::pin(async { None })
    }
}

/// The title a detail page is about, and what chooses its page.
#[derive(Debug, Clone, Default)]
pub struct Subject {
    /// What the page shows of it.
    pub item: Item,
    /// Its library's number.
    pub library: i64,
    /// Its library's kind, in the catalogue's words (movies, shows…).
    pub library_kind: String,
    /// Its own kind (film, episode, album…).
    pub media_kind: String,
    /// The other words a module may know its kind by, such as `dvd-iso`.
    pub kinds: Vec<String>,
}

/// Makes the pages of one area of the server whose ids start with its prefix, such as `admin/`.
pub trait Pages: Send + Sync {
    /// The start of its pages' ids.
    fn prefix(&self) -> &str;
    /// The page, or None when there's no such page or it isn't for this person.
    fn page<'a>(&'a self, ask: &'a Ask, id: &'a str) -> BoxFuture<'a, Result<Option<ws::Page>, Error>>;
}

/// Why there's no page.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// No such page, or not one this person may see.
    #[error("not found")]
    NotFound,
    /// The core refused or failed.
    #[error(transparent)]
    Core(#[from] wms_core::Error),
    /// Rendering failed.
    #[error("{0}")]
    Failed(String),
    /// What someone sent isn't right: each wrong field as a JSON Pointer, and what's wrong with it.
    #[error("what was sent isn't right")]
    Invalid(Vec<(String, String)>),
    /// Asked to start at a letter in a list that isn't in order of name.
    #[error("You can jump to a letter only when the list is in order of name.")]
    NotByName,
    /// Too many asked at once: try again after this long.
    #[error("too many at once")]
    Busy(Duration),
}

/// A rendered page or menu: its JSON and its entity tag.
#[derive(Debug, Clone)]
pub struct Rendered {
    /// The document.
    pub json: Vec<u8>,
    /// Its entity tag, the same for the same document in the same language.
    pub etag: String,
    /// The language its words are in.
    pub language: &'static str,
}

/// The pages and the menu.
#[derive(Clone)]
pub struct Screens(Arc<Inner>);

struct Inner {
    core: Core,
    sources: HashMap<&'static str, Arc<dyn Source>>,
    titles: Option<Arc<dyn Titles>>,
    pages: Vec<Arc<dyn Pages>>,
    /// The themes people added, worked out.
    memo: ws::themes::ThemeMemo,
    /// What the server's own areas declared.
    declared: Vec<ws::ModuleUi>,
    /// The installed modules, once the server gives them.
    modules: OnceLock<Arc<dyn Modules>>,
    /// What of the server's own waits for an administrator.
    matters: OnceLock<Arc<dyn Matters>>,
    /// Makes this server's addresses of streams outside it.
    outside: OnceLock<Arc<dyn OutsideStreams>>,
    /// What the modules' settings pages are drawn from, once the modules are there.
    settings: OnceLock<Arc<dyn Settings>>,
    /// What the areas and the modules that are on bring, once a page needed it.
    made: Mutex<modules::Made>,
    /// The server's own commands areas declared, besides the catalogue's.
    commands: HashMap<String, ws::catalogue::CommandSpec>,
    offered: Offered,
    /// When the current minute of previews began, and how many it drew.
    previews: Mutex<(Option<Instant>, u32)>,
}

/// Puts the screens together: each area registers what it answers.
pub struct Builder {
    core: Core,
    sources: HashMap<&'static str, Arc<dyn Source>>,
    titles: Option<Arc<dyn Titles>>,
    pages: Vec<Arc<dyn Pages>>,
    declared: Vec<ws::ModuleUi>,
}

impl Builder {
    /// Answers its source types. A later source for the same type replaces an earlier one.
    #[must_use]
    pub fn source(mut self, source: Arc<dyn Source>) -> Self {
        for t in source.types() {
            self.sources.insert(t, source.clone());
        }
        self
    }

    /// Answers what titles' pages are about.
    #[must_use]
    pub fn titles(mut self, titles: Arc<dyn Titles>) -> Self {
        self.titles = Some(titles);
        self
    }

    /// Makes the pages whose ids start with its prefix.
    #[must_use]
    pub fn pages(mut self, pages: Arc<dyn Pages>) -> Self {
        self.pages.push(pages);
        self
    }

    /// Declares the data sources and commands an area's pages name, the way a module's screens file does, so that a
    /// page can use them, the renderer knows to ask for them and `runCommand` knows the commands. The server's own
    /// areas declare under [`SERVER`]: sources `server.<name>`, and bare commands that aren't the catalogue's.
    #[must_use]
    pub fn declare(mut self, ui: ws::ModuleUi) -> Self {
        self.declared.push(ui);
        self
    }

    /// The screens.
    pub fn build(mut self) -> Screens {
        self.declared.push(module_settings::declaration());
        self.declared.push(builtin::declaration());
        // The catalogue is read on first use, not here: a server nobody asks for a page keeps its memory.
        let commands = server_commands(&self.declared);
        Screens(Arc::new(Inner {
            core: self.core,
            sources: self.sources,
            titles: self.titles,
            pages: self.pages,
            memo: ws::themes::ThemeMemo::new(),
            declared: self.declared,
            modules: OnceLock::new(),
            matters: OnceLock::new(),
            outside: OnceLock::new(),
            settings: OnceLock::new(),
            made: Mutex::default(),
            commands,
            offered: Offered::default(),
            previews: Mutex::new((None, 0)),
        }))
    }
}

impl std::fmt::Debug for Screens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut sources: Vec<&str> = self.0.sources.keys().copied().collect();
        sources.sort_unstable();
        f.debug_struct("Screens")
            .field("sources", &sources)
            .field("titles", &self.0.titles.is_some())
            .finish_non_exhaustive()
    }
}

/// What a page is rendered with besides who asks.
struct Setup {
    /// What the server's areas and the modules bring.
    ui: Arc<modules::InUse>,
    vars: BTreeMap<String, String>,
    personal: Option<ws::Personal>,
    source: &'static str,
    looks: InForce,
    /// The look of live TV the theme suggests.
    tv_theme: String,
    /// Whether confirming with the password takes a code too.
    second_factor: bool,
    /// The colours of each module's pages, by module.
    scopes: BTreeMap<String, BTreeMap<String, String>>,
    /// The conditions' flags that hold.
    flags: Vec<&'static str>,
}

impl Screens {
    /// Starts putting them together.
    pub fn builder(core: Core) -> Builder {
        Builder { core, sources: HashMap::new(), titles: None, pages: Vec::new(), declared: Vec::new() }
    }

    /// A page for this person on this device.
    pub async fn page(&self, ask: Ask, id: &str) -> Result<Rendered, Error> {
        let session = ask.viewer.session;
        let can = can(&ask);
        let (mut page, vars, source) = self.choose(&ask, id).await?;
        self.add_to_do(&ask, &mut page).await?;
        let (doc, language) = self.document(ask, id, page, vars, source).await?;
        let json = serde_json::to_value(&doc).map_err(looks::failed)?;
        self.0.offered.record(session, id, can, &json);
        Ok(Rendered { json: serde_json::to_vec(&json).map_err(looks::failed)?, etag: doc.meta.etag, language })
    }

    /// One section of a page as it is now, or with an `offset` the items from there on: what a section's `live.url` and
    /// `more.url` answer.
    pub async fn section(
        &self,
        mut ask: Ask,
        id: &str,
        node: &str,
        offset: usize,
        season: &str,
    ) -> Result<Vec<u8>, Error> {
        let session = ask.viewer.session;
        let (mut page, vars, source) = self.choose(&ask, id).await?;
        // A section's address names the page itself, and the app may have opened it as the page of its kind.
        let mut screens = vec![id.to_owned()];
        if matches!(page.kind.as_str(), "library" | "detail") && page.kind != id {
            screens.push(page.kind.clone());
        }
        if ask.capabilities.is_empty()
            && ask.native_views.is_empty()
            && let Some(can) = screens.iter().find_map(|s| self.0.offered.can(session, s))
        {
            (ask.capabilities, ask.native_views) = (can.capabilities, can.native_views);
        }
        self.lay_out_episodes(&ask, vars.get("show"), &mut page).await?;
        let setup = self.setup(&ask, id, vars, source).await?;
        fit(&mut page, &ask, &setup);
        let (node, season) = (node.to_owned(), season.to_owned());
        let jump = ask.kept.jump();
        let (items, jumped) = self
            .rendering(ask, setup, move |ctx, words| {
                words::page_texts(&mut page, &mut |s| words.put(s));
                let mut offset = offset;
                if let Some(jump) = &jump {
                    // Drawn once from anywhere but the start, for its source to look the letter up.
                    ws::render_section(&page, &node, 1, &season, ctx).map_err(render_error)?;
                    offset = jump.offset().ok_or(Error::NotByName)?;
                }
                let mut items = ws::render_section(&page, &node, offset, &season, ctx).map_err(render_error)?;
                if component_of(&page, &node) == Some(header::COMPONENT) {
                    header::time_left(&mut items.props, ctx.resolver);
                }
                if !words.is_english() {
                    // What the renderer wrote into them itself, as on the page they belong to.
                    let mut held = ws::Document::default();
                    held.root.component = component_of(&page, &node).unwrap_or_default().to_owned();
                    held.root.props = std::mem::take(&mut items.props);
                    held.root.children = std::mem::take(&mut items.items);
                    words::rendered_texts(&mut held, &page, &mut |s| words.put(s));
                    items.props = held.root.props;
                    items.items = held.root.children;
                }
                Ok((items, jump.map(|_| offset)))
            })
            .await?;
        let mut json = serde_json::to_value(&items).map_err(looks::failed)?;
        if let Some(offset) = jumped {
            // These take the place of what the app has, and it asks for what is before them from here.
            json["replace"] = true.into();
            json["cursor"] = offset.into();
        }
        // The section's buttons, and its items', are the page's too.
        for screen in &screens {
            self.0.offered.add(session, screen, &json);
        }
        serde_json::to_vec(&json).map_err(looks::failed)
    }

    /// The main menu for this person on this device.
    pub async fn menu(&self, ask: Ask) -> Result<Rendered, Error> {
        let session = ask.viewer.session;
        let can = can(&ask);
        let nav = self.published_menu().await?;
        let (json, etag, language) = self.render_menu(ask, nav).await?;
        self.0.offered.record(session, MENU, can, &json);
        Ok(Rendered { json: serde_json::to_vec(&json).map_err(looks::failed)?, etag, language })
    }

    /// The draft of a stored page (or the menu), else the version in use, as the administrator asking would see it.
    /// Nothing it offers can be run.
    pub async fn preview_draft(&self, ask: Ask, page: &str) -> Result<Rendered, Error> {
        let stored = self.stored(&ask.viewer, page).await?;
        let doc = stored.draft.or(stored.published).or(stored.stock).ok_or(Error::NotFound)?;
        if page == MENU_PAGE {
            let nav: ws::Navigation = serde_json::from_value(doc).map_err(looks::failed)?;
            let (json, etag, language) = self.render_menu(ask, Some(nav)).await?;
            return Ok(Rendered { json: serde_json::to_vec(&json).map_err(looks::failed)?, etag, language });
        }
        let vars = ask.params.clone();
        let mut draft = page_of(doc)?;
        modules::without_kept(&mut draft, &*self.ui_for(&ask.viewer).await?, &*self.ui().await?);
        let (doc, language) = self.document(ask, page, draft, vars, "draft").await?;
        Ok(Rendered { json: serde_json::to_vec(&doc).map_err(looks::failed)?, etag: doc.meta.etag, language })
    }

    /// What changes between two versions of a stored page, as the administrator asking would see each: witty-screens'
    /// patches. `from` left out is the version in use, `to` left out the draft; version 0 is the built-in page.
    pub async fn diff_page(&self, ask: Ask, page: &str, from: Option<i64>, to: Option<i64>) -> Result<Value, Error> {
        if page == MENU_PAGE {
            return Err(Error::Invalid(vec![("/".into(), "the menu is compared by previewing it".into())]));
        }
        let stored = self.stored(&ask.viewer, page).await?;
        let in_use = stored.published.as_ref().or(stored.stock.as_ref());
        let was = page_of(self.compared(&ask.viewer, page, from, in_use).await?)?;
        let is = page_of(self.compared(&ask.viewer, page, to, stored.draft.as_ref().or(in_use)).await?)?;
        let vars = ask.params.clone();
        let (old, _) = self.document(ask.clone(), page, was, vars.clone(), "draft").await?;
        let (new, _) = self.document(ask, page, is, vars, "draft").await?;
        Ok(json!({"from": old.meta.etag, "to": new.meta.etag, "patches": ws::diff(&old, &new)}))
    }

    /// One side of a comparison: the version asked for (0 is the built-in page), else `usual`.
    async fn compared(
        &self,
        viewer: &Viewer,
        page: &str,
        version: Option<i64>,
        usual: Option<&Value>,
    ) -> Result<Value, Error> {
        match version {
            Some(0) => stored_or_missing(builtin::stock_page(page).map(serde_json::to_value).transpose()),
            Some(v) => self.page_version(viewer, page, v).await,
            None => usual.cloned().ok_or(Error::NotFound),
        }
    }

    /// What the tvOS Top Shelf shows this person: what they were in the middle of, then what's new in their
    /// libraries. `class` is hd or 4k.
    pub async fn top_shelf(&self, viewer: Viewer, class: &str) -> Result<Rendered, Error> {
        let ask = Ask {
            viewer,
            platform: "tvos".into(),
            form_factor: "tv".into(),
            width: 1920,
            height: 1080,
            scale_percent: if class == "4k" { 200 } else { 100 },
            locale: String::new(),
            capabilities: Vec::new(),
            native_views: Vec::new(),
            params: BTreeMap::new(),
            away: None,
            reached: None,
            server: ServerCan::default(),
            clock: PersonClock::default(),
            kept: Kept::default(),
        };
        // The shelf's own words are said in the server's language: tvOS asks for it without saying one.
        let words = Words::of(wms_words::chosen(self.0.core.settings().await?.ui_language, &ask.locale));
        let said = |mut text: String| {
            words.put(&mut text);
            text
        };
        let mut rows: Vec<(String, Vec<Item>)> = Vec::new();
        let ask_for = |source: Value| SourceRequest {
            source: source.as_object().cloned().unwrap_or_default(),
            limit: 10,
            ..SourceRequest::default()
        };
        if let Some(src) = self.0.sources.get("continueWatching") {
            match src.items(&ask, ask_for(json!({"type": "continueWatching", "media": "watch"}))).await {
                Ok(res) if res.items.is_empty() => {}
                Ok(res) => rows.push((said("Continue watching".into()), res.items)),
                Err(e) => tracing::debug!(error = %e, "the Top Shelf has no continue watching"),
            }
        }
        self.module_rows(&ask, &mut rows).await?;
        if let Some(src) = self.0.sources.get("recentlyAdded") {
            for l in self.0.core.libraries(&ask.viewer).await? {
                if rows.len() >= 4 {
                    break;
                }
                let req = ask_for(json!({"type": "recentlyAdded", "library": l.id.to_string()}));
                if let Ok(res) = src.items(&ask, req).await
                    && !res.items.is_empty()
                {
                    rows.push((said(format!("New in {}", isolate(&l.name))), res.items));
                }
            }
        }
        let shelf = ws::top_shelf(&rows, &ws::profile_for("tv", class), TOP_SHELF_TTL);
        let mut shelf = serde_json::to_value(&shelf).map_err(looks::failed)?;
        with_lengths(&mut shelf, &rows);
        let json = serde_json::to_vec(&shelf).map_err(looks::failed)?;
        Ok(Rendered { etag: tag_for(tag("ts", &json), words.language()), json, language: words.language() })
    }

    /// The rows that modules which are on offer for the Top Shelf (`topShelf` on a data source), each under the
    /// source's name. A module this person is kept from offers none, and one that fails is left out.
    async fn module_rows(&self, ask: &Ask, rows: &mut Vec<(String, Vec<Item>)>) -> Result<(), Error> {
        let Some(modules) = self.0.modules.get() else { return Ok(()) };
        let ui = self.ui_for(&ask.viewer).await?;
        for offered in ui.set.top_shelf() {
            if rows.len() >= 3 {
                break;
            }
            let Some((module, name)) = offered.kind.split_once('.') else { continue };
            let req = SourceRequest {
                source: json!({"type": offered.kind}).as_object().cloned().unwrap_or_default(),
                limit: 10,
                ..SourceRequest::default()
            };
            match modules.items(ask, module, name, req).await {
                Ok(res) if res.items.is_empty() => {}
                Ok(res) => rows.push((offered.label.clone(), res.items)),
                Err(e) => tracing::debug!(error = %e, module, "the Top Shelf has no row of a module's"),
            }
        }
        Ok(())
    }

    /// A look drawn on a sample Home and menu, with made-up titles, for the setup screen: before anyone has signed in,
    /// so nothing of the server's is shown but its name.
    pub async fn preview_look(
        &self,
        look: &str,
        theme: &str,
        form_factor: &str,
        viewport: (i64, i64),
    ) -> Result<Value, Error> {
        self.take_preview()?;
        looks::device(form_factor)?;
        let look = ws::catalogue::experience(look).ok_or(Error::NotFound)?;
        let theme = self.public_theme([theme, &look.theme]).await?;
        let server_name = self.0.core.settings().await?.server_name;
        let form_factor = if form_factor.is_empty() { "web" } else { form_factor }.to_owned();
        let job = tokio::task::spawn_blocking(move || {
            let viewport = ws::Viewport { width: viewport.0, height: viewport.1 };
            let mut ctx = ws::RenderContext {
                platform: "web".into(),
                profile: ws::profile_for(&form_factor, "").with_viewport(&viewport),
                viewport,
                profile_kind: "adult".into(),
                user_name: "You".into(),
                server_name,
                library_kinds: sample::LIBRARIES.iter().map(|(_, _, k)| (*k).to_owned()).collect(),
                base_path: "/api/v2".into(),
                source: "preview".into(),
                experience: Some(look),
                tv_theme: theme.file.tv_theme.clone(),
                resolver: Some(&sample::Sample),
                ..ws::RenderContext::default()
            };
            look_fit::sizes(&mut ctx.profile, &look.id);
            let home = ws::catalogue::stock_page("home").ok_or(Error::NotFound)?;
            let document = ws::render(home, &ctx).map_err(render_error)?;
            let libraries: Vec<ws::MenuLibrary> = sample::LIBRARIES
                .iter()
                .map(|(id, name, kind)| ws::MenuLibrary {
                    id: *id,
                    name: (*name).into(),
                    kind: (*kind).into(),
                    count: 12,
                })
                .collect();
            let catalogue = ws::catalogue::catalogue();
            let mut menu =
                ws::render_navigation(&catalogue.stock_navigation, &ws::catalogue::stock_page, &libraries, &ctx);
            menu.shell = Some(ws::shell_for(look, &form_factor));
            menu.etag = ws::menu_etag(&menu);
            let theme = themes::sample(&theme);
            Ok::<_, Error>(json!({"look": look.id, "theme": theme, "document": document, "menu": menu}))
        });
        job.await.map_err(looks::failed)?
    }

    /// The arrangement a page (or, with [`MENU_PAGE`], the menu) is drawn with for this person on this device.
    async fn arranged(&self, ask: &Ask, page: &str) -> Result<Option<ws::Personal>, Error> {
        // A guest has none of their own, and where arranging is off nobody's own is used.
        let own = wms_core::may_rearrange(&ask.viewer) && self.0.core.settings().await?.page_personalisation;
        let Some(json) = self.0.core.arrangement_in_use(&ask.viewer, page, &ask.form_factor, own).await? else {
            return Ok(None);
        };
        // One that no longer reads (the renderer changed) is as good as none.
        Ok(serde_json::from_str(&json).ok())
    }

    /// Checks an arrangement someone sent for a page (or the menu) on a kind of device ("" for any) and keeps it, as
    /// the renderer reads it.
    pub async fn arrange(
        &self,
        viewer: &wms_core::Viewer,
        page: &str,
        whose: wms_core::ArrangedFor,
        form_factor: &str,
        personal: serde_json::Map<String, serde_json::Value>,
    ) -> Result<(), Error> {
        // Who may is settled before what was sent is looked at.
        wms_core::allowed_to_rearrange(viewer, whose)?;
        let personal: ws::Personal = serde_json::from_value(serde_json::Value::Object(personal))
            .map_err(|e| Error::Invalid(vec![("/personal".into(), format!("isn't an arrangement: {e}"))]))?;
        let wrong: Vec<(String, String)> = ws::validate_personal(&builtin::checkable(page, &personal))
            .into_iter()
            .filter(|i| matches!(i.severity, ws::Severity::Error))
            .map(|i| (format!("/personal{}", i.path), i.message))
            .collect();
        if !wrong.is_empty() {
            return Err(Error::Invalid(wrong));
        }
        if whose == wms_core::ArrangedFor::Me && !self.0.core.settings().await?.page_personalisation {
            return Err(Error::Core(wms_core::Error::Conflict("Personalizing pages is switched off on this server.")));
        }
        let allow = self.personal_kinds(page, form_factor).await?;
        let wrong: Vec<(String, String)> = chosen(&personal)
            .into_iter()
            .filter(|(_, kind)| !allow.iter().any(|a| a == kind))
            .map(|(field, _)| (format!("/personal/{field}"), "can't be changed here".into()))
            .collect();
        if !wrong.is_empty() {
            return Err(Error::Invalid(wrong));
        }
        let json = serde_json::to_string(&personal).map_err(|e| Error::Failed(e.to_string()))?;
        Ok(self.0.core.arrange(viewer, page, whose, form_factor, json).await?)
    }

    /// What a profile may change on a page (or the menu), in the catalogue's personalKinds. A page whose ID stands for
    /// several (library, detail) allows what any of them does: each still draws only what it allows itself.
    async fn personal_kinds(&self, page: &str, form_factor: &str) -> Result<Vec<String>, Error> {
        let every = || ws::catalogue::catalogue().lists.personal_kinds.iter().map(|k| k.value.clone()).collect();
        if page == MENU_PAGE {
            let top = matches!(form_factor, "" | "tv").then_some("top");
            return Ok(["reorder", "hide", "group", "overflow"].into_iter().chain(top).map(String::from).collect());
        }
        if self.0.pages.iter().any(|p| page.starts_with(p.prefix())) {
            return Ok(every());
        }
        let kind = if matches!(page, "library" | "detail") { page } else { "" };
        let mut pages = self.published(page, kind).await?;
        let stock = &ws::catalogue::catalogue().stock_pages;
        let ui = self.ui().await?;
        pages.extend(
            stock
                .iter()
                .chain(ui.pages())
                .filter(|s| {
                    (s.id == page || (!kind.is_empty() && s.kind == kind)) && !pages.iter().any(|p| p.id == s.id)
                })
                .cloned()
                .collect::<Vec<_>>(),
        );
        if pages.is_empty() {
            return Err(Error::NotFound);
        }
        let mut allow: Vec<String> = Vec::new();
        for p in pages.iter().filter(|p| p.kind != "livetv" && builtin::arrangeable(p)) {
            match &p.personal {
                None => return Ok(every()),
                Some(policy) => allow.extend(policy.allow.iter().cloned()),
            }
        }
        Ok(allow)
    }

    /// Whether the page (or the menu) last sent to this session offered the command. A button that wasn't shown
    /// is no permission: the command's own handler checks that too.
    pub fn offered(&self, session: i64, screen: &str, op: &str) -> bool {
        self.0.offered.has(session, screen, op) || self.0.offered.has(session, MENU, op)
    }

    /// Keeps the commands that a list of module entries (`list`: its menus, or its actions and controls) answered to
    /// this session and account, so they run as a page's buttons do.
    pub fn offer_listed(&self, session: i64, account: i64, list: ModuleList, ops: impl IntoIterator<Item = String>) {
        self.0.offered.list(session, list.slot(account), ops.into_iter().collect());
    }

    /// Whether a list of module entries last answered to this session and account had the command.
    pub fn listed(&self, session: i64, account: i64, op: &str) -> bool {
        let lists = [ModuleList::Menus, ModuleList::Actions];
        lists.into_iter().any(|l| self.0.offered.has(session, &l.slot(account), op))
    }

    /// A command the server knows: one of the catalogue's, or one an area declared under [`SERVER`].
    pub fn command(&self, op: &str) -> Option<&ws::catalogue::CommandSpec> {
        ws::catalogue::command(op).or_else(|| self.0.commands.get(op))
    }

    /// The most megabytes the upload action `name` takes, when the page last sent to this session for `screen` offered
    /// one of that name.
    pub fn upload_limit(&self, session: i64, screen: &str, name: &str) -> Option<u64> {
        self.upload_offered(session, screen, name).map(|u| u.max_mb())
    }

    /// The upload action `name` the page last sent to this session for `screen` (or the menu) offered: its command,
    /// the types it takes and its size.
    pub fn upload_offered(&self, session: i64, screen: &str, name: &str) -> Option<UploadAction> {
        self.0.offered.upload(session, screen, name).or_else(|| self.0.offered.upload(session, MENU, name))
    }

    /// Forgets what a session was offered, when it ends.
    pub fn forget(&self, session: i64) {
        self.0.offered.forget(session);
    }

    /// Renders a page into a document for this person, with the personal route set, its words in their language:
    /// the document, and that language.
    async fn document(
        &self,
        ask: Ask,
        id: &str,
        mut page: ws::Page,
        vars: BTreeMap<String, String>,
        source: &'static str,
    ) -> Result<(ws::Document, &'static str), Error> {
        self.lay_out_episodes(&ask, vars.get("show"), &mut page).await?;
        let setup = self.setup(&ask, id, vars, source).await?;
        fit(&mut page, &ask, &setup);
        if setup.flags.contains(&"noMusicPlays") {
            builtin::nobodys_artists(&mut page);
        }
        if page.id == "library-music" {
            builtin::artists_to_choose(&mut page);
        }
        let home = if page.id == "library-music" {
            builtin::arrange_home(&mut page, setup.personal.as_ref())
        } else {
            Vec::new()
        };
        if page.id == "library-music" && setup.flags.contains(&HAS_SONGS) {
            builtin::plays_everything(&mut page);
        }
        // Arrangements go through the API's own route.
        let url = format!("/api/v2/screens/{id}/personal");
        self.rendering(ask, setup, move |ctx, words| {
            words::page_texts(&mut page, &mut |s| words.put(s));
            let mut doc = ws::render(&page, ctx).map_err(render_error)?;
            header::in_page(&mut doc.root, ctx.resolver);
            list_home_rows(&mut doc, home, words);
            count_albums(&mut doc.root, words);
            name_plain_sections(&mut doc, words);
            // An app offers to arrange a page only when it is told of an arrangement.
            if !builtin::arrangeable(&page) {
                doc.personal = None;
            }
            if let Some(p) = doc.personal.as_mut() {
                // Someone who only sees an arrangement (a guest gets what the owner arranged for everyone) isn't told
                // what it hides.
                if !ctx.can_personalise {
                    p.sections.retain(|s| !s.hidden);
                }
                p.url = url;
            }
            if !words.is_english() {
                words::rendered_texts(&mut doc, &page, &mut |s| words.put(s));
            }
            doc.meta.etag = tag_for(ws::etag(&doc), words.language());
            Ok((doc, words.language()))
        })
        .await
    }

    /// The menu, the stored one or the built-in one, rendered for this person: its JSON, its entity tag and the
    /// language its words are in.
    async fn render_menu(&self, ask: Ask, nav: Option<ws::Navigation>) -> Result<(Value, String, &'static str), Error> {
        let nav = modules::menu_for(nav, &ask.form_factor);
        let ui = self.ui_for(&ask.viewer).await?;
        let placed = nav.items.iter().map(|i| i.id.clone()).collect();
        let mut nav = modules::with_entries(nav, &ui, &*self.ui().await?, &ask);
        let named: Vec<String> = nav.items.iter().filter(|i| !i.page.is_empty()).map(|i| i.page.clone()).collect();
        let own: Vec<ws::Page> = read_pages(self.0.core.published_named(named).await?);
        let setup = self.setup(&ask, MENU_PAGE, BTreeMap::new(), "builtin").await?;
        let (look, form_factor) = (setup.looks.look, ask.form_factor.clone());
        let placements = setup.looks.placements.clone();
        let grouped = setup.personal.as_ref().is_some_and(|p| p.grouped);
        let groups = if grouped { self.entry_groups(&ask).await? } else { BTreeMap::new() };
        let libraries = self.0.core.libraries(&ask.viewer).await?;
        let of = |l: &wms_core::Library| ws::MenuLibrary {
            id: l.id,
            name: l.name.clone(),
            kind: ask::library_kind(l.kind).into(),
            count: 0,
        };
        let kept_off = match &self.0.titles {
            Some(titles) => titles.off_the_menus(&ask).await,
            None => Vec::new(),
        };
        let mut menu_libraries: Vec<ws::MenuLibrary> =
            libraries.iter().filter(|l| !kept_off.contains(&l.id)).map(of).collect();
        // Someone's own order still counts after this.
        menu_libraries.sort_by_key(|l| !modules::opened_daily(&l.kind));
        modules::live_tv_among_libraries(&mut nav, &ui, &menu_libraries, &placed, &form_factor);
        self.rendering(ask, setup, move |ctx, words| {
            let page = |id: &str| {
                own.iter().find(|p| p.id == id).or_else(|| ws::catalogue::stock_page(id)).or_else(|| ui.page(id))
            };
            let mut menu = ws::render_navigation(&nav, &page, &menu_libraries, ctx);
            modules::one_of_each(&mut menu, &ui, &menu_libraries, words);
            regroup(&mut menu.items, &groups);
            menu.shell = Some(ws::shell_for(look, &form_factor).arranged(&placements, &form_factor));
            // Personal changes to the menu go through the API's own route.
            if let Some(p) = menu.personal.as_mut() {
                p.url = "/api/v2/menu/personal".into();
            }
            words::menu_texts(&mut menu, &mut |s| words.put(s));
            menu.etag = tag_for(ws::menu_etag(&menu), words.language());
            let etag = menu.etag.clone();
            let json = serde_json::to_value(&menu).map_err(looks::failed)?;
            Ok((json, etag, words.language()))
        })
        .await
    }

    /// The group someone gave entries of the menu, by the entry: this person's own, or else everyone's.
    async fn entry_groups(&self, ask: &Ask) -> Result<BTreeMap<String, String>, Error> {
        let own = wms_core::may_rearrange(&ask.viewer) && self.0.core.settings().await?.page_personalisation;
        let kept = self.0.core.arrangement_in_use(&ask.viewer, MENU_GROUPS, &ask.form_factor, own).await?;
        let kept = kept.and_then(|json| serde_json::from_str::<Value>(&json).ok());
        let groups = kept.and_then(|mut v| v.get_mut("entryGroups").map(Value::take));
        Ok(groups.and_then(|g| serde_json::from_value(g).ok()).unwrap_or_default())
    }

    /// What a page is rendered with for this person: their arrangement and their look.
    async fn setup(
        &self,
        ask: &Ask,
        id: &str,
        vars: BTreeMap<String, String>,
        source: &'static str,
    ) -> Result<Setup, Error> {
        let personal = self.arranged(ask, id).await?;
        let looks = self.in_force(&ask.viewer, &ask.form_factor).await?;
        let tv_theme = self.tv_theme(&ask.viewer, &looks).await?;
        let second_factor = self.0.core.two_factor(&ask.viewer).await?.on;
        let ui = self.ui_for(&ask.viewer).await?;
        let mut scopes = self.scopes(&ask.viewer, &looks).await?;
        // A module's own colours, where nobody chose others.
        for (module, colours) in ui.scopes() {
            let chosen = scopes.entry(module).or_default();
            for (token, colour) in colours {
                chosen.entry(token).or_insert(colour);
            }
        }
        let mut flags = match &self.0.titles {
            Some(titles) => titles.flags(ask, id).await,
            None => Vec::new(),
        };
        // As far as the page can say anything: a failure here isn't one of the page.
        let time = self.0.core.screen_time(&ask.viewer, ask.viewer.account.id).await;
        if time.is_ok_and(|t| !t.allowed) {
            flags.push("screenTimeUp");
        }
        if id == "home" && ask.viewer.is_admin() && self.0.core.first_run().await.is_ok_and(|r| !r.complete) {
            flags.push("setupIncomplete");
        }
        if vars.get("query").is_some_and(|q| q.trim().chars().count() >= 2) {
            flags.push("hasQuery");
        }
        Ok(Setup { ui, vars, personal, source, looks, tv_theme, second_factor, scopes, flags })
    }

    /// Runs `work` on a blocking thread with the render context for this person, its sources answered, and the words
    /// of their language.
    async fn rendering<T: Send + 'static>(
        &self,
        ask: Ask,
        setup: Setup,
        work: impl FnOnce(&ws::RenderContext<'_>, &Words) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let mut libraries = self.0.core.libraries(&ask.viewer).await?;
        libraries.sort_by_key(|l| !opened_daily(l.kind.word()));
        let settings = self.0.core.settings().await?;
        // A page made of a row for each library leaves out those that are kept off the menus, as the menu does.
        let kept_off = match &self.0.titles {
            Some(titles) => titles.off_the_menus(&ask).await,
            None => Vec::new(),
        };
        let on_menus: Vec<_> = libraries.iter().filter(|l| !kept_off.contains(&l.id)).cloned().collect();
        let inner = self.0.clone();
        let handle = tokio::runtime::Handle::current();
        let job = tokio::task::spawn_blocking(move || {
            let words = Words::of(wms_words::chosen(settings.ui_language, &ask.locale));
            let bridge = Bridge {
                handle,
                words: &words,
                ask: &ask,
                sources: &inner.sources,
                modules: inner.modules.get().map(AsRef::as_ref),
                settings: inner.settings.get().map(AsRef::as_ref),
                ui: &setup.ui.set,
                titles: inner.titles.as_deref(),
                outside: inner.outside.get().map(AsRef::as_ref),
                offers: &setup.ui.actions,
                libraries: &on_menus,
                own: RefCell::default(),
            };
            let mut ctx = ask::context(&ask, &settings, &libraries);
            // The rest of the page's address is its own state: the open tab, the filters and the order.
            ctx.params = ask.params.clone();
            ctx.flags = setup.flags.iter().map(|f| ((*f).to_owned(), true)).collect();
            ctx.flags.insert("librariesEmpty".into(), libraries.is_empty());
            names_apart(&words, &mut ctx);
            let mut vars = setup.vars;
            if words.right_to_left()
                && let Some(name) = vars.get_mut("libraryName")
            {
                *name = isolate(name);
            }
            ctx.vars = vars;
            ctx.modules = setup.ui.on.clone();
            ctx.switches_on = setup.ui.switches_on.clone();
            ctx.ui = Some(&setup.ui.set);
            ctx.personal = setup.personal;
            ctx.resolver = Some(&bridge);
            ctx.source = setup.source.into();
            ctx.experience = Some(setup.looks.look);
            look_fit::sizes(&mut ctx.profile, &setup.looks.look.id);
            ctx.tv_theme = setup.tv_theme;
            ctx.second_factor = setup.second_factor;
            ctx.placements = setup.looks.placements;
            ctx.scopes = setup.scopes;
            work(&ctx, &words)
        });
        job.await.map_err(looks::failed)?
    }

    /// The pages an administrator published with this ID or of this kind ("" for none).
    async fn published(&self, page: &str, kind: &str) -> Result<Vec<ws::Page>, Error> {
        Ok(read_pages(self.0.core.published_pages(page, kind).await?))
    }

    /// The menu an administrator published, if any.
    async fn published_menu(&self) -> Result<Option<ws::Navigation>, Error> {
        let rows = self.0.core.published_pages(MENU_PAGE, "").await?;
        Ok(rows.into_iter().find(|(id, _)| id == MENU_PAGE).and_then(|(_, json)| match serde_json::from_str(&json) {
            Ok(nav) => Some(nav),
            Err(e) => {
                tracing::warn!(error = %e, "the stored menu can't be read; the built-in one is shown");
                None
            }
        }))
    }

    /// Counts a setup preview, or says how long to wait.
    fn take_preview(&self) -> Result<(), Error> {
        let mut minute = self.0.previews.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        let start = *minute.0.get_or_insert(now);
        if now.duration_since(start) >= Duration::from_secs(60) {
            *minute = (Some(now), 0);
        }
        if minute.1 >= PREVIEWS_A_MINUTE {
            let wait = Duration::from_secs(60).saturating_sub(now.duration_since(start));
            return Err(Error::Busy(wait));
        }
        minute.1 += 1;
        Ok(())
    }

    /// The page an id names, what it was opened with, and where it came from: builtin, or config for one an
    /// administrator saved.
    async fn choose(&self, ask: &Ask, id: &str) -> Result<(ws::Page, BTreeMap<String, String>, &'static str), Error> {
        let mut vars = ask.params.clone();
        // Pages call what was searched for `$query`; its address calls it q.
        if let Some(q) = ask.params.get("q") {
            vars.insert("query".into(), q.clone());
        }
        if id == modules::TO_DO {
            return Ok((self.to_do_page(ask).await?, vars, "builtin"));
        }
        if let Some(maker) = self.0.pages.iter().find(|p| id.starts_with(p.prefix())) {
            let page = maker.page(ask, id).await?.ok_or(Error::NotFound)?;
            return Ok((page, vars, "builtin"));
        }
        if id == module_settings::PREFIX || module_settings::module_of(id).is_some() {
            let page = self.settings_page(ask, id).await?.ok_or(Error::NotFound)?;
            return Ok((page, vars, "builtin"));
        }
        let stock = &ws::catalogue::catalogue().stock_pages;
        let ui = self.ui_for(&ask.viewer).await?;
        // Modules bring pages of their own, and pages for the kinds of library and title they are about.
        let brought: Vec<ws::Page> = ui.pages().filter(|p| !stock.iter().any(|s| s.id == p.id)).cloned().collect();
        let theirs = &brought;
        let kind = if matches!(id, "library" | "detail") { id } else { "" };
        let mut own = self.published(id, kind).await?;
        // A module's page this person is kept from isn't there, nor what an administrator made of it.
        let whole = self.ui().await?;
        own.retain(|p| !ui.keeps_from(&whole, &p.id));
        // An administrator's page comes before the built-in one it replaces.
        let mine = &own;
        let all = move || {
            mine.iter()
                .chain(theirs.iter().filter(move |s| !mine.iter().any(|o| o.id == s.id)))
                .chain(stock.iter().filter(move |s| !mine.iter().any(|o| o.id == s.id)))
        };
        // A page asked for by its own ID, as its sections' addresses do, knows as much of what it was opened with as
        // one asked for by its kind.
        let named = all().find(|p| p.id == id);
        let about = named.map_or(id, |p| p.kind.as_str());
        let page = match about {
            "library" if id == "library" || ask.params.contains_key("library") => {
                let library = number(ask.params.get("library"))?;
                let l = self
                    .0
                    .core
                    .libraries(&ask.viewer)
                    .await?
                    .into_iter()
                    .find(|l| l.id == library)
                    .ok_or(Error::NotFound)?;
                let kind = ask::library_kind(l.kind);
                vars.insert("libraryKind".into(), kind.into());
                vars.insert("libraryName".into(), l.name.clone());
                if id == "library" {
                    let best = ws::select_page(all(), "library", l.id, kind, "");
                    // A module's own kind of library opens that module's page, unless an administrator made one for it.
                    let made = best.is_some_and(|b| mine.iter().any(|o| std::ptr::eq(o, b)));
                    ui.library_page(kind).filter(|_| !made).or(best)
                } else {
                    named
                }
            }
            "detail" if id == "detail" => {
                let titles = self.0.titles.as_ref().ok_or(Error::NotFound)?;
                let s = titles.subject(ask).await.map_err(subject_failed)?;
                know_title(&mut vars, &s);
                let of = |media: &str| ws::select_page(all(), "detail", s.library, &s.library_kind, media);
                if s.media_kind == "season" {
                    // A season's page is its show's, opened on that season, unless a page was made for seasons.
                    let own = |p: &&ws::Page| p.matches.as_ref().is_some_and(|m| m.media_kind == "season");
                    of("season").filter(own).or_else(|| of("show"))
                } else {
                    of(&s.media_kind)
                }
            }
            "detail" => {
                // It may be about something that isn't a title, such as a page a module made for things of its own.
                if let Some(titles) = &self.0.titles {
                    match titles.subject(ask).await {
                        Ok(s) => know_title(&mut vars, &s),
                        Err(SourceError::NotFound) => {}
                        Err(e) => return Err(subject_failed(e)),
                    }
                }
                named
            }
            _ => named,
        };
        let page = page.ok_or(Error::NotFound)?;
        if let Some(feature) = Self::kept_from(ask, &ui, &page.id) {
            return Err(Error::Core(wms_core::Error::FeatureOff(feature)));
        }
        let source = if own.iter().any(|o| std::ptr::eq(o, page)) { "config" } else { "builtin" };
        // Who may not see what the server is doing is told who may, with nothing to try again.
        if source == "builtin"
            && page.id == "activity"
            && let Some(why) = self.0.core.tasks_kept_from(&ask.viewer).await?
        {
            let mut page = page.clone();
            let notice = json!({"tone": "info", "title": "Not shown to you", "text": why});
            page.sections = vec![module_settings::section("kept".into(), "Notice", notice)];
            page.variants.clear();
            return Ok((page, vars, source));
        }
        // An administrator's own page is left as they made it.
        let page = if source == "builtin" {
            let mut page = ui.with_inserts(builtin::finished(page.clone()));
            builtin::on_tv_now(&mut page, &ui.set);
            builtin::to_watch_first(&mut page);
            if modules::is_child(&ask.viewer) {
                builtin::for_a_child(&mut page);
            }
            if ask.viewer.account.role.is_adult() {
                builtin::what_to_watch(&mut page);
            }
            if id == "search"
                && ask.viewer.account.role != wms_core::Role::Guest
                && self.0.core.settings().await?.wishes
                // Whoever may ask a parent for a title is offered that by the app, beside what was found.
                && !self.0.core.limits(&ask.viewer, ask.viewer.account.id).await?.keeps_titles()
            {
                builtin::ask_for_it(&mut page, vars.get("query").map(String::as_str).unwrap_or_default());
            }
            if id.starts_with("library") && ask.params.contains_key("library") {
                self.say_scan(ask, &mut page).await?;
            }
            if id == "library" {
                self.shelve(ask, &mut page).await?;
                if let Some(name) = vars.get("pictured").filter(|n| !n.trim().is_empty()) {
                    builtin::only_pictured(&mut page, name);
                }
                let flags = match &self.0.titles {
                    Some(titles) => titles.flags(ask, id).await,
                    None => Vec::new(),
                };
                if flags.contains(&WAITS_FOR_MODULE) {
                    builtin::needs_module(&mut page, ask.viewer.is_admin());
                }
                let library = number(ask.params.get("library"))?;
                let kind = vars.get("libraryKind").map(String::as_str).unwrap_or_default();
                let who = (ask.viewer.is_admin(), modules::is_child(&ask.viewer));
                // The page that ties videos to songs is the web app's own, and for whoever looks after the server.
                if kind == "music" && who.0 && ask.platform == "web" && self.has_music_videos(ask).await {
                    builtin::to_music_videos(&mut page);
                }
                if kind == "podcasts" && who.0 {
                    builtin::to_podcasts(&mut page, library);
                }
                if flags.contains(&KEPT_OFF_MENUS) {
                    builtin::commercials(&mut page, who.0, flags.contains(&HOLDS_NOTHING));
                }
                modules::with_library_buttons(&mut page, &ui.library_actions, (library, kind), who);
                if flags.contains(&KEPT_OFF_MENUS) {
                    builtin::about_commercials(&mut page, who.0);
                }
            }
            page
        } else {
            let mut page = page.clone();
            modules::without_kept(&mut page, &ui, &whole);
            page
        };
        let mut page = page;
        if id == "library" {
            let var = |name: &str| vars.get(name).map(String::as_str).unwrap_or_default();
            let library = (number(ask.params.get("library"))?, var("libraryKind"), var("libraryName"));
            let kept = |page: &str| Self::kept_from(ask, &ui, page).is_some();
            let read = modules::reads_of(&ui, library.1);
            let holds = match &self.0.titles {
                Some(titles) if !read.is_empty() => titles.file_endings(ask, library.0, read).await,
                _ => None,
            };
            modules::with_ways_to_modules(&mut page, &ui, kept, holds.as_ref(), library);
        }
        Ok((page, vars, source))
    }
}

/// Why a title's page can't say what it is about.
fn subject_failed(e: SourceError) -> Error {
    match e {
        SourceError::NotFound => Error::NotFound,
        SourceError::Failed(m) | SourceError::Said(m) => Error::Failed(m),
    }
}

/// Tells a title's page what is known of the title.
fn know_title(vars: &mut BTreeMap<String, String>, s: &Subject) {
    if s.library != 0 {
        vars.insert("library".into(), s.library.to_string());
    }
    vars.insert("libraryKind".into(), s.library_kind.clone());
    // A title opened by its number is the same page as one opened by its show or its names.
    let mut known = |name: &str, value: String| {
        if !value.is_empty() {
            vars.entry(name.to_owned()).or_insert(value);
        }
    };
    match s.media_kind.as_str() {
        "show" => known("show", s.item.id.clone()),
        "episode" | "season" => {
            known("show", s.item.show_id.clone());
            known("season", s.item.season.to_string());
        }
        "album" => {
            known("album", s.item.title.clone());
            known("artist", s.item.artist.clone());
        }
        "artist" => known("artist", s.item.title.clone()),
        _ => {}
    }
}

/// What the app that asks can do.
fn can(ask: &Ask) -> offered::Can {
    offered::Can { capabilities: ask.capabilities.clone(), native_views: ask.native_views.clone() }
}

/// The component of the section a node of a page was drawn from: the one with its ID, or the repeated one it is a copy of.
fn component_of<'p>(page: &'p ws::Page, node: &str) -> Option<&'p str> {
    fn find<'p>(sections: &'p [ws::Section], node: &str) -> Option<&'p str> {
        sections.iter().find_map(|s| {
            let copy = s.repeat.is_some() && node.strip_prefix(s.id.as_str()).is_some_and(|rest| rest.starts_with('-'));
            if s.id == node || copy { Some(s.component.as_str()) } else { find(&s.children, node) }
        })
    }
    page.variants.iter().map(|v| &v.sections).chain([&page.sections]).find_map(|s| find(s, node))
}

/// Says in each item of a Top Shelf how long its title is, in seconds, when that is known.
fn with_lengths(shelf: &mut Value, rows: &[(String, Vec<Item>)]) {
    let lengths: HashMap<&str, i64> = rows
        .iter()
        .flat_map(|(_, items)| items)
        .filter(|i| i.runtime_sec >= 1.0)
        .map(|i| (i.id.as_str(), i.runtime_sec.round() as i64))
        .collect();
    let sections = shelf.get_mut("sections").and_then(Value::as_array_mut);
    let items = sections.into_iter().flatten().filter_map(|s| s.get_mut("items")?.as_array_mut()).flatten();
    for item in items.filter_map(Value::as_object_mut) {
        if let Some(length) = item.get("id").and_then(Value::as_str).and_then(|id| lengths.get(id).copied()) {
            item.insert("runtimeSec".into(), length.into());
        }
    }
}

impl Screens {
    /// Whether there is a music video this person may see. One that can't be told is none.
    async fn has_music_videos(&self, ask: &Ask) -> bool {
        let Some(source) = self.0.sources.get("server.musicVideos") else { return false };
        let asked = json!({"type": "server.musicVideos"}).as_object().cloned().unwrap_or_default();
        let req = SourceRequest { source: asked, limit: 1, ..SourceRequest::default() };
        source.items(ask, req).await.is_ok_and(|found| !found.items.is_empty())
    }

    /// Has an empty library's page say where its scan is, until one has ended.
    async fn say_scan(&self, ask: &Ask, page: &mut ws::Page) -> Result<(), Error> {
        let library = number(ask.params.get("library"))?;
        let Some(titles) = self.0.titles.as_ref() else { return Ok(()) };
        if let Some((text, scanning)) = titles.not_yet(ask, library).await {
            builtin::says_not_yet(&mut page.sections, &text, scanning);
        }
        Ok(())
    }

    /// Opens a library's page on the tab this person chose for the library.
    async fn shelve(&self, ask: &Ask, page: &mut ws::Page) -> Result<(), Error> {
        let library = number(ask.params.get("library"))?;
        let chosen = self.arranged(ask, "library").await?;
        builtin::opens_as_chosen(page, chosen.as_ref(), library);
        Ok(())
    }
}

/// What a built-in page needs for the person's look and for what they narrowed its lists to. An administrator's own page is left as they made it.
fn fit(page: &mut ws::Page, ask: &Ask, setup: &Setup) {
    if setup.source == "builtin" {
        builtin::says_no_match(page, &ask.params);
        look_fit::page(page, setup.looks.look, ask::profile_kind(&ask.viewer) == "adult");
    }
}

/// A greeting and a button have no heading of their own, so the list of what can be customised would call them by
/// their component ("Text", "Button").
fn name_plain_sections(doc: &mut ws::Document, words: &Words) {
    let Some(info) = doc.personal.as_mut() else { return };
    for section in &mut info.sections {
        let name = match section.id.as_str() {
            "greeting" => builtin::GREETING_NAME,
            "what-to-watch" => builtin::WHAT_TO_WATCH,
            _ => continue,
        };
        section.title = name.into();
        words.put(&mut section.title);
    }
}

/// A music library's albums are counted as albums, not as titles.
fn count_albums(node: &mut ws::Node, words: &Words) {
    if node.id == "albums-filters"
        && let Some(count) = node.props.get("count").and_then(Value::as_u64)
    {
        let mut text = wms_words::counted("{count} album", "{count} albums", count);
        words.put(&mut text);
        node.props.insert("countText".into(), text.into());
    }
    for child in &mut node.children {
        count_albums(child, words);
    }
}

/// Adds the rows of a music library's Home tab to the page's list of what can be customised, after the tabs that hold
/// them.
fn list_home_rows(doc: &mut ws::Document, rows: Vec<builtin::HomeRow>, words: &Words) {
    fn drawn(node: &ws::Node, out: &mut Vec<String>) {
        if node.id == "home" && node.component == "Tab" {
            out.extend(node.children.iter().map(|c| c.id.clone()));
        }
        node.children.iter().for_each(|c| drawn(c, out));
    }
    let mut shown = Vec::new();
    drawn(&doc.root, &mut shown);
    let Some(info) = doc.personal.as_mut() else { return };
    let at = info.sections.iter().position(|s| s.id == "views").map_or(info.sections.len(), |n| n + 1);
    let rows = rows.into_iter().map(|row| {
        let mut title = row.title;
        words.put(&mut title);
        ws::PersonalSection {
            // With another tab open, there is no telling what Home has nothing in.
            empty: !row.hidden && !shown.is_empty() && !shown.contains(&row.id),
            id: row.id,
            title,
            hidden: row.hidden,
            pinned: row.pinned,
            locked: false,
        }
    });
    info.sections.splice(at..at, rows);
}

/// An entity tag for one language: a page with nothing to translate is still not the same page in another one.
fn tag_for(etag: String, language: &str) -> String {
    match etag.strip_suffix('"') {
        Some(tag) if language != "en" => format!("{tag}-{language}\""),
        _ => etag,
    }
}

/// In a language written right to left, the names that go into its sentences keep their own direction.
fn names_apart(words: &Words, ctx: &mut ws::RenderContext<'_>) {
    if words.right_to_left() {
        ctx.user_name = isolate(&ctx.user_name);
        ctx.server_name = isolate(&ctx.server_name);
    }
}

/// The parts of an arrangement that change something, each as (its field, the personal kind it takes).
fn chosen(p: &ws::Personal) -> Vec<(&'static str, &'static str)> {
    [
        ("order", "reorder", !p.order.is_empty()),
        ("hidden", "hide", !p.hidden.is_empty()),
        ("pinned", "pin", !p.pinned.is_empty()),
        ("density", "density", !p.density.is_empty()),
        ("cardSize", "cardSize", !p.card_size.is_empty()),
        ("defaultTab", "defaultTab", !p.default_tab.is_empty()),
        ("view", "view", !p.view.is_empty()),
        ("top", "top", !p.top.is_empty()),
        ("grouped", "group", p.grouped),
        ("overflow", "overflow", !p.overflow.is_empty()),
    ]
    .into_iter()
    .filter_map(|(field, kind, set)| set.then_some((field, kind)))
    .collect()
}

fn number(s: Option<&String>) -> Result<i64, Error> {
    s.and_then(|s| s.parse().ok()).ok_or(Error::NotFound)
}

fn render_error(e: ws::RenderError) -> Error {
    match e {
        ws::RenderError::NotFound => Error::NotFound,
        ws::RenderError::Source(m) => Error::Failed(m),
    }
}

/// A page from its JSON.
fn page_of(json: Value) -> Result<ws::Page, Error> {
    serde_json::from_value(json).map_err(looks::failed)
}

fn stored_or_missing(json: Result<Option<Value>, serde_json::Error>) -> Result<Value, Error> {
    json.map_err(looks::failed)?.ok_or(Error::NotFound)
}

/// The pages of stored rows, leaving out the menu and any that no longer read.
fn read_pages(rows: Vec<(String, String)>) -> Vec<ws::Page> {
    rows.into_iter()
        .filter(|(id, _)| id != MENU_PAGE)
        .filter_map(|(id, json)| match serde_json::from_str(&json) {
            Ok(page) => Some(page),
            Err(e) => {
                tracing::warn!(page = %id, error = %e, "a stored page can't be read; the built-in one is shown");
                None
            }
        })
        .collect()
}

/// A weak entity tag for an answer's bytes.
fn tag(kind: &str, bytes: &[u8]) -> String {
    let sum = Sha256::digest(bytes);
    format!("W/\"{kind}-{}\"", sum.iter().take(16).map(|b| format!("{b:02x}")).collect::<String>())
}

/// The server's own commands in what was declared under [`SERVER`]: bare names the catalogue doesn't have.
fn server_commands(declared: &[ws::ModuleUi]) -> HashMap<String, ws::catalogue::CommandSpec> {
    declared
        .iter()
        .filter(|ui| ui.module == SERVER)
        .flat_map(|ui| &ui.commands)
        .filter(|c| !c.op.is_empty() && !c.op.contains(':') && ws::catalogue::command(&c.op).is_none())
        .map(|c| (c.op.clone(), c.clone()))
        .collect()
}

/// What a rendered page or menu offers: the command of every action of type command, and of every upload (which runs
/// its command once the file is sent), wherever it is.
fn commands(json: &Value, into: &mut Vec<String>) {
    walk(json, &mut |m| {
        if matches!(m.get("type").and_then(Value::as_str), Some("command" | "upload"))
            && let Some(op) = m.get("op").and_then(Value::as_str)
        {
            into.push(op.to_owned());
        }
        // A notice's second button is written as what it runs, not as an action.
        if let Some(op) = m.get("dismiss").and_then(|d| d.get("op")).and_then(Value::as_str) {
            into.push(op.to_owned());
        }
    });
}

/// One of the two lists of module entries, for [`Screens::offer_listed`].
#[derive(Debug, Clone, Copy)]
pub enum ModuleList {
    /// The menu entries.
    Menus,
    /// The buttons of titles and libraries, and the player's controls.
    Actions,
}

impl ModuleList {
    /// Where its commands are kept: no page's id starts with a colon.
    fn slot(self, account: i64) -> String {
        match self {
            ModuleList::Menus => format!(":listed-menus:{account}"),
            ModuleList::Actions => format!(":listed-actions:{account}"),
        }
    }
}

/// An upload a page offered: its name on the page, the command that takes the file, and what it takes.
#[derive(Debug, Clone, PartialEq)]
pub struct UploadAction {
    /// Its name on its page.
    pub name: String,
    /// The command that's run with the file.
    pub op: String,
    /// The types it takes (`image/png`, `image/*`, `.srt`); none means any.
    pub accept: Vec<String>,
    /// The most it takes.
    pub max_bytes: u64,
}

impl UploadAction {
    /// Whether a file sent as this type is one it takes. A file ending (`.zip`) can't be told from a type, so it takes
    /// what isn't named any better: `application/octet-stream`.
    pub fn takes(&self, kind: &str) -> bool {
        let kind = kind.to_ascii_lowercase();
        self.accept.is_empty()
            || self.accept.iter().any(|t| {
                let t = t.to_ascii_lowercase();
                t == kind
                    || t == "*/*"
                    || t.strip_suffix("/*").is_some_and(|major| kind.split('/').next() == Some(major))
                    || (t.starts_with('.') && kind == "application/octet-stream")
            })
    }

    /// The most megabytes it takes, rounded down.
    pub fn max_mb(&self) -> u64 {
        self.max_bytes >> 20
    }
}

/// The upload actions a rendered page offers.
fn uploads(json: &Value, into: &mut Vec<UploadAction>) {
    walk(json, &mut |m| {
        if m.get("type").and_then(Value::as_str) != Some("upload") {
            return;
        }
        let params = m.get("params");
        let text = |key: &str| params.and_then(|p| p.get(key)).and_then(Value::as_str).unwrap_or_default();
        let (name, op) = (text("name"), m.get("op").and_then(Value::as_str).unwrap_or_default());
        if name.is_empty() || op.is_empty() {
            return;
        }
        let accept = match params.and_then(|p| p.get("accept")) {
            Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
            Some(Value::String(one)) => one.split(',').map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).collect(),
            _ => Vec::new(),
        };
        let mb = params.and_then(|p| p.get("maxMb")).and_then(Value::as_f64).unwrap_or(8.0);
        // A negative size is nothing.
        let max_bytes = (mb.max(0.0) * 1024.0 * 1024.0) as u64;
        into.push(UploadAction { name: name.to_owned(), op: op.to_owned(), accept, max_bytes });
    });
}

/// Calls `found` with every object in a document.
fn walk(json: &Value, found: &mut impl FnMut(&serde_json::Map<String, Value>)) {
    match json {
        Value::Object(m) => {
            found(m);
            for v in m.values() {
                walk(v, &mut *found);
            }
        }
        Value::Array(a) => {
            for v in a {
                walk(v, &mut *found);
            }
        }
        _ => {}
    }
}

/// Puts entries under the groups someone gave them. Groups keep the order their first entry has, and entries theirs.
fn regroup(items: &mut [ws::MenuEntry], groups: &BTreeMap<String, String>) {
    if groups.is_empty() {
        return;
    }
    for entry in items.iter_mut() {
        if let Some(group) = groups.get(&entry.id) {
            entry.group.clone_from(group);
        }
    }
    let mut seen: Vec<String> = Vec::new();
    for entry in items.iter() {
        if !seen.contains(&entry.group) {
            seen.push(entry.group.clone());
        }
    }
    items.sort_by_key(|entry| seen.iter().position(|g| *g == entry.group));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_command_of_a_page_is_found() {
        let page = json!({"children": [
            {"action": {"type": "command", "op": "watchLater.add"}},
            {"items": [{"actions": [{"type": "navigate", "to": "/x"}, {"type": "command", "op": "watched.set"}]}]},
            {"component": "Notice", "props": {"dismiss": {"label": "Dismiss", "op": "setup.skip"}}}
        ]});
        let mut found = Vec::new();
        commands(&page, &mut found);
        assert_eq!(found, ["watchLater.add", "watched.set", "setup.skip"]);
    }

    #[test]
    fn a_tag_is_the_same_for_the_same_answer() {
        assert_eq!(tag("ts", b"{}"), tag("ts", b"{}"));
        assert_ne!(tag("ts", b"{}"), tag("ts", b"[]"));
    }

    #[test]
    fn an_upload_offers_its_command_and_its_name() {
        let page = json!({"items": [{"actions": [
            {"type": "upload", "op": "backup.check", "params": {"name": "backup-file", "accept": ".zip", "maxMb": 512}},
            {"type": "upload", "op": "x.y", "params": {"accept": ".zip"}}
        ]}]});
        let mut found = Vec::new();
        commands(&page, &mut found);
        assert_eq!(found, ["backup.check", "x.y"]);
        let mut named = Vec::new();
        uploads(&page, &mut named);
        assert_eq!(named.len(), 1);
        let up = &named[0];
        assert_eq!((up.name.as_str(), up.op.as_str(), up.max_bytes), ("backup-file", "backup.check", 512 << 20));
    }

    #[test]
    fn entries_go_under_the_groups_someone_gave_them() {
        let entry = |id: &str, group: &str| ws::MenuEntry { id: id.into(), group: group.into(), ..Default::default() };
        let mut items = vec![entry("films", "Watch"), entry("songs", "Listen"), entry("concerts", "Listen")];
        super::regroup(&mut items, &[("concerts".into(), "Watch".into()), ("gone".into(), "Read".into())].into());
        let order: Vec<_> = items.iter().map(|e| (e.id.as_str(), e.group.as_str())).collect();
        assert_eq!(order, [("films", "Watch"), ("concerts", "Watch"), ("songs", "Listen")]);
    }

    #[test]
    fn an_upload_takes_the_types_its_page_named() {
        let page = json!({"action": {"type": "upload", "op": "x.y",
            "params": {"name": "n", "accept": ["application/zip", "image/*", ".srt"], "maxMb": 2}}});
        let mut named = Vec::new();
        uploads(&page, &mut named);
        let up = &named[0];
        assert_eq!(up.max_bytes, 2 << 20);
        assert!(up.takes("application/zip") && up.takes("IMAGE/png") && up.takes("application/octet-stream"));
        assert!(!up.takes("text/html") && !up.takes("audio/mpeg"));
        let comma =
            json!({"action": {"type": "upload", "op": "x.y", "params": {"name": "n", "accept": "video/mp4, .mkv"}}});
        named.clear();
        uploads(&comma, &mut named);
        assert!(named[0].takes("video/mp4") && !named[0].takes("video/webm"));
        let any = json!({"action": {"type": "upload", "op": "x.y", "params": {"name": "n", "accept": "*/*"}}});
        named.clear();
        uploads(&any, &mut named);
        assert!(named[0].takes("text/html"));
    }

    #[test]
    fn the_server_declares_bare_commands_that_are_not_the_catalogue_s() {
        let spec = |op: &str| ws::catalogue::CommandSpec { op: op.into(), ..Default::default() };
        let server = ws::ModuleUi {
            module: SERVER.into(),
            commands: vec![spec("backup.run"), spec("refresh"), spec("other:thing")],
            ..Default::default()
        };
        let module =
            ws::ModuleUi { module: "wittyplay".into(), commands: vec![spec("loose.op")], ..Default::default() };
        let found = server_commands(&[server, module]);
        assert_eq!(found.keys().collect::<Vec<_>>(), ["backup.run"]);
    }
}
