// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A photo or a video's file as a picture at a width, and as itself to keep.

use std::{io::Read, path::Path, path::PathBuf};

use axum::response::{IntoResponse, Response};
use http::{HeaderMap, HeaderValue, StatusCode, header};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use wms_api::{Outcome, Problem, server::OriginalsApi};
use wms_core::Feature;
use wms_library::{self as lib, ItemFile, ItemKind, StillOf};
use wms_pictures::{MAX_WIDTH, Rounding, snap_width, sniff};
use wms_play::plan::Limits;

use super::*;
use crate::{App, Caller, play::PlayRules};

/// The largest drawing that is read to be cleaned.
const MAX_DRAWING: u64 = 8 << 20;

/// What a picture and a file of a title may do in a browser: nothing.
const SHUT: &str = "default-src 'none'; sandbox";

/// The lines and the rate, in kbit/s, of a video's file. 0 is not known.
fn size_of(file: &ItemFile) -> (u32, u64) {
    let video = file.info.as_ref().and_then(|i| i.video()).and_then(|s| s.video.as_ref());
    let lines = video.map_or(0, |v| v.height);
    let told = file.info.as_ref().and_then(|i| i.bitrate).filter(|b| *b > 0).and_then(|b| u64::try_from(b).ok());
    let guessed = (file.runtime_sec > 1.0).then(|| (file.size as f64 * 8.0 / file.runtime_sec) as u64);
    (lines, told.or(guessed).map_or(0, |bits| bits / 1000))
}

/// Whether a video of `lines` and `kbps` is more than may be sent under these limits. One that can't be told is.
fn over(limits: Limits, lines: u32, kbps: u64) -> bool {
    (limits.max_height > 0 && (lines == 0 || lines > limits.max_height))
        || (limits.max_kbps > 0 && (kbps == 0 || kbps > u64::from(limits.max_kbps)))
}

/// The first bytes of a file, enough to tell a picture by.
fn head(path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    if let Ok(file) = std::fs::File::open(path) {
        let _ = file.take(64).read_to_end(&mut bytes);
    }
    bytes
}

/// Headers of an answer that belongs to one account and runs nothing.
fn guard(headers: &mut HeaderMap, policy: &'static str) {
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(policy));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
}

impl App {
    /// The file of a photo or a video this account may see.
    async fn photo_or_video(&self, caller: &Caller, item_id: &str) -> Result<(i64, ItemFile), Problem> {
        let viewer = caller.viewer()?;
        let id = number(item_id)?;
        let file = self.library.item_original(viewer, id).await.map_err(library_problem)?;
        let file = file.filter(|f| matches!(f.kind, ItemKind::Photo | ItemKind::Video));
        Ok((id, file.ok_or_else(Problem::not_found)?))
    }

    /// A video held to what may be sent away from home.
    async fn held_away(&self, caller: &Caller, file: &ItemFile) -> Result<(), Problem> {
        if caller.origin.home {
            return Ok(());
        }
        let viewer = caller.viewer()?;
        let theirs = self.core.my_stream_limits(viewer).await.map_err(problem)?;
        let rules = PlayRules::of(&self.core.settings().await.map_err(problem)?).held_to(theirs);
        let (lines, kbps) = size_of(file);
        if over(rules.limits_for(true), lines, kbps) {
            return Err(Problem::new(StatusCode::FORBIDDEN, "limited_away", "Not away from home")
                .detail("This file is more than may be sent away from home."));
        }
        Ok(())
    }
}

impl OriginalsApi for App {
    async fn get_item_image(&self, caller: Caller, item_id: String, query: GetItemImageQuery) -> Outcome<Response> {
        let (_, file) = self.photo_or_video(&caller, &item_id).await?;
        let none = || Problem::not_found().detail("There is no such picture.");
        let width = query.w.and_then(|w| u32::try_from(w).ok()).filter(|w| *w > 0).unwrap_or(MAX_WIDTH).min(MAX_WIDTH);
        let scan = self.scan()?;
        let store = scan.pictures_handle();
        let path = PathBuf::from(&file.path);
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
            if file.size > MAX_DRAWING {
                return Err(none());
            }
            let bytes = tokio::fs::read(&path).await.map_err(|_| none())?;
            let clean = wms_pictures::sanitize_svg(&bytes).map_err(|_| none())?;
            let mut headers = HeaderMap::new();
            guard(&mut headers, wms_pictures::SVG_CSP);
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/svg+xml"));
            return Ok((headers, clean.into_bytes()).into_response().into());
        }
        let picture = if file.kind == ItemKind::Video {
            let ffmpeg = scan.ffmpeg().ok_or_else(none)?;
            let mtime = lib::mtime_secs(&path);
            let width = snap_width(width, Rounding::Down);
            tokio::task::spawn_blocking(move || {
                let input = vec!["-i".to_owned(), file.path.clone()];
                let still = StillOf {
                    input: &input,
                    path: &file.path,
                    mtime,
                    size: file.size,
                    runtime_sec: file.runtime_sec,
                };
                store.video_still(&still, width, &ffmpeg).ok()
            })
            .await
        } else {
            let (location, at) = (file.path.clone(), path);
            tokio::task::spawn_blocking(move || super::screens::sized_copy(&store, &location, at, Some(width), None))
                .await
        };
        let picture = picture.ok().flatten().ok_or_else(none)?;
        // Only what a browser can show, told by the bytes.
        let kind = sniff(&head(&picture)).ok_or_else(|| {
            Problem::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "not_shown", "This picture can't be shown here")
                .detail("Its original can be downloaded instead.")
        })?;
        let mut answer = super::ranged::serve(&picture, kind.mime(), None, None, None).await?;
        guard(answer.headers_mut(), SHUT);
        Ok(answer.into())
    }

    async fn get_item_original(&self, caller: Caller, item_id: String) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        viewer.may(Feature::Downloads).map_err(problem)?;
        let (_, file) = self.photo_or_video(&caller, &item_id).await?;
        let path = PathBuf::from(&file.path);
        let video = file.kind == ItemKind::Video;
        if video {
            self.held_away(&caller, &file).await?;
        }
        // Watching counts, and is refused when the account's time is up. A photo doesn't.
        let playing = if video { Some(self.core.start_playing(viewer).await.map_err(problem)?) } else { None };
        let mime = if video {
            super::playback::video_type(&path)
        } else {
            sniff(&head(&path)).map_or("application/octet-stream", |k| k.mime())
        };
        let hold = super::ranged::Hold {
            login: Some((self.core.clone(), viewer.session)),
            cut: None,
            touch: None,
            counting: None,
        };
        let mut answer = super::ranged::serve(&path, mime, caller.range(), playing, Some(hold)).await?;
        let headers = answer.headers_mut();
        guard(headers, SHUT);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let named = format!("attachment; filename*=UTF-8''{}", utf8_percent_encode(&name, NON_ALPHANUMERIC));
        if let Ok(value) = HeaderValue::from_str(&named) {
            headers.insert(header::CONTENT_DISPOSITION, value);
        }
        Ok(answer.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_over_the_limit_or_of_unknown_size_is_held_back() {
        let none = Limits::default();
        assert!(!over(none, 0, 0), "no limit holds nothing");
        let limits = Limits { max_height: 720, max_kbps: 4000 };
        assert!(!over(limits, 720, 4000));
        assert!(over(limits, 1080, 3000));
        assert!(over(limits, 480, 9000));
        assert!(over(limits, 0, 3000), "lines that can't be told");
        assert!(over(limits, 480, 0), "a rate that can't be told");
    }
}
