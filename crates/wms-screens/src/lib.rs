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
pub mod words;

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::Value;
use witty_screens as ws;
use wms_core::Core;
use wms_words::{Words, chosen, isolate};

pub use ask::Ask;
pub use ws::{Each, Facet, Item, SourceError, SourceRequest, SourceResult};

use offered::Offered;
use resolver::Bridge;

/// A future a source or page maker answers with.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Where the main menu's arrangement is kept: no page has this ID.
pub const MENU_PAGE: &str = ":menu";

/// The menu's own commands are recorded under this screen.
pub const MENU: &str = "menu";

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
    /// The sources areas declared, which pages may name.
    declared: ws::ModuleSet,
    /// The server's own commands areas declared, besides the catalogue's.
    commands: HashMap<String, ws::catalogue::CommandSpec>,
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

    /// Declares the data sources and commands an area's pages name, the way a module's screens file does, so that a
    /// page can use them, the renderer knows to ask for them and `runCommand` knows the commands. The server's own
    /// areas declare under [`SERVER`]: sources `server.<name>`, and bare commands that aren't the catalogue's.
    #[must_use]
    pub fn declare(mut self, ui: ws::ModuleUi) -> Self {
        self.declared.push(ui);
        self
    }

    /// The screens.
    pub fn build(self) -> Screens {
        // The catalogue is read on first use, not here: a server nobody asks for a page keeps its memory.
        Screens(Arc::new(Inner {
            core: self.core,
            sources: self.sources,
            titles: self.titles,
            pages: self.pages,
            commands: server_commands(&self.declared),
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

/// Draws with this arrangement. Answers whether the person only sees it: a guest gets what the owner arranged for
/// everyone, and can't change it, while the renderer uses an arrangement only for someone who can.
fn arranged_for(ctx: &mut ws::RenderContext<'_>, personal: Option<ws::Personal>) -> bool {
    let only_shown = personal.is_some() && !ctx.can_personalise;
    ctx.can_personalise |= only_shown;
    ctx.personal = personal;
    only_shown
}

impl Screens {
    /// Starts putting them together.
    pub fn builder(core: Core) -> Builder {
        Builder { core, sources: HashMap::new(), titles: None, pages: Vec::new(), declared: Vec::new() }
    }

    /// A page for this person on this device.
    pub async fn page(&self, ask: Ask, id: &str) -> Result<Rendered, Error> {
        let (mut page, mut vars) = self.choose(&ask, id).await?;
        let personal = self.arranged(&ask, id).await?;
        let libraries = self.0.core.libraries(&ask.viewer).await?;
        let settings = self.0.core.settings().await?;
        let inner = self.0.clone();
        let handle = tokio::runtime::Handle::current();
        let session = ask.viewer.session;
        let screen = id.to_owned();
        let screen_for_url = screen.clone();
        let job = tokio::task::spawn_blocking(move || {
            let words = Words::of(chosen(settings.ui_language, &ask.locale));
            words::page_texts(&mut page, &mut |s| words.put(s));
            let bridge = Bridge {
                handle,
                words: &words,
                ask: &ask,
                sources: &inner.sources,
                titles: inner.titles.as_deref(),
                libraries: &libraries,
            };
            let mut ctx = ask::context(&ask, &settings, &libraries);
            // The open tab is the page's own state, which its Tabs read.
            if let Some(tab) = vars.get("tab") {
                ctx.params.insert("tab".into(), tab.clone());
            }
            names_apart(&words, &mut ctx);
            if words.right_to_left()
                && let Some(name) = vars.get_mut("libraryName")
            {
                *name = isolate(name);
            }
            ctx.vars = vars;
            let only_shown = arranged_for(&mut ctx, personal);
            ctx.resolver = Some(&bridge);
            ctx.ui = Some(&inner.declared);
            let mut doc = ws::render(&page, &ctx).map_err(|e| match e {
                ws::RenderError::NotFound => Error::NotFound,
                ws::RenderError::Source(m) => Error::Failed(m),
            })?;
            if only_shown && let Some(p) = doc.personal.as_mut() {
                p.editable = false;
                p.allow.clear();
                p.sections.retain(|s| !s.hidden);
            }
            // Arrangements go through the API's own route.
            if let Some(p) = doc.personal.as_mut() {
                p.url = format!("/api/v2/screens/{screen_for_url}/personal");
            }
            if !words.is_english() {
                words::rendered_texts(&mut doc, &page, &mut |s| words.put(s));
            }
            doc.meta.etag = tag_for(ws::etag(&doc), words.language());
            let json = serde_json::to_value(&doc).map_err(|e| Error::Failed(e.to_string()))?;
            Ok::<_, Error>((json, doc.meta.etag, words.language()))
        });
        let (json, etag, language) = job.await.map_err(|e| Error::Failed(e.to_string()))??;
        self.0.offered.record(session, &screen, &json);
        Ok(Rendered { json: serde_json::to_vec(&json).map_err(|e| Error::Failed(e.to_string()))?, etag, language })
    }

    /// The main menu for this person on this device.
    pub async fn menu(&self, ask: Ask) -> Result<Rendered, Error> {
        let personal = self.arranged(&ask, MENU_PAGE).await?;
        let libraries = self.0.core.libraries(&ask.viewer).await?;
        let settings = self.0.core.settings().await?;
        let session = ask.viewer.session;
        let job = tokio::task::spawn_blocking(move || {
            let catalogue = ws::catalogue::catalogue();
            let words = Words::of(chosen(settings.ui_language, &ask.locale));
            let mut ctx = ask::context(&ask, &settings, &libraries);
            let look = ask::look();
            ctx.experience = look;
            let only_shown = arranged_for(&mut ctx, personal);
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
            if only_shown {
                menu.personal = None;
            }
            // Personal changes to the menu go through the API's own route.
            if let Some(p) = menu.personal.as_mut() {
                p.url = "/api/v2/menu/personal".into();
            }
            words::menu_texts(&mut menu, &mut |s| words.put(s));
            menu.etag = tag_for(ws::menu_etag(&menu), words.language());
            let json = serde_json::to_value(&menu).map_err(|e| Error::Failed(e.to_string()))?;
            Ok::<_, Error>((json, menu.etag, words.language()))
        });
        let (json, etag, language) = job.await.map_err(|e| Error::Failed(e.to_string()))??;
        self.0.offered.record(session, MENU, &json);
        Ok(Rendered { json: serde_json::to_vec(&json).map_err(|e| Error::Failed(e.to_string()))?, etag, language })
    }

    /// The arrangement a page (or, with [`MENU_PAGE`], the menu) is drawn with for this person.
    async fn arranged(&self, ask: &Ask, page: &str) -> Result<Option<ws::Personal>, Error> {
        let Some(json) = self.0.core.arrangement_in_use(&ask.viewer, page).await? else { return Ok(None) };
        // One that no longer reads (the renderer changed) is as good as none.
        Ok(serde_json::from_str(&json).ok())
    }

    /// Checks an arrangement someone sent for a page (or the menu) and keeps it, as the renderer reads it.
    pub async fn arrange(
        &self,
        viewer: &wms_core::Viewer,
        page: &str,
        whose: wms_core::ArrangedFor,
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
        let json = serde_json::to_string(&personal).map_err(|e| Error::Failed(e.to_string()))?;
        Ok(self.0.core.arrange(viewer, page, whose, json).await?)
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

fn number(s: Option<&String>) -> Result<i64, Error> {
    s.and_then(|s| s.parse().ok()).ok_or(Error::NotFound)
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
    });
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
