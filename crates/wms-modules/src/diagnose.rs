// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Modules that look over a folder or file an administrator picked (`extends.diagnose`): which ones take a kind, and
//! having one do it. The module is given a task of its own to say how far it is, and ends it with its report. It isn't
//! on the Tasks page: whoever started it shows it.

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Arc, PoisonError,
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    time::Duration,
};

use serde_json::{Value, json};
pub use witty_api::host::DiagnoseCheckStatus as CheckStatus;
use witty_api::{
    Problem,
    host::{DiagnoseReport, TaskPatch, TaskPatchState},
    module::{DiagnoseRequest, ModuleClient},
};
use witty_hostkit::process::State;

use crate::{Inner, Modules, Running, asked, tasks::Open};

/// How long a module has to say it took the work.
const TAKES: Duration = Duration::from_secs(30);

/// A kind of folder or file a running module looks over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnoses {
    /// The module's id.
    pub module: String,
    /// Its name.
    pub name: String,
    /// The kind, as the module calls it.
    pub kind: String,
    /// Names a folder of this kind holds, such as `BDMV`.
    pub markers: Vec<String>,
    /// The endings of files of this kind, in lower case and without the dot.
    pub extensions: Vec<String>,
}

/// What came of a diagnose since it was last asked.
#[derive(Debug)]
pub enum Diagnosed {
    /// How far it is, and what it is at.
    Going(Option<f64>, Option<String>),
    /// It is done.
    Done(DiagnoseReport),
    /// It ended without a report, and why in words.
    Failed(String),
}

/// A diagnose that is going on. Dropping it forgets it: the module is told to stop, and nothing it says is kept.
pub struct Diagnosing {
    inner: Arc<Inner>,
    module: String,
    task: String,
    said: Receiver<Diagnosed>,
    over: bool,
}

impl std::fmt::Debug for Diagnosing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Diagnosing").field("module", &self.module).field("task", &self.task).finish_non_exhaustive()
    }
}

impl Diagnosing {
    /// Waits for what the module says next, at most `within`. `None` when it said nothing.
    pub fn next(&mut self, within: Duration) -> Option<Diagnosed> {
        if self.over {
            return None;
        }
        let said = match self.said.recv_timeout(within) {
            Ok(said) => said,
            Err(RecvTimeoutError::Timeout) => return None,
            Err(RecvTimeoutError::Disconnected) => Diagnosed::Failed("The module stopped.".into()),
        };
        self.over = !matches!(said, Diagnosed::Going(..));
        Some(said)
    }

    /// Tells the module to stop. It says when it has.
    pub fn stop(&self) {
        self.inner.tell(&self.module, witty_api::host::events::TASK_CANCELLED, json!({ "id": self.task }));
    }
}

impl Drop for Diagnosing {
    fn drop(&mut self) {
        if !self.over {
            self.stop();
        }
        self.inner.open_tasks().remove(&self.task);
    }
}

impl Running {
    /// The process that looks things over, when it can be asked.
    fn diagnoser(&self) -> Option<(&witty_manifest::Diagnose, &str)> {
        let d = self.manifest.extends.diagnose.as_ref()?;
        let named = d.process.as_str();
        let name = if named.is_empty() { self.manifest.main().unwrap_or("main") } else { named };
        let (name, p) = self.processes.get_key_value(name)?;
        let needs = self.manifest.processes.get(name).map_or("", |p| p.opt_in.as_str());
        let can = p.state() != State::Disabled && (needs.is_empty() || self.grants.iter().any(|g| g == needs));
        can.then_some((d, name.as_str()))
    }
}

impl Modules {
    /// Every kind the running modules look over, by module.
    pub fn diagnosers(&self) -> Vec<Diagnoses> {
        let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
        let mut all: Vec<Diagnoses> = running
            .iter()
            .filter_map(|(id, m)| Some((id, m, m.diagnoser()?.0)))
            .flat_map(|(id, m, d)| {
                d.kinds.iter().map(|k| Diagnoses {
                    module: id.clone(),
                    name: m.manifest.name.clone(),
                    kind: k.name.clone(),
                    markers: k.markers.clone(),
                    extensions: k.extensions.iter().map(|e| e.trim_start_matches('.').to_lowercase()).collect(),
                })
            })
            .collect();
        all.sort_by(|a, b| (&a.module, &a.kind).cmp(&(&b.module, &b.kind)));
        all
    }

    /// Has a module look over `path` as one of its kinds. The caller has settled that whoever asked may name the path.
    /// `options` are sent to a module that describes options of its own, and left out for the others.
    ///
    /// # Errors
    /// The module is off, doesn't take the kind, or didn't take the work.
    pub async fn start_diagnose(
        &self,
        id: &str,
        kind: &str,
        path: &Path,
        options: BTreeMap<String, Value>,
    ) -> Result<Diagnosing, Problem> {
        let off =
            || Problem::new(404, "WM5004", "The module is off", format!("{id} isn't installed, or is turned off"));
        let m = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned().ok_or_else(off)?;
        let (d, process) = m.diagnoser().ok_or_else(off)?;
        let Some(k) = d.kinds.iter().find(|k| k.name == kind) else {
            return Err(Problem::new(
                404,
                "WM3007",
                "There is no such operation",
                format!("the diagnose kind {kind:?}"),
            ));
        };
        let lease = m.processes.get(process).ok_or_else(off)?.acquire().await?;
        let task = witty_hostkit::secret()[..16].to_owned();
        let (tell, said) = channel();
        self.0.open_tasks().insert(task.clone(), Open::watched(id, process, &k.title, tell));
        // From here on the task goes when this is dropped, whatever happens.
        let going = Diagnosing { inner: self.0.clone(), module: id.to_owned(), task: task.clone(), said, over: false };
        let ask = DiagnoseRequest {
            task,
            kind: kind.to_owned(),
            path: path.to_string_lossy().into_owned(),
            options: if d.options.is_empty() { BTreeMap::new() } else { options },
        };
        let asked = asked(&self.0, id, &m, None, None, process, TAKES);
        ModuleClient(lease.client(&asked)?.0.within(TAKES)).diagnose(&ask).await?;
        Ok(going)
    }
}

/// What a patch of a watched task says. A task that ends well without a report, or with too long a one, has failed.
pub(crate) fn said(b: TaskPatch) -> Diagnosed {
    let why = |or: &str| b.result.clone().filter(|r| !r.trim().is_empty()).unwrap_or_else(|| or.to_owned());
    match b.state {
        None | Some(TaskPatchState::Running) => Diagnosed::Going(b.progress, b.detail),
        Some(TaskPatchState::Done) => match b.report {
            Some(r) if r.checks.len() <= 500 => Diagnosed::Done(r),
            _ => Diagnosed::Failed("It ended without a report.".into()),
        },
        Some(TaskPatchState::Failed) => Diagnosed::Failed(why("It failed.")),
        Some(TaskPatchState::Cancelled) => Diagnosed::Failed(why("It was stopped.")),
    }
}
