// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A title's canvas: the short looping clip behind its page, cut from its own video by an administrator's task, kept
//! once, and served with ranges and a tag. Removed with the title.

use std::path::PathBuf;

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use wms_api::Outcome;
use wms_core::{TaskSpec, Unfinished};
use wms_library::ItemKind;
use wms_play::canvas;

use super::*;
use crate::{App, Caller};

/// The kinds that have a canvas.
fn has_canvas(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Track | ItemKind::Movie | ItemKind::Episode | ItemKind::Video | ItemKind::Extra)
}

/// What a canvas is cut from.
fn has_video(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Movie | ItemKind::Episode | ItemKind::Video | ItemKind::Extra)
}

fn machine() -> canvas::Machine {
    match wms_media::hw::Machine::current().class {
        wms_media::hw::Class::Tiny => canvas::Machine::Tiny,
        wms_media::hw::Class::Small => canvas::Machine::Small,
        wms_media::hw::Class::Roomy => canvas::Machine::Roomy,
    }
}

impl App {
    /// Where a title's canvas is kept.
    fn canvas_file(&self, item: i64) -> Result<PathBuf, Problem> {
        Ok(self.engine()?.canvas_dir.join(format!("{item}.mp4")))
    }

    /// Removes the canvases of titles that are gone (LIB-104: they go with their title). Cheap: it looks at the folder,
    /// and at the library only for the clips there are.
    pub(crate) async fn sweep_canvases(&self) {
        let Ok(engine) = self.engine() else { return };
        let Ok(mut dir) = tokio::fs::read_dir(&engine.canvas_dir).await else { return };
        let mut found = Vec::new();
        while let Ok(Some(entry)) = dir.next_entry().await {
            let name = entry.file_name().to_string_lossy().into_owned();
            match name.strip_suffix(".mp4").and_then(|n| n.parse::<i64>().ok()) {
                Some(id) => found.push((id, entry.path())),
                // What an earlier run left half-made.
                None if name.ends_with(".tmp.mp4") => {
                    let _ = tokio::fs::remove_file(entry.path()).await;
                }
                None => {}
            }
        }
        if found.is_empty() {
            return;
        }
        let ids: Vec<i64> = found.iter().map(|(id, _)| *id).collect();
        let Ok(alive) = self.library.items_exist(ids).await else { return };
        for (id, path) in found {
            if !alive.contains(&id) {
                let _ = tokio::fs::remove_file(path).await;
            }
        }
    }

    pub(super) async fn canvas_info(&self, caller: Caller, item_id: String) -> Outcome<Canvas> {
        let viewer = caller.viewer()?;
        let item = number(&item_id)?;
        self.library.item(viewer, item).await.map_err(library_problem)?;
        let path = self.canvas_file(item)?;
        let Ok(meta) = tokio::fs::metadata(&path).await else {
            return Ok(Canvas {
                available: false,
                size_bytes: None,
                duration_ms: None,
                width: None,
                height: None,
                url: None,
            }
            .into());
        };
        let probed = self.engine()?.tools.probe(&path).await.ok();
        let video = probed.as_ref().and_then(|p| p.video()).and_then(|v| v.video.as_ref().map(|f| (f.width, f.height)));
        Ok(Canvas {
            available: true,
            size_bytes: Some(i64::try_from(meta.len()).unwrap_or(i64::MAX)),
            duration_ms: probed.as_ref().and_then(|p| p.duration_ms),
            width: video.map(|(w, _)| i32::try_from(w).unwrap_or(0)),
            height: video.map(|(_, h)| i32::try_from(h).unwrap_or(0)),
            url: Some(format!("{}/items/{item}/canvas/file", witty_client_api::BASE_PATH)),
        }
        .into())
    }

    pub(super) async fn canvas_file_answer(&self, caller: Caller, item_id: String) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        let item = number(&item_id)?;
        let none = || Problem::not_found().detail("This title has no canvas.");
        if self.library.item(viewer, item).await.is_err() {
            return Err(none());
        }
        let path = self.canvas_file(item)?;
        let meta = tokio::fs::metadata(&path).await.map_err(|_| none())?;
        // What changes the answer: the clip's own length and date.
        let tag = format!("\"{:x}-{:x}\"", meta.len(), wms_library::mtime_secs(&path));
        let held = caller.if_none_match.as_deref().unwrap_or_default();
        let mut headers = http::HeaderMap::new();
        headers.insert(header::ETAG, HeaderValue::from_str(&tag).map_err(|e| Problem::internal(&e))?);
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
        if held.split(',').any(|t| t.trim().trim_start_matches("W/") == tag) {
            return Ok((StatusCode::NOT_MODIFIED, headers).into_response().into());
        }
        let mut response = super::ranged::serve(&path, "video/mp4", caller.range(), None, None).await?;
        response.headers_mut().extend(headers);
        Ok(response.into())
    }

    pub(super) async fn canvas_delete(&self, _: Caller, item_id: String) -> Outcome<()> {
        let path = self.canvas_file(number(&item_id)?)?;
        tokio::fs::remove_file(&path).await.map_err(|_| Problem::not_found().detail("This title has no canvas."))?;
        Ok(().into())
    }

    pub(super) async fn canvas_make(&self, caller: Caller, item_id: String, body: CanvasRequest) -> Outcome<Task> {
        let viewer = caller.viewer()?.clone();
        let item = number(&item_id)?;
        let target = self.library.item(&viewer, item).await.map_err(library_problem)?;
        if !has_canvas(target.kind) {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "That has no canvas")
                .detail("Only songs and videos have one."));
        }
        let engine = self.engine()?.clone();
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
        let encoders = canvas::encoders(&engine.tools);
        if encoders.is_empty() {
            return Err(Problem::new(StatusCode::SERVICE_UNAVAILABLE, "no_encoder", "This server can't make one")
                .detail("Its FFmpeg has no H.264 encoder."));
        }
        let shape = canvas::shape(machine());
        let duration_ms = body.duration_ms.map_or(shape.duration_ms, |d| u64::try_from(d).unwrap_or(0));
        if !(canvas::MIN_MS..=canvas::MAX_MS).contains(&duration_ms) {
            return Err(
                Problem::new(StatusCode::BAD_REQUEST, "invalid", "That length can't be made").field("/durationMs")
            );
        }
        let runtime_ms = (source.runtime_sec * 1000.0) as u64;
        // By default a quarter of the way in: past the logos and titles, before any ending.
        let start_ms = body.start_ms.map_or(runtime_ms / 4, |s| u64::try_from(s).unwrap_or(0));
        let fade = body.crossfade.unwrap_or(true);
        let cut = canvas::Cut { start_ms, duration_ms, fade, crop: None };
        if runtime_ms > 0 && start_ms + cut.needs_ms() > runtime_ms {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "The clip has to fit inside the video")
                .field("/startMs"));
        }
        let out = self.canvas_file(item)?;
        let path = PathBuf::from(&source.path);
        let spec = TaskSpec {
            by: Some(viewer.account.id),
            key: Some(item.to_string()),
            again: serde_json::to_string(&(&item_id, &body)).ok(),
            ..TaskSpec::new("canvas", format!("Making a canvas for {}", target.title))
        };
        let started = self
            .core
            .start_task(spec, move |progress| async move {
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
                    if matches!(&made, Err(canvas::Error::Failed(text)) if cut.fade && text.contains("xfade")) {
                        let plain = canvas::Cut { fade: false, ..cut.clone() };
                        made = canvas::make(&engine.tools, shape, &plain, encoder, &path, &tmp, tell).await;
                    }
                    if !matches!(made, Err(canvas::Error::Failed(_))) {
                        break;
                    }
                }
                match made {
                    Ok(()) => {
                        tokio::fs::rename(&tmp, &out).await.map_err(|e| Unfinished::Failed(e.to_string()))?;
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
