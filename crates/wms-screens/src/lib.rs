// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pages and the main menu for the apps.
//!
//! `witty-screens` renders a page for one person on one device and reads nothing itself. This crate gives it what it
//! needs: the page (a built-in one, or one an area of the server makes, such as an administrator's screen), who is
//! asking and on what, and the answers to the page's data sources, which the areas that own the data register here.
//! It also remembers which commands each page offered to each session, so a command is only run from a page that
//! offered it to that person.
//!
//! Rendering is synchronous and holds the page in one thread, so it runs on a blocking thread. A data source is
//! asynchronous: the resolver waits for it there.

mod ask;
mod offered;
mod resolver;

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::Value;
use witty_screens as ws;
use wms_core::Core;

pub use ask::Ask;
pub use ws::{Facet, Item, SourceError, SourceRequest, SourceResult};

use offered::Offered;
use resolver::Bridge;

/// A future a source or page maker answers with.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The menu's own commands are recorded under this screen.
pub const MENU: &str = "menu";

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
    /// The sources and commands areas declared, which pages may name.
    declared: ws::ModuleSet,
    offered: Offered,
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

    /// Declares the data sources and commands an area's pages name (`<area>.<name>`), the way a module's screens file
    /// does, so that a page can use them and the renderer knows to ask for them.
    #[must_use]
    pub fn declare(mut self, ui: ws::ModuleUi) -> Self {
        self.declared.push(ui);
        self
    }

    /// The screens.
    pub fn build(self) -> Screens {
        // The catalogue is read on first use; read it now rather than in someone's first page.
        let _ = ws::catalogue::catalogue();
        Screens(Arc::new(Inner {
            core: self.core,
            sources: self.sources,
            titles: self.titles,
            pages: self.pages,
            declared: ws::ModuleSet::new(self.declared),
            offered: Offered::default(),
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

impl Screens {
    /// Starts putting them together.
    pub fn builder(core: Core) -> Builder {
        Builder { core, sources: HashMap::new(), titles: None, pages: Vec::new(), declared: Vec::new() }
    }

    /// A page for this person on this device.
    pub async fn page(&self, ask: Ask, id: &str) -> Result<Rendered, Error> {
        let (page, vars) = self.choose(&ask, id).await?;
        let libraries = self.0.core.libraries(&ask.viewer).await?;
        let settings = self.0.core.settings().await?;
        let inner = self.0.clone();
        let handle = tokio::runtime::Handle::current();
        let session = ask.viewer.session;
        let screen = id.to_owned();
        let job = tokio::task::spawn_blocking(move || {
            let bridge = Bridge {
                handle,
                ask: &ask,
                sources: &inner.sources,
                titles: inner.titles.as_deref(),
                libraries: &libraries,
            };
            let mut ctx = ask::context(&ask, &settings, &libraries);
            ctx.vars = vars;
            ctx.resolver = Some(&bridge);
            ctx.ui = Some(&inner.declared);
            let doc = ws::render(&page, &ctx).map_err(|e| match e {
                ws::RenderError::NotFound => Error::NotFound,
                ws::RenderError::Source(m) => Error::Failed(m),
            })?;
            let etag = ws::etag(&doc);
            let json = serde_json::to_value(&doc).map_err(|e| Error::Failed(e.to_string()))?;
            Ok::<_, Error>((json, etag))
        });
        let (json, etag) = job.await.map_err(|e| Error::Failed(e.to_string()))??;
        self.0.offered.record(session, &screen, &json);
        Ok(Rendered { json: serde_json::to_vec(&json).map_err(|e| Error::Failed(e.to_string()))?, etag })
    }

    /// The main menu for this person on this device.
    pub async fn menu(&self, ask: Ask) -> Result<Rendered, Error> {
        let libraries = self.0.core.libraries(&ask.viewer).await?;
        let settings = self.0.core.settings().await?;
        let session = ask.viewer.session;
        let job = tokio::task::spawn_blocking(move || {
            let catalogue = ws::catalogue::catalogue();
            let mut ctx = ask::context(&ask, &settings, &libraries);
            let look = ask::look();
            ctx.experience = look;
            let menu_libraries: Vec<ws::MenuLibrary> = libraries
                .iter()
                .map(|l| ws::MenuLibrary {
                    id: l.id,
                    name: l.name.clone(),
                    kind: ask::library_kind(l.kind).into(),
                    count: 0,
                })
                .collect();
            let mut menu =
                ws::render_navigation(&catalogue.stock_navigation, &ws::catalogue::stock_page, &menu_libraries, &ctx);
            if let Some(look) = look {
                menu.shell = Some(ws::shell_for(look, &ask.form_factor));
            }
            // Personal changes to the menu go through the API's own route.
            if let Some(p) = menu.personal.as_mut() {
                p.url = "/api/v2/menu/personal".into();
            }
            menu.etag = ws::menu_etag(&menu);
            let etag = menu.etag.clone();
            let json = serde_json::to_value(&menu).map_err(|e| Error::Failed(e.to_string()))?;
            Ok::<_, Error>((json, etag))
        });
        let (json, etag) = job.await.map_err(|e| Error::Failed(e.to_string()))??;
        self.0.offered.record(session, MENU, &json);
        Ok(Rendered { json: serde_json::to_vec(&json).map_err(|e| Error::Failed(e.to_string()))?, etag })
    }

    /// Whether the page (or the menu) last sent to this session offered the command. A button that wasn't shown
    /// is no permission: the command's own handler checks that too.
    pub fn offered(&self, session: i64, screen: &str, op: &str) -> bool {
        self.0.offered.has(session, screen, op) || self.0.offered.has(session, MENU, op)
    }

    /// Forgets what a session was offered, when it ends.
    pub fn forget(&self, session: i64) {
        self.0.offered.forget(session);
    }

    /// The page an id names, and what it was opened with.
    async fn choose(&self, ask: &Ask, id: &str) -> Result<(ws::Page, BTreeMap<String, String>), Error> {
        let mut vars = ask.params.clone();
        if let Some(maker) = self.0.pages.iter().find(|p| id.starts_with(p.prefix())) {
            let page = maker.page(ask, id).await?.ok_or(Error::NotFound)?;
            return Ok((page, vars));
        }
        let stock = &ws::catalogue::catalogue().stock_pages;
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
                ws::select_page(stock, "library", l.id, kind, "")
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
                ws::select_page(stock, "detail", s.library, &s.library_kind, &s.media_kind)
            }
            _ => ws::catalogue::stock_page(id),
        };
        Ok((page.ok_or(Error::NotFound)?.clone(), vars))
    }
}

fn number(s: Option<&String>) -> Result<i64, Error> {
    s.and_then(|s| s.parse().ok()).ok_or(Error::NotFound)
}

/// The commands a rendered page or menu offers: every action of type command, wherever it is.
fn commands(json: &Value, into: &mut Vec<String>) {
    match json {
        Value::Object(m) => {
            if m.get("type").and_then(Value::as_str) == Some("command")
                && let Some(op) = m.get("op").and_then(Value::as_str)
            {
                into.push(op.to_owned());
            }
            m.values().for_each(|v| commands(v, into));
        }
        Value::Array(a) => a.iter().for_each(|v| commands(v, into)),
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
            {"items": [{"actions": [{"type": "navigate", "to": "/x"}, {"type": "command", "op": "watched.set"}]}]}
        ]});
        let mut found = Vec::new();
        commands(&page, &mut found);
        assert_eq!(found, ["watchLater.add", "watched.set"]);
    }
}
