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
mod episodes;
mod looks;
mod module_settings;
mod modules;
mod offered;
mod player_settings;
mod policy;
mod resolver;
mod sample;
mod store;
mod themes;

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use witty_screens as ws;
use wms_core::{Core, Viewer};

pub use ask::Ask;
pub use looks::{InForce, LookChoice};
pub use module_settings::{Settings, Sheet, SheetPage, read_back};
pub use modules::{Brought, Modules, SetupStep, kept_from_module};
pub use store::{Listed, Listing, PageFrom, Stored, storable};
pub use themes::{MOST_OWN_THEMES, NameWarning, ThemeFile, ThemeInfo, name_warnings};
pub use ws::{Facet, Item, SourceError, SourceRequest, SourceResult};

use offered::Offered;
use resolver::Bridge;

/// A future a source or page maker answers with.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Where the main menu's arrangement and stored versions are kept: no page has this ID.
pub const MENU_PAGE: &str = ":menu";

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
    /// Too many asked at once: try again after this long.
    #[error("too many at once")]
    Busy(Duration),
}

/// A rendered page or menu: its JSON and its entity tag.
#[derive(Debug, Clone)]
pub struct Rendered {
    /// The document.
    pub json: Vec<u8>,
    /// Its entity tag, the same for the same document.
    pub etag: String,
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
    /// The colours of each module's pages, by module.
    scopes: BTreeMap<String, BTreeMap<String, String>>,
}

impl Screens {
    /// Starts putting them together.
    pub fn builder(core: Core) -> Builder {
        Builder { core, sources: HashMap::new(), titles: None, pages: Vec::new(), declared: Vec::new() }
    }

    /// A page for this person on this device.
    pub async fn page(&self, ask: Ask, id: &str) -> Result<Rendered, Error> {
        let session = ask.viewer.session;
        let (mut page, vars, source) = self.choose(&ask, id).await?;
        self.add_setup_steps(&ask, &mut page).await?;
        let doc = self.document(ask, id, page, vars, source).await?;
        let json = serde_json::to_value(&doc).map_err(looks::failed)?;
        self.0.offered.record(session, id, &json);
        Ok(Rendered { json: serde_json::to_vec(&json).map_err(looks::failed)?, etag: doc.meta.etag })
    }

    /// The next items of one section of a page, from where `offset` says: what a section's `more.url` answers.
    pub async fn section(&self, ask: Ask, id: &str, node: &str, offset: usize, season: &str) -> Result<Vec<u8>, Error> {
        let session = ask.viewer.session;
        let (mut page, vars, source) = self.choose(&ask, id).await?;
        self.lay_out_episodes(&ask, &mut page).await?;
        let setup = self.setup(&ask, id, vars, source).await?;
        let (node, season) = (node.to_owned(), season.to_owned());
        let items = self
            .rendering(ask, setup, move |ctx| {
                ws::render_section(&page, &node, offset, &season, ctx).map_err(render_error)
            })
            .await?;
        let json = serde_json::to_value(&items).map_err(looks::failed)?;
        // The items' buttons are the page's too.
        self.0.offered.add(session, id, &json);
        serde_json::to_vec(&json).map_err(looks::failed)
    }

    /// The main menu for this person on this device.
    pub async fn menu(&self, ask: Ask) -> Result<Rendered, Error> {
        let session = ask.viewer.session;
        let nav = self.published_menu().await?;
        let (json, etag) = self.render_menu(ask, nav).await?;
        self.0.offered.record(session, MENU, &json);
        Ok(Rendered { json: serde_json::to_vec(&json).map_err(looks::failed)?, etag })
    }

    /// The draft of a stored page (or the menu), else the version in use, as the administrator asking would see it.
    /// Nothing it offers can be run.
    pub async fn preview_draft(&self, ask: Ask, page: &str) -> Result<Rendered, Error> {
        let stored = self.stored(&ask.viewer, page).await?;
        let doc = stored.draft.or(stored.published).or(stored.stock).ok_or(Error::NotFound)?;
        if page == MENU_PAGE {
            let nav: ws::Navigation = serde_json::from_value(doc).map_err(looks::failed)?;
            let (json, etag) = self.render_menu(ask, Some(nav)).await?;
            return Ok(Rendered { json: serde_json::to_vec(&json).map_err(looks::failed)?, etag });
        }
        let vars = ask.params.clone();
        let doc = self.document(ask, page, page_of(doc)?, vars, "draft").await?;
        Ok(Rendered { json: serde_json::to_vec(&doc).map_err(looks::failed)?, etag: doc.meta.etag })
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
        let old = self.document(ask.clone(), page, was, vars.clone(), "draft").await?;
        let new = self.document(ask, page, is, vars, "draft").await?;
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
            Some(0) => stored_or_missing(ws::catalogue::stock_page(page).map(serde_json::to_value).transpose()),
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
        };
        let mut rows: Vec<(String, Vec<Item>)> = Vec::new();
        let ask_for = |source: Value| SourceRequest {
            source: source.as_object().cloned().unwrap_or_default(),
            limit: 10,
            ..SourceRequest::default()
        };
        if let Some(src) = self.0.sources.get("continueWatching") {
            match src.items(&ask, ask_for(json!({"type": "continueWatching"}))).await {
                Ok(res) => rows.push(("Continue watching".into(), res.items)),
                Err(e) => tracing::debug!(error = %e, "the Top Shelf has no continue watching"),
            }
        }
        if let Some(src) = self.0.sources.get("recentlyAdded") {
            for l in self.0.core.libraries(&ask.viewer).await? {
                if rows.len() >= 4 {
                    break;
                }
                let req = ask_for(json!({"type": "recentlyAdded", "library": l.id.to_string()}));
                if let Ok(res) = src.items(&ask, req).await
                    && !res.items.is_empty()
                {
                    rows.push((format!("New in {}", l.name), res.items));
                }
            }
        }
        let shelf = ws::top_shelf(&rows, &ws::profile_for("tv", class), TOP_SHELF_TTL);
        let json = serde_json::to_vec(&shelf).map_err(looks::failed)?;
        Ok(Rendered { etag: tag("ts", &json), json })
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
            let ctx = ws::RenderContext {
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
                resolver: Some(&sample::Sample),
                ..ws::RenderContext::default()
            };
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
        let own = wms_core::may_arrange(&ask.viewer) && self.0.core.settings().await?.page_personalisation;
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
        let personal: ws::Personal = serde_json::from_value(serde_json::Value::Object(personal))
            .map_err(|e| Error::Invalid(vec![("/personal".into(), format!("isn't an arrangement: {e}"))]))?;
        let wrong: Vec<(String, String)> = ws::validate_personal(&personal)
            .into_iter()
            .filter(|i| matches!(i.severity, ws::Severity::Error))
            .map(|i| (format!("/personal{}", i.path), i.message))
            .collect();
        if !wrong.is_empty() {
            return Err(Error::Invalid(wrong));
        }
        if whose == wms_core::ArrangedFor::Me && !self.0.core.settings().await?.page_personalisation {
            return Err(Error::Core(wms_core::Error::Conflict("Personalising pages is switched off on this server.")));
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
        for p in pages.iter().filter(|p| p.kind != "livetv") {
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

    /// A command the server knows: one of the catalogue's, or one an area declared under [`SERVER`].
    pub fn command(&self, op: &str) -> Option<&ws::catalogue::CommandSpec> {
        ws::catalogue::command(op).or_else(|| self.0.commands.get(op))
    }

    /// The most megabytes the upload action `name` takes, when the page last sent to this session for `screen` offered
    /// one of that name.
    pub fn upload_limit(&self, session: i64, screen: &str, name: &str) -> Option<u64> {
        self.0.offered.upload(session, screen, name)
    }

    /// Forgets what a session was offered, when it ends.
    pub fn forget(&self, session: i64) {
        self.0.offered.forget(session);
    }

    /// Renders a page into a document for this person, with the personal route set.
    async fn document(
        &self,
        ask: Ask,
        id: &str,
        mut page: ws::Page,
        vars: BTreeMap<String, String>,
        source: &'static str,
    ) -> Result<ws::Document, Error> {
        self.lay_out_episodes(&ask, &mut page).await?;
        let setup = self.setup(&ask, id, vars, source).await?;
        // Arrangements go through the API's own route.
        let url = format!("/api/v2/screens/{id}/personal");
        self.rendering(ask, setup, move |ctx| {
            let mut doc = ws::render(&page, ctx).map_err(render_error)?;
            if let Some(p) = doc.personal.as_mut() {
                p.url = url;
            }
            doc.meta.etag = ws::etag(&doc);
            Ok(doc)
        })
        .await
    }

    /// The menu, the stored one or the built-in one, rendered for this person: its JSON and its entity tag.
    async fn render_menu(&self, ask: Ask, nav: Option<ws::Navigation>) -> Result<(Value, String), Error> {
        let nav = nav.unwrap_or_else(|| ws::Navigation::clone(&ws::catalogue::catalogue().stock_navigation));
        let ui = self.ui_for(&ask.viewer).await?;
        let nav = modules::with_entries(nav, &ui);
        let named: Vec<String> = nav.items.iter().filter(|i| !i.page.is_empty()).map(|i| i.page.clone()).collect();
        let own: Vec<ws::Page> = read_pages(self.0.core.published_named(named).await?);
        let setup = self.setup(&ask, MENU_PAGE, BTreeMap::new(), "builtin").await?;
        let (look, form_factor) = (setup.looks.look, ask.form_factor.clone());
        let placements = setup.looks.placements.clone();
        let libraries = self.0.core.libraries(&ask.viewer).await?;
        self.rendering(ask, setup, move |ctx| {
            let menu_libraries: Vec<ws::MenuLibrary> = libraries
                .iter()
                .map(|l| ws::MenuLibrary {
                    id: l.id,
                    name: l.name.clone(),
                    kind: ask::library_kind(l.kind).into(),
                    count: 0,
                })
                .collect();
            let page = |id: &str| {
                own.iter().find(|p| p.id == id).or_else(|| ws::catalogue::stock_page(id)).or_else(|| ui.page(id))
            };
            let mut menu = ws::render_navigation(&nav, &page, &menu_libraries, ctx);
            let mut shell = ws::shell_for(look, &form_factor);
            shell.placements = placements;
            menu.shell = Some(shell);
            // Personal changes to the menu go through the API's own route.
            if let Some(p) = menu.personal.as_mut() {
                p.url = "/api/v2/menu/personal".into();
            }
            menu.etag = ws::menu_etag(&menu);
            let etag = menu.etag.clone();
            let json = serde_json::to_value(&menu).map_err(looks::failed)?;
            Ok((json, etag))
        })
        .await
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
        let ui = self.ui_for(&ask.viewer).await?;
        let mut scopes = self.scopes(&ask.viewer, &looks).await?;
        // A module's own colours, where nobody chose others.
        for (module, colours) in ui.scopes() {
            let chosen = scopes.entry(module).or_default();
            for (token, colour) in colours {
                chosen.entry(token).or_insert(colour);
            }
        }
        Ok(Setup { ui, vars, personal, source, looks, scopes })
    }

    /// Runs `work` on a blocking thread with the render context for this person, its sources answered.
    async fn rendering<T: Send + 'static>(
        &self,
        ask: Ask,
        setup: Setup,
        work: impl FnOnce(&ws::RenderContext<'_>) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let libraries = self.0.core.libraries(&ask.viewer).await?;
        let settings = self.0.core.settings().await?;
        let inner = self.0.clone();
        let handle = tokio::runtime::Handle::current();
        let job = tokio::task::spawn_blocking(move || {
            let bridge = Bridge {
                handle,
                ask: &ask,
                sources: &inner.sources,
                modules: inner.modules.get().map(AsRef::as_ref),
                settings: inner.settings.get().map(AsRef::as_ref),
                ui: &setup.ui.set,
                titles: inner.titles.as_deref(),
                libraries: &libraries,
            };
            let mut ctx = ask::context(&ask, &settings, &libraries);
            // The open tab is the page's own state, which its Tabs read.
            if let Some(tab) = setup.vars.get("tab") {
                ctx.params.insert("tab".into(), tab.clone());
            }
            ctx.vars = setup.vars;
            ctx.modules = setup.ui.on.clone();
            ctx.ui = Some(&setup.ui.set);
            ctx.personal = setup.personal;
            ctx.resolver = Some(&bridge);
            ctx.source = setup.source.into();
            ctx.experience = Some(setup.looks.look);
            ctx.placements = setup.looks.placements;
            ctx.scopes = setup.scopes;
            work(&ctx)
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
        let own = self.published(id, kind).await?;
        // An administrator's page comes before the built-in one it replaces.
        let mine = &own;
        let all = move || {
            mine.iter()
                .chain(theirs.iter().filter(move |s| !mine.iter().any(|o| o.id == s.id)))
                .chain(stock.iter().filter(move |s| !mine.iter().any(|o| o.id == s.id)))
        };
        let page = match id {
            "library" => {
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
                ws::select_page(all(), "library", l.id, kind, "")
            }
            "detail" => {
                let titles = self.0.titles.as_ref().ok_or(Error::NotFound)?;
                let s = titles.subject(ask).await.map_err(|e| match e {
                    SourceError::NotFound => Error::NotFound,
                    SourceError::Failed(m) => Error::Failed(m),
                })?;
                if s.library != 0 {
                    vars.insert("library".into(), s.library.to_string());
                }
                vars.insert("libraryKind".into(), s.library_kind.clone());
                ws::select_page(all(), "detail", s.library, &s.library_kind, &s.media_kind)
            }
            _ => all().find(|p| p.id == id),
        };
        let page = page.ok_or(Error::NotFound)?;
        let source = if own.iter().any(|o| std::ptr::eq(o, page)) { "config" } else { "builtin" };
        // An administrator's own page is left as they made it.
        let page = if source == "builtin" { ui.with_inserts(page.clone()) } else { page.clone() };
        Ok((page, vars, source))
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

/// The upload actions a rendered page offers: each one's name, and the most megabytes it takes.
fn uploads(json: &Value, into: &mut Vec<(String, u64)>) {
    walk(json, &mut |m| {
        if m.get("type").and_then(Value::as_str) == Some("upload")
            && let Some(params) = m.get("params").and_then(Value::as_object)
            && let Some(name) = params.get("name").and_then(Value::as_str).filter(|n| !n.is_empty())
        {
            let most = params.get("maxMb").and_then(Value::as_u64).unwrap_or(0);
            into.push((name.to_owned(), most));
        }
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
        assert_eq!(named, [("backup-file".to_owned(), 512)]);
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
