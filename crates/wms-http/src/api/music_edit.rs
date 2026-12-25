// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Changing the details and pictures of music. Which songs a change reaches, and where they go, is decided in the
//! library; the contract says that only administrators may.

use http::StatusCode;
use wms_api::{Outcome, rt::Upload, server::MusicEditApi};
use wms_library as lib;

use super::*;
use crate::{App, Caller};

/// Changes reaching more songs than this write their `.wittyaudio` files after the answer.
const AT_ONCE: usize = 60;

fn kind_of(word: &str) -> Result<lib::MusicKind, Problem> {
    lib::MusicKind::from_word(word).ok_or_else(Problem::not_found)
}

fn count(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

impl MusicEditApi for App {
    async fn get_music_details(
        &self,
        caller: Caller,
        kind: String,
        query: GetMusicDetailsQuery,
    ) -> Outcome<MusicDetails> {
        let kind = kind_of(&kind)?;
        let ids = query.ids.split(',').map(|id| number(id.trim())).collect::<Result<Vec<_>, _>>()?;
        let d = self.library.music_details(caller.viewer()?, kind, &ids).await.map_err(library_problem)?;
        let picture = d.picture.map(|id| match kind {
            lib::MusicKind::Artist => format!("/api/v2/music/artists/{id}/photo"),
            _ => format!("/api/v2/pictures/{id}-poster"),
        });
        Ok(MusicDetails {
            kind: kind.word().into(),
            ids: ids.iter().map(ToString::to_string).collect(),
            songs: count(d.songs),
            name: d.name,
            artist: d.artist,
            library_id: d.library.to_string(),
            picture,
            picture_yours: d.picture_yours,
            fields: d
                .fields
                .into_iter()
                .map(|f| MusicField {
                    name: f.name.into(),
                    value: f.value,
                    mixed: f.mixed,
                    yours: f.yours,
                    original: f.original,
                })
                .collect(),
        }
        .into())
    }

    async fn edit_music_details(&self, caller: Caller, kind: String, body: MusicEdit) -> Outcome<MusicEdited> {
        let kind = kind_of(&kind)?;
        let ids = body.ids.iter().map(|id| number(id)).collect::<Result<Vec<_>, _>>()?;
        let set = body.set.unwrap_or_default().into_iter().map(|f| (f.name, f.value)).collect();
        let sources = self.scan.sources().await.map_err(problem)?;
        let done = self
            .library
            .edit_music(caller.viewer()?, kind, &ids, set, body.revert.unwrap_or_default(), &sources)
            .await
            .map_err(library_problem)?;
        self.keep_music_info(&caller, &done.batch).await?;
        Ok(MusicEdited {
            batch: done.batch,
            songs: count(done.songs),
            library_id: done.place.library.to_string(),
            id: done.place.id.to_string(),
            artist: done.place.artist,
            album: done.place.album,
        }
        .into())
    }

    async fn stage_music_picture(&self, _: Caller, body: Upload) -> Outcome<StagedPicture> {
        let sources = self.scan.sources().await.map_err(problem)?;
        let bytes = body.all().await?.to_vec();
        if bytes.is_empty() {
            return Err(Problem::new(StatusCode::BAD_REQUEST, "invalid", "Send a picture"));
        }
        let url = self.library.stage_picture(bytes, &sources).await.map_err(library_problem)?;
        Ok(StagedPicture { url }.into())
    }
}

impl App {
    /// Brings the `.wittyaudio` files beside the music up to date after a change or its undoing, where the server may
    /// write beside media. The change itself is kept whatever becomes of them.
    pub(super) async fn keep_music_info(&self, caller: &Caller, batch: &str) -> Result<(), Problem> {
        if !self.info_may_write().await? {
            return Ok(());
        }
        let touched = self.library.music_touched(batch).await.map_err(library_problem)?;
        if touched.songs.is_empty() && touched.albums.is_empty() {
            return Ok(());
        }
        let account = &caller.viewer()?.account;
        let author = account.display_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| account.name.clone());
        let (library, sources) = (self.library.clone(), self.scan.sources().await.map_err(problem)?);
        let many = touched.songs.len() > AT_ONCE;
        let work = async move {
            let at = witty_format::record::now();
            if let Err(error) =
                library.save_music_info(&touched, &author, env!("CARGO_PKG_VERSION"), &at, &sources).await
            {
                tracing::warn!(%error, "couldn't save details beside the music");
            }
        };
        if many {
            tokio::spawn(work);
        } else {
            work.await;
        }
        Ok(())
    }
}
