// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Sound as the file holds it: the album player's songs.

use axum::response::Response;
use wms_api::Problem;
use wms_library as lib;

use super::{ranged, *};
use crate::{App, Caller, watching::Counting};

/// The type of a sound file whose name says nothing a player goes by.
pub(super) const UNKNOWN_SOUND: &str = "application/octet-stream";

/// What a sound file's name says it is, for a player that goes by the type.
pub(crate) fn sound_type(path: &std::path::Path) -> &'static str {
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
        _ => UNKNOWN_SOUND,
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
        self.check_player(viewer, item.id).await?;
        let mut files = self.library.media_files(viewer, item.id).await.map_err(library_problem)?;
        if let Some(source) = self.far_episode(item.id, &files).await? {
            if let Some(sound) = App::far_sound(&source) {
                let playing = self.core.start_playing(viewer).await.map_err(problem)?;
                let (stream, new) =
                    self.playbacks.watching.title(viewer.account.id, item.id, std::path::Path::new(&item.title));
                if new {
                    stream.show(self.stream_facts(&caller, viewer, item.id, item.runtime_ms).await);
                }
                let hold = ranged::Hold {
                    login: Some((self.core.clone(), viewer.session)),
                    cut: None,
                    touch: None,
                    counting: Some(Counting::new(&stream)),
                };
                return ranged::serve_far(&self.podcasts, &sound, caller.range(), playing, hold).await;
            }
            self.core.may_play_for(viewer.account.id, &viewer.limits).await.map_err(problem)?;
            self.bring_episode(source).await?;
            files = self.library.media_files(viewer, item.id).await.map_err(library_problem)?;
        }
        let file = files.first().ok_or_else(Problem::not_found)?;
        // Counted, and refused when the account's time is up.
        let playing = self.core.start_playing(viewer).await.map_err(problem)?;
        let (stream, new) = self.playbacks.watching.title(viewer.account.id, item.id, &file.path);
        if new {
            stream.show(self.stream_facts(&caller, viewer, item.id, item.runtime_ms).await);
        }
        // A MIDI song or a tune is played into a WAV file first.
        let path = if crate::midi::is_made(&file.path) { self.midi_wav(&file.path).await? } else { file.path.clone() };
        let may_see = viewer.limits.can(wms_core::Feature::SeePlaces);
        let (path, mime, written) = self.plays_for(may_see, path.clone(), sound_type(&path)).await?;
        ranged::serve_written(
            &path,
            mime,
            caller.range(),
            Some(playing),
            Some(ranged::Hold {
                login: Some((self.core.clone(), viewer.session)),
                cut: None,
                touch: None,
                counting: Some(Counting::new(&stream)),
            }),
            written,
        )
        .await
    }

    pub(super) async fn midi_wav(&self, song: &std::path::Path) -> Result<std::path::PathBuf, Problem> {
        let midi = self.midi.get().ok_or_else(|| {
            Problem::new(StatusCode::SERVICE_UNAVAILABLE, "midi_not_ready", "MIDI songs can't be played yet")
        })?;
        midi.wav(song).await.map_err(|e| match e {
            crate::midi::Error::Io(e) if e.kind() == std::io::ErrorKind::NotFound => Problem::not_found(),
            crate::midi::Error::Io(e) => {
                tracing::warn!(cat = "play", error = %e, "a song couldn't be played into a file");
                Problem::new(StatusCode::INTERNAL_SERVER_ERROR, "midi_failed", "The song couldn't be made ready")
            }
            crate::midi::Error::Bad(why) => {
                Problem::new(StatusCode::UNPROCESSABLE_ENTITY, "bad_midi", "This song can't be played")
                    .detail(format!("{why}."))
            }
        })
    }

    /// The file of a film, an episode, a video, a photo, a book or a comic.
    pub(super) async fn title_file(&self, caller: Caller, item_id: String) -> Result<Response, Problem> {
        use lib::ItemKind as K;
        let viewer = caller.viewer()?;
        let id = number(&item_id)?;
        let file = self.library.item_file(viewer, id).await.map_err(library_problem)?.ok_or_else(Problem::not_found)?;
        self.check_player(viewer, id).await?;
        let path = std::path::PathBuf::from(&file.path);
        let video = matches!(file.kind, K::Movie | K::Video | K::Episode);
        // Only a file: a disc that is a folder has none of its own to send.
        if !(video || matches!(file.kind, K::Book | K::Comic | K::Photo)) || !path.is_file() {
            return Err(Problem::not_found());
        }
        // Where a photo was taken goes only to who may see that.
        let sent = match file.kind {
            K::Photo => self.picture_file_for(viewer, path.clone()).await?,
            _ => path.clone(),
        };
        // Watching counts, and is refused when the account's time is up. Reading a book or looking at a photo here doesn't.
        let playing = if video { Some(self.core.start_playing(viewer).await.map_err(problem)?) } else { None };
        // The file itself starts an episode as playing it does.
        if file.kind == K::Episode {
            self.core.start_episode(viewer.account.id, &viewer.limits, id).await.map_err(problem)?;
        }
        let mime = match file.kind {
            K::Photo => super::playing_extra::photo_type(&path),
            _ if video => super::playback::video_type(&path),
            _ => book_type(&path),
        };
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
        // A video or a song is its own file, with where it was recorded written over for who may not see that.
        let written = if video {
            let may_see = viewer.limits.can(wms_core::Feature::SeePlaces);
            super::places::download_of(may_see, &sent).await?
        } else {
            None
        };
        let mut answer = ranged::serve_written(&sent, mime, caller.range(), playing, Some(hold), written).await?;
        let headers = answer.headers_mut();
        headers.insert(http::header::X_CONTENT_TYPE_OPTIONS, http::HeaderValue::from_static("nosniff"));
        // A browser's own viewer may show a PDF; nothing else a library holds runs or is drawn as a page.
        if mime != "application/pdf" {
            let shut = http::HeaderValue::from_static("default-src 'none'; sandbox");
            headers.insert(http::header::CONTENT_SECURITY_POLICY, shut);
        }
        Ok(answer)
    }
}

/// What a book or a comic is sent as, by its name. One that isn't known stays a download.
fn book_type(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("epub") => "application/epub+zip",
        Some("pdf") => "application/pdf",
        Some("mobi" | "azw" | "azw3") => "application/x-mobipocket-ebook",
        Some("cbz") => "application/vnd.comicbook+zip",
        Some("cbr") => "application/vnd.comicbook-rar",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
