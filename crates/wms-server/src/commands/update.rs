// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Updating: what the server does about it while it runs, and `setup --post-update` for after an update.

use std::path::PathBuf;

use wms_config::Config;
use wms_core::Db;
use wms_db::rusqlite::{self, OptionalExtension};
use wms_instance::{StopReason, restart::Restarter, runlog::RunRecorder};
use wms_update::{
    Fetcher, Updater,
    post_update::{self, ModuleChoice, PostUpdateHost, PostUpdateState},
};

/// What a running server keeps of updating.
pub struct Updating {
    /// Looks for new releases and installs them.
    pub updater: Updater,
    /// Asked for a restart once new files are in place: the server stops, and the program starts again.
    pub restarter: Restarter,
}

impl Updating {
    /// Prepares updating for the program that is running: leftovers of an earlier update are removed, and the list of
    /// withdrawn versions kept from earlier checks is read. `None` when the program can't tell where it is.
    pub fn prepare(config: &Config, recorder: &RunRecorder) -> Option<Updating> {
        let program = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let fetcher = match Fetcher::new(&format!("wittymediaserver/{}", env!("CARGO_PKG_VERSION"))) {
            Ok(fetcher) => fetcher,
            Err(error) => {
                tracing::warn!(%error, "the server won't look for updates");
                return None;
            }
        };
        // Never written by an update: everything that is the person's.
        let protect: Vec<PathBuf> = [&config.data_dir, &config.cache_dir, &config.metadata_dir, &config.transcode_dir]
            .into_iter()
            .chain([&config.log_dir, &config.file])
            .cloned()
            .collect();
        let restarter = Restarter::new();
        let updater = Updater::new(env!("CARGO_PKG_VERSION"), &program, &protect, fetcher)
            .with_download_dir(&config.cache_dir.join("updates"))
            .with_restart({
                let (restarter, recorder) = (restarter.clone(), recorder.clone());
                move || restarter.request(&recorder, StopReason::Update, "a new version", "")
            });
        updater.clean_up();
        updater.load_withdrawals(&config.cache_dir.join("withdrawn.json"));
        Some(Updating { updater, restarter })
    }
}

/// `setup`: the command's words and exit code. The data folder is only opened when there is something to say about it.
pub fn setup(config: &Config, args: &[String]) -> i32 {
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("The system refused something the server needs: {error}");
            return 1;
        }
    };
    let mut host = Host { dir: config.data_dir.clone(), runtime, db: None };
    post_update::setup_command(args, &mut host, &mut std::io::stdout(), &mut std::io::stderr())
}

/// The data folder as `setup --post-update` works on it. No module host exists yet, so no module ever needs a choice;
/// what is kept is the version the server last ran, and whether setup waits.
struct Host {
    dir: PathBuf,
    runtime: tokio::runtime::Runtime,
    db: Option<Db>,
}

impl Host {
    fn db(&mut self) -> Result<Db, String> {
        if self.db.is_none() {
            self.db = Some(Db::open(&self.dir).map_err(|error| error.to_string())?);
        }
        self.db.clone().ok_or_else(|| "The database isn't open.".to_owned())
    }

    fn get(&mut self, key: &'static str) -> Result<Option<String>, String> {
        let db = self.db()?;
        let read = db.read(move |c| {
            c.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get::<_, String>(0))
                .optional()
                .map_err(wms_db::Error::from)
        });
        self.runtime.block_on(read).map_err(|error| error.to_string())
    }
}

impl PostUpdateHost for Host {
    fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_owned()
    }

    fn server_running(&self) -> bool {
        wms_instance::lock::Instance::held(&self.dir)
    }

    fn state(&mut self) -> Result<PostUpdateState, String> {
        let from = self.get(post_update::POST_UPDATE_FROM)?.unwrap_or_default();
        let choices: Vec<ModuleChoice> = Vec::new();
        Ok(PostUpdateState { pending: !from.is_empty(), from, choices })
    }

    fn update_module(&mut self, id: &str) -> Result<(), String> {
        Err(format!("No module called {id} is installed."))
    }

    fn remove_module(&mut self, id: &str) -> Result<Vec<String>, String> {
        Err(format!("No module called {id} is installed."))
    }

    fn finish(&mut self) -> Result<Vec<String>, String> {
        let db = self.db()?;
        let version = env!("CARGO_PKG_VERSION");
        let write = db.write(move |tx| -> Result<(), wms_db::Error> {
            let sql = "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
            tx.execute(sql, rusqlite::params![post_update::LAST_RUN_VERSION, version])?;
            tx.execute(sql, rusqlite::params![post_update::POST_UPDATE_FROM, ""])?;
            Ok(())
        });
        self.runtime.block_on(write).map_err(|error| error.to_string())?;
        Ok(Vec::new())
    }
}
