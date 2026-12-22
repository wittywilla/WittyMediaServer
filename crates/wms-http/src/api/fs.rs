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

fn refused(why: Refused) -> Problem {
    let (status, code, title) = match why {
        Refused::Missing => (StatusCode::NOT_FOUND, "not_found", "There's no such folder"),
        Refused::NotAbsolute => (StatusCode::BAD_REQUEST, "invalid", "That isn't a whole path"),
        Refused::NotFolder => (StatusCode::BAD_REQUEST, "invalid", "That isn't a folder"),
        Refused::NotText => (StatusCode::BAD_REQUEST, "invalid", "That path can't be read"),
        Refused::Unreadable => (StatusCode::FORBIDDEN, "not_allowed", "That folder can't be opened"),
    };
    Problem::new(status, code, title).detail(why.words()).field("/path")
}

/// Why no chooser can be shown to this caller.
fn not_here(detail: &str) -> Problem {
    Problem::new(StatusCode::NOT_IMPLEMENTED, "not_here", "A folder can't be chosen on screen").detail(detail)
}

impl FsApi for App {
    async fn pick_folder(&self, caller: Caller) -> Outcome<PickedFolder> {
        if !caller.origin.here {
            return Err(not_here(
                "The chooser opens on the server's own computer. From here, browse the folders instead.",
            ));
        }
        let none = || not_here("This server has no screen to show it on. Browse the folders instead.");
        let picker = self.picker.clone().ok_or_else(none)?;
        let open = self.picking.clone().try_acquire_owned().map_err(|_| {
            Problem::new(StatusCode::CONFLICT, "busy", "A folder chooser is already open on the server's screen")
        })?;
        // The permit goes with the chooser, so it stays held if this request is given up.
        let chosen = tokio::task::spawn_blocking(move || {
            let chosen = picker.show();
            drop(open);
            chosen
        })
        .await
        .map_err(|e| Problem::internal(&e))?
        .map_err(|_| none())?;
        let path = match chosen {
            Some(path) => Some(path.into_os_string().into_string().map_err(|_| refused(Refused::NotText))?),
            None => None,
        };
        Ok(PickedFolder { cancelled: path.is_none(), path }.into())
    }

    async fn list_folder(&self, caller: Caller, query: ListFolderQuery) -> Outcome<FolderListing> {
        // Where libraries already are come first. An administrator is told where their files are.
        let libraries = self.core.libraries(caller.viewer()?).await.map_err(problem)?;
        let path = query.path.filter(|p| !p.is_empty());
        let hidden = query.hidden.unwrap_or(false);
        let (listing, mut places) = tokio::task::spawn_blocking(move || {
            let listing = path.as_deref().map(|p| folders::list(p, hidden)).transpose();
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
                    .map(|e| FolderEntry { name: e.name, path: e.path, dir: e.dir })
                    .collect(),
                more: found.more.then_some(true),
                places,
            },
        }
        .into())
    }
}
