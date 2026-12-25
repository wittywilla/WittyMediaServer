// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A title's `.wittyinfo` through the API (LIB-057): read, edit, import, export and pictures. An edit is written beside
//! the media when the administrator allows it (saveMetadata and saveWittyinfo both on, the library not read-only) and
//! kept by the server otherwise, ready to export.

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use serde_json::{Map, Value, json};
use witty_client_api::types as api;
use witty_format::edit::SUBTITLE_EXTS;
use witty_format::limits::{MAX_IMAGE, MAX_SUBTITLE};
use witty_format::{Package, VERSION};
use wms_api::Problem;
use wms_library as lib;

use super::playback;
use super::*;
use crate::{App, Caller};

/// What a request does to one role's pictures.
pub(super) enum ImageChange {
    /// Put a picture in place of the one shown, or after the others.
    Put { data: Vec<u8>, add: bool },
    /// Show one first.
    First(String),
    /// Take one out, or with no name every one.
    Remove(Option<String>),
}

fn refused(e: witty_format::Error) -> Problem {
    invalid(e.to_string())
}

fn invalid(detail: impl Into<String>) -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "invalid", "That isn't right").detail(detail.into())
}

fn too_big(what: &str) -> Problem {
    Problem::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "That is too big")
        .detail(format!("{what} is over the limit."))
}

/// Whether a subtitle's name is a plain one: letters, digits, dots and dashes, ending in a subtitle type.
fn subtitle_name_ok(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    let mut chars = name.chars();
    name.len() <= 85
        && SUBTITLE_EXTS.iter().any(|e| low.ends_with(e))
        && chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

impl App {
    async fn info_target(&self, target: &str, id: &str, season: Option<i32>) -> Result<lib::InfoTarget, Problem> {
        let id = number(id)?;
        match target {
            "item" => Ok(lib::InfoTarget::Item(id)),
            "show" => Ok(match season {
                Some(n) => {
                    lib::InfoTarget::Season(id, u32::try_from(n).map_err(|_| invalid("A season is a number from 0."))?)
                }
                None => lib::InfoTarget::Show(id),
            }),
            // A song's album, by the album's id or one of its songs'.
            "album" => Ok(lib::InfoTarget::Album(self.library.album_of(id).await.map_err(library_problem)?)),
            _ => Err(Problem::not_found()),
        }
    }

    pub(super) async fn info_may_write(&self) -> Result<bool, Problem> {
        Ok(self.core.settings().await.map_err(problem)?.writes_wittyinfo())
    }

    async fn info_answer(&self, target: &str, t: lib::InfoTarget) -> Result<api::WittyInfo, Problem> {
        let (loaded, infos) = match t {
            lib::InfoTarget::Item(item) => {
                let infos = self.library.item_infos(item).await.map_err(library_problem)?;
                (infos.item.clone(), Some(infos))
            }
            _ => (self.library.info_load(t).await.map_err(library_problem)?, None),
        };
        let allowed = self.info_may_write().await?;
        let id = t.id().to_string();
        let season = t.season().and_then(|n| i32::try_from(n).ok());
        let query = season.map(|n| format!("&season={n}")).unwrap_or_default();
        let mut files = Vec::new();
        let mut newer = false;
        let mut info = None;
        if let Some(a) = &loaded.archive {
            for (name, body) in &a.files {
                let url = name
                    .starts_with("images/")
                    .then(|| format!("/api/v2/wittyinfo/{target}/{id}/file?name={}{query}", name.replace(' ', "%20")));
                files.push(api::WittyInfoFile { name: name.clone(), size: body.len() as i64, url });
            }
            newer = a.doc.newer();
            info = Some(a.doc.manifest.clone());
        }
        let cut = match (t, &loaded.archive) {
            (lib::InfoTarget::Item(item), a) if a.as_ref().is_none_or(|a| !a.doc.manifest.contains_key("cuts")) => {
                self.library.info_cut(item).await.map_err(library_problem)?
            }
            _ => None,
        };
        let (mut fit, mut defaults, mut chapters) = (None, None, None);
        if let (lib::InfoTarget::Item(item), Some(infos)) = (t, &infos) {
            fit = infos.fit.as_ref().map(|m| api::WittyInfoMatch {
                result: m.result.as_str().to_owned(),
                usable: m.usable,
                message: Some(m.message.clone()).filter(|s| !s.is_empty()),
                delta_sec: Some(m.delta_sec).filter(|d| *d != 0.0),
            });
            if infos.show.is_some() {
                let (season, show) = lib::Library::info_summaries(infos);
                let one = |s: Option<lib::InfoSummary>| {
                    s.map(|s| {
                        json!({
                            "origin": match s.origin {
                                Some(lib::InfoOrigin::Stored) => "stored",
                                Some(lib::InfoOrigin::File) => "file",
                                None => "",
                            },
                            "segments": s.segments,
                            "error": s.error,
                        })
                    })
                };
                let mut map = Map::new();
                if let Some(v) = one(show) {
                    map.insert("show".into(), v);
                }
                if let Some(v) = one(season) {
                    map.insert("season".into(), v);
                }
                defaults = Some(map);
            }
            let list = self.library.info_chapters(item).await.map_err(library_problem)?;
            chapters =
                Some(list.into_iter().map(|c| api::WittyInfoChapter { start: c.start_sec, title: c.title }).collect())
                    .filter(|l: &Vec<api::WittyInfoChapter>| !l.is_empty());
        }
        // Why a file beside the media can't be used; else what was set aside in the one in use.
        let found = match (&loaded.file_error, &loaded.path, &loaded.archive) {
            (Some(_), Some(path), _) => {
                let path = path.clone();
                let bytes = tokio::task::spawn_blocking(move || {
                    std::fs::File::open(&path).ok().and_then(|f| {
                        let len = f.metadata().ok()?.len();
                        wms_scan::sidecars::wittyinfo::read_limited(f, len, wms_scan::sidecars::wittyinfo::MAX_FILE)
                            .ok()
                    })
                })
                .await
                .ok()
                .flatten();
                bytes.map(|b| wms_scan::sidecars::wittyinfo::problems_of(&b)).unwrap_or_default()
            }
            (_, _, Some(a)) => a.doc.report.problems.clone(),
            _ => Vec::new(),
        };
        let problems = Some(
            found.into_iter().map(|p| api::WittyInfoProblem { r#where: p.place, what: p.what }).collect::<Vec<_>>(),
        )
        .filter(|l| !l.is_empty());
        let own = match t {
            lib::InfoTarget::Item(id) | lib::InfoTarget::Show(id) => {
                let (title, overview, tagline) = self.library.own_words(id).await.map_err(library_problem)?;
                let mut map = Map::new();
                map.insert("title".into(), title.into());
                for (key, value) in [("overview", overview), ("tagline", tagline)] {
                    if let Some(v) = value.filter(|v| !v.is_empty()) {
                        map.insert(key.into(), v.into());
                    }
                }
                Some(map)
            }
            _ => None,
        };
        Ok(api::WittyInfo {
            own,
            r#match: fit,
            problems,
            defaults,
            chapters,
            kept_because: None,
            kind: match t {
                lib::InfoTarget::Item(_) => "item",
                lib::InfoTarget::Album(_) => "album",
                _ => "show",
            }
            .into(),
            id,
            season,
            info,
            origin: match loaded.origin {
                Some(lib::InfoOrigin::Stored) => "stored".into(),
                Some(lib::InfoOrigin::File) => "file".into(),
                None => String::new(),
            },
            path: loaded.path.as_ref().map(|p| p.to_string_lossy().into_owned()),
            file_found: loaded.file_found,
            file_error: loaded.file_error,
            force: loaded.force,
            files,
            version: i32::try_from(VERSION).unwrap_or(1),
            newer,
            can_write: allowed && !loaded.read_only && loaded.path.is_some(),
            cut: cut.and_then(|v| v.as_object().cloned()),
            duration_sec: loaded.runtime_ms.map(|ms| ms as f64 / 1000.0),
        })
    }

    /// Saves a file for a target, then takes what it says into the title at once.
    async fn info_keep(
        &self,
        caller: &Caller,
        t: lib::InfoTarget,
        file: Package,
    ) -> Result<Option<&'static str>, Problem> {
        let viewer = caller.viewer()?;
        let author = viewer
            .account
            .display_name
            .clone()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| viewer.account.name.clone());
        let allowed = self.info_may_write().await?;
        let saved = self
            .library
            .info_save(t, file, &author, env!("CARGO_PKG_VERSION"), &witty_format::record::now(), allowed)
            .await
            .map_err(library_problem)?;
        if let lib::InfoTarget::Item(id) | lib::InfoTarget::Show(id) = t {
            self.info_take(id).await;
        }
        Ok(saved.kept_because)
    }

    /// Saves a changed file and answers with what is now in use, saying why when the server had to keep it.
    async fn info_saved(
        &self,
        caller: &Caller,
        (target, t): (&str, lib::InfoTarget),
        file: Package,
    ) -> Result<api::WittyInfo, Problem> {
        let kept = self.info_keep(caller, t, file).await?;
        let mut answer = self.info_answer(target, t).await?;
        answer.kept_because = kept.map(str::to_owned);
        Ok(answer)
    }

    /// Takes a file's details into the title by describing it again; a failure is logged and the edit stands.
    async fn info_take(&self, id: i64) {
        let Ok(sources) = self.describing().await else { return };
        let library = match self.library.library_of(id).await {
            Ok(l) => l,
            Err(error) => {
                tracing::warn!(item = id, %error, "a .wittyinfo's details could not be taken in");
                return;
            }
        };
        if let Err(error) = self.library.describe_items(library, &[id], false, &sources).await {
            tracing::warn!(item = id, %error, "a .wittyinfo's details could not be taken in");
        }
    }

    /// The target's file to change: the one in use, or a new one.
    async fn info_current(&self, t: lib::InfoTarget) -> Result<Package, Problem> {
        let loaded = self.library.info_load(t).await.map_err(library_problem)?;
        if let Some(a) = loaded.archive {
            return Ok(a);
        }
        let mut a = self.library.info_blank(t).await.map_err(library_problem)?;
        if let lib::InfoTarget::Item(id) = t
            && let Some(cut) = self.library.info_cut(id).await.map_err(library_problem)?
        {
            a.change(|m| {
                m.insert("cuts".into(), Value::Array(vec![cut]));
            })
            .map_err(refused)?;
        }
        Ok(a)
    }

    pub(super) async fn wittyinfo_get(
        &self,
        target: &str,
        id: &str,
        season: Option<i32>,
    ) -> Result<api::WittyInfo, Problem> {
        let t = self.info_target(target, id, season).await?;
        self.info_answer(target, t).await
    }

    pub(super) async fn wittyinfo_put(
        &self,
        caller: &Caller,
        (target, id, season): (&str, &str, Option<i32>),
        info: Map<String, Value>,
    ) -> Result<api::WittyInfo, Problem> {
        let t = self.info_target(target, id, season).await?;
        let mut next = self.info_current(t).await?;
        let mut sent = info;
        // What kind of file it is isn't the sender's to change, and one made here without saying which cut it is for is
        // for this one.
        for key in ["format", "version", "cuts"] {
            if let Some(v) = next.doc.manifest.get(key)
                && !sent.contains_key(key)
            {
                sent.insert(key.to_owned(), v.clone());
            }
        }
        if sent.get("format").and_then(Value::as_str) != Some(next.doc.format.name) {
            return Err(invalid(format!("This has to stay a {} file.", next.doc.format.extension)));
        }
        next.change(|m| *m = sent).map_err(refused)?;
        self.info_saved(caller, (target, t), next).await
    }

    pub(super) async fn wittyinfo_delete(
        &self,
        (target, id, season): (&str, &str, Option<i32>),
        file: bool,
    ) -> Result<api::WittyInfo, Problem> {
        let t = self.info_target(target, id, season).await?;
        let allowed = self.info_may_write().await?;
        self.library.info_forget(t, file, allowed).await.map_err(library_problem)?;
        self.info_answer(target, t).await
    }

    pub(super) async fn wittyinfo_export(
        &self,
        target: &str,
        id: &str,
        season: Option<i32>,
    ) -> Result<Response, Problem> {
        let t = self.info_target(target, id, season).await?;
        let loaded = self.library.info_load(t).await.map_err(library_problem)?;
        let Some(a) = loaded.archive else {
            return Err(Problem::new(StatusCode::NOT_FOUND, "not_found", "There is no .wittyinfo for this yet"));
        };
        let body = a.to_bytes().map_err(refused)?;
        let media_type = a.doc.format.media_type;
        let name = loaded
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "info.wittyinfo".into())
            .replace('"', "");
        let mut response = body.into_response();
        let h = response.headers_mut();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(media_type));
        if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
            h.insert(header::CONTENT_DISPOSITION, v);
        }
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        Ok(response)
    }

    pub(super) async fn wittyinfo_import(
        &self,
        caller: &Caller,
        (target, id, season): (&str, &str, Option<i32>),
        preview: bool,
        body: &[u8],
    ) -> Result<api::WittyInfo, Problem> {
        let t = self.info_target(target, id, season).await?;
        let a = Package::load(body).map_err(refused)?;
        // What is set aside in a file that is brought in would be kept and never used: say it instead. A preview
        // lists it all.
        if let Some(first) = a.doc.report.problems.first()
            && !preview
        {
            return Err(invalid(first.to_string()));
        }
        let wanted = self.library.info_blank(t).await.map_err(library_problem)?;
        if a.doc.format != wanted.doc.format || a.doc.scope() != wanted.doc.scope() {
            return Err(invalid(format!("This file is for a {}, not a {}.", a.doc.scope(), wanted.doc.scope())));
        }
        if preview {
            // What the file holds, beside what is in use: nothing is kept or written.
            let mut answer = self.info_answer(target, t).await?;
            answer.files = a
                .files
                .iter()
                .map(|(name, body)| api::WittyInfoFile { name: name.clone(), size: body.len() as i64, url: None })
                .collect();
            answer.newer = a.doc.newer();
            let problems: Vec<_> = a
                .doc
                .report
                .problems
                .iter()
                .map(|p| api::WittyInfoProblem { r#where: p.place.clone(), what: p.what.clone() })
                .collect();
            answer.problems = (!problems.is_empty()).then_some(problems);
            answer.info = Some(a.doc.manifest.clone());
            return Ok(answer);
        }
        self.info_saved(caller, (target, t), a).await
    }

    pub(super) async fn wittyinfo_force(
        &self,
        (target, id, season): (&str, &str, Option<i32>),
        on: bool,
    ) -> Result<api::WittyInfo, Problem> {
        let t = self.info_target(target, id, season).await?;
        self.library.set_info_force(t, on).await.map_err(library_problem)?;
        if let lib::InfoTarget::Item(id) = t {
            self.info_take(id).await;
        }
        self.info_answer(target, t).await
    }

    pub(super) async fn wittyinfo_image(
        &self,
        caller: &Caller,
        (target, id, season): (&str, &str, Option<i32>),
        role: &str,
        change: Result<ImageChange, Problem>,
    ) -> Result<api::WittyInfo, Problem> {
        let t = self.info_target(target, id, season).await?;
        let change = change?;
        let mut a = self.info_current(t).await?;
        match change {
            ImageChange::Put { data, add } => a.put_picture(role, data, add).map(|_| ()),
            ImageChange::First(name) => a.first_picture(role, &name),
            ImageChange::Remove(name) => a.remove_pictures(role, name.as_deref()),
        }
        .map_err(refused)?;
        self.info_saved(caller, (target, t), a).await
    }

    pub(super) async fn wittyinfo_subtitle(
        &self,
        caller: &Caller,
        (target, id, season): (&str, &str, Option<i32>),
        name: &str,
        put: Option<(Vec<u8>, Map<String, Value>)>,
    ) -> Result<api::WittyInfo, Problem> {
        let t = self.info_target(target, id, season).await?;
        if !matches!(t, lib::InfoTarget::Item(_)) {
            return Err(invalid("Subtitles belong to one video."));
        }
        if put.is_some() && !subtitle_name_ok(name) {
            return Err(invalid(
                "Name it like de.forced.srt: letters, digits, dots and dashes, ending .srt, .vtt, .ass or .ssa.",
            ));
        }
        let member = format!("subtitles/{name}");
        let mut a = self.info_current(t).await?;
        match put {
            Some((body, entry)) => {
                if body.len() as u64 > MAX_SUBTITLE {
                    return Err(too_big("A subtitle file"));
                }
                if std::str::from_utf8(body.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&body)).is_err() {
                    return Err(invalid("Subtitles have to be UTF-8 text."));
                }
                a.put_subtitle(&member, body, entry).map_err(refused)?;
            }
            None => {
                if !a.files.contains_key(&member) {
                    return Err(Problem::not_found());
                }
                a.remove_subtitle(&member).map_err(refused)?;
            }
        }
        self.info_saved(caller, (target, t), a).await
    }

    /// The video a subtitle call is about: one the caller may see.
    async fn subtitled(&self, caller: &Caller, target: &str, id: &str) -> Result<i64, Problem> {
        let t = self.info_target(target, id, None).await?;
        let lib::InfoTarget::Item(item) = t else { return Err(invalid("Subtitles belong to one video.")) };
        self.library.item(caller.viewer()?, item).await.map_err(library_problem)?;
        Ok(item)
    }

    /// Every subtitle of a video: the tracks inside it, the files beside it and the ones in its `.wittyinfo`.
    pub(super) async fn wittyinfo_subtitles(
        &self,
        caller: &Caller,
        target: &str,
        id: &str,
    ) -> Result<api::WittyInfoSubtitles, Problem> {
        let item = self.subtitled(caller, target, id).await?;
        let viewer = caller.viewer()?;
        let mut subtitles = Vec::new();
        let files = self.library.media_files(viewer, item).await.map_err(library_problem)?;
        // A video that can't be read still has its other subtitles; a disc's are its own.
        if let Some(file) = files.first().filter(|f| !f.path.is_dir())
            && let Ok(info) = self.info_of(file).await
        {
            for s in info.subtitles() {
                let title = s.title.clone().unwrap_or_default();
                let kind = if s.forced {
                    "forced"
                } else if playback::says_sdh(&title) {
                    "sdh"
                } else {
                    "full"
                };
                subtitles.push(api::WittyInfoSubtitle {
                    from: "video".into(),
                    name: title,
                    language: s.language.clone(),
                    kind: kind.into(),
                    label: None,
                    size: None,
                });
            }
        }
        let sides = self.library.side_files(viewer, item, "subtitle").await.map_err(library_problem)?;
        for b in playback::beside(sides) {
            let name = b.path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
            let sdh = playback::says_sdh(b.title.as_deref().unwrap_or(&name));
            subtitles.push(api::WittyInfoSubtitle {
                from: "beside".into(),
                language: b.language,
                kind: if b.forced {
                    "forced"
                } else if sdh {
                    "sdh"
                } else {
                    "full"
                }
                .into(),
                label: b.title,
                size: std::fs::metadata(&b.path).ok().and_then(|m| i64::try_from(m.len()).ok()),
                name,
            });
        }
        let loaded = self.library.info_load(lib::InfoTarget::Item(item)).await.map_err(library_problem)?;
        let mut other_cut = false;
        if let Some(a) = &loaded.archive {
            let text = |o: &Value, k: &str| o.get(k).and_then(Value::as_str).map(str::to_owned);
            let before = subtitles.len();
            for o in a.doc.manifest.get("subtitles").and_then(Value::as_array).into_iter().flatten() {
                let Some(member) = text(o, "file") else { continue };
                let (Some(name), Some(data)) = (member.strip_prefix("subtitles/"), a.files.get(&member)) else {
                    continue;
                };
                subtitles.push(api::WittyInfoSubtitle {
                    from: "info".into(),
                    name: name.to_owned(),
                    language: text(o, "language"),
                    kind: text(o, "kind").unwrap_or_else(|| "full".into()),
                    label: text(o, "label"),
                    size: i64::try_from(data.len()).ok(),
                });
            }
            other_cut = subtitles.len() > before && self.library.info_fit(&loaded).await.is_some_and(|m| !m.usable);
        }
        Ok(api::WittyInfoSubtitles { subtitles, other_cut })
    }

    /// A subtitle file out of a video's `.wittyinfo`.
    pub(super) async fn wittyinfo_subtitle_file(
        &self,
        caller: &Caller,
        target: &str,
        id: &str,
        name: &str,
    ) -> Result<Response, Problem> {
        let item = self.subtitled(caller, target, id).await?;
        let loaded = self.library.info_load(lib::InfoTarget::Item(item)).await.map_err(library_problem)?;
        let body = loaded
            .archive
            .and_then(|a| a.files.get(&format!("subtitles/{name}")).cloned())
            .ok_or_else(Problem::not_found)?;
        let mut response = body.into_response();
        let h = response.headers_mut();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
        h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
        let safe: String = name.chars().filter(|c| !c.is_control() && !matches!(c, '"' | '\\')).collect();
        if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{safe}\"")) {
            h.insert(header::CONTENT_DISPOSITION, v);
        }
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        Ok(response)
    }

    /// Changes what a subtitle in a video's `.wittyinfo` says of itself: its language, kind and name.
    pub(super) async fn wittyinfo_subtitle_edit(
        &self,
        caller: &Caller,
        (target, id): (&str, &str),
        name: &str,
        changes: [(&str, Option<String>); 3],
    ) -> Result<api::WittyInfo, Problem> {
        let item = self.subtitled(caller, target, id).await?;
        let t = lib::InfoTarget::Item(item);
        let member = format!("subtitles/{name}");
        let mut a = self.info_current(t).await?;
        let listed = a.doc.manifest.get("subtitles").and_then(Value::as_array).into_iter().flatten();
        if !listed.into_iter().any(|s| s.get("file").and_then(Value::as_str) == Some(member.as_str())) {
            return Err(Problem::not_found());
        }
        a.change(|m| {
            let list = m.get_mut("subtitles").and_then(Value::as_array_mut);
            let entry = list
                .into_iter()
                .flatten()
                .find(|s| s.get("file").and_then(Value::as_str) == Some(member.as_str()))
                .and_then(Value::as_object_mut);
            let Some(entry) = entry else { return };
            for (key, value) in changes {
                match value {
                    Some(v) if v.is_empty() => drop(entry.remove(key)),
                    Some(v) => drop(entry.insert(key.to_owned(), v.into())),
                    None => {}
                }
            }
        })
        .map_err(refused)?;
        self.info_saved(caller, (target, t), a).await
    }

    pub(super) async fn wittyinfo_file(
        &self,
        caller: &Caller,
        (target, id, season): (&str, &str, Option<i32>),
        name: &str,
    ) -> Result<Response, Problem> {
        let t = self.info_target(target, id, season).await?;
        let viewer = caller.viewer()?;
        self.library.item(viewer, t.id()).await.map_err(library_problem)?;
        let low = name.to_ascii_lowercase();
        let mime = match low.rsplit('.').next() {
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("png") => "image/png",
            Some("webp") => "image/webp",
            _ => return Err(Problem::not_found()),
        };
        let loaded = self.library.info_load(t).await.map_err(library_problem)?;
        let body = loaded
            .archive
            .and_then(|a| a.files.get(name).cloned())
            .filter(|_| name.starts_with("images/"))
            .ok_or_else(Problem::not_found)?;
        let mut response = body.into_response();
        let h = response.headers_mut();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
        h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
        h.insert("content-security-policy", HeaderValue::from_static("default-src 'none'"));
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=60"));
        Ok(response)
    }
}

/// What a picture is, from the type it came with.
pub(super) fn picture_change(content_type: &str, bytes: &[u8], add: bool) -> Result<ImageChange, Problem> {
    let ext = match content_type.split(';').next().unwrap_or("").trim() {
        "image/jpeg" => ".jpg",
        "image/png" => ".png",
        "image/webp" => ".webp",
        _ => return Err(invalid("Send a JPEG, PNG or WebP picture.")),
    };
    let real = match ext {
        ".jpg" => bytes.starts_with(&[0xFF, 0xD8, 0xFF]),
        ".png" => bytes.starts_with(&[0x89, b'P', b'N', b'G']),
        _ => bytes.len() > 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP",
    };
    if !real {
        return Err(invalid("That isn't a picture of the type it says."));
    }
    if bytes.len() as u64 > MAX_IMAGE {
        return Err(too_big("A picture"));
    }
    Ok(ImageChange::Put { data: bytes.to_vec(), add })
}
