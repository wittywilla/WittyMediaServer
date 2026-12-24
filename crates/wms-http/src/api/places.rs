// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where photos were taken is for who may see it: what anyone else is sent of a picture says nothing of it.

use std::path::PathBuf;
use std::sync::LazyLock;

use wms_api::Problem;
use wms_core::{Feature, Viewer};
use wms_pictures::Slots;

use crate::App;

/// Cleaned one at a time: a picture is held in memory while it is.
static TURNS: LazyLock<Slots> = LazyLock::new(|| Slots::new(1));

/// The bytes of a picture to send someone. None when they may not see places and it can't be made sure that these
/// name none.
pub(super) fn picture_for(may_see: bool, bytes: Vec<u8>) -> Option<Vec<u8>> {
    if may_see { Some(bytes) } else { wms_share::without_notes(bytes) }
}

impl App {
    /// The picture file to send someone: the file itself, or for someone who may not see where photos were taken, a
    /// copy without what the camera noted. Not found when such a copy can't be made (a camera's RAW file).
    pub(super) async fn picture_file_for(&self, viewer: &Viewer, path: PathBuf) -> Result<PathBuf, Problem> {
        if viewer.limits.can(Feature::SeePlaces) {
            return Ok(path);
        }
        let images = self.scan()?.online().images.dir().to_owned();
        tokio::task::spawn_blocking(move || wms_share::without_notes_file(&path, &images, &TURNS))
            .await
            .map_err(|e| Problem::internal(&e))?
            .map(|(path, _)| path)
            .map_err(|_| Problem::not_found())
    }
}
