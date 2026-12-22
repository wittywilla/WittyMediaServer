// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Sound as the file holds it: the album player's songs.

use axum::response::Response;
use wms_api::Problem;
use wms_library as lib;

use super::{ranged, *};
use crate::{App, Caller};

/// What a sound file's name says it is, for a player that goes by the type.
pub(super) fn sound_type(path: &std::path::Path) -> &'static str {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("mp3" | "mp2") => "audio/mpeg",
        Some("flac") => "audio/flac",
        Some("m4a" | "m4b" | "mp4" | "alac") => "audio/mp4",
        Some("aac") => "audio/aac",
        Some("ogg" | "oga" | "opus") => "audio/ogg",
        Some("wav") => "audio/wav",
        Some("aif" | "aiff") => "audio/aiff",
        Some("wma") => "audio/x-ms-wma",
        _ => "application/octet-stream",
    }
}

impl App {
    /// A song's file, or the piece of it that was asked for.
    pub(super) async fn stream_audio(&self, caller: Caller, item_id: String) -> Result<Response, Problem> {
        let viewer = caller.viewer()?;
        let item = self.library.item(viewer, number(&item_id)?).await.map_err(library_problem)?;
        if item.kind != lib::ItemKind::Track {
            return Err(Problem::not_found());
        }
        let files = self.library.media_files(viewer, item.id).await.map_err(library_problem)?;
        let file = files.first().ok_or_else(Problem::not_found)?;
        // Counted, and refused when the account's time is up.
        let playing = self.core.start_playing(viewer).await.map_err(problem)?;
        // A MIDI song is played into a WAV file first.
        let path =
            if wms_midi::is_midi_name(&file.path) { self.midi_wav(&file.path).await? } else { file.path.clone() };
        ranged::serve(
            &path,
            sound_type(&path),
            caller.range(),
            Some(playing),
            Some(ranged::Hold { login: Some((self.core.clone(), viewer.session)), cut: None, touch: None }),
        )
        .await
    }

    pub(super) async fn midi_wav(&self, song: &std::path::Path) -> Result<std::path::PathBuf, Problem> {
        let midi = self.midi.get().ok_or_else(|| {
            Problem::new(StatusCode::SERVICE_UNAVAILABLE, "midi_not_ready", "MIDI songs can't be played yet")
        })?;
        midi.wav(song).await.map_err(|e| match e {
            wms_midi::Error::Io(e) if e.kind() == std::io::ErrorKind::NotFound => Problem::not_found(),
            wms_midi::Error::Io(e) => {
                tracing::warn!(cat = "play", error = %e, "a MIDI song couldn't be played into a file");
                Problem::new(StatusCode::INTERNAL_SERVER_ERROR, "midi_failed", "The song couldn't be made ready")
            }
            other => Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "bad_midi", "This song can't be played")
                .detail(format!("{other}.")),
        })
    }
}
