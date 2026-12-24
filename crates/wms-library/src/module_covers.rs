// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The pictures modules give, in a folder of the server's own. A row's location counts by its file name alone, so it
//! leads nowhere but into that folder, and goes on doing so when the data folder is moved.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use wms_db::rusqlite::{OptionalExtension, params};

use crate::{Error, Library};

/// A picture younger than this may be about to get its row.
const SETTLED: Duration = Duration::from_secs(60 * 60);

/// The picture a location names in the folder. A link out of the folder leads nowhere.
pub(crate) fn picture_in(folder: Option<&Path>, location: &str) -> Option<PathBuf> {
    let at = folder?.join(Path::new(location).file_name()?);
    let real = std::fs::canonicalize(&at).ok()?;
    (real.is_file() && real.starts_with(std::fs::canonicalize(folder?).ok()?)).then_some(at)
}

impl Library {
    /// Says where the pictures modules give are kept. The first folder given stays.
    pub fn keep_module_pictures_in(&self, folder: PathBuf) {
        let _ = self.module_pictures.set(folder);
    }

    pub(crate) fn module_pictures_folder(&self) -> Option<PathBuf> {
        self.module_pictures.get().cloned()
    }

    /// The picture a module gave an item for a role, when it is there.
    pub async fn module_picture_at(&self, item: i64, role: String) -> Result<Option<PathBuf>, Error> {
        let folder = self.module_pictures_folder();
        self.db
            .read(move |c| {
                let sql = "SELECT location FROM item_pictures WHERE item_id = ?1 AND role = ?2 AND source = 'module'";
                let found: Option<String> =
                    c.prepare_cached(sql)?.query_row(params![item, role], |r| r.get(0)).optional()?;
                Ok(found.and_then(|location| picture_in(folder.as_deref(), &location)))
            })
            .await
    }

    /// Takes away the pictures in that folder that no item has any more, and says how many.
    pub async fn sweep_module_pictures(&self) -> Result<usize, Error> {
        let Some(folder) = self.module_pictures_folder() else { return Ok(0) };
        // The files first and the rows after: one that is kept in between has its row by then, or is too young.
        let list = move || -> Vec<PathBuf> {
            let settled = |e: &std::fs::DirEntry| {
                let made = e.metadata().ok().filter(std::fs::Metadata::is_file).and_then(|m| m.modified().ok());
                made.is_some_and(|at| SystemTime::now().duration_since(at).is_ok_and(|age| age > SETTLED))
            };
            let Ok(files) = std::fs::read_dir(folder) else { return Vec::new() };
            files.flatten().filter(settled).map(|e| e.path()).collect()
        };
        let files = tokio::task::spawn_blocking(list).await.unwrap_or_default();
        if files.is_empty() {
            return Ok(0);
        }
        let had: HashSet<std::ffi::OsString> = self
            .db
            .read(|c| {
                let mut q = c.prepare("SELECT location FROM item_pictures WHERE source = 'module'")?;
                let rows = q.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
                let names = rows.iter().filter_map(|l| Path::new(l).file_name().map(ToOwned::to_owned));
                Ok::<_, Error>(names.collect())
            })
            .await?;
        let mut gone = 0;
        for path in files.iter().filter(|p| p.file_name().is_some_and(|n| !had.contains(n))) {
            match tokio::fs::remove_file(path).await {
                Ok(()) => gone += 1,
                Err(error) => tracing::warn!(path = %path.display(), %error, "an old picture couldn't be removed"),
            }
        }
        Ok(gone)
    }
}
