// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The doctor inside a running server: one check or repair at a time, and what the last one found, for the repair page.
//! It holds nothing and does nothing until asked. Everything here but claiming a turn reads or writes files, so it
//! belongs on a blocking thread.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use wms_backup::repair::{self, RepairResult};

use super::{
    DoctorEnv, DoctorReport, Features, FixError, FixResult, Issue, MetadataSource, ModuleOps, RemapPlan, Safety,
    apply_fixes, apply_remap, plan_remap, run_doctor, selected,
};

/// Where the running server keeps things, so that the doctor looks at the right ones.
#[derive(Debug, Clone)]
pub struct Settings {
    /// The data folder.
    pub data: PathBuf,
    /// The cache folder.
    pub cache: PathBuf,
    /// The artwork folder.
    pub images: PathBuf,
    /// The folder of converted video.
    pub transcode: PathBuf,
    /// The log folder.
    pub log_dir: PathBuf,
    /// The config file.
    pub config_file: Option<PathBuf>,
    /// The folder of the program.
    pub program: Option<PathBuf>,
    /// The address the server listens on.
    pub listen: Option<String>,
    /// The FFmpeg the settings name.
    pub ffmpeg: Option<PathBuf>,
    /// The ffprobe the settings name.
    pub ffprobe: Option<PathBuf>,
    /// The server's version.
    pub version: String,
    /// Every part of the database the server keeps tables in.
    pub areas: Vec<wms_db::Area>,
    /// The library's titles, artwork and matches.
    pub metadata: Arc<dyn MetadataSource>,
}

impl Settings {
    /// The defaults for a data folder.
    pub fn new(data: impl Into<PathBuf>, version: impl Into<String>) -> Settings {
        let env = DoctorEnv::new(data, version);
        Settings {
            data: env.data,
            cache: env.cache,
            images: env.images,
            transcode: env.transcode,
            log_dir: env.log_dir,
            config_file: None,
            program: None,
            listen: None,
            ffmpeg: None,
            ffprobe: None,
            version: env.version,
            areas: Vec::new(),
            metadata: env.metadata,
        }
    }

    fn env(&self, server: &Server) -> DoctorEnv {
        let mut env = DoctorEnv::new(&self.data, self.version.clone());
        env.cache.clone_from(&self.cache);
        env.images.clone_from(&self.images);
        env.transcode.clone_from(&self.transcode);
        env.log_dir.clone_from(&self.log_dir);
        env.config_file.clone_from(&self.config_file);
        env.program.clone_from(&self.program);
        env.listen.clone_from(&self.listen);
        env.ffmpeg.clone_from(&self.ffmpeg);
        env.ffprobe.clone_from(&self.ffprobe);
        env.areas.clone_from(&self.areas);
        env.metadata = Arc::clone(&self.metadata);
        env.in_server = true;
        env.features.clone_from(&server.features);
        env.modules.clone_from(&server.modules);
        env
    }
}

/// What a turn is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doing {
    /// Looking.
    Check,
    /// Applying fixes.
    Fix,
    /// Moving a folder.
    Remap,
}

/// The work going on now.
#[derive(Debug, Clone)]
pub struct Running {
    /// What kind.
    pub doing: Doing,
    /// What it is looking at, in words.
    pub step: String,
    /// How far along, 0 to 100.
    pub percent: u8,
}

/// Something is already running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Busy;

/// Why fixes weren't started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Nothing has been looked at yet.
    NotChecked,
    /// The last check found nothing by this key.
    NoSuchIssue(String),
    /// Only a person can do this one.
    NotFixable(String),
    /// That issue doesn't offer this choice.
    NoSuchOption,
    /// Nothing was picked, or nothing safe is left to fix.
    NothingToFix,
}

/// The page's state.
#[derive(Debug, Clone)]
pub struct View {
    /// The work going on.
    pub running: Option<Running>,
    /// The last check.
    pub report: Option<DoctorReport>,
    /// What the last fixes did.
    pub results: Vec<FixResult>,
    /// A rebuilt database waits for the next start.
    pub restart_needed: bool,
    /// How the last rebuild went in.
    pub last_repair: Option<RepairResult>,
    /// The safety copies kept, newest first.
    pub copies: Vec<String>,
}

#[derive(Debug, Default)]
struct State {
    running: Option<Running>,
    report: Option<DoctorReport>,
    /// The ids and areas the report looked at, to look again after fixing.
    looked_at: Vec<String>,
    results: Vec<FixResult>,
}

/// The running server, as the doctor asks and changes it.
#[derive(Default)]
struct Server {
    features: Option<Arc<dyn Features>>,
    modules: Option<Arc<dyn ModuleOps>>,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Server")
    }
}

#[derive(Debug)]
struct Inner {
    settings: Settings,
    server: Server,
    state: Mutex<State>,
}

/// The doctor of a running server. Cloning shares it.
#[derive(Debug, Clone)]
pub struct Service(Arc<Inner>);

impl Service {
    /// Nothing is read until asked.
    pub fn new(settings: Settings) -> Service {
        Service(Arc::new(Inner { settings, server: Server::default(), state: Mutex::default() }))
    }

    /// The same, for a server that says how its features are, and changes its modules itself.
    pub fn of_server<T: Features + ModuleOps + 'static>(settings: Settings, server: Arc<T>) -> Service {
        let server = Server { features: Some(server.clone()), modules: Some(server) };
        Service(Arc::new(Inner { settings, server, state: Mutex::default() }))
    }

    fn env(&self) -> DoctorEnv {
        self.0.settings.env(&self.0.server)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The data folder.
    pub fn data(&self) -> &Path {
        &self.0.settings.data
    }

    /// Takes the one turn there is. Dropping it gives it back.
    pub fn claim(&self, doing: Doing) -> Result<Slot, Busy> {
        let mut state = self.state();
        if state.running.is_some() {
            return Err(Busy);
        }
        state.running = Some(Running { doing, step: String::new(), percent: 0 });
        Ok(Slot { service: self.clone() })
    }

    /// Whether a check or repair is going on.
    pub fn busy(&self) -> bool {
        self.state().running.is_some()
    }

    /// What a support bundle says about this server's health: what the last check found, and how the modules and
    /// private connections are now. It asks the running server, so it's for a thread that may wait.
    pub fn bundle_files(&self) -> Vec<wms_log::bundle::BundleFile> {
        // Keys whose text is the program's own sentences, which stay readable with paths and addresses hidden.
        const WORDS: [&str; 12] = [
            "title",
            "what",
            "fix",
            "steps",
            "details",
            "name",
            "notice",
            "lastFailure",
            "askError",
            "error",
            "mappingError",
            "check",
        ];
        let file = |name: &str, description: &str, data: serde_json::Result<Vec<u8>>| wms_log::bundle::BundleFile {
            name: name.into(),
            description: description.into(),
            data: data.unwrap_or_default(),
            plain: WORDS.map(str::to_owned).into(),
        };
        let report = self.state().report.clone();
        let mut files = Vec::new();
        if let Some(report) = report {
            files.push(file("doctor.json", "What Repair's last check found", serde_json::to_vec_pretty(&report)));
        }
        if let Some(features) = &self.0.server.features {
            let what = "How every module and private connections away from home are, with no secrets";
            files.push(file("features.json", what, serde_json::to_vec_pretty(&features.state())));
        }
        files
    }

    /// The page's state. It reads files.
    pub fn view(&self) -> View {
        let restart_needed = repair::pending(self.data()).is_some();
        let last_repair = repair::last(self.data());
        let copies = super::safety::safety_copies(self.data());
        let state = self.state();
        View {
            running: state.running.clone(),
            report: state.report.clone(),
            results: state.results.clone(),
            restart_needed,
            last_repair,
            copies,
        }
    }
}

/// The turn: whoever holds it is the only one looking or fixing.
#[derive(Debug)]
pub struct Slot {
    service: Service,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.service.state().running = None;
    }
}

impl Slot {
    /// The issues to fix: the ones named, and with `all_safe` every one that loses nothing. `option` is another way of
    /// fixing, for exactly one named issue that offers it.
    pub fn choose(&self, keys: &[String], all_safe: bool, option: &str) -> Result<Vec<Issue>, Refused> {
        let state = self.service.state();
        let report = state.report.as_ref().ok_or(Refused::NotChecked)?;
        let mut chosen: Vec<Issue> = Vec::new();
        for key in keys {
            let issue = report.find(key).ok_or_else(|| Refused::NoSuchIssue(key.clone()))?;
            if !issue.can_fix() {
                return Err(Refused::NotFixable(key.clone()));
            }
            if !chosen.iter().any(|c| c.key == issue.key) {
                chosen.push(issue.clone());
            }
        }
        let offered = chosen.len() == 1 && !all_safe && chosen[0].options.iter().any(|o| o.id == option);
        if !option.is_empty() && !offered {
            return Err(Refused::NoSuchOption);
        }
        if all_safe {
            for issue in report.issues.iter().filter(|i| i.can_fix() && i.safety == Safety::Safe) {
                if !chosen.iter().any(|c| c.key == issue.key) {
                    chosen.push(issue.clone());
                }
            }
        }
        if chosen.is_empty() {
            return Err(Refused::NothingToFix);
        }
        Ok(chosen)
    }

    fn look(&self, env: &DoctorEnv, only: &[String]) {
        // The names were checked before the work started.
        let checks = selected(only).unwrap_or_default();
        let service = self.service.clone();
        let mut progress = |title: &str, share: f64| {
            if let Some(running) = service.state().running.as_mut() {
                running.step = title.to_owned();
                running.percent = (share * 100.0).clamp(0.0, 100.0) as u8;
            }
        };
        let report = run_doctor(env, &checks, Some(&mut progress), None);
        let mut state = self.service.state();
        state.report = Some(report);
        state.looked_at = only.to_vec();
    }

    /// Looks, and forgets what earlier fixes said.
    pub fn check(self, only: &[String]) {
        self.service.state().results.clear();
        self.look(&self.service.env(), only);
    }

    /// Applies the fixes, then looks again so that what was fixed is gone from the list.
    pub fn fix(self, issues: &[Issue], option: &str) {
        let env = self.service.env();
        if let Some(running) = self.service.state().running.as_mut() {
            running.step = "Fixing".into();
        }
        let refs: Vec<&Issue> = issues.iter().collect();
        let results = apply_fixes(&env, &refs, option);
        let only = {
            let mut state = self.service.state();
            state.results = results;
            state.looked_at.clone()
        };
        self.look(&env, &only);
    }

    /// What moving a folder would change, or with `apply`, moves it.
    pub fn remap(self, from: &str, to: &str, apply: bool) -> Result<RemapPlan, FixError> {
        let env = self.service.env();
        if !apply {
            return plan_remap(&env, from, to);
        }
        let plan = apply_remap(&env, from, to)?;
        if plan.applied {
            // What the last check said about these folders is out of date.
            let mut state = self.service.state();
            state.report = None;
            state.results.clear();
        }
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A support bundle has what was found, once something was looked at.
    #[test]
    fn a_bundle_holds_the_last_check() {
        let dir = tempfile::tempdir().expect("folder");
        let service = Service::new(Settings::new(dir.path(), "0.10.0-alpha"));
        assert!(service.bundle_files().is_empty(), "nothing was looked at yet");
        service.claim(Doing::Check).expect("free").check(&["config-file".to_owned()]);
        let files = service.bundle_files();
        assert_eq!(files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["doctor.json"]);
        assert!(serde_json::from_slice::<DoctorReport>(&files[0].data).is_ok());
    }
}
