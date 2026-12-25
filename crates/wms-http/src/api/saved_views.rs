// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Saved views.

use std::collections::BTreeMap;

use serde_json::Value;
use wms_api::{Outcome, Problem, server::SavedViewsApi};
use wms_core as core;

use super::*;
use crate::{App, Caller};

/// The filter's words by name, as the rules take them.
fn words(filter: ViewFilter) -> Result<BTreeMap<String, String>, Problem> {
    let Value::Object(fields) = serde_json::to_value(filter).map_err(|e| Problem::internal(&e))? else {
        return Err(Problem::internal(&"a view's filter"));
    };
    let words: BTreeMap<String, String> =
        fields.into_iter().filter_map(|(k, v)| v.as_str().map(|v| (k, v.to_owned()))).collect();
    if let Some(sort) = words.get("sort").filter(|s| !s.is_empty())
        && !offered_sort(sort)
    {
        return Err(Problem::new(
            http::StatusCode::BAD_REQUEST,
            "invalid",
            "That didn't work. Reload the page and try again.",
        )
        .detail("That isn't an order titles can be sorted in.")
        .field("/filter/sort"));
    }
    Ok(words)
}

/// Whether WittyScreens' FilterBar offers this order.
fn offered_sort(sort: &str) -> bool {
    let bar = witty_screens::catalogue::component("FilterBar");
    bar.and_then(|c| c.prop("sorts")).is_some_and(|p| p.options.iter().any(|o| o.value == sort))
}

fn view(v: core::SavedView) -> Result<SavedView, Problem> {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.extend_pairs(&v.filter);
    let query = query.finish();
    let mark = if query.is_empty() { "" } else { "?" };
    let link = format!("/library/{}{mark}{query}", v.library);
    let fields = v.filter.into_iter().map(|(k, v)| (k, Value::String(v))).collect();
    Ok(SavedView {
        id: v.id.to_string(),
        library_id: v.library.to_string(),
        name: v.name,
        filter: serde_json::from_value(Value::Object(fields)).map_err(|e| Problem::internal(&e))?,
        pinned: v.pinned,
        season_from: Some(v.season_from).filter(|d| !d.is_empty()),
        season_to: Some(v.season_to).filter(|d| !d.is_empty()),
        position: i32::try_from(v.position).unwrap_or(i32::MAX),
        link,
    })
}

/// A library's number, as a request's field gives it.
fn library(id: &str) -> Result<i64, Problem> {
    // One that isn't a number is no library, which the rules say in the same words.
    Ok(id.parse().unwrap_or(0))
}

impl SavedViewsApi for App {
    async fn list_saved_views(&self, caller: Caller) -> Outcome<SavedViewList> {
        let views = self.core.saved_views(caller.viewer()?).await.map_err(problem)?;
        Ok(SavedViewList { views: views.into_iter().map(view).collect::<Result<_, _>>()? }.into())
    }

    async fn save_view(&self, caller: Caller, body: SavedViewInput) -> Outcome<SavedView> {
        let draft = core::ViewDraft {
            name: body.name,
            library: library(&body.library_id)?,
            filter: words(body.filter)?,
            pinned: body.pinned.unwrap_or(false),
            season_from: body.season_from.unwrap_or_default(),
            season_to: body.season_to.unwrap_or_default(),
        };
        Ok(view(self.core.save_view(caller.viewer()?, draft).await.map_err(problem)?)?.into())
    }

    async fn change_saved_view(&self, caller: Caller, view_id: String, body: SavedViewChange) -> Outcome<SavedView> {
        let change = core::ViewChange {
            name: body.name,
            library: body.library_id.as_deref().map(library).transpose()?,
            filter: body.filter.map(words).transpose()?,
            pinned: body.pinned,
            season: (body.season_from.is_some() || body.season_to.is_some())
                .then(|| (body.season_from.unwrap_or_default(), body.season_to.unwrap_or_default())),
            position: body.position.map(|p| usize::try_from(p).unwrap_or(0)),
        };
        let changed = self.core.change_view(caller.viewer()?, number(&view_id)?, change).await;
        Ok(view(changed.map_err(problem)?)?.into())
    }

    async fn delete_saved_view(&self, caller: Caller, view_id: String) -> Outcome<()> {
        self.core.delete_view(caller.viewer()?, number(&view_id)?).await.map_err(problem)?;
        Ok(().into())
    }
}
