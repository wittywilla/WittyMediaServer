// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tidying music: what the library proposes, and accepting it or leaving it. The contract says that only administrators
//! may.

use wms_api::{Outcome, server::MusicTidyApi};
use wms_library as lib;

use super::*;
use crate::{App, Caller};

fn proposal(p: lib::TidyProposal) -> TidyProposal {
    TidyProposal {
        key: p.key,
        kind: p.kind.word().into(),
        name: p.name,
        names: p.names,
        artist: p.artist,
        reasons: p.reasons.into_iter().map(str::to_owned).collect(),
        folder: p.folder,
        items: p
            .items
            .into_iter()
            .map(|i| TidyItem {
                id: i.id.to_string(),
                kind: i.kind.word().into(),
                title: i.title,
                artist: i.artist,
                songs: i32::try_from(i.songs).unwrap_or(i32::MAX),
                track: i.track.and_then(|n| i32::try_from(n).ok()),
            })
            .collect(),
    }
}

impl MusicTidyApi for App {
    async fn get_music_tidy(&self, caller: Caller, library: String) -> Outcome<MusicTidy> {
        let found = self.library.music_tidy(caller.viewer()?, number(&library)?).await.map_err(library_problem)?;
        let left =
            found.left.into_iter().map(|l| TidyLeft { key: l.key, kind: l.kind, name: l.name, artist: l.artist });
        Ok(MusicTidy {
            proposals: found.proposals.into_iter().map(proposal).collect(),
            more: found.more,
            left: left.collect(),
        }
        .into())
    }

    async fn accept_music_tidy(&self, caller: Caller, library: String, body: TidyAccept) -> Outcome<TidyDone> {
        let library = number(&library)?;
        let (batch, songs) = self
            .library
            .accept_music_tidy(caller.viewer()?, library, &body.key, body.name.as_deref())
            .await
            .map_err(library_problem)?;
        self.keep_music_info(&caller, &batch).await?;
        Ok(TidyDone { batch, songs: i32::try_from(songs).unwrap_or(i32::MAX) }.into())
    }

    async fn leave_music_tidy(&self, caller: Caller, library: String, body: TidyLeave) -> Outcome<()> {
        let library = number(&library)?;
        self.library.leave_music_tidy(caller.viewer()?, library, &body.key).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn unleave_music_tidy(&self, caller: Caller, library: String, body: TidyLeave) -> Outcome<()> {
        let library = number(&library)?;
        self.library.unleave_music_tidy(caller.viewer()?, library, &body.key).await.map_err(library_problem)?;
        Ok(().into())
    }
}
