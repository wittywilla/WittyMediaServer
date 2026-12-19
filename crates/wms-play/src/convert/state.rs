// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The states conversions pass through and the records the library keeps of them (LIB2-120). There is no database here:
//! these are plain types, and the library stores them.

use serde::{Deserialize, Serialize};

use super::plan::Plan;
use super::policy::{Output, Policy};

/// How many runs of a library are kept (LIB2-120).
pub const HISTORY_RUNS: usize = 20;

/// States of one file in a run (LIB2-120).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileState {
    /// A dry run looked at it.
    Planned,
    /// Waiting its turn.
    Pending,
    /// Being converted.
    Running,
    /// Converted, checked and in place.
    Done,
    /// Nothing to do.
    Skipped,
    /// Left alone on purpose.
    Refused,
    /// Went wrong; the old file is untouched.
    Failed,
    /// The file changed while it was being converted.
    Changed,
    /// Came out no smaller.
    #[serde(rename = "notworth")]
    NotWorth,
    /// Someone was playing it.
    Postponed,
    /// The original was put back.
    Undone,
}

impl FileState {
    /// The word the library stores.
    pub fn as_str(self) -> &'static str {
        match self {
            FileState::Planned => "planned",
            FileState::Pending => "pending",
            FileState::Running => "running",
            FileState::Done => "done",
            FileState::Skipped => "skipped",
            FileState::Refused => "refused",
            FileState::Failed => "failed",
            FileState::Changed => "changed",
            FileState::NotWorth => "notworth",
            FileState::Postponed => "postponed",
            FileState::Undone => "undone",
        }
    }

    /// Every state, in the order the row lists them.
    pub const ALL: [FileState; 11] = [
        FileState::Planned,
        FileState::Pending,
        FileState::Running,
        FileState::Done,
        FileState::Skipped,
        FileState::Refused,
        FileState::Failed,
        FileState::Changed,
        FileState::NotWorth,
        FileState::Postponed,
        FileState::Undone,
    ];

    /// States a retry takes up again.
    pub fn is_retryable(self) -> bool {
        matches!(
            self,
            FileState::Pending | FileState::Running | FileState::Failed | FileState::Postponed | FileState::Changed
        )
    }
}

/// How a run as a whole stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunState {
    /// Waiting its turn.
    Queued,
    /// Going.
    Running,
    /// Finished.
    Done,
    /// Ended by an error.
    Failed,
    /// Stopped by a person.
    Cancelled,
    /// The server stopped before it finished.
    Interrupted,
}

impl RunState {
    /// Whether the run is over.
    pub fn is_finished(self) -> bool {
        !matches!(self, RunState::Queued | RunState::Running)
    }
}

/// Room on a drive against what a job needs there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveRoom {
    /// The mount (or folder) it is.
    pub folder: String,
    /// Free bytes; None when the system can't say.
    pub free: Option<u64>,
    /// What the job needs there.
    pub needs: u64,
    /// Enough, with the floor kept.
    pub enough: bool,
}

/// Adds up a run, for the page and the estimate shown before starting.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    /// Files looked at.
    pub files: u32,
    /// To convert.
    pub convert: u32,
    /// To tidy.
    pub remux: u32,
    /// Already fine.
    pub skip: u32,
    /// Left alone.
    pub refuse: u32,
    /// Done.
    pub done: u32,
    /// Failed.
    pub failed: u32,
    /// Came out no smaller.
    pub not_worth: u32,
    /// Left for next time.
    pub postponed: u32,
    /// Changed meanwhile.
    pub changed: u32,
    /// Size before.
    pub bytes_before: i64,
    /// Estimated size after.
    pub est_bytes: i64,
    /// Estimated seconds.
    pub est_sec: f64,
    /// Size after.
    pub bytes_after: i64,
    /// Room the job needs.
    pub needs_bytes: u64,
    /// Room on each drive involved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drives: Vec<DriveRoom>,
}

impl Summary {
    /// Counts one planned file.
    pub fn add_plan(&mut self, plan: &Plan, size: i64) {
        use super::plan::Verdict;
        self.files += 1;
        self.bytes_before += size;
        match plan.verdict {
            Verdict::Convert => self.convert += 1,
            Verdict::Remux => self.remux += 1,
            Verdict::Skip => self.skip += 1,
            Verdict::Refuse => self.refuse += 1,
        }
        if plan.does_work() {
            self.est_bytes += plan.est_bytes;
            self.est_sec += plan.est_sec;
        } else {
            self.est_bytes += size;
        }
    }

    /// The sentence a run ends with.
    pub fn words(&self, dry: bool) -> String {
        if dry {
            return format!(
                "Looked at {} files: {} to convert, {} to tidy, {} already fine, {} left alone. Nothing was changed.",
                self.files, self.convert, self.remux, self.skip, self.refuse
            );
        }
        let mut parts = vec![format!("Converted {} of {}", self.done, count_files(self.convert + self.remux))];
        if self.bytes_after > 0 {
            parts.push(format!("now taking {}", size_words(self.bytes_after)));
        }
        if self.not_worth > 0 {
            parts.push(format!("{} came out no smaller and stayed as they were", self.not_worth));
        }
        if self.failed > 0 {
            parts.push(format!("{} failed with their old files untouched", self.failed));
        }
        if self.postponed > 0 {
            parts.push(format!("{} were being played and were left for next time", self.postponed));
        }
        parts.join(", ") + "."
    }
}

/// "1 file" or "3 files".
pub fn count_files(n: u32) -> String {
    if n == 1 { "1 file".into() } else { format!("{n} files") }
}

/// A size in a person's words.
pub fn size_words(n: i64) -> String {
    const KB: i64 = 1 << 10;
    match n {
        n if n >= 1 << 40 => format!("{:.1} TB", n as f64 / (1u64 << 40) as f64),
        n if n >= 1 << 30 => format!("{:.1} GB", n as f64 / (1u64 << 30) as f64),
        n if n >= 1 << 20 => format!("{:.0} MB", n as f64 / (1u64 << 20) as f64),
        n => format!("{} KB", n / KB),
    }
}

/// One go at a library, as the history keeps it (LIB2-120).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRecord {
    /// The run's id.
    pub id: i64,
    /// The library.
    pub library_id: i64,
    /// Looked at, changed nothing.
    pub dry: bool,
    /// A scan started it, not a person.
    pub auto: bool,
    /// The recipe.
    pub policy: Policy,
    /// What each file's run did with the old one.
    pub output: Output,
    /// How it stands.
    pub state: RunState,
    /// Who started it.
    #[serde(default)]
    pub by: String,
    /// When (Unix seconds).
    pub created_at: i64,
    /// When it ended (Unix seconds).
    pub finished_at: Option<i64>,
    /// What it came to.
    pub summary: Summary,
}

/// Which finished runs of a library the history lets go of: all but the last 20 (LIB2-120), except a run whose files still
/// hold a kept original or a done conversion (`holds_files`), which the page needs for undo and cleanup. `runs` is one
/// library's runs in any order; the result is the ids to delete.
pub fn runs_to_forget(runs: &[RunRecord], holds_files: impl Fn(i64) -> bool) -> Vec<i64> {
    let mut by_newest: Vec<&RunRecord> = runs.iter().collect();
    by_newest.sort_by_key(|r| std::cmp::Reverse(r.id));
    by_newest
        .into_iter()
        .skip(HISTORY_RUNS)
        .filter(|r| r.finished_at.is_some() && !holds_files(r.id))
        .map(|r| r.id)
        .collect()
}

/// What a run came to for one file, kept so a later run knows (LIB2-109): keyed by path, recipe, size and time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memo {
    /// The file.
    pub path: String,
    /// [`Policy::hash`].
    pub policy: String,
    /// The file's size when it was dealt with.
    pub size: i64,
    /// Its modification time (Unix seconds).
    pub mtime: i64,
    /// What came of it: a file state, or `cancelled`.
    pub outcome: String,
    /// When (Unix seconds).
    pub at: i64,
}

/// What was dealt with, remembered by the library (LIB2-109). A file that fails is never tried again until it changes, or
/// the recipe does, or someone asks.
pub trait Memory: Send + Sync {
    /// What came of this file under this recipe, when it still looks the same.
    fn recall(&self, path: &std::path::Path, policy: &Policy, size: i64, mtime: i64) -> Option<String>;
    /// Writes down what came of it.
    fn remember(&self, path: &std::path::Path, policy: &Policy, size: i64, mtime: i64, outcome: &str);
}

/// A [`Memory`] kept in memory: for tests, and for a library that stores nothing between runs.
#[derive(Default)]
pub struct MemoryMemo {
    memos: std::sync::Mutex<Vec<Memo>>,
}

impl MemoryMemo {
    /// Everything remembered.
    pub fn all(&self) -> Vec<Memo> {
        self.memos.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
}

impl Memory for MemoryMemo {
    fn recall(&self, path: &std::path::Path, policy: &Policy, size: i64, mtime: i64) -> Option<String> {
        let hash = policy.hash();
        let path = path.to_string_lossy();
        let memos = self.memos.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        memos
            .iter()
            .find(|m| m.path == path && m.policy == hash && m.size == size && m.mtime == mtime)
            .map(|m| m.outcome.clone())
    }

    fn remember(&self, path: &std::path::Path, policy: &Policy, size: i64, mtime: i64, outcome: &str) {
        let (hash, path) = (policy.hash(), path.to_string_lossy().into_owned());
        let mut memos = self.memos.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let memo = Memo { path: path.clone(), policy: hash.clone(), size, mtime, outcome: outcome.into(), at: 0 };
        match memos.iter_mut().find(|m| m.path == path && m.policy == hash) {
            Some(m) => *m = memo,
            None => memos.push(memo),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::policy::{PresetId, preset_policy};
    use super::*;
    use std::path::Path;

    fn run(id: i64, finished: bool) -> RunRecord {
        RunRecord {
            id,
            library_id: 1,
            dry: false,
            auto: false,
            policy: preset_policy(PresetId::Compatible).unwrap(),
            output: Output::Keep,
            state: RunState::Done,
            by: String::new(),
            created_at: id,
            finished_at: finished.then_some(id),
            summary: Summary::default(),
        }
    }

    /// LIB2-120: the states the row lists, and the history it keeps.
    #[test]
    fn states_and_history() {
        let words: Vec<_> = FileState::ALL.iter().map(|s| s.as_str()).collect();
        assert_eq!(
            words,
            [
                "planned",
                "pending",
                "running",
                "done",
                "skipped",
                "refused",
                "failed",
                "changed",
                "notworth",
                "postponed",
                "undone"
            ]
        );
        for s in FileState::ALL {
            assert_eq!(serde_json::to_string(&s).unwrap(), format!("\"{}\"", s.as_str()));
        }
        assert!(
            FileState::Failed.is_retryable() && !FileState::Done.is_retryable() && !FileState::NotWorth.is_retryable()
        );
        assert!(RunState::Cancelled.is_finished() && !RunState::Running.is_finished());
        // Twenty runs are kept; older finished ones go, unless their files still hold something to undo.
        let mut runs: Vec<_> = (1..=25).map(|i| run(i, true)).collect();
        runs[24].finished_at = None;
        assert_eq!(runs_to_forget(&runs, |_| false), [5, 4, 3, 2, 1]);
        assert_eq!(runs_to_forget(&runs, |id| id == 3), [5, 4, 2, 1]);
        assert!(runs_to_forget(&runs[..20], |_| false).is_empty());
        let mut old = vec![run(1, false)];
        old.extend((2..=22).map(|i| run(i, true)));
        assert_eq!(runs_to_forget(&old, |_| false), [2], "a run that has not finished is never forgotten");
    }

    #[test]
    fn summary_words() {
        let mut s = Summary { files: 3, convert: 2, remux: 1, skip: 0, refuse: 0, ..Summary::default() };
        assert_eq!(
            s.words(true),
            "Looked at 3 files: 2 to convert, 1 to tidy, 0 already fine, 0 left alone. Nothing was changed."
        );
        s.done = 2;
        s.bytes_after = 3 << 30;
        s.failed = 1;
        assert_eq!(
            s.words(false),
            "Converted 2 of 3 files, now taking 3.0 GB, 1 failed with their old files untouched."
        );
        assert_eq!(size_words(5 << 20), "5 MB");
        assert_eq!(size_words(2048), "2 KB");
        assert_eq!(count_files(1), "1 file");
    }

    #[test]
    fn memory_keys_on_path_recipe_size_and_time() {
        let m = MemoryMemo::default();
        let p = preset_policy(PresetId::Compatible).unwrap();
        let other = preset_policy(PresetId::SaveSpace).unwrap();
        m.remember(Path::new("/m/a.avi"), &p, 10, 100, "failed");
        assert_eq!(m.recall(Path::new("/m/a.avi"), &p, 10, 100).as_deref(), Some("failed"));
        assert_eq!(m.recall(Path::new("/m/a.avi"), &p, 11, 100), None, "a changed size is a new file");
        assert_eq!(m.recall(Path::new("/m/a.avi"), &p, 10, 101), None, "a changed time is a new file");
        assert_eq!(m.recall(Path::new("/m/a.avi"), &other, 10, 100), None, "another recipe starts again");
        m.remember(Path::new("/m/a.avi"), &p, 10, 100, "done");
        assert_eq!(m.all().len(), 1);
        assert_eq!(m.recall(Path::new("/m/a.avi"), &p, 10, 100).as_deref(), Some("done"));
    }
}
