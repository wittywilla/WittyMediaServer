// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Special features added by hand: choosing files of the server, sending them from a device, correcting and taking
//! off. And finding them on the free sources an administrator turned on, and the queue of downloads.

use std::path::{Path, PathBuf};

use axum::response::{IntoResponse, Response};
use http::StatusCode;
use wms_api::{Outcome, Problem, rt::Upload, server::SpecialsApi};
use wms_library::{Addition, How, ItemKind, MOST_AT_ONCE};
use wms_metadata::find_extras::{Finder, Hit, Site};

use super::*;
use crate::{App, Caller, folders};

fn outside() -> Problem {
    Problem::new(StatusCode::FORBIDDEN, "not_allowed", "That folder isn't allowed")
        .detail(
            "Choose files in a library's folders, or add the folder to import-folders in the server's configuration.",
        )
        .field("/path")
}

fn wrong_file() -> Problem {
    Problem::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "wrong_file", "This file isn't taken here")
        .detail("The media check couldn't read it as a video, a sound or a picture.")
}

impl App {
    fn special_scanner(&self) -> Option<&crate::Scan> {
        self.scan().ok()
    }

    /// The media check for a video or a sound. A picture is checked by its first bytes, by the library.
    pub(crate) async fn special_probe(&self, path: &Path) -> Option<Result<wms_media::MediaInfo, ()>> {
        let read = self.special_scanner()?.probe(path).await?;
        Some(match read {
            Ok(info) if info.video().is_some() || info.audio().next().is_some() => Ok(info),
            _ => Err(()),
        })
    }

    async fn roots_for(&self, caller: &Caller) -> Result<Vec<PathBuf>, Problem> {
        self.library.special_roots(caller.viewer()?, &self.import_folders).await.map_err(library_problem)
    }
}

fn is_picture_name(path: &Path) -> bool {
    let ending = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let name = format!("a.{ending}");
    wms_scan::names::classify(&name) == wms_scan::names::FileClass::Photo
}

/// The setting that turns each source on.
const SOURCES: [(&str, Site); 2] = [("specialsArchive", Site::Archive), ("specialsCommons", Site::Commons)];

fn hit_of(h: Hit) -> SpecialHit {
    let downloadable = h.downloadable();
    SpecialHit {
        source: h.site.word().into(),
        r#ref: h.id,
        file: h.file,
        title: h.title,
        extra_type: h.kind.into(),
        page_url: h.page,
        has_picture: h.picture,
        runtime_ms: h.runtime_ms,
        size_bytes: h.size.and_then(|s| i64::try_from(s).ok()),
        license: h.license.word(),
        license_url: h.license.url(),
        downloadable,
        sure: h.sure,
    }
}

impl App {
    pub(crate) fn extras_finder(&self) -> Result<&Finder, Problem> {
        self.finder.as_deref().ok_or_else(|| super::unavailable("This server can't make secure connections"))
    }

    /// The sources that are turned on.
    pub(crate) async fn special_sources(&self) -> Result<Vec<Site>, Problem> {
        let keys = SOURCES.iter().map(|(k, _)| (*k).to_owned()).collect();
        let kept = self.core.stored(keys).await.map_err(problem)?;
        Ok(SOURCES.iter().filter(|(k, _)| kept.get(*k).is_some_and(|v| v == "1")).map(|(_, s)| *s).collect())
    }
}

impl SpecialsApi for App {
    async fn find_specials(&self, caller: Caller, item_id: String) -> Outcome<SpecialFinds> {
        let viewer = caller.viewer()?;
        let mut item = self.library.item(viewer, number(&item_id)?).await.map_err(library_problem)?;
        // A season or an episode is searched by its series' title.
        for _ in 0..2 {
            match (item.kind, item.parent_id) {
                (ItemKind::Season | ItemKind::Episode, Some(parent)) => {
                    item = self.library.item(viewer, parent).await.map_err(library_problem)?;
                }
                _ => break,
            }
        }
        let sources = self.special_sources().await?;
        if sources.is_empty() {
            return Err(Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now")
                .detail("No place to search is turned on."));
        }
        let found = self.extras_finder()?.search(&sources, &item.title, item.year).await;
        Ok(SpecialFinds {
            searched: found.searched,
            hits: found.hits.into_iter().map(hit_of).collect(),
            failed: found.failed.into_iter().map(|s| s.word().to_owned()).collect(),
        }
        .into())
    }

    async fn download_special(&self, caller: Caller, item_id: String, body: SpecialWanted) -> Outcome<SpecialMade> {
        let viewer = caller.viewer()?;
        let id = self.want_special(viewer, number(&item_id)?, &body.source, &body.r#ref, &body.file, false).await?;
        tracing::info!(by = viewer.account.id, "a special feature was asked to be downloaded");
        Ok(SpecialMade { id: id.to_string() }.into())
    }

    async fn list_special_downloads(&self, caller: Caller) -> Outcome<DownloadQueue> {
        let found = self.library.special_downloads(caller.viewer()?).await.map_err(library_problem)?;
        let downloads = found
            .into_iter()
            .map(|d| QueuedDownload {
                id: d.id.to_string(),
                on_id: d.on.to_string(),
                on_title: d.on_title,
                source: d.source,
                r#ref: d.r#ref,
                title: d.title,
                extra_type: d.kind,
                state: d.state,
                got_bytes: d.got,
                size_bytes: d.size,
                error: Some(d.error).filter(|e| !e.is_empty()),
            })
            .collect();
        Ok(DownloadQueue { downloads }.into())
    }

    async fn steer_special_download(&self, caller: Caller, download_id: String, body: DownloadSteer) -> Outcome<()> {
        self.steer_download(caller.viewer()?, number(&download_id)?, &body.action).await?;
        Ok(().into())
    }

    async fn remove_special_download(&self, caller: Caller, download_id: String) -> Outcome<()> {
        self.drop_download(caller.viewer()?, number(&download_id)?).await?;
        Ok(().into())
    }

    async fn get_special_find_picture(&self, _: Caller, query: GetSpecialFindPictureQuery) -> Outcome<Response> {
        let none = Problem::not_found;
        let site = Site::from_word(&query.source).ok_or_else(none)?;
        if !self.special_sources().await?.contains(&site) {
            return Err(none());
        }
        let body = self.extras_finder()?.picture(site, &query.r#ref).await.ok_or_else(none)?;
        // Written again from its pixels, so what a source sends is never served as it came.
        let (clean, ext) = wms_pictures::clean_picture(&body).map_err(|_| none())?;
        let kind = if ext == ".png" { "image/png" } else { "image/jpeg" };
        let mut response = clean.into_response();
        let headers = response.headers_mut();
        headers.insert(http::header::CONTENT_TYPE, http::HeaderValue::from_static(kind));
        headers.insert(http::header::CACHE_CONTROL, http::HeaderValue::from_static("private, max-age=3600"));
        Ok(response.into())
    }

    async fn list_special_files(&self, caller: Caller, query: ListSpecialFilesQuery) -> Outcome<FolderListing> {
        let roots = self.roots_for(&caller).await?;
        let places = roots
            .iter()
            .filter_map(|r| {
                let path = r.to_str()?.to_owned();
                let name = r.file_name().and_then(|n| n.to_str()).unwrap_or(&path).to_owned();
                Some(FolderPlace {
                    name,
                    path,
                    kind: "library".into(),
                    free: None,
                    size: None,
                    read_only: None,
                    readable: None,
                    aside: None,
                })
            })
            .collect();
        let sep = folders::SEP.to_string();
        let container = folders::in_container_here();
        let Some(path) = query.path.filter(|p| !p.is_empty()) else {
            return Ok(FolderListing {
                path: String::new(),
                parent: None,
                sep,
                entries: Vec::new(),
                more: None,
                places,
                container,
                read_only: None,
                admin_rights: None,
            }
            .into());
        };
        self.admin_path(&caller, &path, "/path")?;
        let allowed = wms_library::allowed_file(Path::new(&path), &roots).ok_or_else(outside)?;
        let shown = allowed.clone();
        let found =
            tokio::task::spawn_blocking(move || folders::list(&shown.to_string_lossy(), folders::Mode::All, false))
                .await
                .map_err(|e| Problem::internal(&e))?
                .map_err(super::fs::refused)?;
        let entries = found
            .entries
            .into_iter()
            .filter(|e| e.dir || wms_library::is_special_file(&e.name))
            .map(|e| {
                super::fs::entry(folders::Entry { path: allowed.join(&e.name).to_string_lossy().into_owned(), ..e })
            })
            .collect();
        // Up stops at the top of the allowed folder.
        let parent = allowed
            .parent()
            .filter(|p| wms_library::allowed_file(p, &roots).is_some())
            .map(|p| p.to_string_lossy().into_owned());
        let path = allowed.to_string_lossy().into_owned();
        Ok(FolderListing {
            path,
            parent,
            sep,
            entries,
            more: found.more.then_some(true),
            places,
            container,
            read_only: None,
            admin_rights: None,
        }
        .into())
    }

    async fn list_specials(&self, caller: Caller, item_id: String) -> Outcome<SpecialList> {
        let viewer = caller.viewer()?;
        let id = number(&item_id)?;
        let item = self.library.item(viewer, id).await.map_err(library_problem)?;
        let mut on = vec![id];
        if item.kind == ItemKind::Show {
            on.extend(self.library.seasons(viewer, id).await.map_err(library_problem)?.iter().map(|s| s.id));
        }
        let found = self.library.specials(viewer, &on).await.map_err(library_problem)?;
        let mut specials = Vec::new();
        for s in found {
            let of = self.library.item(viewer, s.on).await.map_err(library_problem)?;
            let on_title = match (of.kind, of.number) {
                (ItemKind::Season, Some(n)) if of.title.is_empty() => format!("Season {n}"),
                (ItemKind::Episode, Some(n)) => format!("{n}. {}", of.title),
                _ => of.title,
            };
            specials.push(Special {
                id: s.item.id.to_string(),
                title: s.item.title,
                extra_type: s.kind,
                on_id: s.on.to_string(),
                on_title,
                how: s.how,
                runtime_ms: s.item.runtime_ms,
                source: s.from.as_ref().map(|f| f.source.clone()),
                license: s.from.as_ref().map(|f| f.license.clone()),
                license_url: s.from.as_ref().map(|f| f.license_url.clone()),
                credit: s.from.as_ref().map(|f| f.credit.clone()).filter(|c| !c.is_empty()),
                page_url: s.from.map(|f| f.page),
            });
        }
        Ok(SpecialList { specials }.into())
    }

    async fn guess_specials(&self, caller: Caller, item_id: String, body: SpecialPaths) -> Outcome<SpecialGuesses> {
        let viewer = caller.viewer()?;
        for path in &body.paths {
            self.admin_path(&caller, path, "/paths")?;
        }
        let paths: Vec<PathBuf> = body.paths.iter().map(PathBuf::from).collect();
        let found = self
            .library
            .guess_specials(viewer, number(&item_id)?, &paths, &self.import_folders)
            .await
            .map_err(library_problem)?;
        let files = found
            .into_iter()
            .map(|g| SpecialGuess {
                name: g.path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                path: g.path.to_string_lossy().into_owned(),
                title: g.title,
                extra_type: g.kind,
                on_id: g.on.to_string(),
                size_bytes: g.size,
                item_id: g.item.map(|i| i.to_string()),
            })
            .collect();
        Ok(SpecialGuesses { files }.into())
    }

    async fn add_specials(&self, caller: Caller, item_id: String, body: SpecialAdditions) -> Outcome<SpecialsAdded> {
        let viewer = caller.viewer()?;
        let main = number(&item_id)?;
        let roots = self.roots_for(&caller).await?;
        let (mut added, mut failed) = (Vec::new(), Vec::new());
        for file in body.files.into_iter().take(MOST_AT_ONCE) {
            let name = file.path.clone().or_else(|| file.item_id.clone()).unwrap_or_default();
            let name = name.rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
            let one = async {
                let how = How::from_word(file.how.as_deref().unwrap_or("leave"))
                    .ok_or_else(|| Problem::new(StatusCode::BAD_REQUEST, "invalid", "That way isn't known"))?;
                let on = match file.on_id.as_deref() {
                    Some(on) => number(on)?,
                    None => main,
                };
                let mut probe = None;
                if let Some(path) = &file.path {
                    self.admin_path(&caller, path, "/files")?;
                    // Only what is allowed is read at all.
                    let real = wms_library::allowed_file(Path::new(path), &roots).ok_or_else(outside)?;
                    if !is_picture_name(&real) {
                        probe = match self.special_probe(&real).await {
                            Some(read) => Some(read.map_err(|()| wrong_file())?),
                            // Without FFmpeg, a file already on the server is taken as a scan takes it.
                            None => None,
                        };
                    }
                }
                let add = Addition {
                    path: file.path.as_ref().map(PathBuf::from),
                    item: file.item_id.as_deref().map(number).transpose()?,
                    kind: file.extra_type.clone(),
                    title: file.title.clone().unwrap_or_default(),
                    how,
                };
                self.library
                    .add_special(viewer, on, add, &self.import_folders, probe, wms_diag::machine::free_bytes)
                    .await
                    .map_err(library_problem)
            };
            match one.await {
                Ok(id) => added.push(id.to_string()),
                Err(problem) => failed.push(SpecialFailed { name, detail: problem.words().to_string() }),
            }
        }
        tracing::info!(by = viewer.account.id, added = added.len(), "special features were added");
        Ok(SpecialsAdded { added, failed }.into())
    }

    async fn upload_special(
        &self,
        caller: Caller,
        item_id: String,
        query: UploadSpecialQuery,
        mut body: Upload,
    ) -> Outcome<SpecialMade> {
        let viewer = caller.viewer()?;
        let settings = self.core.settings().await.map_err(problem)?;
        let most = u64::from(settings.upload_max_mb) << 20;
        let mut file = self
            .library
            .begin_special_upload(
                viewer,
                number(&item_id)?,
                &query.extra_type,
                &query.name,
                wms_diag::machine::free_bytes,
            )
            .await
            .map_err(library_problem)?;
        let mut size = 0;
        while let Some(piece) = body.chunk().await? {
            size += piece.len() as u64;
            if size > most {
                return Err(Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "This file is too large")
                    .detail(format!("Files of up to {} MB can be sent.", settings.upload_max_mb)));
            }
            file.write(&piece).await.map_err(library_problem)?;
        }
        let picture = file.is_picture();
        let written = file.written_to().await.map_err(library_problem)?;
        let probe = match picture {
            true => None,
            // What came from a device is shown only once the media check has read it.
            false => match self.special_probe(written).await {
                Some(read) => Some(read.map_err(|()| wrong_file())?),
                None => {
                    return Err(super::unavailable("This server has no FFmpeg to check the file with"));
                }
            },
        };
        let title = query.title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| {
            let name = query.name.rsplit(['/', '\\']).next().unwrap_or_default();
            name.rsplit_once('.').map_or(name, |(stem, _)| stem).replace(['_', '.'], " ")
        });
        let id =
            self.library.keep_upload(viewer, file, &query.extra_type, &title, probe).await.map_err(library_problem)?;
        tracing::info!(by = viewer.account.id, size, "a special feature was sent");
        Ok(SpecialMade { id: id.to_string() }.into())
    }

    async fn change_special(&self, caller: Caller, special_id: String, body: SpecialChange) -> Outcome<()> {
        let viewer = caller.viewer()?;
        self.library
            .change_special(
                viewer,
                number(&special_id)?,
                number(&body.on_id)?,
                &body.extra_type,
                body.title.as_deref().unwrap_or_default(),
            )
            .await
            .map_err(library_problem)?;
        Ok(().into())
    }

    async fn remove_special(&self, caller: Caller, special_id: String) -> Outcome<()> {
        let viewer = caller.viewer()?;
        self.library.remove_special(viewer, number(&special_id)?).await.map_err(library_problem)?;
        Ok(().into())
    }
}
