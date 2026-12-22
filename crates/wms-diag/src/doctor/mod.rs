// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The doctor: looks at the server's own data and install, says in plain words what is wrong and what a fix would
//! do, and fixes it when told to.
//!
//! It needs nothing from a running server, so it works when the server won't start, and it never changes anything
//! unless asked. Each check looks at one kind of trouble. A fix that changes data makes a safety copy first, and what
//! a fix would remove is moved into that copy instead.

mod cmd;
mod data;
mod env;
mod features;
mod install;
mod installed;
mod metadata;
mod modules;
mod proc;
mod recover;
mod remap;
mod safety;
mod service;
#[cfg(test)]
mod tests;

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::atomic::{AtomicBool, Ordering},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

pub use cmd::{DoctorArgs, DoctorCommand, Hooks, run, run_with};
pub use env::{DoctorEnv, ModuleHost, ModuleOps};
pub use features::{
    FeatureState, Features, ModuleFinding, ModuleHealth, OverrideState, P2pState, SduiState, SeparatorState,
};
pub use install::{AppControl, AppControlState};
pub use metadata::{ArtRef, DuplicateSet, ItemRow, MatchRow, MetadataSource, NoMetadata, sidecar_problem};
pub use remap::{RemapPlan, apply_remap, plan_remap};
pub use safety::{FixContext, backups_dir, safety_copies};
pub use service::{Busy, Doing, Refused, Running, Service, Settings, Slot, View};

/// The kind of trouble a check looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Area {
    /// The database and the data folder.
    Data,
    /// Titles, artwork and the files beside the media.
    Metadata,
    /// Installed modules.
    Modules,
    /// The program, its folders, FFmpeg and the port.
    #[default]
    Install,
    /// Features as a running server sees them.
    Features,
}

/// The areas in the order they are shown and run. The database goes first: other checks need to know whether what
/// they read can be believed.
pub const AREAS: [Area; 5] = [Area::Data, Area::Metadata, Area::Modules, Area::Install, Area::Features];

impl Area {
    /// The word used on the command line and in reports.
    pub fn word(self) -> &'static str {
        match self {
            Area::Data => "data",
            Area::Metadata => "metadata",
            Area::Modules => "modules",
            Area::Install => "install",
            Area::Features => "features",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Area::Data => "THE DATABASE AND DATA FOLDER",
            Area::Metadata => "METADATA",
            Area::Modules => "MODULES",
            Area::Install => "THE INSTALL",
            Area::Features => "FEATURES",
        }
    }

    fn rank(self) -> usize {
        AREAS.iter().position(|a| *a == self).unwrap_or(AREAS.len())
    }
}

/// How much a finding matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Nothing is wrong.
    #[default]
    Ok,
    /// Something to read, nothing to do.
    Info,
    /// Needs attention.
    Warn,
    /// Something is broken.
    Problem,
}

impl Severity {
    /// Worst first: smaller is worse.
    pub fn rank(self) -> u8 {
        match self {
            Severity::Problem => 0,
            Severity::Warn => 1,
            Severity::Info => 2,
            Severity::Ok => 3,
        }
    }

    /// The word reports use for it.
    pub fn word(self) -> &'static str {
        match self {
            Severity::Problem => "Problem",
            Severity::Warn => "Warning",
            Severity::Info => "Note",
            Severity::Ok => "Fine",
        }
    }
}

/// What a fix risks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Safety {
    /// Nothing can be lost by it.
    Safe,
    /// It changes data, and a safety copy is made first.
    Careful,
    /// Only a person can do it, and the steps say how.
    #[default]
    Manual,
}

impl Safety {
    /// The words reports use for it.
    pub fn word(self) -> &'static str {
        match self {
            Safety::Safe => "safe",
            Safety::Careful => "backed up first",
            Safety::Manual => "you'll need to do this yourself",
        }
    }
}

/// What a fix needs to know that the report doesn't carry. It never leaves the process.
#[derive(Debug, Clone, Default)]
pub enum FixData {
    /// Nothing.
    #[default]
    None,
    /// A word saying which kind of fix.
    Word(&'static str),
    /// A name, such as a copy's folder.
    Name(String),
    /// Files or folders.
    Paths(Vec<std::path::PathBuf>),
    /// Temporary files: ones that move to the safety copy, and ones that are simply removed.
    Temp {
        /// Stray files, which move to the safety copy.
        moved: Vec<std::path::PathBuf>,
        /// Working files the server makes again.
        remove: Vec<std::path::PathBuf>,
    },
    /// Row keys the metadata source gave out.
    Keys(Vec<String>),
    /// Processes proven to be this server's.
    Procs(Vec<proc::OwnedProcess>),
    /// A module version.
    Version {
        /// The module.
        id: String,
        /// The version.
        version: String,
        /// Whether it is the one in use.
        in_use: bool,
    },
}

/// Another way of fixing an issue, chosen by a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixOption {
    /// Its short name.
    pub id: String,
    /// What a button would say.
    pub label: String,
    /// What it does.
    pub what: String,
    /// It goes online.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub network: bool,
}

/// One thing a check found.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Issue {
    /// The check that found it.
    #[serde(default)]
    pub check: String,
    /// Its area.
    #[serde(default)]
    pub area: Area,
    /// The same issue gets the same key on the next run.
    pub key: String,
    /// How much it matters.
    pub severity: Severity,
    /// A few words.
    pub title: String,
    /// What was found.
    pub what: String,
    /// What the fix does; for a manual one, what is wanted of the person.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fix: String,
    /// What the fix risks.
    pub safety: Safety,
    /// Steps a person can follow.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    /// Lines with more detail.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<String>,
    /// File names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// How many there are in all.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub count: usize,
    /// How many names and details were left out.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: usize,
    /// The fix needs the server stopped, or takes effect at its next start.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exclusive: bool,
    /// The fix needs an answer from a person; "remap" is the new place of a folder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub input: String,
    /// Other ways of fixing it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<FixOption>,
    /// The check couldn't run, and this says why. Not a problem in itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_checked: bool,
    /// What the fix needs.
    #[serde(skip)]
    pub data: FixData,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl Issue {
    /// A new issue.
    pub fn new(key: impl Into<String>, severity: Severity, safety: Safety, title: impl Into<String>) -> Issue {
        Issue { key: key.into(), severity, safety, title: title.into(), ..Issue::default() }
    }

    /// Says what was found.
    pub fn what(mut self, text: impl Into<String>) -> Issue {
        self.what = text.into();
        self
    }

    /// Says what the fix does.
    pub fn fix(mut self, text: impl Into<String>) -> Issue {
        self.fix = text.into();
        self
    }

    /// Adds steps.
    pub fn steps<I, S>(mut self, steps: I) -> Issue
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.steps = steps.into_iter().map(Into::into).collect();
        self
    }

    /// Adds detail lines.
    pub fn details(mut self, lines: Vec<String>) -> Issue {
        self.details = lines;
        self
    }

    /// Adds file names.
    pub fn names(mut self, names: Vec<String>) -> Issue {
        self.names = names;
        self
    }

    /// Says how many there are.
    pub fn count(mut self, n: usize) -> Issue {
        self.count = n;
        self
    }

    /// Keeps what the fix needs.
    pub fn data(mut self, data: FixData) -> Issue {
        self.data = data;
        self
    }

    /// Needs the server stopped.
    pub fn exclusive(mut self, yes: bool) -> Issue {
        self.exclusive = yes;
        self
    }

    /// There's something this program can do about it.
    pub fn can_fix(&self) -> bool {
        self.safety != Safety::Manual && !self.not_checked
    }
}

/// A fix that didn't work, in words a person can act on.
#[derive(Debug, thiserror::Error)]
pub enum FixError {
    /// Said in a sentence.
    #[error("{0}")]
    Said(String),
    /// A file or folder couldn't be used.
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// The database refused.
    #[error("the database said: {0}")]
    Database(wms_db::rusqlite::Error),
}

impl FixError {
    /// A fix that says why in a sentence.
    pub fn said(text: impl Into<String>) -> FixError {
        FixError::Said(text.into())
    }
}

/// The look a check takes.
pub type RunFn = fn(&DoctorEnv) -> Vec<Issue>;
/// The fix of a check. It answers with a sentence saying what it did.
pub type FixFn = fn(&DoctorEnv, &Issue, &mut FixContext) -> Result<String, FixError>;

/// One kind of look at the server.
#[derive(Clone, Copy)]
pub struct Check {
    /// Its name, as `--only` takes it.
    pub id: &'static str,
    /// Its area.
    pub area: Area,
    /// A question in plain words.
    pub title: &'static str,
    /// The look.
    pub run: RunFn,
    /// The fix, where there is one.
    pub fix: Option<FixFn>,
}

/// Every check, in the order they run.
pub fn all_checks() -> Vec<Check> {
    let mut out = data::checks();
    out.extend(metadata::checks());
    out.extend(modules::checks());
    out.extend(install::checks());
    out.extend(features::checks());
    out
}

fn find_check(id: &str) -> Option<Check> {
    all_checks().into_iter().find(|c| c.id == id)
}

/// The checks a list of ids and areas means. An empty list means all of them.
pub fn selected(only: &[String]) -> Result<Vec<Check>, String> {
    let all = all_checks();
    let wanted: Vec<&str> = only.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if wanted.is_empty() {
        return Ok(all);
    }
    for w in &wanted {
        if !all.iter().any(|c| c.id == *w || c.area.word() == *w) {
            return Err(format!("there's no check called \"{w}\""));
        }
    }
    Ok(all.into_iter().filter(|c| wanted.iter().any(|w| *w == c.id || *w == c.area.word())).collect())
}

/// Says a check ran, and how much it found.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckResult {
    /// The check.
    pub id: String,
    /// Its area.
    pub area: Area,
    /// Its question.
    pub title: String,
    /// How many issues it found.
    pub found: usize,
}

/// One run's results, worst first.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorReport {
    /// The server version that looked.
    pub version: String,
    /// When, in Unix milliseconds.
    pub at: u64,
    /// How long it took.
    #[serde(rename = "tookMs")]
    pub took_ms: u64,
    /// The data folder.
    pub data: String,
    /// A server is running on that folder.
    #[serde(rename = "serverRunning")]
    pub server_running: bool,
    /// The checks that ran.
    pub checks: Vec<CheckResult>,
    /// What they found.
    pub issues: Vec<Issue>,
    /// How many problems.
    pub problems: usize,
    /// How many warnings.
    pub warnings: usize,
    /// How many notes.
    pub notes: usize,
    /// How many this program can fix.
    pub fixable: usize,
}

impl DoctorReport {
    /// Nothing needs anyone's attention. Notes don't count.
    pub fn healthy(&self) -> bool {
        self.problems == 0 && self.warnings == 0
    }

    /// Looks an issue up by its key.
    pub fn find(&self, key: &str) -> Option<&Issue> {
        self.issues.iter().find(|i| i.key == key)
    }

    /// The report for a program.
    pub fn json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }

    /// The report for a person at a terminal.
    pub fn text(&self) -> String {
        let mut b = format!("WittyMediaServer doctor, version {}\nData folder: {}\n", self.version, self.data);
        if self.server_running {
            b.push_str("A server is running on this folder.\n");
        }
        if self.issues.is_empty() {
            b.push_str(&format!("\nEverything looks fine: {} checks found nothing.\n", self.checks.len()));
            return b;
        }
        for area in AREAS {
            let mut first = true;
            for issue in self.issues.iter().filter(|i| i.area == area) {
                if first {
                    b.push_str(&format!("\n{}\n", area.title()));
                    first = false;
                }
                write_issue(&mut b, issue);
            }
        }
        b.push_str(&format!("\n{}\n", self.summary()));
        b
    }

    /// The last line.
    pub fn summary(&self) -> String {
        if self.healthy() {
            if self.notes > 0 {
                return format!(
                    "Nothing needs fixing. {} to read above. {} checks ran.",
                    count_of(self.notes, "note", "notes"),
                    self.checks.len()
                );
            }
            return format!("Nothing needs fixing. {} checks ran.", self.checks.len());
        }
        format!(
            "{} and {}. {} can be fixed by this program, and the rest need you.",
            count_of(self.problems, "problem", "problems"),
            count_of(self.warnings, "warning", "warnings"),
            self.fixable
        )
    }
}

fn write_issue(b: &mut String, i: &Issue) {
    b.push_str(&format!("\n  [{}] {}\n", i.severity.word(), i.title));
    if !i.what.is_empty() {
        b.push_str(&format!("    Found: {}\n", i.what));
    }
    if !i.fix.is_empty() {
        b.push_str(&format!("    Fix ({}): {}\n", i.safety.word(), i.fix));
    }
    for (n, s) in i.steps.iter().enumerate() {
        b.push_str(&format!("    {}. {s}\n", n + 1));
    }
    for d in i.details.iter().chain(&i.names) {
        b.push_str(&format!("      - {d}\n"));
    }
    if i.more > 0 {
        b.push_str(&format!("      ...and {} more\n", i.more));
    }
}

/// "1 problem" or "3 problems".
pub(crate) fn count_of(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

/// A size in words.
pub(crate) fn size_words(n: u64) -> String {
    if n >= 1 << 30 {
        format!("{:.1} GB", n as f64 / (1u64 << 30) as f64)
    } else if n >= 1 << 20 {
        format!("{} MB", n >> 20)
    } else {
        format!("{} KB", n.div_ceil(1024))
    }
}

/// The most names or details one issue carries; the rest are counted.
const LIST_MAX: usize = 40;

fn clip(list: &mut Vec<String>, more: &mut usize) {
    if list.len() > LIST_MAX {
        *more += list.len() - LIST_MAX;
        list.truncate(LIST_MAX);
    }
}

/// A count, for `counted`.
pub(crate) fn number(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// What a check says when it can't look. The title is whole, not put together here, so that it can be translated.
pub(crate) fn not_checked(key: &str, title: &str, why: impl Into<String>) -> Vec<Issue> {
    let mut i = Issue::new(key, Severity::Info, Safety::Manual, title).what(why);
    i.not_checked = true;
    vec![i]
}

/// Hears a check's title and how far along a run is.
pub type Progress<'a> = dyn FnMut(&str, f64) + 'a;

/// Runs checks and returns what they found. One check crashing is reported as a finding, and the rest carry on.
/// `progress` hears the check's title and how far along the run is; `cancel` stops the run between checks.
pub fn run_doctor(
    env: &DoctorEnv,
    checks: &[Check],
    mut progress: Option<&mut Progress<'_>>,
    cancel: Option<&AtomicBool>,
) -> DoctorReport {
    let started = Instant::now();
    env.close_db();
    env.reset_run();
    let mut report = DoctorReport {
        version: env.version.clone(),
        at: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64),
        took_ms: 0,
        data: env.data.display().to_string(),
        server_running: env.server_up(),
        checks: vec![],
        issues: vec![],
        problems: 0,
        warnings: 0,
        notes: 0,
        fixable: 0,
    };
    for (n, check) in checks.iter().enumerate() {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            break;
        }
        if let Some(p) = progress.as_mut() {
            p(check.title, n as f64 / checks.len() as f64);
        }
        let found = run_one(env, check);
        report.checks.push(CheckResult {
            id: check.id.into(),
            area: check.area,
            title: check.title.into(),
            found: found.len(),
        });
        report.issues.extend(found);
    }
    env.close_db();
    report.issues.sort_by_key(|i| (i.severity.rank(), i.area.rank()));
    for i in &report.issues {
        match i.severity {
            Severity::Problem => report.problems += 1,
            Severity::Warn => report.warnings += 1,
            Severity::Info => report.notes += 1,
            Severity::Ok => {}
        }
        if i.can_fix() {
            report.fixable += 1;
        }
    }
    report.took_ms = started.elapsed().as_millis() as u64;
    if let Some(p) = progress.as_mut() {
        p("Finished", 1.0);
    }
    report
}

fn run_one(env: &DoctorEnv, check: &Check) -> Vec<Issue> {
    let mut out = match catch_unwind(AssertUnwindSafe(|| (check.run)(env))) {
        Ok(found) => found,
        Err(_) => {
            tracing::error!(check = check.id, "a repair check crashed");
            let mut i = Issue::new(
                format!("{}:crashed", check.id),
                Severity::Warn,
                Safety::Manual,
                format!("This check stopped unexpectedly: {}", check.title),
            )
            .what("The check itself failed, which says nothing about your server. Nothing was changed. It's worth reporting.");
            i.not_checked = true;
            vec![i]
        }
    };
    for i in &mut out {
        i.check = check.id.into();
        i.area = check.area;
        if i.key.is_empty() {
            i.key = check.id.into();
        }
        clip(&mut i.names, &mut i.more);
        clip(&mut i.details, &mut i.more);
    }
    out
}

/// How one fix went.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FixResult {
    /// The issue's key.
    pub key: String,
    /// Its title.
    pub title: String,
    /// It worked.
    pub ok: bool,
    /// What was done.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub done: String,
    /// Why not.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// Where the safety copy is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub copy: String,
    /// It takes over at the server's next start.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restart: bool,
}

/// Runs the fixes of the given issues, in order: the database first, because other fixes need it sound. A safety copy
/// is made before the first one. If it can't be made, nothing runs. `option` is another way of fixing, for one issue.
pub fn apply_fixes(env: &DoctorEnv, issues: &[&Issue], option: &str) -> Vec<FixResult> {
    env.close_db();
    let mut ordered: Vec<&Issue> = issues.to_vec();
    ordered.sort_by_key(|i| i.area.rank());
    let mut ctx = FixContext::new(option);
    let mut out = vec![];
    for issue in ordered {
        let mut r = FixResult {
            key: issue.key.clone(),
            title: issue.title.clone(),
            ok: false,
            done: String::new(),
            error: String::new(),
            copy: String::new(),
            restart: false,
        };
        let check = find_check(&issue.check);
        match check.and_then(|c| c.fix) {
            None => r.error = format!("this one has no fix to run: {}", issue.steps.join(" ")),
            Some(_) if !issue.can_fix() => r.error = format!("this one has no fix to run: {}", issue.steps.join(" ")),
            Some(_) if issue.exclusive && !env.in_server && env.server_up() => {
                r.error = "this fix can't run while the server is running. Stop the server and run this again, or use Settings, Repair, which does it at the next start.".into();
            }
            Some(fix) => match ctx.ensure_copy(env) {
                Err(e) => r.error = format!("no safety copy could be made, so nothing was changed: {e}"),
                Ok(()) => {
                    ctx.option = option.to_string();
                    ctx.restart = false;
                    let result = catch_unwind(AssertUnwindSafe(|| fix(env, issue, &mut ctx)));
                    r.copy = ctx.copy_dir().map(|p| p.display().to_string()).unwrap_or_default();
                    r.restart = ctx.restart;
                    match result {
                        Ok(Ok(done)) => {
                            r.ok = true;
                            r.done = done;
                            tracing::warn!(check = %issue.check, title = %issue.title, "a repair was made");
                        }
                        Ok(Err(e)) => r.error = e.to_string(),
                        Err(_) => r.error = "the fix stopped unexpectedly, and nothing more was done".into(),
                    }
                }
            },
        }
        out.push(r);
    }
    env.close_db();
    out
}

impl From<wms_db::rusqlite::Error> for FixError {
    fn from(error: wms_db::rusqlite::Error) -> Self {
        wms_db::report(&error);
        FixError::Database(error)
    }
}
