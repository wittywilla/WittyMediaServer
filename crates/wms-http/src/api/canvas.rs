// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A title's canvas: the short looping clip behind its page. One cut from a video by an administrator's task or sent by
//! an administrator is kept by the server; else the one that lies beside the media counts, then one put in the metadata
//! folder. Served with ranges and a tag. What the server keeps goes with its title.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use wms_api::{Outcome, rt::Upload};
use wms_core::{TaskSpec, Unfinished};
use wms_library::ItemKind;
use wms_play::canvas;
use wms_scan::music::extras;

use super::*;
use crate::{App, Caller};

/// How long what the metadata folder holds is believed.
const FOLDER_FOR: Duration = Duration::from_secs(60);
/// How many clips are remembered.
const REMEMBERED: usize = 512;
/// The shortest part of a clip that can loop.
const MIN_LOOP_MS: i64 = 500;
/// A half-made file this old was left by an earlier run.
const LEFT_BEHIND: Duration = Duration::from_secs(6 * 3600);

/// What was found out about canvases, kept so a page that asks again costs nothing.
#[derive(Debug, Default)]
pub(crate) struct Canvases {
    /// The metadata folder's, by item, and when it was read.
    folder: Mutex<Option<(Instant, HashMap<i64, PathBuf>)>>,
    /// What each clip is, by its path and tag.
    clips: Mutex<HashMap<(PathBuf, String), Clip>>,
}

/// What a clip is.
#[derive(Debug, Clone, Default)]
pub(super) struct Clip {
    mime: Option<&'static str>,
    pub(super) duration_ms: Option<i64>,
    size: Option<(i32, i32)>,
}

/// A canvas that was found.
pub(super) struct Found {
    pub(super) path: PathBuf,
    pub(super) source: CanvasSource,
    bytes: u64,
    /// Its length and date: another clip has another.
    pub(super) tag: String,
    pub(super) clip: Clip,
}

impl Found {
    pub(super) fn refused(&self) -> Option<CanvasRefusal> {
        let longest = i64::from(extras::MAX_CANVAS_SECONDS) * 1000;
        if self.bytes > extras::MAX_CANVAS_SIDECAR {
            Some(CanvasRefusal::TooBig)
        } else if self.clip.mime.is_none() {
            Some(CanvasRefusal::NotVideo)
        } else if self.clip.duration_ms.is_some_and(|ms| ms > longest) {
            Some(CanvasRefusal::TooLong)
        } else {
            None
        }
    }
}

fn no_canvas() -> Problem {
    Problem::not_found().detail("This title has no canvas.")
}

fn needs_kind() -> Problem {
    Problem::new(StatusCode::BAD_REQUEST, "invalid", "That has no canvas")
        .detail("Only songs, albums and videos have one.")
}

/// Writes what is sent to `to`, a piece at a time; nothing is left there when it fails.
pub(super) async fn receive(mut body: Upload, to: &Path) -> Result<(), Problem> {
    let write = async {
        let mut file = tokio::fs::File::create(to).await.map_err(|e| Problem::internal(&e))?;
        while let Some(piece) = body.chunk().await? {
            file.write_all(&piece).await.map_err(|e| Problem::internal(&e))?;
        }
        file.flush().await.map_err(|e| Problem::internal(&e))
    };
    let written = write.await;
    if written.is_err() {
        let _ = tokio::fs::remove_file(to).await;
    }
    written
}

/// The first bytes of a file, which say what it is.
async fn head(path: &Path) -> Vec<u8> {
    let mut head = Vec::with_capacity(4096);
    if let Ok(file) = tokio::fs::File::open(path).await {
        let _ = file.take(4096).read_to_end(&mut head).await;
    }
    head
}

/// What to cut a canvas from, and how.
struct CutFrom {
    item: i64,
    title: String,
    by: i64,
    video: PathBuf,
    runtime_ms: u64,
    start_ms: Option<i64>,
    duration_ms: Option<i32>,
    crossfade: Option<bool>,
    /// The video was sent for this and goes when the canvas is cut.
    sent: Option<Sent>,
    /// What is needed to do it again; nothing for a video that was sent, as it is gone by then.
    again: Option<String>,
}

/// A file that was sent, removed when nothing needs it any more, however that came about.
pub(super) struct Sent(pub(super) PathBuf);

impl Drop for Sent {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The encoders a canvas may be made with: the ones that need no graphics chip, and the chip's that the owner allows.
pub(super) fn allowed_encoders(setting: &str, mut have: Vec<&'static str>) -> Vec<&'static str> {
    let setting = setting.trim();
    if setting != "auto" {
        have.retain(|e| e.starts_with("lib") || setting.split(',').any(|name| name.trim() == *e));
    }
    have
}

/// The kinds that have a canvas.
fn has_canvas(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::Track | ItemKind::Album | ItemKind::Movie | ItemKind::Episode | ItemKind::Video | ItemKind::Extra
    )
}

/// Removes a file. On Windows one that is being read can't be, so it is tried again for a few seconds: what reads a
/// canvas (its ready copy being made, a look at what it is) is soon done. Whether it was there and is gone.
async fn remove_when_free(path: &Path) -> bool {
    let mut left = if cfg!(windows) { 50 } else { 0 };
    loop {
        match tokio::fs::remove_file(path).await {
            Ok(()) => return true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound || left == 0 => return false,
            Err(_) => {}
        }
        left -= 1;
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// What a canvas is cut from.
fn has_video(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Movie | ItemKind::Episode | ItemKind::Video | ItemKind::Extra)
}

pub(super) fn machine() -> canvas::Machine {
    match wms_media::hw::Machine::current().class {
        wms_media::hw::Class::Tiny => canvas::Machine::Tiny,
        wms_media::hw::Class::Small => canvas::Machine::Small,
        wms_media::hw::Class::Roomy => canvas::Machine::Roomy,
    }
}

/// The address of a title's ready copy.
pub(super) fn ready_url(item: i64, key: &str) -> String {
    format!("{}/items/{item}/canvas/ready?v={key}", witty_client_api::BASE_PATH)
}

/// Where a title's canvas is looked for.
struct Finder<'a> {
    library: &'a wms_library::Library,
    scan: &'a crate::Scan,
    engine: Option<&'a crate::play::Engine>,
    canvases: &'a Canvases,
}

/// The canvas of a title the viewer may see, when it may be shown: what the canvas's own answer names, and whether
/// the server keeps it itself (so it can remove it).
pub(crate) async fn find_canvas(
    library: &wms_library::Library,
    scan: &crate::Scan,
    engine: Option<&crate::play::Engine>,
    canvases: &Canvases,
    viewer: &wms_core::Viewer,
    item: i64,
) -> Result<Option<(PathBuf, bool)>, Problem> {
    let title = library.item(viewer, item).await.map_err(library_problem)?;
    let found = Finder { library, scan, engine, canvases }.canvas_of(item, title.kind).await?;
    let kept = |f: &Found| matches!(f.source, CanvasSource::Made | CanvasSource::Uploaded);
    Ok(found.filter(|f| f.refused().is_none()).map(|f| (kept(&f), f)).map(|(kept, f)| (f.path, kept)))
}

impl Finder<'_> {
    /// Where the server may keep a title's canvas: made here, or sent as either kind of video.
    fn canvas_kept(&self, item: i64) -> Vec<(PathBuf, CanvasSource)> {
        let Some(engine) = self.engine else { return Vec::new() };
        let sent = extras::CANVAS_EXTS.iter().map(|ext| (format!("{item}.sent{ext}"), CanvasSource::Uploaded));
        std::iter::once((format!("{item}.mp4"), CanvasSource::Made))
            .chain(sent)
            .map(|(name, source)| (engine.canvas_dir.join(name), source))
            .collect()
    }

    /// The canvas someone put in the metadata folder for a title.
    async fn canvas_in_folder(&self, item: i64) -> Option<PathBuf> {
        if let Ok(held) = self.canvases.folder.lock()
            && let Some((read, found)) = held.as_ref()
            && read.elapsed() < FOLDER_FOR
        {
            return found.get(&item).cloned();
        }
        let dir = self.scan.shared.meta_dir.clone();
        let found = tokio::task::spawn_blocking(move || extras::canvases_in_folder(&dir)).await.ok()?;
        let mine = found.get(&item).cloned();
        if let Ok(mut held) = self.canvases.folder.lock() {
            *held = Some((Instant::now(), found));
        }
        mine
    }

    /// What a clip is: from its first bytes, and from FFmpeg when there is one.
    async fn clip_of(&self, path: &Path, tag: &str) -> Clip {
        let key = (path.to_owned(), tag.to_owned());
        if let Some(known) = self.canvases.clips.lock().ok().and_then(|c| c.get(&key).cloned()) {
            return known;
        }
        let mime = extras::video_ext(&head(path).await).map(extras::canvas_mime);
        let mut clip = Clip { mime, ..Clip::default() };
        if mime.is_some()
            && let Some(engine) = self.engine
            && let Ok(probed) = engine.tools.probe(path).await
        {
            clip.duration_ms = probed.duration_ms;
            clip.size = probed
                .video()
                .and_then(|v| v.video.as_ref())
                .map(|f| (i32::try_from(f.width).unwrap_or(0), i32::try_from(f.height).unwrap_or(0)));
        }
        if let Ok(mut clips) = self.canvases.clips.lock() {
            if clips.len() >= REMEMBERED {
                clips.clear();
            }
            clips.insert(key, clip.clone());
        }
        clip
    }

    /// A title's canvas: what the server keeps, then what lies beside the media, then what is in the metadata folder.
    async fn canvas_of(&self, item: i64, kind: ItemKind) -> Result<Option<Found>, Problem> {
        if !has_canvas(kind) {
            return Ok(None);
        }
        let ordinary = async |path: &Path| tokio::fs::symlink_metadata(path).await.ok().filter(|m| m.is_file());
        // The newest: Windows may keep an older one for a while when something still reads it.
        let mut found: Option<(PathBuf, CanvasSource, std::fs::Metadata)> = None;
        for (path, source) in self.canvas_kept(item) {
            if let Some(meta) = ordinary(&path).await
                && found.as_ref().is_none_or(|(_, _, m)| m.modified().ok() < meta.modified().ok())
            {
                found = Some((path, source, meta));
            }
        }
        if found.is_none()
            && let Some(path) = self.library.canvas_beside(item).await.map_err(library_problem)?
            && let Some(meta) = ordinary(&path).await
        {
            found = Some((path, CanvasSource::Beside, meta));
        }
        if found.is_none()
            && let Some(path) = self.canvas_in_folder(item).await
            && let Some(meta) = ordinary(&path).await
        {
            found = Some((path, CanvasSource::Folder, meta));
        }
        let Some((path, source, meta)) = found else { return Ok(None) };
        let nanos = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
        let tag = format!("\"{:x}-{:x}\"", meta.len(), nanos.map_or(0, |d| d.as_nanos()));
        let clip = self.clip_of(&path, &tag).await;
        Ok(Some(Found { path, source, bytes: meta.len(), tag, clip }))
    }
}

impl App {
    fn finder(&self) -> Finder<'_> {
        Finder {
            library: &self.library,
            scan: &self.scan,
            engine: self.engine().ok().map(std::sync::Arc::as_ref),
            canvases: &self.canvases,
        }
    }

    /// See [`Finder::canvas_of`]. The caller has checked that the viewer may see the title.
    pub(super) async fn canvas_of(&self, item: i64, kind: ItemKind) -> Result<Option<Found>, Problem> {
        self.finder().canvas_of(item, kind).await
    }

    /// Where a title's canvas is kept once the server made it.
    fn canvas_made(&self, item: i64) -> Result<PathBuf, Problem> {
        Ok(self.engine()?.canvas_dir.join(format!("{item}.mp4")))
    }

    /// Removes what the server keeps for a title, but for `keep`. Whether there was anything.
    async fn canvas_forget(&self, item: i64, keep: Option<&Path>) -> bool {
        let mut any = false;
        for (path, _) in self.finder().canvas_kept(item) {
            if Some(path.as_path()) != keep {
                any |= remove_when_free(&path).await;
            }
        }
        any
    }

    /// Removes the canvases of titles that are gone (LIB-104: they go with their title). Cheap: it looks at the folder,
    /// and at the library only for the clips there are.
    pub(crate) async fn sweep_canvases(&self) {
        let Ok(engine) = self.engine() else { return };
        let Ok(mut dir) = tokio::fs::read_dir(&engine.canvas_dir).await else { return };
        let mut found = Vec::new();
        let mut newest = std::collections::HashMap::new();
        while let Ok(Some(entry)) = dir.next_entry().await {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.contains(".tmp") {
                // What an earlier run left half-made. A newer one may be being made now.
                let old = entry.metadata().await.ok().and_then(|m| m.modified().ok()?.elapsed().ok());
                if old.is_some_and(|age| age > LEFT_BEHIND) {
                    let _ = tokio::fs::remove_file(entry.path()).await;
                }
            } else if let Some(id) = name.split('.').next().and_then(|n| n.parse::<i64>().ok()) {
                let at = entry.metadata().await.ok().and_then(|m| m.modified().ok());
                let latest = newest.entry(id).or_insert(at);
                *latest = at.max(*latest);
                found.push((id, entry.path(), at));
            }
        }
        if found.is_empty() {
            return;
        }
        let ids: Vec<i64> = found.iter().map(|(id, ..)| *id).collect();
        let Ok(alive) = self.library.items_exist(ids).await else { return };
        for (id, path, at) in found {
            // An older one beside a newer is what couldn't be removed when the newer came.
            if !alive.contains(&id) || newest.get(&id).is_some_and(|latest| at < *latest) {
                let _ = tokio::fs::remove_file(path).await;
            }
        }
    }

    async fn canvas_answer(&self, caller: &Caller, item: i64) -> Outcome<Canvas> {
        let viewer = caller.viewer()?;
        let title = self.library.item(viewer, item).await.map_err(library_problem)?;
        let playing = self.core.settings().await.map_err(problem)?.playback;
        let can_make = viewer.is_admin()
            && has_canvas(title.kind)
            && self.engine().is_ok_and(|e| !canvas::encoders(&e.tools).is_empty());
        let mut out = Canvas {
            available: false,
            source: None,
            mime: None,
            size_bytes: None,
            duration_ms: None,
            width: None,
            height: None,
            url: None,
            loop_start_ms: None,
            loop_end_ms: None,
            ready: None,
            ready_url: None,
            refused: None,
            limited: (!caller.origin.home && (playing.remote_max_kbps > 0 || playing.remote_max_height > 0))
                .then_some(true),
            can_make: viewer.is_admin().then_some(can_make),
        };
        // What is asked about is written down too, and its copy made when it has none.
        self.canvas_refresh(item).await?;
        let Some(found) = self.canvas_of(item, title.kind).await? else { return Ok(out.into()) };
        out.refused = found.refused();
        if out.refused.is_some() {
            return Ok(out.into());
        }
        let part = self.library.canvas_loop(item, found.tag.clone()).await.map_err(library_problem)?;
        out.available = true;
        out.source = Some(found.source);
        out.mime = found.clip.mime.map(str::to_owned);
        out.size_bytes = Some(i64::try_from(found.bytes).unwrap_or(i64::MAX));
        out.duration_ms = found.clip.duration_ms;
        (out.width, out.height) = (found.clip.size.map(|s| s.0), found.clip.size.map(|s| s.1));
        out.url = Some(format!("{}/items/{item}/canvas/file", witty_client_api::BASE_PATH));
        (out.loop_start_ms, out.loop_end_ms) = (part.map(|p| p.0), part.map(|p| p.1));
        let row = self.library.canvas_row(item).await.map_err(library_problem)?;
        let ready = row.filter(|r| r.ready.as_ref().is_some_and(|n| !n.is_empty()));
        out.ready = Some(ready.is_some());
        out.ready_url = ready.map(|r| ready_url(item, &r.key));
        Ok(out.into())
    }

    pub(super) async fn canvas_info(&self, caller: Caller, item_id: String) -> Outcome<Canvas> {
        self.canvas_answer(&caller, number(&item_id)?).await
    }

    pub(super) async fn canvas_file_answer(&self, caller: Caller, item_id: String) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        let item = number(&item_id)?;
        let title = self.library.item(viewer, item).await.map_err(|_| no_canvas())?;
        // What the canvas's own answer wouldn't name isn't sent either.
        let found = self.canvas_of(item, title.kind).await?.filter(|f| f.refused().is_none()).ok_or_else(no_canvas)?;
        let held = caller.if_none_match.as_deref().unwrap_or_default();
        // A canvas of someone's own may be any video of theirs.
        let may_see = viewer.limits.can(wms_core::Feature::SeePlaces);
        let mime = found.clip.mime.unwrap_or("video/mp4");
        let (path, mime, written) = self.plays_for(may_see, found.path.clone(), mime).await?;
        let tag = match &written {
            Some(_) => format!("{}-noplace\"", found.tag.trim_end_matches('"')),
            None => found.tag.clone(),
        };
        let mut headers = http::HeaderMap::new();
        headers.insert(header::ETAG, HeaderValue::from_str(&tag).map_err(|e| Problem::internal(&e))?);
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
        // A file from a media folder is only ever a video to the browser.
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
        if held.split(',').any(|t| t.trim().trim_start_matches("W/") == tag) {
            return Ok((StatusCode::NOT_MODIFIED, headers).into_response().into());
        }
        let mut response = super::ranged::serve_written(&path, mime, caller.range(), None, None, written).await?;
        response.headers_mut().extend(headers);
        Ok(response.into())
    }

    pub(super) async fn canvas_delete(&self, _: Caller, item_id: String) -> Outcome<()> {
        let item = number(&item_id)?;
        let removed = self.canvas_forget(item, None).await;
        // Its ready copy goes with it; a clip beside the media may show now.
        self.canvas_refresh(item).await?;
        if !removed {
            return Err(Problem::not_found().detail(
                "This server keeps no canvas for this title. One beside the media is removed from its folder.",
            ));
        }
        Ok(().into())
    }

    /// A new half-made file in the canvases' folder.
    async fn canvas_tmp(&self, item: i64) -> Result<PathBuf, Problem> {
        let dir = self.engine()?.canvas_dir.clone();
        tokio::fs::create_dir_all(&dir).await.map_err(|e| Problem::internal(&e))?;
        let mut mark = [0u8; 8];
        getrandom::fill(&mut mark).map_err(|e| Problem::internal(&e))?;
        Ok(dir.join(format!("{item}.{:016x}.tmp", u64::from_ne_bytes(mark))))
    }

    pub(super) async fn canvas_upload(&self, caller: Caller, item_id: String, body: Upload) -> Outcome<Canvas> {
        let item = number(&item_id)?;
        let title = self.library.item(caller.viewer()?, item).await.map_err(library_problem)?;
        if !has_canvas(title.kind) {
            return Err(needs_kind());
        }
        let sent = Sent(self.canvas_tmp(item).await?);
        receive(body, &sent.0).await?;
        let Some(ext) = extras::video_ext(&head(&sent.0).await) else {
            return Err(Problem::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "not_video", "That isn't a canvas")
                .detail("A canvas is an MP4 or a WebM video."));
        };
        let probed = self.engine()?.tools.probe(&sent.0).await.ok();
        let Some(probed) = probed.filter(|p| p.video().is_some()) else {
            return Err(Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "unreadable_file", "That video can't be read"));
        };
        if probed.duration_ms.is_some_and(|ms| ms > i64::from(extras::MAX_CANVAS_SECONDS) * 1000) {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "too_long", "That video is too long")
                .detail("A canvas is at most 60 seconds. Cut one from it instead."));
        }
        let to = self.engine()?.canvas_dir.join(format!("{item}.sent{ext}"));
        tokio::fs::rename(&sent.0, &to).await.map_err(|e| Problem::internal(&e))?;
        self.canvas_forget(item, Some(&to)).await;
        self.canvas_answer(&caller, item).await
    }

    pub(super) async fn canvas_loop_set(
        &self,
        caller: Caller,
        item_id: String,
        part: Option<CanvasLoop>,
    ) -> Outcome<Canvas> {
        let item = number(&item_id)?;
        let title = self.library.item(caller.viewer()?, item).await.map_err(library_problem)?;
        let part = match part {
            None => None,
            Some(part) => {
                let found = self.canvas_of(item, title.kind).await?.filter(|f| f.refused().is_none());
                let found = found.ok_or_else(no_canvas)?;
                let bad = |field: &str, why: &str| {
                    Problem::new(StatusCode::BAD_REQUEST, "invalid", "That part can't loop").detail(why).field(field)
                };
                if part.start_ms < 0 || part.end_ms - part.start_ms < MIN_LOOP_MS {
                    return Err(bad("/startMs", "It has to be at least half a second."));
                }
                if found.clip.duration_ms.is_some_and(|ms| part.end_ms > ms) {
                    return Err(bad("/endMs", "It has to end inside the clip."));
                }
                Some((found.tag, part.start_ms, part.end_ms))
            }
        };
        self.library.set_canvas_loop(item, part).await.map_err(library_problem)?;
        self.canvas_answer(&caller, item).await
    }

    pub(super) async fn canvas_cut_upload(
        &self,
        caller: Caller,
        item_id: String,
        query: CutCanvasFromUploadQuery,
        body: Upload,
    ) -> Outcome<Task> {
        let viewer = caller.viewer()?;
        let item = number(&item_id)?;
        let title = self.library.item(viewer, item).await.map_err(library_problem)?;
        if !has_canvas(title.kind) {
            return Err(needs_kind());
        }
        let sent = Sent(self.canvas_tmp(item).await?);
        receive(body, &sent.0).await?;
        let probed = self.engine()?.tools.probe(&sent.0).await.ok().filter(|p| p.video().is_some());
        let Some(probed) = probed else {
            return Err(Problem::new(StatusCode::CONFLICT, "no_video", "That isn't a video")
                .detail("A canvas is cut from a video."));
        };
        self.canvas_cut(CutFrom {
            item,
            title: title.title,
            by: viewer.account.id,
            video: sent.0.clone(),
            runtime_ms: probed.duration_ms.and_then(|ms| u64::try_from(ms).ok()).unwrap_or(0),
            start_ms: query.start_ms,
            duration_ms: query.duration_ms,
            crossfade: query.crossfade,
            sent: Some(sent),
            again: None,
        })
        .await
    }

    pub(super) async fn canvas_make(&self, caller: Caller, item_id: String, body: CanvasRequest) -> Outcome<Task> {
        let viewer = caller.viewer()?.clone();
        let item = number(&item_id)?;
        let target = self.library.item(&viewer, item).await.map_err(library_problem)?;
        if !has_canvas(target.kind) {
            return Err(needs_kind());
        }
        let source_id = match body.from_id.as_deref() {
            Some(other) => number(other)?,
            None => item,
        };
        let source = self
            .library
            .item_file(&viewer, source_id)
            .await
            .map_err(library_problem)?
            .ok_or_else(|| Problem::not_found().detail("That has no file."))?;
        if !has_video(source.kind) || source.info.as_ref().is_some_and(|i| i.video().is_none()) {
            return Err(Problem::new(StatusCode::CONFLICT, "no_video", "That isn't a video")
                .detail("A canvas is cut from a video. For a song, name its music video in fromId."));
        }
        let again = serde_json::to_string(&(&item_id, &body)).ok();
        self.canvas_cut(CutFrom {
            item,
            title: target.title,
            by: viewer.account.id,
            video: PathBuf::from(&source.path),
            runtime_ms: (source.runtime_sec * 1000.0) as u64,
            start_ms: body.start_ms,
            duration_ms: body.duration_ms,
            crossfade: body.crossfade,
            sent: None,
            again,
        })
        .await
    }

    /// Starts the task that cuts a canvas.
    async fn canvas_cut(&self, from: CutFrom) -> Outcome<Task> {
        let CutFrom { item, title, by, video: path, runtime_ms, start_ms, duration_ms, crossfade, sent, again } = from;
        let engine = self.engine()?.clone();
        let allowed = self.core.settings().await.map_err(problem)?.hw_encoders;
        let encoders = allowed_encoders(&allowed, canvas::encoders(&engine.tools));
        if encoders.is_empty() {
            return Err(Problem::new(StatusCode::SERVICE_UNAVAILABLE, "no_encoder", "This server can't make one")
                .detail("Its FFmpeg has no H.264 encoder."));
        }
        let shape = canvas::shape(machine());
        let duration_ms = duration_ms.map_or(shape.duration_ms, |d| u64::try_from(d).unwrap_or(0));
        if !(canvas::MIN_MS..=canvas::MAX_MS).contains(&duration_ms) {
            return Err(
                Problem::new(StatusCode::BAD_REQUEST, "invalid", "That length can't be made").field("/durationMs")
            );
        }
        // By default a quarter of the way in: past the logos and titles, before any ending.
        let start_ms = start_ms.map_or(runtime_ms / 4, |s| u64::try_from(s).unwrap_or(0));
        let fade = crossfade.unwrap_or(true);
        let fade_ms = if fade { canvas::FADE_MS } else { 0 };
        let cut = canvas::Cut { start_ms, duration_ms, fade_ms, crop: None };
        if runtime_ms > 0 && start_ms + cut.needs_ms() > runtime_ms {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "The clip has to fit inside the video")
                .field("/startMs"));
        }
        let out = self.canvas_made(item)?;
        let app = self.clone();
        let spec = TaskSpec {
            by: Some(by),
            key: Some(item.to_string()),
            again,
            ..TaskSpec::new("canvas", format!("Making a canvas for {title}"))
        };
        let started = self
            .core
            .start_task(spec, move |progress| async move {
                // A video that was sent stays until this is over, however it ends.
                let _sent = sent;
                // One at a time, and after what is playing: it's background work.
                let _turn = engine.canvas_turn.acquire().await;
                progress.check()?;
                if let Some(dir) = out.parent() {
                    tokio::fs::create_dir_all(dir).await.map_err(|e| Unfinished::Failed(e.to_string()))?;
                }
                let tmp = out.with_extension("tmp.mp4");
                let mut cut = cut;
                // A film's own black bars are left out: a canvas fills a cover or the screen, where bars would show.
                cut.crop = canvas::letterbox(&engine.tools, &path, cut.start_ms).await;
                let tell = |p: u8| {
                    progress.report(Some(p), "Cutting the clip");
                    progress.check().is_ok()
                };
                progress.check()?;
                // A graphics chip's encoder first; one that is there without its chip fails, and the next is tried.
                let mut made = Err(canvas::Error::Failed("no encoder".into()));
                for encoder in encoders {
                    made = canvas::make(&engine.tools, shape, &cut, encoder, &path, &tmp, tell).await;
                    // A build of FFmpeg without the blend still makes a canvas, just without it.
                    if matches!(&made, Err(canvas::Error::Failed(text)) if cut.fade_ms > 0 && text.contains("xfade")) {
                        let plain = canvas::Cut { fade_ms: 0, ..cut.clone() };
                        made = canvas::make(&engine.tools, shape, &plain, encoder, &path, &tmp, tell).await;
                    }
                    if !matches!(made, Err(canvas::Error::Failed(_))) {
                        break;
                    }
                }
                match made {
                    Ok(()) => {
                        tokio::fs::rename(&tmp, &out).await.map_err(|e| Unfinished::Failed(e.to_string()))?;
                        app.canvas_forget(item, Some(&out)).await;
                        // Lists say so from now on. The turn is given back first: a copy to make would wait for it.
                        drop(_turn);
                        let _ = app.canvas_refresh(item).await;
                        Ok("Made".to_owned())
                    }
                    Err(canvas::Error::Cancelled) => {
                        let _ = tokio::fs::remove_file(&tmp).await;
                        Err(Unfinished::Cancelled)
                    }
                    Err(error) => {
                        let _ = tokio::fs::remove_file(&tmp).await;
                        tracing::warn!(%error, item, "a canvas couldn't be made");
                        Err(Unfinished::Failed(error.to_string()))
                    }
                }
            })
            .await
            .map_err(problem)?;
        Ok(task(started).into())
    }
}

#[cfg(test)]
mod tests {
    use super::allowed_encoders;

    #[test]
    fn the_owners_setting_narrows_the_encoders_a_canvas_is_made_with() {
        let have = || vec!["h264_nvenc", "h264_qsv", "libx264"];
        assert_eq!(allowed_encoders("auto", have()), have());
        assert_eq!(allowed_encoders("h264_qsv", have()), ["h264_qsv", "libx264"]);
        assert_eq!(allowed_encoders("", have()), ["libx264"]);
    }
}
