// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The genres titles have, for limits by genre.

use wms_api::{Outcome, server::GenresApi};

use super::*;
use crate::{App, Caller};

fn kind(k: core::MediaKind) -> GenreMediaKind {
    match k {
        core::MediaKind::Film => GenreMediaKind::Film,
        core::MediaKind::Tv => GenreMediaKind::Tv,
        core::MediaKind::Game => GenreMediaKind::Game,
        core::MediaKind::Music => GenreMediaKind::Music,
        core::MediaKind::Book => GenreMediaKind::Book,
        core::MediaKind::Other => GenreMediaKind::Other,
    }
}

impl GenresApi for App {
    async fn list_genres(&self, caller: Caller, query: ListGenresQuery) -> Outcome<GenreList> {
        let library = query.library.as_deref().map(number).transpose()?;
        let all = self.library.genres(caller.viewer()?, library).await.map_err(library_problem)?;
        let genres = all
            .into_iter()
            .map(|g| Genre { name: g.name, kinds: g.kinds.into_iter().map(kind).collect() })
            .filter(|g| query.kind.is_none_or(|k| g.kinds.contains(&k)))
            .collect();
        Ok(GenreList { genres }.into())
    }
}
