// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The metadata folder (LIB-120 to LIB-124): every title's details as one small file in a folder the owner picks, to
//! edit in bulk and apply back. Export writes only what changed and never overwrites an edit not yet applied; preview
//! says field by field what applying would change; apply goes through the same edit path as the edit dialog (so
//! fields lock, old values are kept) in one batch that undo takes back whole. The reading and checking of files is
//! `wms_scan::metafolder`; this is the part that knows the database.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use wms_core::Change;
use wms_db::rusqlite::Connection;
use wms_metadata::Source;
use wms_metadata::merge::{MatchState, TitleKind};
use wms_pictures::ImageCache;
use wms_scan::metafolder::doc::Target;
use wms_scan::metafolder::export::{ExportResult, ExportTitle, export};
use wms_scan::metafolder::plan::{self, ApplyResult, Commit, Preview, TitleState};

use super::history;
use super::store::{self, Title};
use crate::title_cast::CAST_LOCK;
use crate::{Error, Library};

/// A way to stop a long export or apply between files.
#[derive(Debug, Clone, Default)]
pub struct StopFlag(Arc<AtomicBool>);

impl StopFlag {
    /// Asks to stop.
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    /// Whether it was asked to stop.
    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

fn target_of(k: TitleKind) -> Target {
    if k == TitleKind::Show { Target::Show } else { Target::Item }
}

/// A title as the files compare it.
fn scan_state(t: &Title, path: &str) -> TitleState {
    let (provider, provider_id) = match &t.state.provider {
        Some((s, id)) => (store::id_key(s), id.clone()),
        None => (String::new(), String::new()),
    };
    let fields: BTreeMap<String, String> = wms_metadata::merge::field_names(t.state.kind)
        .iter()
        .map(|f| ((*f).to_string(), t.state.field(f).to_string()))
        .collect();
    TitleState {
        target: Some(target_of(t.state.kind)),
        id: t.id,
        name: t.state.field("title").to_string(),
        path: path.to_string(),
        fields,
        locks: t.state.meta.locks.iter().cloned().collect(),
        provider,
        provider_id,
    }
}

struct Row {
    t: Title,
    path: String,
    library: String,
    show: Option<(String, i64)>,
    prefix: String,
}

fn rows(c: &Connection, library: Option<i64>) -> Result<Vec<Row>, Error> {
    type Head = (i64, String, String, Option<(String, i64)>, String);
    let ids: Vec<Head> = c
        .prepare(
            "SELECT i.id, l.name, coalesce(f.path, i.key),
                CASE WHEN i.kind = 'episode' THEN g.title WHEN i.kind = 'show' THEN i.title END,
                CASE WHEN i.kind = 'episode' THEN g.id WHEN i.kind = 'show' THEN i.id END,
                CASE WHEN i.kind = 'episode' THEN printf('S%02dE%02d ', coalesce(p.number, 0), coalesce(i.number, 0)) ELSE '' END
             FROM items i JOIN libraries l ON l.id = i.library_id
               LEFT JOIN media_files f ON f.item_id = i.id AND f.part = 0
               LEFT JOIN items p ON p.id = i.parent_id
               LEFT JOIN items g ON g.id = CASE WHEN i.kind = 'episode' THEN CASE WHEN p.kind = 'season' THEN p.parent_id ELSE p.id END END
             WHERE i.kind IN ('movie', 'video', 'show', 'episode') AND i.missing = 0 AND (?1 IS NULL OR i.library_id = ?1)
             ORDER BY i.id",
        )?
        .query_map([library], |r| {
            let show: Option<String> = r.get(3)?;
            let show_id: Option<i64> = r.get(4)?;
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, show.zip(show_id), r.get(5)?))
        })?
        .collect::<Result<_, _>>()?;
    let mut out = Vec::with_capacity(ids.len());
    for (id, lib, path, show, prefix) in ids {
        out.push(Row { t: store::load(c, id)?, path, library: lib, show, prefix });
    }
    Ok(out)
}

/// What an apply did, with the batch to undo it by.
#[derive(Debug, Clone, Default)]
pub struct Applied {
    /// What was done.
    pub result: ApplyResultView,
    /// The batch to give to [`Library::metafolder_undo`]; empty when nothing was saved.
    pub batch: String,
}

/// What an apply did.
pub type ApplyResultView = ApplyResult;

impl Library {
    /// Writes one file per title into `dir`, only those that changed since the last export, and never over a file
    /// someone has edited and not applied (LIB-120).
    pub async fn metafolder_export(
        &self,
        library: Option<i64>,
        dir: &Path,
        stop: &StopFlag,
    ) -> Result<ExportResult, Error> {
        let list = Box::pin(self.db.read(move |c| rows(c, library))).await?;
        let titles: Vec<ExportTitle> = list
            .iter()
            .map(|r| ExportTitle {
                state: scan_state(&r.t, &r.path),
                library_name: r.library.clone(),
                show: r.show.clone(),
                prefix: r.prefix.clone(),
            })
            .collect();
        let dir = dir.to_path_buf();
        let stop = stop.clone();
        tokio::task::spawn_blocking(move || export(&dir, &titles, &|| stop.stopped()))
            .await
            .map_err(|_| Error::invalid("metafolder", "The export was cut off."))?
            .map_err(|e| Error::invalid("metafolder", e.to_string()))
    }

    async fn lookup_table(&self) -> Result<Arc<HashMap<(Target, i64), TitleState>>, Error> {
        let list = Box::pin(self.db.read(|c| rows(c, None))).await?;
        Ok(Arc::new(list.iter().map(|r| ((target_of(r.t.state.kind), r.t.id), scan_state(&r.t, &r.path))).collect()))
    }

    /// Says, field by field, what applying the folder would change. Nothing is written (LIB-121).
    pub async fn metafolder_preview(&self, dir: &Path) -> Result<Preview, Error> {
        let table = self.lookup_table().await?;
        let dir = dir.to_path_buf();
        tokio::task::spawn_blocking(move || {
            plan::preview(&dir, &|t, id| table.get(&(t, id)).cloned(), &plan::default_set_field)
        })
        .await
        .map_err(|_| Error::invalid("metafolder", "The preview was cut off."))
    }

    /// Applies the folder (LIB-122): each changed title through the edit path, in one batch, with its pictures copied
    /// into the cache. A bad file is listed and left out, and the rest go ahead.
    pub async fn metafolder_apply(
        &self,
        dir: &Path,
        images: &ImageCache,
        account: Option<i64>,
        stop: &StopFlag,
    ) -> Result<Applied, Error> {
        let table = self.lookup_table().await?;
        let batch = history::new_batch();
        let dir = dir.to_path_buf();
        let images = images.clone();
        let me = self.clone();
        let (stop, b2) = (stop.clone(), batch.clone());
        let handle = tokio::runtime::Handle::current();
        let (res, libs) = tokio::task::spawn_blocking(move || {
            let mut libs: BTreeSet<i64> = BTreeSet::new();
            let mut save = |bytes: &[u8], _ext: &str| -> Result<String, String> {
                let stored = wms_pictures::store_fetched(&images, bytes, false).map_err(|e| e.to_string())?;
                Ok(stored.reference)
            };
            let mut commit = |c: &Commit| -> Result<(), String> {
                let (b3, me2) = (b2.clone(), me.clone());
                let c = c.clone();
                match handle.block_on(async move { me2.commit_metafolder(&c, &b3, account).await }) {
                    Ok(l) => {
                        libs.insert(l);
                        Ok(())
                    }
                    Err(e) => Err(e.to_string()),
                }
            };
            let r = plan::apply(
                &dir,
                &|t, id| table.get(&(t, id)).cloned(),
                &plan::default_set_field,
                &mut save,
                &mut commit,
                &|| stop.stopped(),
            );
            (r, libs)
        })
        .await
        .map_err(|_| Error::invalid("metafolder", "The apply was cut off."))?;
        for l in libs {
            self.core.tell(Change::Items { library: l });
        }
        let result = res.map_err(|e| Error::invalid("metafolder", e.to_string()))?;
        let batch = if result.applied > 0 { batch } else { String::new() };
        Ok(Applied { result, batch })
    }

    async fn commit_metafolder(&self, c: &Commit, batch: &str, account: Option<i64>) -> Result<i64, Error> {
        let (c, batch) = (c.clone(), batch.to_string());
        self.db
            .write(move |tx| {
                let mut t = store::load(tx, c.id)?;
                history::remember(tx, &t, &batch, "metadata folder", account)?;
                match &c.provider {
                    Some((_, id)) if id.is_empty() => {
                        let name = t.state.field("title").to_string();
                        t.state.remove_match(&name, None);
                        t.state.provider = None;
                        t.state.meta.match_state = MatchState::None;
                    }
                    Some((svc, id)) => {
                        t.state.provider = Some((Source::parse(svc), id.clone()));
                        t.state.meta.match_state = MatchState::Manual;
                    }
                    None => {}
                }
                t.state.edit_fields(&c.fields, true).map_err(|e| Error::invalid("fields", e.0))?;
                if let Some(locks) = &c.locks {
                    // The folder's files say nothing of the cast, so its lock stays as it is.
                    let cast = t.state.meta.locks.contains(CAST_LOCK);
                    t.state.meta.locks = locks.iter().filter(|f| t.state.has_field(f)).cloned().collect();
                    if cast {
                        t.state.meta.locks.insert(CAST_LOCK.to_owned());
                    }
                }
                let country = store::default_country(tx);
                store::save(tx, &mut t, &country)?;
                Ok::<_, Error>(t.library_id)
            })
            .await
    }

    /// Takes back one apply (LIB-123): every title it changed goes back to how it was, in one step. Returns how many.
    pub async fn metafolder_undo(&self, batch: &str) -> Result<usize, Error> {
        let batch = batch.to_string();
        let (n, libs) = self
            .db
            .write(move |tx| {
                let country = store::default_country(tx);
                let items: Vec<(i64, i64)> = tx
                    .prepare(
                        "SELECT DISTINCT h.item_id, i.library_id FROM item_history h JOIN items i ON i.id = h.item_id
                         WHERE h.batch = ?1 AND h.undone = 0",
                    )?
                    .query_map([&batch], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<_, _>>()?;
                if items.is_empty() {
                    return Err(Error::invalid("undo", "There is nothing to undo."));
                }
                let mut n = 0;
                for (id, _) in &items {
                    if history::undo_last(tx, *id, &country)?.is_some() {
                        n += 1;
                    }
                }
                Ok::<_, Error>((n, items.into_iter().map(|x| x.1).collect::<BTreeSet<_>>()))
            })
            .await?;
        for l in libs {
            self.core.tell(Change::Items { library: l });
        }
        Ok(n)
    }
}
