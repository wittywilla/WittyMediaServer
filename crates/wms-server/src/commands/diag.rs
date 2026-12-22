// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Starts the logs, system facts, statistics and WittyDiagnoser for the server's HTTP side.

use std::{path::PathBuf, sync::Arc};

use wms_config::Config;
use wms_core::Db;
use wms_diag::{
    diagnoser::{self, Diagnoser, NoCheckers, ServerFolders},
    pace::MachineClass,
    service::{Diag, Setup},
    storage::{ItemPaths, Limits, StorageContext},
};

use super::Kept;

/// Opens the area's table, loads the saved log settings and applies them to the running log. The levels given with
/// `--log` stay as they are. Without it the server still runs, and the routes say they aren't available.
pub async fn start(config: &Config, db: &Db, kept: &Kept) -> Option<Diag> {
    let setup = Setup {
        logger: kept._log.logger(),
        db: db.clone(),
        data_dir: config.data_dir.clone(),
        log_dir: config.log_dir.clone(),
        crash_dir: config.data_dir.join("crash"),
        folders: vec![config.cache_dir.clone(), config.metadata_dir.clone(), config.transcode_dir.clone()],
        ffmpeg: config.ffmpeg.clone(),
        probe_hardware: true,
        roomy: kept.pace.class() == MachineClass::Roomy,
    };
    match Diag::start(setup).await {
        Ok(diag) => Some(diag),
        Err(error) => {
            tracing::error!(target: "server", %error, "logs and statistics couldn't start, so their routes aren't available");
            None
        }
    }
}

/// WittyDiagnoser: storage checks of the libraries' folders and the server's own, and disc checks by the installed
/// modules. It runs nothing until a check is asked for.
///
/// No module can check a disc yet: the module host doesn't offer the disc-checking extension point, so every disc is
/// answered "no installed module checks it" until it does.
pub fn diagnoser(config: &Config, db: &Db) -> Diagnoser {
    let folders = ServerFolders {
        data: config.data_dir.clone(),
        transcode: config.transcode_dir.clone(),
        cache: config.cache_dir.clone(),
        images: config.metadata_dir.clone(),
        logs: config.log_dir.clone(),
    };
    let storage = StorageContext { item_paths: Some(item_paths(db.clone())), ..StorageContext::default() };
    Diagnoser::new(diagnoser::Setup {
        folders,
        version: env!("CARGO_PKG_VERSION").into(),
        busy: None,
        storage,
        checkers: Arc::new(NoCheckers),
        limits: Limits::default(),
    })
}

/// The files the database knows in a library, for the storage check to look for. It's asked on the diagnoser's own
/// thread, which waits for the database there.
fn item_paths(db: Db) -> ItemPaths {
    let runtime = tokio::runtime::Handle::current();
    Arc::new(move |library: i64, limit: usize| {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let read = db.read(move |c| {
            let sql = "SELECT f.path FROM media_files f JOIN items i ON i.id = f.item_id \
                       WHERE i.library_id = ?1 AND f.missing = 0 LIMIT ?2";
            let mut statement = c.prepare(sql).map_err(wms_db::Error::from)?;
            let rows = statement.query_map((library, limit), |r| r.get::<_, String>(0)).map_err(wms_db::Error::from)?;
            let paths: Vec<PathBuf> = rows.filter_map(Result::ok).map(PathBuf::from).collect();
            Ok::<_, wms_db::Error>(paths)
        });
        runtime.block_on(read).unwrap_or_else(|error| {
            tracing::warn!(%error, "the storage check couldn't read the library's files from the database");
            Vec::new()
        })
    })
}
