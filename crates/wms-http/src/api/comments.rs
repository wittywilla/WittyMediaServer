// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Comments on titles. A profile whose parents turned comments off can neither read nor write them.

use wms_api::{Outcome, server::CommentsApi};
use wms_core::Feature;
use wms_library as lib;

use super::*;
use crate::{App, Caller};

fn comment(mine: i64, c: lib::Comment) -> Comment {
    Comment {
        id: c.id.to_string(),
        item_id: c.item_id.to_string(),
        parent_id: c.parent_id.map(|p| p.to_string()),
        mine: Some(c.account_id == Some(mine)),
        account_id: c.account_id.map(|a| a.to_string()),
        author: c.author,
        body: c.body,
        imported: c.imported,
        likes: (c.likes != 0).then_some(c.likes),
        created_at: when(c.created_at),
        edited_at: c.edited_at.map(when),
    }
}

impl CommentsApi for App {
    async fn list_comments(&self, caller: Caller, item_id: String, query: ListCommentsQuery) -> Outcome<CommentPage> {
        let viewer = caller.viewer()?;
        may_comment(viewer)?;
        let limit = query.limit.and_then(|l| u32::try_from(l).ok()).unwrap_or(0);
        let offset = query.offset.and_then(|o| u32::try_from(o).ok()).unwrap_or(0);
        let (found, total) =
            self.library.comments(viewer, number(&item_id)?, limit, offset).await.map_err(library_problem)?;
        Ok(CommentPage { comments: found.into_iter().map(|c| comment(viewer.account.id, c)).collect(), total }.into())
    }

    async fn add_comment(&self, caller: Caller, item_id: String, body: CommentInput) -> Outcome<Comment> {
        let viewer = caller.viewer()?;
        may_comment(viewer)?;
        let parent = body.parent_id.as_deref().map(number).transpose()?;
        let written =
            self.library.add_comment(viewer, number(&item_id)?, parent, &body.body).await.map_err(library_problem)?;
        Ok(comment(viewer.account.id, written).into())
    }

    async fn edit_comment(&self, caller: Caller, comment_id: String, body: CommentText) -> Outcome<Comment> {
        let viewer = caller.viewer()?;
        may_comment(viewer)?;
        let changed =
            self.library.edit_comment(viewer, number(&comment_id)?, &body.body).await.map_err(library_problem)?;
        Ok(comment(viewer.account.id, changed).into())
    }

    async fn delete_comment(&self, caller: Caller, comment_id: String) -> Outcome<()> {
        let viewer = caller.viewer()?;
        may_comment(viewer)?;
        self.library.delete_comment(viewer, number(&comment_id)?).await.map_err(library_problem)?;
        Ok(().into())
    }
}

/// Comments are for adults and for whoever the limits leave them on for; a child's profile never has them.
fn may_comment(viewer: &wms_core::Viewer) -> Result<(), Problem> {
    if viewer.account.role == wms_core::Role::Kids {
        return Err(problem(wms_core::Error::FeatureOff(Feature::Comments)));
    }
    viewer.may(Feature::Comments).map_err(problem)
}
