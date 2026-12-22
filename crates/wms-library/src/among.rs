// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which of a set of titles a viewer may see, read in one go.

use wms_core::Viewer;

use crate::{Error, Item, Library, items::get};

impl Library {
    /// The titles among these that the viewer may see, in the order given. The rest are left out, as if they didn't
    /// exist.
    pub async fn items_among(&self, viewer: &Viewer, ids: Vec<i64>) -> Result<Vec<Item>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let mut seen = Vec::with_capacity(ids.len());
                for id in ids {
                    match get(c, &viewer, id) {
                        Ok(item) => seen.push(item),
                        Err(Error::NotFound) => {}
                        Err(error) => return Err(error),
                    }
                }
                Ok(seen)
            })
            .await
    }
}
