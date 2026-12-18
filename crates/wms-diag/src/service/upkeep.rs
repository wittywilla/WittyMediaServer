// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the statistics report says about the server's own upkeep: its database, the folders it keeps, and how much
//! has gone wrong lately. It is kept for a minute, since it looks at files.

use std::{
    collections::BTreeMap,
    path::Path,
    sync::PoisonError,
    time::{Duration, Instant},
};

use serde::Serialize;
use wms_log::Level;

use super::Diag;

/// How long it's kept.
const KEEP: Duration = Duration::from_secs(60);
/// The most files looked at in one folder.
const MOST_FILES: usize = 2000;

/// The size of the database.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseSize {
    /// The file.
    pub bytes: u64,
    /// The write-ahead file beside it.
    pub wal_bytes: u64,
}

/// A folder of things the server keeps.
#[derive(Debug, Clone, Serialize)]
pub struct CacheSize {
    /// What it is.
    pub name: String,
    /// Its size.
    pub bytes: u64,
    /// How many files.
    pub files: u64,
    /// Too many to finish counting.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
}

/// How much went wrong in one hour.
#[derive(Debug, Clone, Serialize)]
pub struct LogHour {
    /// The hour's start, in seconds since 1970.
    pub hour: i64,
    /// Warnings.
    pub warnings: u64,
    /// Errors.
    pub errors: u64,
}

/// What the server knows about its own upkeep.
#[derive(Debug, Clone, Serialize)]
pub struct Upkeep {
    /// The database.
    pub database: DatabaseSize,
    /// The folders it keeps.
    pub caches: Vec<CacheSize>,
    /// What went wrong lately.
    pub logs: Vec<LogHour>,
}

fn folder(name: &str, path: &Path) -> CacheSize {
    let mut size = CacheSize { name: name.into(), bytes: 0, files: 0, partial: false };
    for e in std::fs::read_dir(path).into_iter().flatten().flatten() {
        if size.files as usize >= MOST_FILES {
            size.partial = true;
            break;
        }
        if let Ok(m) = e.metadata()
            && m.is_file()
        {
            size.bytes += m.len();
            size.files += 1;
        }
    }
    size
}

impl Diag {
    /// The upkeep report. `fresh` skips what was kept.
    pub async fn upkeep(&self, fresh: bool) -> Upkeep {
        {
            let kept = self.inner().upkeep.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((at, u)) = kept.as_ref()
                && !fresh
                && at.elapsed() < KEEP
            {
                return u.clone();
            }
        }
        let (data, logs, crash) =
            (self.inner().setup.data_dir.clone(), self.log_dir(), self.inner().setup.crash_dir.clone());
        let recent = self.inner().setup.logger.recent();
        let made = tokio::task::spawn_blocking(move || {
            let size = |name: &str| std::fs::metadata(data.join(name)).map_or(0, |m| m.len());
            let mut hours: BTreeMap<i64, (u64, u64)> = BTreeMap::new();
            for r in &recent {
                let e = hours.entry(r.time.unix_timestamp() / 3600 * 3600).or_default();
                match r.level {
                    Level::Warn => e.0 += 1,
                    Level::Error | Level::Crash => e.1 += 1,
                    _ => {}
                }
            }
            Upkeep {
                database: DatabaseSize { bytes: size(wms_db::FILE), wal_bytes: size(&format!("{}-wal", wms_db::FILE)) },
                caches: vec![folder("logs", &logs), folder("crash", &crash)],
                logs: hours.into_iter().map(|(hour, (warnings, errors))| LogHour { hour, warnings, errors }).collect(),
            }
        })
        .await
        .unwrap_or_else(|_| Upkeep {
            database: DatabaseSize { bytes: 0, wal_bytes: 0 },
            caches: Vec::new(),
            logs: Vec::new(),
        });
        *self.inner().upkeep.lock().unwrap_or_else(PoisonError::into_inner) = Some((Instant::now(), made.clone()));
        made
    }
}
