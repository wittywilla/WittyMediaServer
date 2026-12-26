// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A look into the server's folders, for choosing where a library's files are.

use http::StatusCode;
use wms_api::{Outcome, Problem, server::FsApi};
use wms_scan::names::LibraryKind;

use super::*;
use crate::{
    App, Caller,
    folders::{self, NotMade, Refused},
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
    Problem::new(status, code, title).detail(why.detail()).field("/path")
}

fn not_made(why: NotMade) -> Problem {
    let (status, code, detail, field) = match why {
        NotMade::Parent(why) => return refused(why),
        NotMade::Name(why) => (StatusCode::BAD_REQUEST, "invalid", why.to_owned(), "/name"),
        NotMade::Exists => {
            (StatusCode::CONFLICT, "conflict", "There's already something with that name there.".into(), "/name")
        }
        NotMade::ReadOnly => (
            StatusCode::FORBIDDEN,
            "read_only",
            "That folder is on storage that is read-only, so nothing can be made there. In a container, give the \
             volume without :ro."
                .into(),
            "/path",
        ),
        NotMade::Denied(why) => (StatusCode::FORBIDDEN, "not_allowed", why, "/path"),
        NotMade::Failed(why) => (StatusCode::INTERNAL_SERVER_ERROR, "failed", why, "/path"),
    };
    Problem::new(status, code, "The folder wasn't made").detail(detail).field(field)
}

/// A count for the contract, which has no unsigned numbers.
fn bytes(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn time(at: std::time::SystemTime) -> Option<String> {
    jiff::Timestamp::try_from(at).ok().map(|t| t.to_string())
}

/// An entry as the contract says it.
pub(super) fn entry(e: folders::Entry) -> FolderEntry {
    FolderEntry {
        name: e.name,
        path: e.path,
        dir: e.dir,
        disc: e.disc.map(|d| match d {
            folders::Disc::Dvd => DiscShape::Dvd,
            folders::Disc::Bluray => DiscShape::Bluray,
            folders::Disc::Image => DiscShape::Image,
        }),
        size: e.size.map(bytes),
        readable: e.readable,
        link: e.link,
        items: e.items,
        modified: e.modified.and_then(time),
    }
}

impl FsApi for App {
    async fn list_folder(&self, caller: Caller, query: ListFolderQuery) -> Outcome<FolderListing> {
        // Where libraries already are come first. An administrator is told where their files are.
        let libraries = self.core.libraries(caller.viewer()?).await.map_err(problem)?;
        let path = query.path.filter(|p| !p.is_empty());
        self.admin_path(&caller, path.as_deref().unwrap_or_default(), "/path")?;
        let mode = if query.discs.unwrap_or(false) { folders::Mode::Discs } else { folders::Mode::All };
        let hidden = query.hidden.unwrap_or(false);
        let mut known = Vec::new();
        for library in libraries {
            let several = library.folders.len() > 1;
            for folder in library.folders {
                let name = if several {
                    let last = folder.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default();
                    format!("{} ({last})", library.name)
                } else {
                    library.name.clone()
                };
                known.push((name, folder));
            }
        }
        // The server's own data folder is no place for media.
        let data = self.place.as_ref().map(|p| p.place.data.clone()).unwrap_or_default();
        let (listing, places, container) = tokio::task::spawn_blocking(move || {
            let listing = path.as_deref().map(|p| folders::list(p, mode, hidden)).transpose();
            let container = folders::in_container_here();
            (listing, folders::starting_places(known, container, &data), container)
        })
        .await
        .map_err(|e| Problem::internal(&e))?;
        let listing = listing.map_err(refused)?;

        let places = places
            .into_iter()
            .map(|p| FolderPlace {
                name: p.name,
                path: p.path,
                kind: p.kind.as_str().into(),
                free: p.free.map(bytes),
                size: p.size.map(bytes),
                read_only: p.read_only,
                readable: p.readable,
                aside: p.aside.then_some(true),
            })
            .collect();
        let sep = folders::SEP.to_string();
        Ok(match listing {
            None => FolderListing {
                path: String::new(),
                parent: None,
                sep,
                entries: Vec::new(),
                more: None,
                places,
                container,
            },
            Some(found) => FolderListing {
                path: found.path,
                parent: found.parent,
                sep,
                entries: found.entries.into_iter().map(entry).collect(),
                more: found.more.then_some(true),
                places,
                container,
            },
        }
        .into())
    }

    async fn look_folder(&self, caller: Caller, query: LookFolderQuery) -> Outcome<FolderLook> {
        self.admin_path(&caller, &query.path, "/path")?;
        let kind = query.kind.filter(|k| !k.is_empty()).and_then(|k| LibraryKind::parse(&k));
        let found = tokio::task::spawn_blocking(move || folders::look(&query.path, kind))
            .await
            .map_err(|e| Problem::internal(&e))?
            .map_err(refused)?;
        Ok(FolderLook {
            videos: found.videos,
            episodes: found.episodes,
            music: found.music,
            photos: found.photos,
            books: found.books,
            games: found.games,
            other: found.other,
            more: found.more,
            sample: found.sample,
            suggests: found.suggests.map(Into::into),
        }
        .into())
    }

    async fn make_folder(&self, caller: Caller, body: NewFolder) -> Outcome<MadeFolder> {
        self.admin_path(&caller, &body.path, "/path")?;
        let path = tokio::task::spawn_blocking(move || folders::make(&body.path, &body.name))
            .await
            .map_err(|e| Problem::internal(&e))?
            .map_err(not_made)?;
        Ok(MadeFolder { path }.into())
    }

    async fn pick_folder(&self, caller: Caller) -> Outcome<PickedFolder> {
        let no = |why: &str| {
            let title = "There's no folder window here";
            Problem::new(StatusCode::SERVICE_UNAVAILABLE, "no_desktop", title).detail(why)
        };
        if !caller.origin.here {
            return Err(no("The system's folder window only opens on the server's own screen."));
        }
        let asleep = "This server runs without a desktop, such as as a service or in a container.";
        let picker = self.picker.clone().ok_or_else(|| no(asleep))?;
        let path = match picker.pick().await {
            None => {
                return Err(Problem::new(StatusCode::CONFLICT, "already_open", "A folder window is open already")
                    .detail("Choose a folder in it, or close it."));
            }
            Some(folders::Picked::NoDesktop) => return Err(no(asleep)),
            Some(folders::Picked::Nothing) => None,
            Some(folders::Picked::Folder(path)) => {
                Some(path.into_os_string().into_string().map_err(|_| refused(Refused::NotText))?)
            }
        };
        Ok(PickedFolder { path }.into())
    }
}
