// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where the songs' files are, for the server's own work on them. It looks at no viewer's limits, so what it gives is
//! never an answer to a person.

use crate::{Error, Library};

impl Library {
    /// Every path the library has for these titles, there or missing.
    pub async fn song_paths(&self, ids: Vec<i64>) -> Result<Vec<(i64, std::path::PathBuf)>, Error> {
        self.db
            .read(move |c| {
                let mut q = c.prepare_cached("SELECT path FROM media_files WHERE item_id = ?1")?;
                let mut out = Vec::new();
                for id in ids {
                    for path in q.query_map([id], |r| r.get::<_, String>(0))? {
                        out.push((id, path?.into()));
                    }
                }
                Ok::<_, Error>(out)
            })
            .await
    }
}
