// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Starts the logs, system facts, statistics and WittyDiagnoser for the server's HTTP side.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use wms_config::Config;
use wms_core::Db;
use wms_diag::{
    diagnoser::{
        self, Claim, Diagnoser, DiscCheckers, DiscFailure, DiscKind, DiscOptions, DiscPath, NoCheckers, ServerFolders,
    },
    pace::MachineClass,
    service::{Diag, Setup},
    storage::{Finding, ItemPaths, JobCtx, Limits, Severity, StorageContext},
};
use wms_modules::{CheckStatus, Diagnosed, Modules};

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
pub fn diagnoser(config: &Config, db: &Db, modules: Option<Modules>) -> Diagnoser {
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
        checkers: match modules {
            Some(modules) => Arc::new(ModuleCheckers { modules, runtime: tokio::runtime::Handle::current() }),
            None => Arc::new(NoCheckers),
        },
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

/// How long a module may say nothing while it checks a disc.
const QUIET: Duration = Duration::from_secs(60);

/// How long it has to end a check it was told to stop.
const STOPS: Duration = Duration::from_secs(10);

/// The modules that check discs (`extends.diagnose`), asked over the module host.
struct ModuleCheckers {
    modules: Modules,
    runtime: tokio::runtime::Handle,
}

impl DiscCheckers for ModuleCheckers {
    fn claims(&self, kind: DiscKind) -> Vec<Claim> {
        let holds = |markers: &[String], name: &str| markers.iter().any(|m| m.eq_ignore_ascii_case(name));
        let mut found = self.modules.diagnosers();
        found.retain(|d| match kind {
            DiscKind::DvdFolder => holds(&d.markers, "VIDEO_TS"),
            DiscKind::BlurayFolder => holds(&d.markers, "BDMV"),
            DiscKind::Image(f) => d.extensions.iter().any(|e| e == f.ext()),
        });
        // One that names few endings knows them best: a video disc's module before one for every image there is.
        found.sort_by_key(|d| d.extensions.len());
        found.into_iter().map(|d| Claim { module: d.module, name: d.name, kind: d.kind }).collect()
    }

    fn check(&self, claim: &Claim, disc: &DiscPath, options: DiscOptions, job: &JobCtx) -> Result<(), DiscFailure> {
        let chosen =
            BTreeMap::from([("crawl".to_owned(), options.crawl.into()), ("damage".to_owned(), options.damage.into())]);
        let mut going = self
            .runtime
            .block_on(self.modules.start_diagnose(&claim.module, &claim.kind, &disc.path, chosen))
            .map_err(|p| DiscFailure::Failed(p.title))?;
        let (mut heard, mut stopped) = (Instant::now(), None);
        loop {
            match going.next(Duration::from_millis(500)) {
                Some(Diagnosed::Going(fraction, at)) => {
                    heard = Instant::now();
                    match (at, fraction) {
                        (Some(at), f) => job.step(&at, f.unwrap_or_default()),
                        (None, Some(f)) => job.progress(f),
                        (None, None) => {}
                    }
                }
                Some(Diagnosed::Done(report)) => {
                    // The modules that read images say it this way when it is another kind of disc.
                    let other = report.checks.len() <= 2
                        && report
                            .checks
                            .iter()
                            .any(|c| c.status == CheckStatus::Fail && c.id.starts_with("this-isnt-"));
                    if other {
                        return Err(DiscFailure::NotMine);
                    }
                    for c in report.checks {
                        let severity = match c.status {
                            CheckStatus::Ok => Severity::Ok,
                            CheckStatus::Info => Severity::Info,
                            CheckStatus::Warn => Severity::Warn,
                            CheckStatus::Fail => Severity::Problem,
                        };
                        job.add(Finding::new(severity, &c.title).what(c.detail.unwrap_or_default()));
                    }
                    return Ok(());
                }
                Some(Diagnosed::Failed(why)) => {
                    return if stopped.is_some() { Ok(()) } else { Err(DiscFailure::Failed(why)) };
                }
                None => {}
            }
            if stopped.is_none() && job.cancelled() {
                going.stop();
                stopped = Some(Instant::now());
            }
            if stopped.is_some_and(|at| at.elapsed() > STOPS) {
                return Ok(());
            }
            if heard.elapsed() > QUIET {
                return Err(DiscFailure::Failed("it stopped answering".into()));
            }
        }
    }
}
