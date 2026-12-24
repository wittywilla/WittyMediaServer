// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where photos and videos were taken is for who may see it: what anyone else is sent of a picture, a video or a
//! song says nothing of it.

use std::{
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
    time::Duration,
};

use http::StatusCode;
use wms_api::Problem;
use wms_core::{Feature, Viewer};
use wms_media::{
    MediaInfo, StreamKind,
    places::{self, Found, Patches},
    proc as run,
};
use wms_pictures::Slots;

use crate::App;

/// Cleaned one at a time: a picture is held in memory while it is.
static TURNS: LazyLock<Slots> = LazyLock::new(|| Slots::new(1));
/// Copies without places are made one at a time.
static COPYING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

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

/// What goes out in place of a video or sound file as it is: its path, what it is sent as, and the bytes that stand
/// in for those saying where it was recorded.
pub(super) type Handed = (PathBuf, &'static str, Option<Arc<Patches>>);

/// The refusal of a file that can't be handed over as it is.
pub(super) fn not_as_it_is() -> Problem {
    Problem::new(StatusCode::FORBIDDEN, "has_a_place", "This file can't be downloaded")
        .detail("It may hold where it was recorded, which you aren't allowed to see. It can still be played.")
}

/// What the file says of where it was recorded, as far as that matters to someone who may or may not see it.
pub(super) async fn place_in(may_see: bool, path: &Path) -> Result<Found, Problem> {
    if may_see {
        return Ok(Found::Nowhere);
    }
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || places::find(&path, 0, None)).await.map_err(|e| Problem::internal(&e))
}

/// The bytes to write over in a file that is downloaded, or the refusal of it.
pub(super) async fn download_of(may_see: bool, path: &Path) -> Result<Option<Arc<Patches>>, Problem> {
    match place_in(may_see, path).await? {
        Found::Nowhere => Ok(None),
        Found::Written(patches) => Ok(Some(patches)),
        Found::Withheld(_) => Err(not_as_it_is()),
    }
}

/// Leaves the subtitle tracks that say places out of what is known of a file. Answers which are left, by their places
/// among the file's subtitle tracks.
pub(super) fn without_place_subtitles(info: &mut MediaInfo, found: &Found) -> Vec<u32> {
    let (mut next, mut left) = (0, Vec::new());
    info.streams.retain(|s| {
        if s.kind != StreamKind::Subtitle {
            return true;
        }
        let keep = match found {
            Found::Withheld(Some(said)) => !said.contains(&s.index),
            Found::Withheld(None) => false,
            _ => true,
        };
        if keep {
            left.push(next);
        }
        next += 1;
        keep
    });
    left
}

/// Whether a subtitle file beside a video says no place. One that can't be looked through may.
pub(super) fn says_no_place(path: &Path) -> bool {
    let small = std::fs::metadata(path).is_ok_and(|m| m.len() <= wms_scan::subtitles::MAX_INPUT as u64);
    small && std::fs::read(path).is_ok_and(|text| !places::text_names_place(&text))
}

impl App {
    /// What plays in place of the file at `path` for someone: the file, or, when it can't be sent as it is, a copy of
    /// its picture and sound alone, made without converting them.
    pub(super) async fn plays_for(&self, may_see: bool, path: PathBuf, mime: &'static str) -> Result<Handed, Problem> {
        match place_in(may_see, &path).await? {
            Found::Nowhere => Ok((path, mime, None)),
            Found::Written(patches) => Ok((path, mime, Some(patches))),
            Found::Withheld(_) => {
                let (copy, mime) = self.without_places(&path, mime).await?;
                let patches = download_of(false, &copy).await?;
                Ok((copy, mime, patches))
            }
        }
    }

    async fn without_places(&self, path: &Path, mime: &'static str) -> Result<(PathBuf, &'static str), Problem> {
        let about = tokio::fs::metadata(path).await.map_err(|_| Problem::not_found())?;
        let mut name = std::hash::DefaultHasher::new();
        (path, about.len(), about.modified().ok()).hash(&mut name);
        // The same kind of file where its tags can be read afterwards, and otherwise one that holds any sound.
        let own = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
        let (ending, mime) = match own.as_str() {
            "mp3" | "flac" | "ogg" | "opus" | "m4a" => (own.as_str(), mime),
            _ if mime.starts_with("video/") => ("mp4", "video/mp4"),
            _ => ("mka", "audio/x-matroska"),
        };
        let dir = self.scan()?.online().images.dir().join("no-places");
        let made = dir.join(format!("{:016x}.{ending}", name.finish()));
        let _turn = COPYING.acquire().await.map_err(|e| Problem::internal(&e))?;
        if !made.is_file() {
            let ffmpeg = &self.engine()?.tools.ffmpeg;
            tokio::fs::create_dir_all(&dir).await.map_err(|e| Problem::internal(&e))?;
            let part = dir.join(format!("{:016x}.part.{ending}", name.finish()));
            let mut args = run::args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"]);
            args.push(path.into());
            args.extend(run::args(["-map", "0:v?", "-map", "0:a?", "-dn", "-sn", "-map_metadata", "-1"]));
            args.extend(run::args(["-map_chapters", "-1", "-c", "copy"]));
            args.push(part.clone().into());
            let options = run::RunOptions { timeout: Some(Duration::from_secs(300)), ..Default::default() };
            if let Err(error) = run::run_checked(ffmpeg, &args, &options).await {
                tracing::debug!(%error, "a file can't be copied without its places");
                let _ = tokio::fs::remove_file(&part).await;
                return Err(not_as_it_is());
            }
            tokio::fs::rename(&part, &made).await.map_err(|e| Problem::internal(&e))?;
        }
        Ok((made, mime))
    }
}
