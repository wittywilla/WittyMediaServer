// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Starts the logs, system facts and statistics for the server's HTTP side.

use wms_config::Config;
use wms_core::Db;
use wms_diag::{
    pace::MachineClass,
    service::{Diag, Setup},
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
        allow_network_paths: config.allow_network_paths,
    };
    match Diag::start(setup).await {
        Ok(diag) => Some(diag),
        Err(error) => {
            tracing::error!(target: "server", %error, "logs and statistics couldn't start, so their routes aren't available");
            None
        }
    }
}
