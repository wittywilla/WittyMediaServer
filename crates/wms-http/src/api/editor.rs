// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The page editor's store: pages and the menu administrators save whole, their history, drafts, export, import and
//! presets.

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use serde_json::Value;
use witty_client_api::types::{
    ImportedScreens, PresetApply, PublishScreenDraftQuery, SavedVersion, ScreenBundle, ScreenCheck, ScreenDiff,
    ScreenFindings, ScreenIssue, ScreenRequest, ScreenSave, ScreenSource, ScreenVersion, ScreenVersionList,
    StoredScreen, StoredScreenHead, StoredScreenList,
};
use wms_api::server::EditorApi;
use wms_api::{Outcome, Problem};
use wms_screens::{MENU_PAGE, PageFrom, storable};

use crate::api::screens::{ask, json_answer, screen_problem};
use crate::{App, Caller};

impl EditorApi for App {
    async fn list_stored_screens(&self, caller: Caller) -> Outcome<StoredScreenList> {
        let listing = self.screens.page_list(caller.viewer()?).await.map_err(screen_problem)?;
        let screens = listing
            .pages
            .into_iter()
            .map(|p| StoredScreenHead {
                page: outward(&p.page).to_owned(),
                title: p.title,
                kind: p.kind,
                source: match p.from {
                    PageFrom::Builtin => ScreenSource::Builtin,
                    PageFrom::Replaced => ScreenSource::Replaced,
                    PageFrom::Custom => ScreenSource::Custom,
                },
                published: p.head.as_ref().and_then(|h| h.published),
                draft: p.head.as_ref().and_then(|h| h.draft),
                saved_at: p.head.as_ref().map(|h| h.saved_at),
            })
            .collect();
        Ok(StoredScreenList { screens, revision: listing.revision }.into())
    }

    async fn get_stored_screen(&self, caller: Caller, page_id: String) -> Outcome<StoredScreen> {
        let page = inward(&page_id)?;
        let s = self.screens.stored(caller.viewer()?, page).await.map_err(screen_problem)?;
        let object = |v: Option<Value>| match v {
            Some(Value::Object(m)) => Some(m),
            _ => None,
        };
        Ok(StoredScreen {
            page: page_id,
            published: s.head.as_ref().and_then(|h| h.published),
            draft: s.head.as_ref().and_then(|h| h.draft),
            in_use: object(s.published.or(s.stock.clone())),
            draft_document: object(s.draft),
            built_in: object(s.stock),
            revision: s.revision,
            issues: s.issues.into_iter().map(finding).collect(),
            draft_issues: s.draft_issues.into_iter().map(finding).collect(),
        }
        .into())
    }

    async fn check_screens(&self, caller: Caller, body: ScreenCheck) -> Outcome<ScreenFindings> {
        let pages = body.pages.unwrap_or_default();
        let found = self.screens.check_pages(caller.viewer()?, pages, body.menu).await.map_err(screen_problem)?;
        Ok(ScreenFindings { issues: found.into_iter().map(finding).collect() }.into())
    }

    async fn get_screen_catalogue(&self, _: Caller) -> Outcome<Response> {
        Ok(json_answer(&self.screens.catalogue().await.map_err(screen_problem)?)?.into())
    }

    async fn save_stored_screen(&self, caller: Caller, page_id: String, body: ScreenSave) -> Outcome<SavedVersion> {
        let page = inward(&page_id)?;
        let note = body.note.unwrap_or_default();
        let from = body.revision.unwrap_or_else(|| wms_core::NEVER_SAVED.to_owned());
        let version = self
            .screens
            .save_page(caller.viewer()?, page, body.document, &note, body.publish, Some(from))
            .await
            .map_err(screen_problem)?;
        Ok(SavedVersion { version }.into())
    }

    async fn reset_stored_screen(&self, caller: Caller, page_id: String) -> Outcome<()> {
        let page = inward(&page_id)?;
        self.screens.unpublish_page(caller.viewer()?, page).await.map_err(screen_problem)?;
        Ok(().into())
    }

    async fn publish_screen_draft(
        &self,
        caller: Caller,
        page_id: String,
        query: PublishScreenDraftQuery,
    ) -> Outcome<SavedVersion> {
        let page = inward(&page_id)?;
        let over = query.overwrite.unwrap_or_default();
        let version = self.screens.publish_draft(caller.viewer()?, page, over).await.map_err(screen_problem)?;
        Ok(SavedVersion { version }.into())
    }

    async fn drop_screen_draft(&self, caller: Caller, page_id: String) -> Outcome<()> {
        let page = inward(&page_id)?;
        self.screens.drop_draft(caller.viewer()?, page).await.map_err(screen_problem)?;
        Ok(().into())
    }

    async fn preview_screen_draft(&self, caller: Caller, page_id: String, body: ScreenRequest) -> Outcome<Response> {
        let page = inward(&page_id)?;
        let shown = self
            .screens
            .preview_draft(ask(&caller, body, self.server_can().await?)?, page)
            .await
            .map_err(screen_problem)?;
        let private = (header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
        let json = (header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
        Ok(([private, json], shown.json).into_response().into())
    }

    async fn diff_screen(&self, caller: Caller, page_id: String, body: ScreenDiff) -> Outcome<Response> {
        let page = inward(&page_id)?;
        let ScreenDiff { from, to, device } = body;
        let patches = self
            .screens
            .diff_page(ask(&caller, device, self.server_can().await?)?, page, from, to)
            .await
            .map_err(screen_problem)?;
        Ok(json_answer(&patches)?.into())
    }

    async fn list_screen_versions(&self, caller: Caller, page_id: String) -> Outcome<ScreenVersionList> {
        let page = inward(&page_id)?;
        let viewer = caller.viewer()?;
        let history = self.screens.page_history(viewer, page).await.map_err(screen_problem)?;
        let head = self.screens.stored(viewer, page).await.ok().and_then(|s| s.head);
        let (published, draft) = head.map_or((None, None), |h| (h.published, h.draft));
        let versions = history
            .into_iter()
            .map(|v| ScreenVersion {
                version: v.id,
                saved_at: v.saved_at,
                saved_by: v.saved_by,
                note: v.note,
                published: published == Some(v.id),
                draft: draft == Some(v.id),
            })
            .collect();
        Ok(ScreenVersionList { versions }.into())
    }

    async fn get_screen_version(&self, caller: Caller, page_id: String, version: String) -> Outcome<Response> {
        let page = inward(&page_id)?;
        let version = number(&version)?;
        let doc = self.screens.page_version(caller.viewer()?, page, version).await.map_err(screen_problem)?;
        Ok(json_answer(&doc)?.into())
    }

    async fn roll_back_screen(&self, caller: Caller, page_id: String, version: String) -> Outcome<SavedVersion> {
        let page = inward(&page_id)?;
        let version = number(&version)?;
        let version = self.screens.roll_back_page(caller.viewer()?, page, version).await.map_err(screen_problem)?;
        Ok(SavedVersion { version }.into())
    }

    async fn export_screens(&self, caller: Caller) -> Outcome<Response> {
        let bundle = self.screens.export_pages(caller.viewer()?).await.map_err(screen_problem)?;
        let mut response = json_answer(&bundle)?;
        let file = HeaderValue::from_static("attachment; filename=\"screens.json\"");
        response.headers_mut().insert(header::CONTENT_DISPOSITION, file);
        Ok(response.into())
    }

    async fn import_screens(&self, caller: Caller, body: ScreenBundle) -> Outcome<ImportedScreens> {
        if body.sdui.is_some_and(|v| i64::from(v) != i64::from(witty_screens::VERSION)) {
            return Err(Problem::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "other_version",
                "That export is from another SDUI",
            )
            .detail(format!("This server reads version {} only.", witty_screens::VERSION))
            .field("/sdui"));
        }
        let ScreenBundle { pages, menu, publish, replace, revision, .. } = body;
        let replacing = match (replace.unwrap_or_default(), revision) {
            (false, _) => None,
            (true, Some(revision)) => Some(revision),
            (true, None) => {
                return Err(Problem::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "invalid",
                    "That didn't work. Reload the page and try again.",
                )
                .wrong("/revision", "Replacing everything needs the revision the list gave."));
            }
        };
        let kept = self
            .screens
            .import_pages(caller.viewer()?, pages, menu, publish, replacing)
            .await
            .map_err(screen_problem)?;
        Ok(ImportedScreens { kept: i32::try_from(kept).unwrap_or(i32::MAX) }.into())
    }

    async fn list_screen_presets(&self, _: Caller) -> Outcome<Response> {
        let presets = self.screens.presets().await.map_err(screen_problem)?;
        Ok(json_answer(&serde_json::json!({"presets": presets}))?.into())
    }

    async fn apply_screen_preset(&self, caller: Caller, preset_id: String, body: PresetApply) -> Outcome<SavedVersion> {
        let page = inward(&body.page)?;
        if page == MENU_PAGE {
            return Err(Problem::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid",
                "That didn't work. Reload the page and try again.",
            )
            .wrong("/page", "A preset goes on a page, not the menu."));
        }
        let version = self
            .screens
            .apply_preset(caller.viewer()?, &preset_id, page, body.publish)
            .await
            .map_err(screen_problem)?;
        Ok(SavedVersion { version }.into())
    }
}

fn finding(i: witty_screens::Issue) -> ScreenIssue {
    ScreenIssue {
        path: i.path,
        severity: if i.severity == witty_screens::Severity::Error { "error" } else { "warning" }.into(),
        message: i.message,
        fix: Some(i.fix).filter(|f| !f.is_empty()),
    }
}

/// The store's key for an address's page ID: menu is the main menu.
fn inward(page: &str) -> Result<&str, Problem> {
    if page == "menu" {
        return Ok(MENU_PAGE);
    }
    if storable(page) { Ok(page) } else { Err(Problem::not_found()) }
}

/// The address's word for a store's key.
fn outward(page: &str) -> &str {
    if page == MENU_PAGE { "menu" } else { page }
}

fn number(version: &str) -> Result<i64, Problem> {
    version.parse().map_err(|_| Problem::not_found())
}
