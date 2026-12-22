// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The sources of the stock pages that are lists of a library's things: games, playlists, music videos and brands.

use witty_screens::{self as ws, PropsExt};
use wms_library::Browse;
use wms_screens::Ask;

use crate::sources::{merged, narrowed, number, paged, sort_of, want};
use crate::{LibrarySources, failed};

impl LibrarySources {
    /// The viewer's libraries of these kinds, by number; only the one the source names, when it names one.
    pub(crate) async fn libraries_of(&self, ask: &Ask, props: &ws::Props, of: &[wms_core::LibraryKind]) -> Vec<i64> {
        let kinds = self.shown(ask).library_kinds().await;
        let mut ids: Vec<i64> = kinds.into_iter().filter(|(_, k)| of.contains(k)).map(|(id, _)| id).collect();
        if let Some(named) = number(props, "library") {
            ids.retain(|id| *id == named);
        }
        ids.sort_unstable();
        ids
    }

    /// A games library's games, narrowed to a platform, in an order. Each says its platform.
    pub(crate) async fn games(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let all = merged(&req.source, &req.filter);
        let libraries = self.libraries_of(ask, &all, &[wms_core::LibraryKind::Games]).await;
        // With none, a browse would look everywhere.
        if libraries.is_empty() {
            return Ok(ws::SourceResult::default());
        }
        let query = narrowed(
            &all,
            Browse {
                libraries,
                search: Some(all.text("search").to_owned()).filter(|t| !t.is_empty()),
                sort: sort_of(all.text_or("sort", "title")),
                descending: all.flag("desc", false),
                offset: req.offset,
                limit: want(&req),
                ..Browse::default()
            },
        );
        let found = self.library.browse(&ask.viewer, query).await.map_err(failed)?;
        let ids: Vec<i64> = found.items.iter().map(|i| i.id).collect();
        let platforms = self.library.platforms_of(&ids).await.map_err(failed)?;
        let mut shown = self.shown(ask).items(found.items.clone()).await.map_err(failed)?;
        for (item, id) in shown.iter_mut().zip(ids) {
            item.console = platforms.get(&id).cloned().unwrap_or_default();
            item.subtitle.clone_from(&item.console);
        }
        Ok(paged(&found, shown, &req))
    }
}
