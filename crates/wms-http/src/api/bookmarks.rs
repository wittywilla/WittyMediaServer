// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Bookmarks in books and comics.

use witty_client_api::types::*;
use wms_api::{Outcome, server::BookmarksApi};
use wms_core::Change;
use wms_library as lib;

use super::{library_problem, number, when};
use crate::{App, Caller};

fn bookmark(b: lib::Bookmark) -> Bookmark {
    Bookmark { id: b.id.to_string(), name: b.name, position_ms: b.position_ms, created_at: when(b.created_at) }
}

impl BookmarksApi for App {
    async fn list_bookmarks(&self, caller: Caller, item_id: String) -> Outcome<BookmarkList> {
        let all = self.library.bookmarks(caller.viewer()?, number(&item_id)?).await.map_err(library_problem)?;
        Ok(BookmarkList { bookmarks: all.into_iter().map(bookmark).collect() }.into())
    }

    async fn add_bookmark(&self, caller: Caller, item_id: String, body: BookmarkInput) -> Outcome<Bookmark> {
        let viewer = caller.viewer()?;
        let added = self.library.add_bookmark(viewer, number(&item_id)?, &body.name, body.position_ms).await;
        let added = added.map_err(library_problem)?;
        self.core.tell(Change::Progress { account: viewer.account.id });
        Ok(bookmark(added).into())
    }

    async fn rename_bookmark(
        &self,
        caller: Caller,
        item_id: String,
        bookmark_id: String,
        body: BookmarkName,
    ) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let (item, id) = (number(&item_id)?, number(&bookmark_id)?);
        self.library.rename_bookmark(viewer, item, id, &body.name).await.map_err(library_problem)?;
        self.core.tell(Change::Progress { account: viewer.account.id });
        Ok(().into())
    }

    async fn delete_bookmark(&self, caller: Caller, item_id: String, bookmark_id: String) -> Outcome<()> {
        let viewer = caller.viewer()?;
        let (item, id) = (number(&item_id)?, number(&bookmark_id)?);
        self.library.delete_bookmark(viewer, item, id).await.map_err(library_problem)?;
        self.core.tell(Change::Progress { account: viewer.account.id });
        Ok(().into())
    }
}
