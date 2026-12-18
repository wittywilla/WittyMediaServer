// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Describing titles: identifying each against the metadata sources, reading what sits beside the media, keeping
//! credits, pictures and history (LIB-032 to LIB-060, LIB-106 to LIB-128). The scan hands over ids and
//! [`Library::describe_items`] does the rest. Everything on the network goes through the guarded transport of
//! `wms-metadata`.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;
use wms_db::rusqlite::{Connection, OptionalExtension};
use wms_metadata::{Fetch, LibType};
use wms_pictures::{ImageCache, NoPoster};
use wms_scan::names::LibraryKind;

use crate::Error;

pub(crate) mod art;
pub(crate) mod credits;
pub mod facts;
pub mod forget;
pub mod health;
pub(crate) mod history;
pub mod listings;
pub(crate) mod local;
pub mod metafolder;
pub mod nfo_out;
pub mod pictures;
pub(crate) mod run;
pub(crate) mod store;

pub use credits::StoredCredit;
pub use run::DescribeReport;

/// The server's switches that describing reads (the settings page keeps them).
#[derive(Debug, Clone)]
pub struct Settings {
    /// "saveMetadata" (default on): NFO files and artwork are written beside the media.
    pub save_metadata: bool,
    /// "saveWittyinfo" (default on).
    pub save_wittyinfo: bool,
    /// "noPoster": what a title with no poster gets (LIB-108).
    pub no_poster: NoPoster,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { save_metadata: true, save_wittyinfo: true, no_poster: NoPoster::Frame }
    }
}

/// Everything describing asks of the outside: the metadata sources and their keys, a way to fetch a picture, and the
/// image cache. The server builds one. Tests build one over fixtures; nothing here opens a socket by itself.
#[derive(Clone)]
pub struct Sources {
    /// The metadata services.
    pub meta: Arc<wms_metadata::Sources>,
    /// The guarded way to reach the internet, for pictures.
    pub fetch: Arc<dyn Fetch>,
    /// Where pictures are kept.
    pub images: ImageCache,
    /// The server's switches.
    pub settings: Settings,
}

impl Sources {
    /// Sources over a transport; pictures are kept in `images`.
    pub fn new(meta: Arc<wms_metadata::Sources>, fetch: Arc<dyn Fetch>, images: ImageCache) -> Self {
        Sources { meta, fetch, images, settings: Settings::default() }
    }

    /// With these switches.
    pub fn with_settings(mut self, settings: Settings) -> Self {
        self.settings = settings;
        self
    }
}

impl std::fmt::Debug for Sources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sources").field("settings", &self.settings).finish_non_exhaustive()
    }
}

/// A library as describing needs it.
#[derive(Debug, Clone)]
pub(crate) struct LibCtx {
    pub id: i64,
    pub name: String,
    pub kind: LibraryKind,
    pub lib: LibType,
    pub roots: Vec<PathBuf>,
    pub read_only: bool,
    pub read_foreign_nfo: bool,
    pub country: String,
    pub options: Value,
}

impl LibCtx {
    /// The NFO switch of the library.
    pub fn nfo_settings(&self) -> wms_scan::sidecars::nfo::NfoSettings {
        wms_scan::sidecars::nfo::NfoSettings { read_foreign: self.read_foreign_nfo }
    }
}

/// Reads a library's kind, folders and options.
pub(crate) fn lib_ctx(c: &Connection, library: i64, default_country: &str) -> Result<LibCtx, Error> {
    let (name, kind): (String, String) = c
        .query_row("SELECT name, kind FROM libraries WHERE id = ?1", [library], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .ok_or(Error::NotFound)?;
    let options: Option<String> =
        c.query_row("SELECT options FROM library_options WHERE library_id = ?1", [library], |r| r.get(0)).optional()?;
    let options: Value = options.and_then(|o| serde_json::from_str(&o).ok()).unwrap_or(Value::Null);
    let roots = c
        .prepare_cached("SELECT path FROM library_folders WHERE library_id = ?1 ORDER BY position")?
        .query_map([library], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let flag = |k: &str, default: bool| options.get(k).and_then(Value::as_bool).unwrap_or(default);
    Ok(LibCtx {
        id: library,
        name,
        kind: LibraryKind::parse(&kind).unwrap_or(LibraryKind::Movies),
        lib: LibType::parse(&kind),
        roots,
        read_only: flag("readOnly", false),
        read_foreign_nfo: flag("readNfo", true),
        country: store::country_of(&options, default_country),
        options,
    })
}

/// Items by id, in one query's worth of ids that exist.
pub(crate) fn existing(c: &Connection, ids: &[i64]) -> Result<BTreeSet<i64>, Error> {
    let mut out = BTreeSet::new();
    let mut stmt = c.prepare_cached("SELECT 1 FROM items WHERE id = ?1")?;
    for id in ids {
        if stmt.exists([id])? {
            out.insert(*id);
        }
    }
    Ok(out)
}
