// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The library's records and jobs: scanning, items, progress, search. The library's SQL lives here.
//!
//! Everything a person asks goes through their `Viewer`: what their limits don't allow doesn't exist for them.

mod artist_facts;
mod browse_music;
mod items;
mod logos;
mod modules;
mod music_files;
mod people;
mod progress;
mod search;

use std::time::SystemTime;

pub use artist_facts::{ArtistFacts, Online};
pub use browse_music::{
    Album, AlbumQuery, AlbumSort, Artist, ArtistPage, Home, Listing, Song, SongQuery, SongSort, SongView,
};
pub use items::{Item, ItemKind, Page, Query, Sort};
pub use logos::LogoRows;
pub use modules::ItemModules;
pub use music_files::{Extra, ExtraKind, ExtraOpened, Loudness, PictureData};
pub use people::{CreditGroup, FoundPerson, Person, PersonPage, PersonTitle};
pub use progress::{Progress, ProgressInput, RESUME_FLOOR_MS, WATCHED_SHARE, counts_as_watched, resume_at};
pub use search::fts_query;
use wms_core::Core;
use wms_db::Db;

/// What can go wrong.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// There's no such thing, or the viewer may not see it.
    #[error("there's nothing there")]
    NotFound,
    /// What was asked isn't right.
    #[error("{message}")]
    Invalid {
        /// Which part of the request.
        field: String,
        /// What's wrong, in plain words.
        message: String,
    },
    /// The database failed.
    #[error(transparent)]
    Database(#[from] wms_db::rusqlite::Error),
    /// The database's work was cut off.
    #[error(transparent)]
    Db(#[from] wms_db::Error),
}

impl Error {
    pub(crate) fn invalid(field: impl Into<String>, message: impl Into<String>) -> Self {
        Error::Invalid { field: field.into(), message: message.into() }
    }
}

/// The library, over the server's database. Cloning it is cheap.
#[derive(Debug, Clone)]
pub struct Library {
    db: Db,
    #[allow(dead_code, reason = "used by scans to tell devices what changed")]
    core: Core,
}

impl Library {
    /// The library over an open database and the server's rules. Brings the library's tables up to date first.
    pub async fn start(db: Db, core: Core) -> Result<Library, Error> {
        db.area(area()).await?;
        Ok(Library { db, core })
    }
}

/// The library's area of the database: its tables, and how its search index is filled again after a restore.
pub fn area() -> wms_db::Area {
    wms_db::Area::new("library", STEPS).rebuilt_by(search::rebuild)
}

/// The library's steps from no tables to the newest. A released step never changes.
const STEPS: &[&str] = &[
    include_str!("../migrations/0001_library.sql"),
    include_str!("../migrations/0002_logos.sql"),
    include_str!("../migrations/0003_item_modules.sql"),
    include_str!("../migrations/0020_browse.sql"),
];

/// Seconds since 1970.
pub(crate) fn now() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
