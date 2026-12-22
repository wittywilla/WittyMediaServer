// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pages and menus for the apps (owned by the core, RS5, planned until built), and the pictures they show.

use std::path::PathBuf;

use axum::response::{IntoResponse, Response};
use http::{HeaderMap, HeaderValue, StatusCode, header};
use wms_api::{Outcome, Problem, server::ScreensApi};
use wms_library::{self as lib, ItemKind, PictureStore, StillOf};
use wms_pictures::{Rounding, SmallCopy, fit_width, read_header, snap_width, sniff};

use super::*;
use crate::{App, Caller};

/// The biggest picture file sent whole.
const MAX_SENT: u64 = 64 << 20;

/// The file to send for a picture asked at a size: a smaller copy, made once and kept, when the picture is bigger.
pub(super) fn sized_copy(
    store: &PictureStore,
    location: &str,
    at: PathBuf,
    width: Option<u32>,
    height: Option<u32>,
) -> Option<PathBuf> {
    // The size it can be sent at is decided from its header.
    let opened = std::fs::File::open(&at).ok()?;
    // Not a picture that can be measured (a drawing, or one that can't be read): sent as it is, if it is a picture at
    // all, which the caller checks.
    let Ok(header) = read_header(std::io::BufReader::new(opened)) else { return Some(at) };
    let ask = fit_width(header.width, header.height, width, height)?;
    if ask >= header.width {
        return Some(at);
    }
    match store.small(location, ask).ok()? {
        SmallCopy::Made(path) => Some(path),
        SmallCopy::Original => Some(at),
    }
}

impl ScreensApi for App {
    async fn get_picture(&self, caller: Caller, picture_id: String, query: GetPictureQuery) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        let none = || Problem::not_found().detail("There is no such picture.");
        // The id is a title and a role: "12-poster", "12-backdrop", "12-logo" or "12-thumbnail".
        // A chapter's still is "12-chapter-3".
        let (item, role) = picture_id.split_once('-').ok_or_else(none)?;
        let item = number(item).map_err(|_| none())?;
        let chapter = role.strip_prefix("chapter-").map(|n| n.parse::<usize>().map_err(|_| none())).transpose()?;
        let role = match chapter {
            Some(_) => "chapter",
            None => ["poster", "backdrop", "logo", "thumbnail"].into_iter().find(|r| *r == role).ok_or_else(none)?,
        };
        let clamp = |n: i32| u32::try_from(n).unwrap_or(0).clamp(16, 3840);
        let (width, height) = (query.w.map(clamp), query.h.map(clamp));
        // Neither asked for: as stored, but never wider than the most a picture is asked at.
        let ask_width = if width.is_none() && height.is_none() { Some(3840) } else { width };
        let scan = self.scan()?;
        let pictures = scan.pictures();

        let found = match chapter {
            Some(_) => None,
            None => self.library.item_picture(viewer, item, role).await.map_err(library_problem)?,
        };
        let file: PathBuf = match found {
            None if chapter.is_some() => {
                let n = chapter.unwrap_or(0);
                let ffmpeg = scan.ffmpeg().ok_or_else(none)?;
                let of = self.library.item_file(viewer, item).await.map_err(library_problem)?.ok_or_else(none)?;
                if !matches!(of.kind, ItemKind::Movie | ItemKind::Video | ItemKind::Episode) {
                    return Err(none());
                }
                // The moment the title's own file picks for the chapter, else where it starts.
                let info = self.library.wittyinfo_playback(item).await.map_err(library_problem)?;
                let at_ms = match info.scenes.get(n) {
                    Some(scene) => scene.thumbnail_ms.unwrap_or(scene.start_ms),
                    None if info.scenes.is_empty() => {
                        let file = self.library.info_chapters(item).await.map_err(library_problem)?;
                        file.get(n).map(|c| (c.start_sec * 1000.0) as i64).ok_or_else(none)?
                    }
                    None => return Err(none()),
                };
                let store = scan.pictures_handle();
                let mtime = lib::mtime_secs(std::path::Path::new(&of.path));
                // Small: a chapter's picture is a thumbnail in a list.
                let still_width = snap_width(width.or(height).unwrap_or(480), Rounding::Down);
                tokio::task::spawn_blocking(move || {
                    let input = vec!["-i".to_owned(), of.path.clone()];
                    let still =
                        StillOf { input: &input, path: &of.path, mtime, size: of.size, runtime_sec: of.runtime_sec };
                    // Never past the end, where there is nothing to take.
                    let last = (of.runtime_sec - 1.0).max(0.0);
                    let at = (at_ms as f64 / 1000.0).clamp(0.0, last);
                    store.video_still_at(&still, at, still_width, &ffmpeg).ok()
                })
                .await
                .ok()
                .flatten()
                .ok_or_else(none)?
            }
            Some(found) => {
                let mut location = found.location;
                // A cover inside a song is taken out first; the file is inside the library, as `item_picture` saw.
                if found.embedded {
                    let (images, ffmpeg) = (scan.online().images.clone(), scan.ffmpeg());
                    location = tokio::task::spawn_blocking(move || {
                        lib::song_cover(&images, std::path::Path::new(&location), ffmpeg.as_ref())
                    })
                    .await
                    .ok()
                    .flatten()
                    .ok_or_else(none)?;
                }
                let original = pictures.path_of(&location).ok_or_else(none)?;
                let store = scan.pictures_handle();
                let at = original.clone();
                tokio::task::spawn_blocking(move || sized_copy(&store, &location, at, ask_width, height))
                    .await
                    .ok()
                    .flatten()
                    .ok_or_else(none)?
            }
            // A film or an episode with no picture yet shows a frame of itself, as the first server did.
            None if chapter.is_none() && matches!(role, "poster" | "thumbnail") => {
                let ffmpeg = scan.ffmpeg().ok_or_else(none)?;
                let of = self.library.item_file(viewer, item).await.map_err(library_problem)?.ok_or_else(none)?;
                if !matches!(of.kind, ItemKind::Movie | ItemKind::Video | ItemKind::Episode) {
                    return Err(none());
                }
                let store = scan.pictures_handle();
                let mtime = lib::mtime_secs(std::path::Path::new(&of.path));
                let still_width = snap_width(width.or(height).unwrap_or(1280), Rounding::Down);
                tokio::task::spawn_blocking(move || {
                    let input = vec!["-i".to_owned(), of.path.clone()];
                    let still =
                        StillOf { input: &input, path: &of.path, mtime, size: of.size, runtime_sec: of.runtime_sec };
                    store.video_still(&still, still_width, &ffmpeg).ok()
                })
                .await
                .ok()
                .flatten()
                .ok_or_else(none)?
            }
            None => return Err(none()),
        };

        let sent = tokio::task::spawn_blocking(move || -> Option<(Vec<u8>, i64)> {
            let meta = std::fs::metadata(&file).ok()?;
            if !meta.is_file() || meta.len() > MAX_SENT {
                return None;
            }
            let mtime = lib::mtime_secs(&file);
            Some((std::fs::read(&file).ok()?, mtime))
        })
        .await
        .ok()
        .flatten()
        .ok_or_else(none)?;
        let (bytes, mtime) = sent;
        // Only pictures are ever sent, by what the bytes are: artwork comes from places the owner doesn't control.
        // A drawing is cleaned of scripts, outside references and the rest first, and sent sandboxed.
        let (mime, bytes, policy) = match sniff(&bytes) {
            Some(kind) => (kind.mime(), bytes, "default-src 'none'; sandbox"),
            None => {
                let clean = wms_pictures::sanitize_svg(&bytes).map_err(|_| none())?;
                ("image/svg+xml", clean.into_bytes(), wms_pictures::SVG_CSP)
            }
        };
        // What changes the answer: which picture, how big it was asked, and the file's own length and date. A
        // checksum of those (not of the bytes) is enough for a tag, and cheap.
        let tag = {
            let mut sum: u64 = 0xcbf2_9ce4_8422_2325;
            for b in format!("{picture_id}|{ask_width:?}x{height:?}|{}|{mtime}", bytes.len()).bytes() {
                sum = (sum ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            }
            format!("\"{sum:016x}\"")
        };
        let mut headers = HeaderMap::new();
        headers.insert(header::ETAG, HeaderValue::from_str(&tag).map_err(|e| Problem::internal(&e))?);
        // Private: the picture may belong to a title other accounts can't see.
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(policy));
        headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        let held = caller.if_none_match.as_deref().unwrap_or_default();
        if held.split(',').any(|t| t.trim().trim_start_matches("W/") == tag) {
            return Ok((StatusCode::NOT_MODIFIED, headers).into_response().into());
        }
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
        Ok((headers, bytes).into_response().into())
    }
}
