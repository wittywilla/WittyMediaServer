// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The file of a title itself, for what hands it out as it is.

use wms_core::Viewer;

use crate::{Error, ItemFile, Library};

impl Library {
    /// The first file of a title the viewer may see, only while it lies inside the library's own folders as the disk
    /// has them now: a folder swapped for a link is never served.
    pub async fn item_original(&self, viewer: &Viewer, id: i64) -> Result<Option<ItemFile>, Error> {
        let Some(file) = self.item_file(viewer, id).await? else { return Ok(None) };
        let path = file.path.clone();
        let inside = self
            .db
            .read(move |c| {
                let mut q = c.prepare(
                    "SELECT f.path FROM library_folders f JOIN items i ON i.library_id = f.library_id WHERE i.id = ?1",
                )?;
                let roots = q.query_map([id], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
                let inside = std::fs::canonicalize(&path).is_ok_and(|real| {
                    roots.iter().any(|root| std::fs::canonicalize(root).is_ok_and(|r| real.starts_with(r)))
                });
                Ok::<_, Error>(inside)
            })
            .await?;
        Ok(inside.then_some(file))
    }
}
