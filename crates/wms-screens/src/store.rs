// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The pages and the menu administrators save whole: checked here with witty-screens, kept by the core with their
//! history, a draft and the version in use.

use serde_json::{Map, Value, json};
use witty_screens as ws;
use wms_core::{PageHead, PageToSave, PageVersion, Viewer};

use crate::looks::failed;
use crate::{Error, MENU_PAGE, Screens};

/// A stored page or menu: the version in use and the draft, as JSON.
#[derive(Debug, Clone)]
pub struct Stored {
    /// Which versions are in use.
    pub head: Option<PageHead>,
    /// The version the apps are shown, or the built-in one.
    pub published: Option<Value>,
    /// The draft.
    pub draft: Option<Value>,
    /// The built-in page or menu, when there is one.
    pub stock: Option<Value>,
    /// What a save of it says it was made from.
    pub revision: String,
    /// What the checker says of what everyone is shown.
    pub issues: Vec<ws::Issue>,
    /// What it says of the draft.
    pub draft_issues: Vec<ws::Issue>,
}

/// Where a page in the list comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageFrom {
    /// It ships with the server.
    Builtin,
    /// An administrator's, in place of a built-in one.
    Replaced,
    /// An administrator's own.
    Custom,
}

/// One page, or the menu, in the editor's list.
#[derive(Debug, Clone)]
pub struct Listed {
    /// The page's ID, or `:menu`.
    pub page: String,
    /// What it is called.
    pub title: String,
    /// Its kind; "" for the menu.
    pub kind: String,
    /// Where the one in use comes from.
    pub from: PageFrom,
    /// The versions in use, when it was ever saved.
    pub head: Option<PageHead>,
}

/// Every page there is, and what a whole replacement says it was made from.
#[derive(Debug, Clone)]
pub struct Listing {
    /// The built-in pages and menu, then the administrator's own.
    pub pages: Vec<Listed>,
    /// The store's revision.
    pub revision: String,
}

/// The most pages one import brings.
const MOST_IMPORTED: usize = 200;

impl Screens {
    /// Every page there is, built-in ones included, and the menu (`:menu`).
    pub async fn page_list(&self, viewer: &Viewer) -> Result<Listing, Error> {
        let core = &self.0.core;
        let revision = core.pages_revision(viewer).await?;
        let mut heads = core.stored_pages(viewer).await?;
        let mut pages = Vec::new();
        let catalogue = ws::catalogue::catalogue();
        let shipped = catalogue.stock_pages.iter().map(|p| (p.id.clone(), p.title.clone(), p.kind.clone())).chain([(
            MENU_PAGE.to_owned(),
            "Menu".to_owned(),
            String::new(),
        )]);
        for (page, title, kind) in shipped {
            let head = heads.iter().position(|h| h.page == page).map(|i| heads.remove(i));
            let from = match head.as_ref().and_then(|h| h.published) {
                Some(_) => PageFrom::Replaced,
                None => PageFrom::Builtin,
            };
            pages.push(Listed { page, title, kind, from, head });
        }
        for head in heads {
            let Some(version) = head.draft.or(head.published) else {
                // Put back: only its history is left.
                continue;
            };
            let doc: ws::Page =
                serde_json::from_str(&core.page_version(viewer, &head.page, version).await?).map_err(failed)?;
            let page = head.page.clone();
            pages.push(Listed { page, title: doc.title, kind: doc.kind, from: PageFrom::Custom, head: Some(head) });
        }
        Ok(Listing { pages, revision })
    }

    /// A stored page or the menu: the version in use, the draft, the built-in one and what the checker says.
    pub async fn stored(&self, viewer: &Viewer, page: &str) -> Result<Stored, Error> {
        let core = &self.0.core;
        let revision = core.page_revision(viewer, page).await?;
        let head = core.page_head(viewer, page).await?;
        let read = |json: String| serde_json::from_str::<Value>(&json).map_err(failed);
        let published = match head.as_ref().and_then(|h| h.published) {
            Some(v) => Some(read(core.page_version(viewer, page, v).await?)?),
            None => None,
        };
        let draft = match head.as_ref().and_then(|h| h.draft) {
            Some(v) => Some(read(core.page_version(viewer, page, v).await?)?),
            None => None,
        };
        let stock = stock_json(page)?;
        if head.is_none() && stock.is_none() {
            return Err(Error::NotFound);
        }
        let ui = self.ui().await?;
        let known = self.published_ids(viewer).await?;
        let issues = |doc: Option<&Value>| doc.map(|d| examine(page, d.clone(), &known, &ui.set).1).unwrap_or_default();
        let (issues, draft_issues) = (issues(published.as_ref().or(stock.as_ref())), issues(draft.as_ref()));
        Ok(Stored { head, published, draft, stock, revision, issues, draft_issues })
    }

    /// Checks pages and a menu without keeping anything: what the checker says, each path from the request's root.
    pub async fn check_pages(
        &self,
        viewer: &Viewer,
        pages: Vec<Map<String, Value>>,
        menu: Option<Map<String, Value>>,
    ) -> Result<Vec<ws::Issue>, Error> {
        if !viewer.is_admin() {
            return Err(Error::Core(wms_core::Error::NotAllowed("That takes an administrator.")));
        }
        if pages.len() > MOST_IMPORTED {
            return Err(Error::Invalid(vec![("/pages".into(), format!("has at most {MOST_IMPORTED} pages"))]));
        }
        let ui = self.ui().await?;
        let mut known = self.published_ids(viewer).await?;
        known.extend(pages.iter().map(id_of));
        let mut found = Vec::new();
        let menu = menu.map(|m| (MENU_PAGE.to_owned(), "/menu".to_owned(), m));
        let pages = pages.into_iter().enumerate().map(|(i, p)| (id_of(&p), format!("/pages/{i}"), p));
        for (id, at, document) in pages.chain(menu) {
            let issues = examine(&id, Value::Object(document), &known, &ui.set).1;
            found.extend(issues.into_iter().map(|i| ws::Issue { path: format!("{at}{}", i.path), ..i }));
        }
        Ok(found)
    }

    /// The versions of a page, newest first.
    pub async fn page_history(&self, viewer: &Viewer, page: &str) -> Result<Vec<PageVersion>, Error> {
        Ok(self.0.core.page_history(viewer, page).await?)
    }

    /// One version of a page, as JSON.
    pub async fn page_version(&self, viewer: &Viewer, page: &str, version: i64) -> Result<Value, Error> {
        let json = self.0.core.page_version(viewer, page, version).await?;
        serde_json::from_str(&json).map_err(failed)
    }

    /// Checks a whole page (or, for `:menu`, the menu) an administrator sent and keeps it as the draft or, with
    /// `publish`, for everyone. With `from`, the revision it was opened at, it's refused when the page changed since.
    /// Gives the version's number.
    pub async fn save_page(
        &self,
        viewer: &Viewer,
        page: &str,
        document: Map<String, Value>,
        note: &str,
        publish: bool,
        from: Option<String>,
    ) -> Result<i64, Error> {
        let ui = self.ui().await?;
        let known = self.published_ids(viewer).await?;
        let page = checked(page, Value::Object(document), "/document", &known, &ui.set)?;
        Ok(self.0.core.save_page(viewer, page, note, publish, from).await?)
    }

    /// Shows everyone the draft; `over` even when the page was published again since it was begun.
    pub async fn publish_draft(&self, viewer: &Viewer, page: &str, over: bool) -> Result<i64, Error> {
        Ok(self.0.core.publish_draft(viewer, page, over).await?)
    }

    /// Throws the draft away.
    pub async fn drop_draft(&self, viewer: &Viewer, page: &str) -> Result<(), Error> {
        Ok(self.0.core.drop_draft(viewer, page).await?)
    }

    /// Shows everyone the built-in page (or menu) again.
    pub async fn unpublish_page(&self, viewer: &Viewer, page: &str) -> Result<(), Error> {
        Ok(self.0.core.unpublish_page(viewer, page).await?)
    }

    /// Shows everyone an earlier version again.
    pub async fn roll_back_page(&self, viewer: &Viewer, page: &str, version: i64) -> Result<i64, Error> {
        Ok(self.0.core.roll_back_page(viewer, page, version).await?)
    }

    /// Every page and the menu in use that an administrator saved, as one document to import elsewhere.
    pub async fn export_pages(&self, viewer: &Viewer) -> Result<Value, Error> {
        let mut pages = Vec::new();
        let mut menu = Value::Null;
        for head in self.0.core.stored_pages(viewer).await? {
            let Some(v) = head.published else { continue };
            let doc: Value =
                serde_json::from_str(&self.0.core.page_version(viewer, &head.page, v).await?).map_err(failed)?;
            if head.page == MENU_PAGE {
                menu = doc;
            } else {
                pages.push(doc);
            }
        }
        let mut out = json!({"sdui": ws::VERSION, "pages": pages});
        if !menu.is_null() {
            out["menu"] = menu;
        }
        Ok(out)
    }

    /// Checks every page (and the menu) of an export first, then keeps all of them as drafts or, with `publish`, for
    /// everyone. With `replacing`, the store's revision, they take the place of everything stored. Gives how many were
    /// kept.
    pub async fn import_pages(
        &self,
        viewer: &Viewer,
        pages: Vec<Map<String, Value>>,
        menu: Option<Map<String, Value>>,
        publish: bool,
        replacing: Option<String>,
    ) -> Result<usize, Error> {
        if pages.len() > MOST_IMPORTED {
            return Err(Error::Invalid(vec![("/pages".into(), format!("has at most {MOST_IMPORTED} pages"))]));
        }
        // The menu may name a page that comes with it.
        let ui = self.ui().await?;
        let mut known = self.published_ids(viewer).await?;
        known.extend(pages.iter().map(id_of));
        let mut kept: Vec<PageToSave> = Vec::new();
        let mut wrong = Vec::new();
        let menu = menu.map(|m| (MENU_PAGE.to_owned(), "/menu".to_owned(), m));
        let pages = pages.into_iter().enumerate().map(|(i, p)| (id_of(&p), format!("/pages/{i}"), p));
        for (id, at, document) in pages.chain(menu) {
            if kept.iter().any(|k| k.page == id) {
                wrong.push((format!("{at}/id"), "is there twice".into()));
                continue;
            }
            match checked(&id, Value::Object(document), &at, &known, &ui.set) {
                Ok(page) => kept.push(page),
                Err(Error::Invalid(w)) => wrong.extend(w),
                Err(e) => return Err(e),
            }
        }
        if !wrong.is_empty() {
            return Err(Error::Invalid(wrong));
        }
        let count = kept.len();
        self.0.core.save_pages(viewer, kept, "Imported", publish, replacing).await?;
        Ok(count)
    }

    /// The catalogue for editors: WittyScreens' own with what the modules that are on add to it, and under `modules`
    /// what each of them brings, so an editor can say where a page, a row or a menu entry comes from.
    pub async fn catalogue(&self) -> Result<Value, Error> {
        let ui = self.ui().await?;
        let inner = self.0.clone();
        let make = move || -> Result<Value, serde_json::Error> {
            let mut all = serde_json::to_value(ui.catalogue())?;
            let brought = inner.modules.get().map(|m| m.brought(&[], &[])).unwrap_or_default();
            let modules: Vec<ws::ModuleUi> = brought.into_iter().flat_map(|b| b.screens).collect();
            all["modules"] = serde_json::to_value(modules)?;
            Ok(all)
        };
        tokio::task::spawn_blocking(make).await.map_err(failed)?.map_err(failed)
    }

    /// The presets the page editor offers: the catalogue's, then the modules'.
    pub async fn presets(&self) -> Result<Vec<ws::catalogue::Preset>, Error> {
        let mut all = ws::catalogue::catalogue().presets.to_vec();
        all.extend(self.ui().await?.presets());
        Ok(all)
    }

    /// Applies a preset to a page: a page preset replaces it, a section preset is added at its end. Kept as the draft,
    /// or with `publish` for everyone. Gives the version's number.
    pub async fn apply_preset(&self, viewer: &Viewer, preset: &str, page: &str, publish: bool) -> Result<i64, Error> {
        let preset = self.presets().await?.into_iter().find(|p| p.id == preset).ok_or(Error::NotFound)?;
        let made = match (&preset.page, &preset.section) {
            (Some(p), _) => ws::Page { id: page.to_owned(), ..p.clone() },
            (None, Some(section)) => {
                let now = self.stored(viewer, page).await?;
                let base = now.draft.or(now.published).or(now.stock).ok_or(Error::NotFound)?;
                let mut base: ws::Page = serde_json::from_value(base).map_err(failed)?;
                let mut section = section.clone();
                let taken = |id: &str| base.sections.iter().any(|s| s.id == id);
                let stem = section.id.clone();
                let mut n = 2;
                while taken(&section.id) {
                    section.id = format!("{stem}-{n}");
                    n += 1;
                }
                base.sections.push(section);
                base
            }
            (None, None) => return Err(Error::NotFound),
        };
        let Value::Object(doc) = serde_json::to_value(&made).map_err(failed)? else {
            return Err(Error::Failed("a page isn't an object".into()));
        };
        self.save_page(viewer, page, doc, &format!("Preset {}", preset.id), publish, None).await
    }

    /// The IDs of the pages an administrator published: a menu may name them.
    async fn published_ids(&self, viewer: &Viewer) -> Result<Vec<String>, Error> {
        let stored = self.0.core.stored_pages(viewer).await?;
        Ok(stored.into_iter().filter(|h| h.published.is_some()).map(|h| h.page).collect())
    }
}

fn id_of(page: &Map<String, Value>) -> String {
    page.get("id").and_then(Value::as_str).unwrap_or_default().to_owned()
}

/// A page (or, for `:menu`, the menu) as witty-screens reads it and what's wrong with it: the JSON to keep, when it
/// could be read, and the checker's findings, each path from the document's root.
fn examine(
    page: &str,
    document: Value,
    known: &[String],
    declared: &ws::ModuleSet,
) -> (Option<PageToSave>, Vec<ws::Issue>) {
    let error = |path: &str, message: String| ws::Issue {
        path: path.to_owned(),
        severity: ws::Severity::Error,
        message,
        fix: String::new(),
    };
    let keep = |kind: String, json: Result<String, serde_json::Error>| {
        json.ok().map(|document| PageToSave { page: page.to_owned(), kind, document })
    };
    if page == MENU_PAGE {
        let nav: ws::Navigation = match serde_json::from_value(document) {
            Ok(nav) => nav,
            Err(e) => return (None, vec![error("", format!("isn't a menu: {e}"))]),
        };
        let exists = |id: &str| ws::catalogue::stock_page(id).is_some() || known.iter().any(|s| s == id);
        let issues = ws::validate_navigation(&nav, &exists);
        return (keep(String::new(), serde_json::to_string(&nav)), issues);
    }
    let p: ws::Page = match serde_json::from_value(document) {
        Ok(p) => p,
        Err(e) => return (None, vec![error("", format!("isn't a page: {e}"))]),
    };
    let mut issues = ws::validate_page(&p, declared);
    if p.id != page {
        issues.push(error("/id", format!("must be {page:?}, the page's ID")));
    }
    if !storable(&p.id) || p.id == MENU_PAGE {
        issues.push(error("/id", "isn't a page's ID".into()));
    }
    if let Some(shipped) = ws::catalogue::stock_page(&p.id)
        && shipped.kind != p.kind
    {
        issues.push(error("/kind", format!("must be {:?}, the kind of the built-in page it replaces", shipped.kind)));
    }
    (keep(p.kind.clone(), serde_json::to_string(&p)), issues)
}

/// The page to keep, or everything that stops it being kept.
fn checked(
    page: &str,
    document: Value,
    at: &str,
    known: &[String],
    declared: &ws::ModuleSet,
) -> Result<PageToSave, Error> {
    let (kept, issues) = examine(page, document, known, declared);
    let wrong: Vec<(String, String)> = issues
        .into_iter()
        .filter(|i| i.severity == ws::Severity::Error)
        .map(|i| (format!("{at}{}", i.path), i.message))
        .collect();
    match kept {
        Some(page) if wrong.is_empty() => Ok(page),
        _ => Err(Error::Invalid(wrong)),
    }
}

/// The built-in page or menu, as JSON.
fn stock_json(page: &str) -> Result<Option<Value>, Error> {
    if page == MENU_PAGE {
        return serde_json::to_value(&ws::catalogue::catalogue().stock_navigation).map(Some).map_err(failed);
    }
    crate::builtin::stock_page(page).map(serde_json::to_value).transpose().map_err(failed)
}

/// Whether a page's ID can be stored: the catalogue's rule, or the menu's.
pub fn storable(page: &str) -> bool {
    page == MENU_PAGE || ws::valid_id(page)
}
