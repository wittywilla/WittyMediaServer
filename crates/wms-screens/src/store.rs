// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The pages and the menu administrators save whole: checked here with witty-screens, kept by the core with their
//! history, a draft and the version in use.

use serde_json::{Map, Value, json};
use witty_screens as ws;
use wms_core::{PageHead, PageVersion, Viewer};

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
}

/// The most pages one import brings.
const MOST_IMPORTED: usize = 200;

impl Screens {
    /// Every stored page and the menu (`:menu`), and which versions are in use.
    pub async fn stored_pages(&self, viewer: &Viewer) -> Result<Vec<PageHead>, Error> {
        Ok(self.0.core.stored_pages(viewer).await?)
    }

    /// A stored page or the menu: the version in use, the draft and the built-in one.
    pub async fn stored(&self, viewer: &Viewer, page: &str) -> Result<Stored, Error> {
        let core = &self.0.core;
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
        Ok(Stored { head, published, draft, stock })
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
    /// `publish`, for everyone. Gives the version's number.
    pub async fn save_page(
        &self,
        viewer: &Viewer,
        page: &str,
        document: Map<String, Value>,
        note: &str,
        publish: bool,
    ) -> Result<i64, Error> {
        let (json, kind) = self.checked(viewer, page, Value::Object(document), "/document").await?;
        Ok(self.0.core.save_page(viewer, page, &kind, json, note, publish).await?)
    }

    /// Shows everyone the draft.
    pub async fn publish_draft(&self, viewer: &Viewer, page: &str) -> Result<i64, Error> {
        Ok(self.0.core.publish_draft(viewer, page).await?)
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

    /// Checks every page (and the menu) of an export first, then keeps each as a draft or, with `publish`, for
    /// everyone. Gives how many were kept.
    pub async fn import_pages(
        &self,
        viewer: &Viewer,
        pages: Vec<Map<String, Value>>,
        menu: Option<Map<String, Value>>,
        publish: bool,
    ) -> Result<usize, Error> {
        if pages.len() > MOST_IMPORTED {
            return Err(Error::Invalid(vec![("/pages".into(), format!("has at most {MOST_IMPORTED} pages"))]));
        }
        let mut checked: Vec<(String, (String, String))> = Vec::new();
        let mut wrong = Vec::new();
        for (i, page) in pages.into_iter().enumerate() {
            let id = page.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
            if checked.iter().any(|(seen, _)| *seen == id) {
                wrong.push((format!("/pages/{i}/id"), "is there twice".into()));
                continue;
            }
            match self.checked(viewer, &id, Value::Object(page), &format!("/pages/{i}")).await {
                Ok(kept) => checked.push((id, kept)),
                Err(Error::Invalid(w)) => wrong.extend(w),
                Err(e) => return Err(e),
            }
        }
        if let Some(menu) = menu {
            match self.checked(viewer, MENU_PAGE, Value::Object(menu), "/menu").await {
                Ok(kept) => checked.push((MENU_PAGE.to_owned(), kept)),
                Err(Error::Invalid(w)) => wrong.extend(w),
                Err(e) => return Err(e),
            }
        }
        if !wrong.is_empty() {
            return Err(Error::Invalid(wrong));
        }
        let kept = checked.len();
        for (page, (json, kind)) in checked {
            self.0.core.save_page(viewer, &page, &kind, json, "Imported", publish).await?;
        }
        Ok(kept)
    }

    /// The presets the page editor offers, as the catalogue has them.
    pub fn presets(&self) -> Value {
        serde_json::to_value(&ws::catalogue::catalogue().presets).unwrap_or(Value::Null)
    }

    /// Applies a preset to a page: a page preset replaces it, a section preset is added at its end. Kept as the draft,
    /// or with `publish` for everyone. Gives the version's number.
    pub async fn apply_preset(&self, viewer: &Viewer, preset: &str, page: &str, publish: bool) -> Result<i64, Error> {
        let preset = ws::catalogue::catalogue().presets.iter().find(|p| p.id == preset).ok_or(Error::NotFound)?;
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
        self.save_page(viewer, page, doc, &format!("Preset {}", preset.id), publish).await
    }

    /// A page or the menu as witty-screens reads it, checked, as the JSON to keep and the page's kind.
    async fn checked(&self, viewer: &Viewer, page: &str, document: Value, at: &str) -> Result<(String, String), Error> {
        let (json, kind, issues) = if page == MENU_PAGE {
            let nav: ws::Navigation = serde_json::from_value(document)
                .map_err(|e| Error::Invalid(vec![(at.to_owned(), format!("isn't a menu: {e}"))]))?;
            let stored: Vec<String> = self
                .0
                .core
                .stored_pages(viewer)
                .await?
                .into_iter()
                .filter(|h| h.published.is_some())
                .map(|h| h.page)
                .collect();
            let exists = |id: &str| ws::catalogue::stock_page(id).is_some() || stored.iter().any(|s| s == id);
            let issues = ws::validate_navigation(&nav, &exists);
            (serde_json::to_string(&nav).map_err(failed)?, String::new(), issues)
        } else {
            let p: ws::Page = serde_json::from_value(document)
                .map_err(|e| Error::Invalid(vec![(at.to_owned(), format!("isn't a page: {e}"))]))?;
            if p.id != page {
                return Err(Error::Invalid(vec![(format!("{at}/id"), format!("must be {page:?}, the page's ID"))]));
            }
            let issues = ws::validate_page(&p, &ws::ModuleSet::default());
            (serde_json::to_string(&p).map_err(failed)?, p.kind.clone(), issues)
        };
        let wrong: Vec<(String, String)> = issues
            .into_iter()
            .filter(|i| i.severity == ws::Severity::Error)
            .map(|i| (format!("{at}{}", i.path), i.message))
            .collect();
        if wrong.is_empty() { Ok((json, kind)) } else { Err(Error::Invalid(wrong)) }
    }
}

/// The built-in page or menu, as JSON.
fn stock_json(page: &str) -> Result<Option<Value>, Error> {
    if page == MENU_PAGE {
        return serde_json::to_value(&ws::catalogue::catalogue().stock_navigation).map(Some).map_err(failed);
    }
    ws::catalogue::stock_page(page).map(serde_json::to_value).transpose().map_err(failed)
}

/// Whether a page's ID can be stored: the catalogue's rule, or the menu's.
pub fn storable(page: &str) -> bool {
    page == MENU_PAGE || ws::valid_id(page)
}
