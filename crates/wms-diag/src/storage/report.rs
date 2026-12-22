// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a diagnostic job found, and how it is kept and shared.
//!
//! Reports are JSON files in `<data>/diagnostics`. They hold structure, counts and base names of files, never a full
//! path. A copy for sharing leaves out every file name and puts the names and labels the owner chose through
//! [`wms_log::sanitize::Sanitizer`].

use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use wms_log::sanitize::Sanitizer;

pub use crate::doctor::Severity;

/// How many saved reports are kept.
pub const KEEP_REPORTS: usize = 20;
/// The most a saved report is read back from.
const MAX_REPORT_SIZE: u64 = 8 << 20;
/// How many names or details one finding carries.
pub const MAX_EXAMPLES: usize = 50;

/// The states of a job.
pub mod state {
    /// Waiting for its turn.
    pub const QUEUED: &str = "queued";
    /// Under way.
    pub const RUNNING: &str = "running";
    /// Finished.
    pub const DONE: &str = "done";
    /// Stopped before it finished.
    pub const CANCELLED: &str = "cancelled";
}

/// One thing a check found.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Finding {
    /// How much it matters.
    pub severity: Severity,
    /// A few words.
    pub title: String,
    /// What was found.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub what: String,
    /// What to do about it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fix: String,
    /// Lines with more detail.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<String>,
    /// File names (base names only). They come out of a report shared with names hidden, so nothing else here may hold
    /// one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// How many names and details were left out.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: usize,
    /// The folder this is about.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
    /// The folder's name with the owner's own words taken out.
    #[serde(default, rename = "targetPlain", skip_serializing_if = "String::is_empty")]
    pub target_plain: String,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl Finding {
    /// A finding with a severity and a title.
    pub fn new(severity: Severity, title: impl Into<String>) -> Finding {
        Finding { severity, title: title.into(), ..Finding::default() }
    }

    /// Says what was found.
    pub fn what(mut self, what: impl Into<String>) -> Finding {
        self.what = what.into();
        self
    }

    /// Says what to do.
    pub fn fix(mut self, fix: impl Into<String>) -> Finding {
        self.fix = fix.into();
        self
    }

    /// Adds detail lines.
    pub fn details(mut self, details: Vec<String>) -> Finding {
        self.details = details;
        self
    }

    /// Adds names, and counts how many more there were in all.
    pub fn names(mut self, names: Vec<String>, total: usize) -> Finding {
        self.more = total.saturating_sub(names.len().min(MAX_EXAMPLES));
        self.names = names.into_iter().take(MAX_EXAMPLES).collect();
        self
    }
}

/// What a check found. It's what is saved and shared.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Report {
    /// Its id.
    pub id: String,
    /// What kind of check: "storage" or "disc".
    pub kind: String,
    /// "queued", "running", "done" or "cancelled".
    pub state: String,
    /// What was checked, in a few words.
    pub subject: String,
    /// A label on what was checked.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// For a disc, the module that checked it.
    #[serde(default, rename = "checkedBy", skip_serializing_if = "String::is_empty")]
    pub checked_by: String,
    /// The parts chosen.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, bool>,
    /// The server version.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// When it was asked for, in Unix milliseconds.
    pub queued: u64,
    /// When it started.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub started: u64,
    /// When it finished.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub finished: u64,
    /// The worst severity found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst: Option<Severity>,
    /// How many of each severity.
    pub counts: BTreeMap<Severity, usize>,
    /// The findings.
    pub findings: Vec<Finding>,
    /// How many findings were left out past the limit.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dropped: usize,
    /// Names were taken out of this copy.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub redacted: bool,
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}

impl Report {
    /// How many of a severity.
    pub fn count(&self, s: Severity) -> usize {
        self.counts.get(&s).copied().unwrap_or(0)
    }

    /// A copy to share with someone: every file name is taken out, and what the owner called things goes through the
    /// sanitiser.
    pub fn redact(&self) -> Report {
        let mut clean = Sanitizer::new();
        let mut c = self.clone();
        c.redacted = true;
        c.label = String::new();
        c.subject = clean.text(&c.subject);
        c.findings = self
            .findings
            .iter()
            .cloned()
            .map(|mut f| {
                f.more += f.names.len();
                f.names.clear();
                if !f.target_plain.is_empty() {
                    f.target = std::mem::take(&mut f.target_plain);
                }
                f.target = clean.text(&f.target);
                f.title = clean.text(&f.title);
                f.what = clean.text(&f.what);
                f.details = f.details.iter().map(|d| clean.text(d)).collect();
                f
            })
            .collect();
        c
    }

    /// The report as plain text, to read or paste.
    pub fn text(&self) -> String {
        let mut b = String::new();
        let mut line = |s: String| {
            b.push_str(&s);
            b.push('\n');
        };
        line(format!("WittyDiagnoser report {}", self.id));
        if !self.version.is_empty() {
            line(format!("Server version: {}", self.version));
        }
        let what = match self.kind.as_str() {
            "storage" => "Storage",
            "disc" => "Disc",
            other => other,
        };
        line(format!("Checked: {what}: {}", self.subject));
        if !self.checked_by.is_empty() {
            line(format!("Checked by: {}", self.checked_by));
        }
        if !self.label.is_empty() {
            line(format!("Label: {}", self.label));
        }
        let on: Vec<&str> = self.options.iter().filter(|(_, v)| **v).map(|(k, _)| k.as_str()).collect();
        if !on.is_empty() {
            line(format!("Options: {}", on.join(", ")));
        }
        if self.started > 0 && self.finished > self.started {
            line(format!("Took: {} s", (self.finished - self.started).div_ceil(1000)));
        }
        match self.state.as_str() {
            state::CANCELLED => line("Stopped before it finished, so this is only part of the picture.".into()),
            state::RUNNING | state::QUEUED => line("Still running: this is only part of the picture.".into()),
            _ => {}
        }
        if self.redacted {
            line("Names of files were hidden in this copy.".into());
        }
        line("This check only reads. Nothing in your libraries was changed.".into());
        line(String::new());
        line(format!(
            "{}, {}, {}, {} fine",
            plural(self.count(Severity::Problem), "problem", "problems"),
            plural(self.count(Severity::Warn), "warning", "warnings"),
            plural(self.count(Severity::Info), "note", "notes"),
            self.count(Severity::Ok)
        ));
        let mut findings = self.findings.clone();
        findings.sort_by_key(|f| f.severity.rank());
        for f in &findings {
            line(String::new());
            let word = match f.severity {
                Severity::Problem => "PROBLEM",
                Severity::Warn => "WARNING",
                Severity::Info => "NOTE",
                Severity::Ok => "OK",
            };
            if f.target.is_empty() {
                line(format!("[{word}] {}", f.title));
            } else {
                line(format!("[{word}] {}: {}", f.target, f.title));
            }
            if !f.what.is_empty() {
                line(format!("  {}", f.what));
            }
            if !f.fix.is_empty() {
                line(format!("  What to do: {}", f.fix));
            }
            for d in &f.details {
                line(format!("    {d}"));
            }
            for n in &f.names {
                line(format!("    {n}"));
            }
            if f.more > 0 {
                line(format!("    ...and {} more", f.more));
            }
        }
        if self.dropped > 0 {
            line(String::new());
            line(format!("{} more findings were left out of this report.", self.dropped));
        }
        b
    }
}

/// "1 problem" or "3 problems".
pub fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

/// The folder reports are saved in.
pub fn report_dir(data: &Path) -> PathBuf {
    data.join("diagnostics")
}

/// Only what the job manager makes, so an id from a request can't name a file elsewhere.
pub fn valid_report_id(id: &str) -> bool {
    id.strip_prefix("diag-")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

/// Saves a report as JSON, whole or not at all, and keeps the newest few.
pub fn save_report(data: &Path, report: &Report) -> std::io::Result<()> {
    let dir = report_dir(data);
    fs::create_dir_all(&dir)?;
    let text = serde_json::to_string_pretty(report).map_err(std::io::Error::other)?;
    let part = dir.join(format!(".new-{}", report.id));
    fs::write(&part, text)?;
    fs::rename(&part, dir.join(format!("{}.json", report.id)))?;
    prune_reports(&dir);
    Ok(())
}

/// The saved reports' ids, newest first.
fn report_ids(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else { return vec![] };
    let mut found: Vec<(std::time::SystemTime, String)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let id = name.strip_suffix(".json")?.to_string();
            valid_report_id(&id).then(|| (e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), id))
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.into_iter().map(|f| f.1).collect()
}

fn prune_reports(dir: &Path) {
    for id in report_ids(dir).into_iter().skip(KEEP_REPORTS) {
        let _ = fs::remove_file(dir.join(format!("{id}.json"))); // tried again after the next report
    }
}

/// Reads a saved report back.
pub fn load_report(data: &Path, id: &str) -> Option<Report> {
    if !valid_report_id(id) {
        return None;
    }
    let file = fs::File::open(report_dir(data).join(format!("{id}.json"))).ok()?;
    let mut bytes = vec![];
    file.take(MAX_REPORT_SIZE).read_to_end(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The saved reports, newest first, without their findings.
pub fn list_reports(data: &Path) -> Vec<Report> {
    report_ids(&report_dir(data))
        .iter()
        .filter_map(|id| load_report(data, id))
        .map(|mut r| {
            r.findings.clear();
            r
        })
        .collect()
}

/// The newest few reports for a support bundle, with names hidden: a bundle gets passed around. Each is a file name
/// under `diagnostics/` and its JSON.
pub fn bundle_files(data: &Path, n: usize) -> Vec<(String, Vec<u8>)> {
    report_ids(&report_dir(data))
        .into_iter()
        .take(n)
        .filter_map(|id| {
            let report = load_report(data, &id)?;
            let bytes = serde_json::to_vec_pretty(&report.redact()).ok()?;
            Some((format!("diagnostics/{id}.json"), bytes))
        })
        .collect()
}
