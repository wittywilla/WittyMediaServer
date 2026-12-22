// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The links that hold one title, for the page that shares it.

use std::collections::HashSet;

use wms_core::Viewer;

use crate::{Error, Link, Shares};

impl Shares {
    /// The links that hold this title, newest first: the viewer's own, or everyone's for an administrator. A title they
    /// may not see is one that doesn't exist. Links that have ended by date are removed first.
    pub async fn of_title(&self, viewer: &Viewer, item: i64) -> Result<Vec<Link>, Error> {
        if self.library.items_among(viewer, vec![item]).await?.is_empty() {
            return Err(Error::NotFound);
        }
        // The list decides whose links these are, so there is one rule for it.
        let links = self.list(viewer, viewer.is_admin()).await?;
        let holding: HashSet<i64> = self
            .db
            .read(move |c| {
                let mut query = c.prepare_cached("SELECT link_id FROM share_link_items WHERE item_id = ?1")?;
                Ok::<_, Error>(query.query_map([item], |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await?;
        Ok(links.into_iter().filter(|link| holding.contains(&link.id)).collect())
    }
}
