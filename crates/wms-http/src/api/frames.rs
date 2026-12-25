// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A video's picture at a moment.

use axum::response::{IntoResponse, Response};
use http::{HeaderValue, StatusCode, header};
use witty_client_api::types::GetItemFrameQuery;
use wms_api::server::FramesApi;
use wms_api::{Outcome, Problem};
use wms_library::{self as lib, ItemKind, StillOf};
use wms_pictures::{Rounding, snap_width};

use crate::api::{library_problem, number};
use crate::{App, Caller};

/// The second a frame is taken at, to a tenth, never past the end.
fn moment(asked: f64, runtime_sec: f64) -> Option<f64> {
    if !asked.is_finite() || asked < 0.0 {
        return None;
    }
    let last = (runtime_sec - 1.0).max(0.0);
    Some(((asked * 10.0).round() / 10.0).min(last))
}

impl FramesApi for App {
    async fn get_item_frame(&self, caller: Caller, item_id: String, query: GetItemFrameQuery) -> Outcome<Response> {
        let viewer = caller.viewer()?;
        let none = || Problem::not_found().detail("There is no such picture.");
        let item = number(&item_id)?;
        let scan = self.scan()?;
        let ffmpeg = scan.ffmpeg().ok_or_else(none)?;
        let of = self.library.item_file(viewer, item).await.map_err(library_problem)?.ok_or_else(none)?;
        if !matches!(of.kind, ItemKind::Movie | ItemKind::Video | ItemKind::Episode | ItemKind::Extra) {
            return Err(none());
        }
        let at = moment(query.at, of.runtime_sec).ok_or_else(|| {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
                .detail("`at` is a number of seconds from the start.")
                .field("/at")
        })?;
        let width = query.width.or(query.w).map_or(480, |w| u32::try_from(w).unwrap_or(0).clamp(16, 1920));
        let width = snap_width(width, Rounding::Down);
        let store = scan.pictures_handle();
        let mtime = lib::mtime_secs(std::path::Path::new(&of.path));
        let bytes = tokio::task::spawn_blocking(move || {
            let input = vec!["-i".to_owned(), of.path.clone()];
            let still = StillOf { input: &input, path: &of.path, mtime, size: of.size, runtime_sec: of.runtime_sec };
            let file = store.video_still_at(&still, at, width, &ffmpeg).ok()?;
            std::fs::read(file).ok()
        })
        .await
        .ok()
        .flatten()
        .ok_or_else(none)?;
        let headers = [
            (header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg")),
            // Private: it may be of a title other accounts can't see.
            (header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400")),
        ];
        Ok((headers, bytes).into_response().into())
    }
}

#[cfg(test)]
mod tests {
    use super::moment;

    #[test]
    fn a_frame_is_taken_within_the_film() {
        assert_eq!(moment(12.34, 100.0), Some(12.3));
        assert_eq!(moment(500.0, 100.0), Some(99.0));
        assert_eq!(moment(-1.0, 100.0), None);
        assert_eq!(moment(f64::NAN, 100.0), None);
    }
}
