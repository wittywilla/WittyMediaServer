// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A look into the server's folders, for choosing where a library's files are.

use http::StatusCode;
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::FsApi};

use super::*;
use crate::{
    App, Caller,
    folders::{self, Refused},
};

/// Why a path can't be listed or picked, as the contract says it.
pub(super) fn refused(why: Refused) -> Problem {
    let (status, code, title) = match why {
        Refused::Missing => (StatusCode::NOT_FOUND, "not_found", "There's no such folder"),
        Refused::NotAbsolute => (StatusCode::BAD_REQUEST, "invalid", "That isn't a whole path"),
        Refused::NotFolder => (StatusCode::BAD_REQUEST, "invalid", "That isn't a folder"),
        Refused::NotText => (StatusCode::BAD_REQUEST, "invalid", "That path can't be read"),
        Refused::Unreadable => (StatusCode::FORBIDDEN, "not_allowed", "That folder can't be opened"),
        Refused::Hidden => (StatusCode::BAD_REQUEST, "invalid", "That path can't be picked"),
    };
    Problem::new(status, code, title).detail(why.words()).field("/path")
}

impl FsApi for App {
    async fn list_folder(&self, caller: Caller, query: ListFolderQuery) -> Outcome<FolderListing> {
        // Where libraries already are come first. An administrator is told where their files are.
        let libraries = self.core.libraries(caller.viewer()?).await.map_err(problem)?;
        let path = query.path.filter(|p| !p.is_empty());
        self.admin_path(&caller, path.as_deref().unwrap_or_default(), "/path")?;
        let mode = if query.discs.unwrap_or(false) { folders::Mode::Discs } else { folders::Mode::All };
        let (listing, mut places) = tokio::task::spawn_blocking(move || {
            let listing = path.as_deref().map(|p| folders::list(p, mode)).transpose();
            (listing, folders::places())
        })
        .await
        .map_err(|e| Problem::internal(&e))?;
        let listing = listing.map_err(refused)?;

        let mut start = Vec::new();
        for library in libraries {
            let several = library.folders.len() > 1;
            for folder in library.folders {
                let name = if several {
                    let last = folder.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default();
                    format!("{} ({last})", library.name)
                } else {
                    library.name.clone()
                };
                start.push(folders::Place { name, path: folder });
            }
        }
        start.append(&mut places);

        let places = start.into_iter().map(|p| FolderPlace { name: p.name, path: p.path }).collect();
        let sep = folders::SEP.to_string();
        Ok(match listing {
            None => FolderListing { path: String::new(), parent: None, sep, entries: Vec::new(), more: None, places },
            Some(found) => FolderListing {
                path: found.path,
                parent: found.parent,
                sep,
                entries: found
                    .entries
                    .into_iter()
                    .map(|e| FolderEntry {
                        name: e.name,
                        path: e.path,
                        dir: e.dir,
                        disc: e.disc.map(|d| match d {
                            folders::Disc::Dvd => DiscShape::Dvd,
                            folders::Disc::Bluray => DiscShape::Bluray,
                            folders::Disc::Image => DiscShape::Image,
                        }),
                        size: e.size.map(|s| i64::try_from(s).unwrap_or(i64::MAX)),
                    })
                    .collect(),
                more: found.more.then_some(true),
                places,
            },
        }
        .into())
    }
}
