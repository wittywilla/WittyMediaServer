// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Updating: what the server does about it while it runs, and `setup --post-update` for after an update.

use std::path::{Path, PathBuf};

use wms_config::Config;
use wms_core::Db;
use wms_instance::{StopReason, restart::Restarter, runlog::RunRecorder};
use wms_modules::{Actor, AfterUpdate, Modules};
use wms_update::{
    Fetcher, Updater,
    post_update::{self, ModuleChoice, PostUpdateHost, PostUpdateState, Situation},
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
    let mut host = Host { dir: config.data_dir.clone(), opened: None };
    post_update::setup_command(args, &mut host, &mut std::io::stdout(), &mut std::io::stderr())
}

/// The modules in a data folder no server runs on. Nothing is started.
struct Still {
    runtime: tokio::runtime::Runtime,
    modules: Modules,
}

impl Still {
    fn open(data: &Path) -> Result<Still, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build();
        let runtime = runtime.map_err(|error| format!("The system refused something this needs: {error}"))?;
        let db = Db::open(data).map_err(|error| error.to_string())?;
        let modules = runtime.block_on(Modules::open_still(db, data, env!("CARGO_PKG_VERSION")));
        Ok(Still { modules: modules.map_err(|error| error.to_string())?, runtime })
    }

    fn renew(&self, id: &str) -> Result<wms_modules::Renewed, String> {
        self.runtime.block_on(self.modules.renew(id, &Actor::default())).map_err(|error| error.to_string())
    }
}

/// `doctor reinstall`.
pub struct Reinstall;

impl wms_diag::doctor::ModuleHost for Reinstall {
    fn reinstall(&self, data: &Path, id: &str) -> Result<(), String> {
        let now = Still::open(data)?.renew(id)?;
        if now.off {
            println!("{id} {} asks for more than before, so it's off. Turn it on in Settings, Modules.", now.version);
        }
        Ok(())
    }
}

/// The data folder as `setup --post-update` works on it.
struct Host {
    dir: PathBuf,
    opened: Option<(Still, AfterUpdate)>,
}

impl Host {
    fn open(&mut self) -> Result<&(Still, AfterUpdate), String> {
        if self.opened.is_none() {
            let still = Still::open(&self.dir)?;
            let after = still.runtime.block_on(AfterUpdate::look(still.modules.clone()));
            self.opened = Some((still, after.map_err(|error| error.to_string())?));
        }
        self.opened.as_ref().ok_or_else(|| "The modules aren't open.".to_owned())
    }
}

/// The modules that still need a choice, as the command words them.
fn left(standing: &wms_modules::Standing) -> Vec<ModuleChoice> {
    let situation = |s| match s {
        wms_modules::Situation::NeedsUpdate => Situation::NeedsUpdate,
        wms_modules::Situation::NotReady => Situation::NotReady,
        wms_modules::Situation::Withdrawn => Situation::Withdrawn,
        wms_modules::Situation::Offline => Situation::Offline,
    };
    let choice = |c: &wms_modules::Choice| ModuleChoice {
        id: c.id.clone(),
        version: c.version.clone(),
        situation: situation(c.situation),
        offer: c.offer.clone().or_else(|| c.pending.clone()),
        why: c.why.clone(),
    };
    standing.left().map(choice).collect()
}

impl PostUpdateHost for Host {
    fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_owned()
    }

    fn server_running(&self) -> bool {
        wms_instance::lock::Instance::held(&self.dir)
    }

    fn state(&mut self) -> Result<PostUpdateState, String> {
        let (still, after) = self.open()?;
        let now = still.runtime.block_on(after.standing()).map_err(|error| error.to_string())?;
        let choices = left(&now);
        Ok(PostUpdateState { pending: now.from.is_some(), from: now.from.unwrap_or_default(), choices })
    }

    fn update_module(&mut self, id: &str) -> Result<bool, String> {
        Ok(self.open()?.0.renew(id)?.off)
    }

    fn remove_module(&mut self, id: &str) -> Result<Vec<String>, String> {
        let (still, after) = self.open()?;
        let by = Actor::default();
        let work = async {
            // One that needs a choice goes even when a library needs it; any other as it would in Settings.
            if after.standing().await?.choices.iter().any(|c| c.id == id) {
                return after.remove(id, &by).await;
            }
            still.modules.remove(id, true, &by).await.map(|()| Vec::new())
        };
        still.runtime.block_on(work).map_err(|error| error.to_string())
    }

    fn finish(&mut self) -> Result<Vec<String>, String> {
        let (still, after) = self.open()?;
        let now = still.runtime.block_on(after.finish(&Actor::default())).map_err(|error| error.to_string())?;
        Ok(now.left().map(|c| c.id.clone()).collect())
    }
}
