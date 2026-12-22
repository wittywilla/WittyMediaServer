// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A title's cast and crew, a photo or a frame at a width, and the untouched file to keep.

use std::path::{Path, PathBuf};

use axum::response::{IntoResponse, Response};
use http::{HeaderMap, HeaderValue, StatusCode, header};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use witty_client_api::types::{GetItemImageQuery, ItemCredit, ItemCredits};
use wms_api::{Outcome, Problem, server::TitlemediaApi};
use wms_core::Feature;
use wms_library::{self as lib, ItemKind, PictureStore, StillOf};
use wms_pictures::{Rounding, snap_width, sniff};
use wms_play::plan::Limits;

use super::screens::sized_copy;
use super::{ranged, *};
use crate::{App, Caller, play::PlayRules, watching::Counting};

/// How wide a photo is sent when no width is asked for.
const PHOTO_WIDTH: u32 = 2560;
/// The largest picture read into memory to be sent.
const MOST_SENT: u64 = 64 << 20;

/// Whether a file may not be taken as it is away from home: it is above a limit set for watching there. With a
/// limit set, a file whose rate or size isn't known is held back too.
fn over_away_limit(limits: &Limits, kbps: u32, height: u32, is_video: bool) -> bool {
    let too_fast = limits.max_kbps > 0 && is_video && (kbps == 0 || kbps > limits.max_kbps);
    let too_tall = limits.max_height > 0 && is_video && (height == 0 || height > limits.max_height);
    too_fast || too_tall
}

fn photo_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("heic" | "heif") => "image/heic",
        Some("avif") => "image/avif",
        Some("tif" | "tiff") => "image/tiff",
        _ => "application/octet-stream",
    }
}

impl TitlemediaApi for App {
    async fn get_item_credits(&self, caller: Caller, item_id: String) -> Outcome<ItemCredits> {
        let found = self.library.credits(caller.viewer()?, number(&item_id)?).await.map_err(library_problem)?;
        let text = |s: String| Some(s).filter(|s| !s.is_empty());
        let items = found
            .into_iter()
            .map(|c| ItemCredit {
                person_id: c.person.to_string(),
                name: c.name,
                role: c.role,
                department: text(c.department),
                job: text(c.job),
                character: text(c.character),
                has_photo: c.photo,
            })
            .collect();
        Ok(ItemCredits { items }.into())
    }

    async fn get_item_image(&self, caller: Caller, item_id: String, query: GetItemImageQuery) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        let id = number(&item_id)?;
        let file = self.library.item_original(viewer, id).await.map_err(library_problem)?;
        let file = file.ok_or_else(Problem::not_found)?;
        if !matches!(file.kind, ItemKind::Photo | ItemKind::Video) || !Path::new(&file.path).is_file() {
            return Err(Problem::not_found());
        }
        let width = query.w.map_or(PHOTO_WIDTH, |w| u32::try_from(w).unwrap_or(0).clamp(16, 3840));
        let scan = self.scan()?;
        let store = scan.pictures_handle();
        let ffmpeg = scan.ffmpeg();
        let still = file.kind == ItemKind::Video;
        // How far a photo stands turned. It may be turned at any time, so a kept copy is asked about again.
        let turn = self.library.photo_rotation(viewer, id).await.map_err(library_problem)?;
        let quarter = turn.unwrap_or(0);
        let sent = tokio::task::spawn_blocking(move || -> Option<(Vec<u8>, &'static str, &'static str)> {
            let path = PathBuf::from(&file.path);
            let frame = |store: &PictureStore| {
                let ffmpeg = ffmpeg.as_ref()?;
                let input = vec!["-i".to_owned(), file.path.clone()];
                let mtime = lib::mtime_secs(&path);
                let of =
                    StillOf { input: &input, path: &file.path, mtime, size: file.size, runtime_sec: file.runtime_sec };
                store.video_still(&of, snap_width(width, Rounding::Down), ffmpeg).ok()
            };
            let turned = || (quarter != 0).then(|| store.turned(&path, quarter, Some(width), None)).flatten();
            let chosen = if still {
                frame(&store)?
            } else if let Some(turned) = turned() {
                turned
            } else {
                sized_copy(&store, &file.path, path.clone(), Some(width), None)?
            };
            let read = |at: &Path| {
                let meta = std::fs::metadata(at).ok()?;
                (meta.is_file() && meta.len() <= MOST_SENT).then(|| std::fs::read(at).ok()).flatten()
            };
            let bytes = read(&chosen)?;
            if let Some(kind) = sniff(&bytes) {
                return Some((bytes, kind.mime(), "default-src 'none'; sandbox"));
            }
            if let Ok(clean) = wms_pictures::sanitize_svg(&bytes) {
                return Some((clean.into_bytes(), "image/svg+xml", wms_pictures::SVG_CSP));
            }
            // A kind a browser doesn't draw (a phone's own format): made into one it does.
            let bytes = read(&frame(&store)?)?;
            let kind = sniff(&bytes)?;
            Some((bytes, kind.mime(), "default-src 'none'; sandbox"))
        })
        .await
        .map_err(|e| Problem::internal(&e))?
        .ok_or_else(Problem::not_found)?;
        let (bytes, mime, policy) = sent;
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static(if turn.is_some() { "private, no-cache" } else { "private, max-age=3600" }),
        );
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(policy));
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        Ok((headers, bytes).into_response().into())
    }

    async fn get_item_original(&self, caller: Caller, item_id: String) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        viewer.may(Feature::Downloads).map_err(problem)?;
        let id = number(&item_id)?;
        let file = self.library.item_original(viewer, id).await.map_err(library_problem)?;
        let file = file.ok_or_else(Problem::not_found)?;
        let path = PathBuf::from(&file.path);
        let video = file.kind == ItemKind::Video;
        if !(video || file.kind == ItemKind::Photo) || !path.is_file() {
            return Err(Problem::not_found());
        }
        if !caller.origin.home {
            let settings = self.core.settings().await.map_err(problem)?;
            let theirs = self.core.my_stream_limits(viewer).await.map_err(problem)?;
            let rules = PlayRules::of(&settings).held_to(theirs);
            let picture = file.info.as_ref().and_then(|i| i.video()).and_then(|s| s.video.as_ref());
            let height = picture.map_or(0, |v| v.height);
            let kbps = file.info.as_ref().and_then(|i| i.bitrate).filter(|b| *b > 0).map_or_else(
                || if file.runtime_sec > 1.0 { (file.size as f64 * 8.0 / 1000.0 / file.runtime_sec) as u32 } else { 0 },
                |b| u32::try_from(b / 1000).unwrap_or(u32::MAX),
            );
            if over_away_limit(&rules.limits_for(true), kbps, height, video) {
                return Err(Problem::new(
                    StatusCode::FORBIDDEN,
                    "over_away_limit",
                    "This file is too large to download away from home",
                ));
            }
        }
        let playing = if video { Some(self.core.start_playing(viewer).await.map_err(problem)?) } else { None };
        let mime = if video { super::playback::video_type(&path) } else { photo_type(&path) };
        let counting = if video {
            let (stream, new) = self.playbacks.watching.title(viewer.account.id, id, &path);
            if new {
                let runtime = self.library.item(viewer, id).await.map_err(library_problem)?.runtime_ms;
                stream.show(self.stream_facts(&caller, viewer, id, runtime).await);
            }
            Some(Counting::new(&stream))
        } else {
            None
        };
        let hold = ranged::Hold { login: Some((self.core.clone(), viewer.session)), cut: None, touch: None, counting };
        let mut answer = ranged::serve(&path, mime, caller.range(), playing, Some(hold)).await?;
        let headers = answer.headers_mut();
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
        headers.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("attachment"));
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let named = format!("attachment; filename*=UTF-8''{}", utf8_percent_encode(&name, NON_ALPHANUMERIC));
        if let Ok(value) = HeaderValue::from_str(&named) {
            headers.insert(header::CONTENT_DISPOSITION, value);
        }
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
        Ok(answer.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn away_from_home_a_file_over_the_limit_or_of_unknown_rate_is_held_back() {
        let none = Limits { max_height: 0, max_kbps: 0 };
        let some = Limits { max_height: 720, max_kbps: 4000 };
        assert!(!over_away_limit(&none, 0, 0, true));
        assert!(!over_away_limit(&some, 3000, 720, true));
        assert!(over_away_limit(&some, 5000, 720, true));
        assert!(over_away_limit(&some, 3000, 1080, true));
        assert!(over_away_limit(&some, 0, 720, true));
        assert!(!over_away_limit(&some, 0, 0, false));
    }
}
