// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Describing titles: identifying each against the metadata sources, reading what sits beside the media, keeping
//! credits, pictures and history (LIB-032 to LIB-060, LIB-106 to LIB-128). The scan hands over ids and
//! [`Library::describe_items`] does the rest. Everything on the network goes through the guarded transport of
//! `wms-metadata`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use wms_db::rusqlite::{Connection, OptionalExtension};
use wms_metadata::listings::{LISTING_MAX_AGE, WatchOffers, WatchStore};
use wms_metadata::{Fetch, LibType};
use wms_pictures::{ImageCache, NoPoster};
use wms_scan::names::LibraryKind;

use crate::Error;

pub(crate) mod agents;
pub(crate) mod art;
pub mod backfill;
pub(crate) mod credits;
pub mod editor;
pub mod facts;
pub mod forget;
pub mod health;
pub(crate) mod history;
pub mod listings;
pub(crate) mod local;
pub mod metafolder;
pub mod nfo_out;
pub mod pictures;
mod recheck;
pub(crate) mod run;
pub(crate) mod store;
pub mod watching;

pub use credits::StoredCredit;
pub use run::DescribeReport;

/// What describing keeps between calls, per [`crate::Library`] instance: the background search's progress, the network
/// facts fill's progress, the last file check, and the kept where-to-watch answers.
pub(crate) struct State {
    pub suggest: Mutex<crate::matching::SuggestStatus>,
    pub facts: Mutex<wms_metadata::lookups::FactsProgress>,
    pub sidecars: Mutex<BTreeMap<i64, wms_scan::sidecars::health::SidecarCheck>>,
    pub watch: Arc<WatchDb>,
}

impl State {
    pub(crate) fn new(db: wms_db::Db) -> Self {
        State {
            suggest: Mutex::default(),
            facts: Mutex::default(),
            sidecars: Mutex::default(),
            watch: Arc::new(WatchDb { db, map: Mutex::default() }),
        }
    }
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State").finish_non_exhaustive()
    }
}

/// Kept where-to-watch answers: in memory for speed, written through to the database so they outlive a restart.
pub(crate) struct WatchDb {
    db: wms_db::Db,
    map: Mutex<BTreeMap<String, (i64, WatchOffers)>>,
}

impl WatchDb {
    /// Reads the answers still young enough.
    pub(crate) async fn load(&self) -> Result<(), Error> {
        let oldest = crate::now() - LISTING_MAX_AGE.as_secs() as i64;
        let rows: Vec<(String, i64, String)> = self
            .db
            .write(move |tx| {
                tx.execute("DELETE FROM watch_answers WHERE fetched_at < ?1", [oldest])?;
                let mut stmt = tx.prepare("SELECT key, fetched_at, offers FROM watch_answers")?;
                Ok::<_, Error>(
                    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?,
                )
            })
            .await?;
        if let Ok(mut m) = self.map.lock() {
            for (k, t, o) in rows {
                if let Ok(o) = serde_json::from_str(&o) {
                    m.insert(k, (t, o));
                }
            }
        }
        Ok(())
    }

    fn background(&self, work: impl FnOnce(&wms_db::rusqlite::Transaction<'_>) -> Result<(), Error> + Send + 'static) {
        if let Ok(h) = tokio::runtime::Handle::try_current() {
            let db = self.db.clone();
            h.spawn(async move {
                if let Err(e) = db.write(work).await {
                    tracing::warn!(error = %e, "kept where-to-watch answers could not be saved");
                }
            });
        }
    }
}

impl WatchStore for WatchDb {
    fn get(&self, key: &str) -> Option<WatchOffers> {
        let m = self.map.lock().ok()?;
        let oldest = crate::now() - LISTING_MAX_AGE.as_secs() as i64;
        m.get(key).filter(|(t, _)| *t >= oldest).map(|(_, o)| o.clone())
    }

    fn put(&self, key: &str, offers: &WatchOffers) {
        let at = crate::now();
        if let Ok(mut m) = self.map.lock() {
            m.insert(key.to_string(), (at, offers.clone()));
        }
        let (key, json) = (key.to_string(), serde_json::to_string(offers).unwrap_or_default());
        self.background(move |c| {
            c.execute(
                "INSERT INTO watch_answers (key, fetched_at, offers) VALUES (?1, ?2, ?3)
                 ON CONFLICT (key) DO UPDATE SET fetched_at = ?2, offers = ?3",
                wms_db::rusqlite::params![key, at, json],
            )?;
            Ok(())
        });
    }

    fn clear(&self) {
        if let Ok(mut m) = self.map.lock() {
            m.clear();
        }
        self.background(|c| {
            c.execute("DELETE FROM watch_answers", [])?;
            Ok(())
        });
    }
}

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
    /// Who else says where titles can be watched, in the order they are asked, after TMDB.
    pub offers: Vec<Arc<dyn watching::OfferProvider>>,
    /// Whether someone is watching something now; see [`Sources::with_watched`].
    pub watched: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
}

impl Sources {
    /// Sources over a transport; pictures are kept in `images`.
    pub fn new(meta: Arc<wms_metadata::Sources>, fetch: Arc<dyn Fetch>, images: ImageCache) -> Self {
        Sources { meta, fetch, images, settings: Settings::default(), offers: Vec::new(), watched: None }
    }

    /// With another source of where titles can be watched.
    pub fn with_offers(mut self, provider: Arc<dyn watching::OfferProvider>) -> Self {
        self.offers.push(provider);
        self
    }

    /// With a way to ask whether someone is watching: frames aren't taken from films then.
    pub fn with_watched(mut self, watched: Arc<dyn Fn() -> bool + Send + Sync>) -> Self {
        self.watched = Some(watched);
        self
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
    })
}
