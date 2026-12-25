// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Playing a collection, what a camera noted in a photo, changing a theme in place, and what is placed for everyone.

use wms_api::{Outcome, Problem, server::PlayingExtraApi};
use wms_library as lib;

use super::queue::version;
use super::screens::screen_problem;
use super::*;
use crate::{App, Caller};

/// What a photo's file is sent as, by its name. A camera's RAW files have no type a browser knows.
pub(super) fn photo_type(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("jpg" | "jpeg" | "jpe" | "jfif") => "image/jpeg",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("heic" | "heif" | "hif") => "image/heic",
        Some("avif") => "image/avif",
        Some("bmp") => "image/bmp",
        Some("jxl") => "image/jxl",
        Some("tif" | "tiff") => "image/tiff",
        _ => "application/octet-stream",
    }
}

impl PlayingExtraApi for App {
    async fn queue_collection(
        &self,
        caller: Caller,
        query: QueueCollectionQuery,
        body: QueueCollection,
    ) -> Outcome<Queue> {
        let viewer = caller.viewer()?;
        let wanted = version(query.version)?;
        let adds = |place| {
            if body.shuffle.is_some() || body.start_item.is_some() {
                return Err(Problem::from(Invalid::new("/how", "is replace when there is a start or a shuffle")));
            }
            Ok(lib::CollectionPlay::Add(place))
        };
        let how = match body.how {
            QueueCollectionHow::Replace => lib::CollectionPlay::Start {
                first: body.start_item.as_deref().map(collections::title).transpose()?,
                shuffle: body.shuffle.unwrap_or(false),
            },
            QueueCollectionHow::Next => adds(lib::Place::Next)?,
            QueueCollectionHow::End => adds(lib::Place::End)?,
            QueueCollectionHow::Unknown => {
                return Err(Problem::from(Invalid::new("/how", "is replace, next or end")));
            }
        };
        let collection = number(&body.collection_id)?;
        let found = self.library.queue_collection(viewer, wanted, collection, how).await;
        self.queue_answer(viewer, found)
    }

    async fn get_photo_details(&self, caller: Caller, item_id: String) -> Outcome<PhotoDetails> {
        let viewer = caller.viewer()?;
        let f = self.library.photo_details(viewer, number(&item_id)?).await.map_err(library_problem)?;
        Ok(PhotoDetails {
            rotation: i32::try_from(f.rotation).unwrap_or(0),
            taken_at: f.taken_at,
            people: Some(f.people).filter(|p| !p.is_empty()),
            camera_make: f.make,
            camera_model: f.model,
            lens: f.lens,
            exposure_time: f.exposure_time,
            aperture: f.aperture,
            iso: f.iso,
            focal_length_mm: f.focal_mm,
            width: f.width,
            height: f.height,
            size_bytes: f.size_bytes,
            place: f.place.map(|(latitude, longitude)| PhotoPlace { latitude, longitude }),
        }
        .into())
    }

    async fn change_theme(&self, caller: Caller, theme_id: String, body: ThemeChange) -> Outcome<ThemeSummary> {
        let viewer = caller.viewer()?;
        let asked = body.scale.map(|s| wms_core::theme_scale(Some(s))).transpose().map_err(problem)?;
        let had = self.core.theme_scales(Some(viewer)).await.map_err(problem)?.get(&theme_id).copied().unwrap_or(1.0);
        let theme = self.screens.change_theme(viewer, &theme_id, body.theme).await.map_err(screen_problem)?;
        let scale = asked.unwrap_or(had);
        if scale != had {
            self.core.set_theme_scale(viewer, &theme_id, scale).await.map_err(problem)?;
        }
        Ok(looks::summary(theme, scale)?.into())
    }

    async fn get_everyone_placements(
        &self,
        caller: Caller,
        query: GetEveryonePlacementsQuery,
    ) -> Outcome<EveryonePlacements> {
        let viewer = caller.viewer()?;
        let kept = self.screens.everyones_placements(viewer, &query.look).await.map_err(screen_problem)?;
        let placements = match serde_json::to_value(kept) {
            Ok(serde_json::Value::Object(placements)) => placements,
            Ok(_) => return Err(Problem::internal(&"placements aren't an object")),
            Err(e) => return Err(Problem::internal(&e)),
        };
        Ok(EveryonePlacements { look: query.look, placements }.into())
    }
}
