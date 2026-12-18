// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Removing WittyMediaServer from a computer. The uninstaller program and `wittymediaserver --uninstall` are this
//! module with a different way of asking.
//!
//! It works from a plan: it looks at the machine, lists everything of ours that it finds, and removes only what is on
//! the list. Three rules decide what can get on the list:
//!
//! - It is a name we made: a service, a registry key, a known file or folder. Nothing is found by searching for media
//!   or by deleting whole folders it can't vouch for, so a file someone put in the data folder stays, and is reported
//!   as left there.
//! - Media is never touched. Libraries are read from the database, and a folder that holds one stays whatever it is
//!   called. Recorded TV is media too, and goes only when asked for on its own.
//! - A folder someone chose (a cache on another drive, say) is theirs. It's reported, not emptied.
//!
//! Planning and removing run against an [`Env`], so every system's plan is tested on any system.

mod cli;
mod data;
mod mac;
mod secure;
mod shared;
mod system;
mod unix;
mod windows;
mod worker;

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::Serialize;

pub use cli::{Args, intercept, parse_args, report_path, run_cli, write_report};
pub use data::DATA_ENTRIES;
pub use secure::secure_service_data;
pub use system::{RealSystem, here};
pub use worker::{remove_self_later, start_worker};

/// What a person is deciding about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    /// Program files, service, shortcuts, startup entries. Always removed.
    Program,
    /// Library, accounts, settings, logs, caches, modules.
    Data,
    /// Recorded TV.
    Recordings,
    /// Backups someone made, and safety copies.
    Backups,
}

/// Steps run in this order: stop what runs, let an installer remove what it put there, remove what is left, then clear
/// the folders that are now empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Step {
    Stop,
    Installer,
    Files,
    EmptyFolders,
}

type Remove = Box<dyn Fn() -> Result<(), String>>;
type Gone = Box<dyn Fn() -> bool>;

/// One thing to remove.
#[derive(Serialize)]
pub struct Item {
    /// What it is, in plain words: "folder", "service", "startup entry".
    pub kind: String,
    /// The path, or the name it goes by.
    pub name: String,
    /// The answer that decides it.
    pub group: Group,
    /// How much it holds.
    #[serde(skip_serializing_if = "is_zero")]
    pub bytes: u64,
    /// Removing it needs an administrator or root.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub admin: bool,
    #[serde(skip)]
    pub(crate) step: Step,
    #[serde(skip)]
    remove: Remove,
    /// There is nothing left to remove, because a step before took it with it.
    #[serde(skip)]
    gone: Option<Gone>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl std::fmt::Debug for Item {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Item({}: {})", self.kind, self.name)
    }
}

/// Something left in place, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Note {
    /// What was left.
    pub name: String,
    /// Why.
    pub reason: String,
}

/// What removing would do.
#[derive(Debug, Default, Serialize)]
pub struct Plan {
    /// Everything found.
    pub items: Vec<Item>,
    /// What stays, and why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<Note>,
    #[serde(skip)]
    seen: HashSet<String>,
}

/// A person's answers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// Library, accounts, settings, logs, caches, modules.
    pub remove_data: bool,
    /// Recorded TV in the data folder.
    pub remove_recordings: bool,
    /// Backups in the data folder.
    pub remove_backups: bool,
}

impl Options {
    /// Whether these answers take in a group. The program always goes.
    pub fn covers(self, group: Group) -> bool {
        match group {
            Group::Program => true,
            Group::Data => self.remove_data,
            Group::Recordings => self.remove_recordings,
            Group::Backups => self.remove_backups,
        }
    }
}

/// Something that couldn't be removed.
#[derive(Debug, Serialize)]
pub struct Failure {
    /// What it was.
    #[serde(flatten)]
    pub item: Item,
    /// Why not.
    pub error: String,
}

/// What happened.
#[derive(Debug, Default, Serialize)]
pub struct Outcome {
    /// What went.
    pub removed: Vec<Item>,
    /// What couldn't.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<Failure>,
    /// What stays.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<Note>,
}

impl Outcome {
    /// Everything asked for was removed.
    pub fn ok(&self) -> bool {
        self.failed.is_empty()
    }

    /// The result in plain words.
    pub fn report(&self) -> String {
        let mut out = String::new();
        if !self.removed.is_empty() {
            out.push_str("Removed:\n");
            for it in &self.removed {
                out.push_str(&format!("  {}: {}\n", it.kind, it.name));
            }
        }
        if !self.failed.is_empty() {
            out.push_str("\nCouldn't be removed:\n");
            for f in &self.failed {
                out.push_str(&format!("  {}: {} ({})\n", f.item.kind, f.item.name, f.error));
            }
        }
        if !self.kept.is_empty() {
            out.push_str("\nLeft in place:\n");
            for k in &self.kept {
                out.push_str(&format!("  {}: {}\n", k.name, k.reason));
            }
        }
        out
    }
}

/// What changes a machine other than through its files. Tests use a fake.
pub trait System: Send + Sync {
    /// Starts a program and waits for it. The error carries what it said.
    fn run(&self, name: &str, args: &[&str]) -> Result<String, String>;
    /// Ends every running program whose file is inside `dir`.
    fn stop_programs_in(&self, dir: &Path);
    /// Whether a registry key exists. `hive` is `HKCU` or `HKLM`. Elsewhere there are no keys.
    fn reg_key_exists(&self, hive: &str, key: &str) -> bool;
    /// A text value in the registry.
    fn reg_value(&self, hive: &str, key: &str, name: &str) -> Option<String>;
    /// Deletes a registry key and everything under it.
    fn reg_delete_key(&self, hive: &str, key: &str) -> Result<(), String>;
    /// Deletes one registry value.
    fn reg_delete_value(&self, hive: &str, key: &str, name: &str) -> Result<(), String>;
}

/// The systems a plan is made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    /// Windows.
    Windows,
    /// macOS.
    Mac,
    /// Linux.
    Linux,
    /// FreeBSD.
    FreeBsd,
}

impl Os {
    /// The system this program runs on.
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else if cfg!(target_os = "freebsd") {
            Os::FreeBsd
        } else {
            Os::Linux
        }
    }
}

/// The folders a server's database says are not the uninstaller's.
#[derive(Debug, Default, Clone)]
pub struct DataFacts {
    /// Library folders.
    pub libraries: Vec<String>,
    /// Folders chosen in Settings.
    pub chosen: Vec<Note>,
}

/// Reads a data folder's library folders and its chosen folders. An error means they aren't known, which is reported.
pub type ReadLibraries = Box<dyn Fn(&Path) -> Result<DataFacts, String>>;

/// Reads an environment variable.
pub type Getenv = Box<dyn Fn(&str) -> Option<String>>;

/// The machine being looked at.
pub struct Env {
    /// Which system.
    pub os: Os,
    /// Environment variables.
    pub getenv: Getenv,
    /// The home folder of the person running this.
    pub home: PathBuf,
    /// Running as an administrator or root.
    pub is_admin: bool,
    /// Goes before every absolute path on Linux, BSD and macOS. Only tests set it.
    pub prefix: PathBuf,
    /// The package the running program belongs to, `None` when it isn't in one.
    pub self_root: Option<PathBuf>,
    /// Changes the machine.
    pub sys: Arc<dyn System>,
    /// Reads a database's folders.
    pub libraries: ReadLibraries,
}

impl Env {
    /// An absolute path on this system, under the test prefix.
    pub(crate) fn p(&self, path: &str) -> PathBuf {
        if self.prefix.as_os_str().is_empty() {
            PathBuf::from(path)
        } else {
            self.prefix.join(path.trim_start_matches('/'))
        }
    }

    pub(crate) fn var(&self, name: &str) -> String {
        (self.getenv)(name).unwrap_or_default()
    }
}

/// Looks at the machine.
pub fn make_plan(e: &Env) -> Plan {
    let mut pl = Plan::default();
    match e.os {
        Os::Windows => windows::plan(e, &mut pl),
        Os::Mac => mac::plan(e, &mut pl),
        Os::Linux | Os::FreeBsd => unix::plan(e, &mut pl),
    }
    pl.items.sort_by_key(|i| i.step);
    pl
}

impl Plan {
    pub(crate) fn add(&mut self, item: Item) {
        self.items.push(item);
    }

    pub(crate) fn keep(&mut self, name: impl Into<String>, reason: impl Into<String>) {
        let name = name.into();
        if !self.kept.iter().any(|k| k.name == name) {
            self.kept.push(Note { name, reason: reason.into() });
        }
    }

    /// Says a folder hasn't been looked through yet, and marks it as looked through.
    pub(crate) fn first(&mut self, path: &Path) -> bool {
        self.seen.insert(path.to_string_lossy().to_lowercase())
    }

    /// The part of the plan a person's answers cover.
    pub fn select(&self, o: Options) -> Vec<&Item> {
        self.items.iter().filter(|i| o.covers(i.group)).collect()
    }

    /// Some of what these answers cover can't be removed by a normal account.
    pub fn needs_admin(&self, o: Options) -> bool {
        self.select(o).iter().any(|i| i.admin)
    }

    /// The size of everything in a group.
    pub fn bytes(&self, group: Group) -> u64 {
        self.items.iter().filter(|i| i.group == group).map(|i| i.bytes).sum()
    }

    /// The group has something in it.
    pub fn has(&self, group: Group) -> bool {
        self.items.iter().any(|i| i.group == group)
    }

    /// What a group covers, in plain words, for asking.
    pub fn describe(&self, group: Group) -> String {
        let mut out = String::new();
        for it in self.items.iter().filter(|i| i.group == group && i.step != Step::EmptyFolders) {
            out.push_str(&format!("  {}: {}", it.kind, it.name));
            if it.bytes > 0 {
                out.push_str(&format!(" ({})", size(it.bytes)));
            }
            out.push('\n');
        }
        out
    }

    /// Removes what the answers cover. One thing failing doesn't stop the rest, and what the answers didn't cover is
    /// reported as kept. The plan is used up.
    pub fn execute(self, o: Options) -> Outcome {
        let mut out = Outcome { kept: self.kept.clone(), ..Outcome::default() };
        for item in self.items {
            if !o.covers(item.group) {
                if item.step != Step::EmptyFolders {
                    out.kept.push(Note { name: item.name.clone(), reason: "you chose to keep it".into() });
                }
                continue;
            }
            if item.gone.as_ref().is_some_and(|g| g()) {
                if item.step != Step::EmptyFolders {
                    out.removed.push(item);
                }
                continue;
            }
            match (item.remove)() {
                Ok(()) => out.removed.push(item),
                Err(error) => out.failed.push(Failure { item, error }),
            }
        }
        out
    }
}

/// A number of bytes for people.
pub fn size(n: u64) -> String {
    match n {
        n if n >= 1 << 30 => format!("{:.1} GB", n as f64 / (1u64 << 30) as f64),
        n if n >= 1 << 20 => format!("{:.0} MB", n as f64 / (1u64 << 20) as f64),
        n if n >= 1 << 10 => format!("{:.0} KB", n as f64 / 1024.0),
        n => format!("{n} bytes"),
    }
}

// ----- files

pub(crate) fn exists(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}

pub(crate) fn is_dir(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Whether `p` is `dir` or something in it. Paths compare without regard to case, which errs on the side of keeping
/// something on a system where case matters.
pub(crate) fn inside(p: &Path, dir: &Path) -> bool {
    let (p, dir) =
        (PathBuf::from(p.to_string_lossy().to_lowercase()), PathBuf::from(dir.to_string_lossy().to_lowercase()));
    p.starts_with(dir)
}

pub(crate) fn size_of(p: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(p) else { return 0 };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| size_of(&e.path())).sum()
}

fn remove_path(path: &Path) -> Result<(), String> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    let result = if meta.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    result.map_err(|e| e.to_string())
}

/// A file or a whole folder that's entirely ours.
pub(crate) fn file_item(kind: &str, path: &Path, group: Group, admin: bool) -> Item {
    let (p, q) = (path.to_path_buf(), path.to_path_buf());
    Item {
        kind: kind.into(),
        name: path.to_string_lossy().into_owned(),
        group,
        bytes: size_of(path),
        admin,
        step: Step::Files,
        remove: Box::new(move || remove_path(&p)),
        gone: Some(Box::new(move || !exists(&q))),
    }
}

fn not_empty(p: &Path) -> bool {
    std::fs::read_dir(p).is_ok_and(|mut d| d.next().is_some())
}

/// Removes a folder once what we put in it has gone. Whatever is left in it isn't ours, and then the folder stays.
pub(crate) fn empty_folder_item(path: &Path, group: Group, admin: bool) -> Item {
    let (p, q) = (path.to_path_buf(), path.to_path_buf());
    Item {
        kind: "folder".into(),
        name: path.to_string_lossy().into_owned(),
        group,
        bytes: 0,
        admin,
        step: Step::EmptyFolders,
        remove: Box::new(move || match std::fs::remove_dir(&p) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound || not_empty(&p) => Ok(()),
            Err(e) => Err(e.to_string()),
        }),
        gone: Some(Box::new(move || !exists(&q) || not_empty(&q))),
    }
}

/// An item that runs something.
pub(crate) fn action_item(
    kind: &str,
    name: impl Into<String>,
    group: Group,
    admin: bool,
    step: Step,
    remove: impl Fn() -> Result<(), String> + 'static,
) -> Item {
    Item { kind: kind.into(), name: name.into(), group, bytes: 0, admin, step, remove: Box::new(remove), gone: None }
}

pub(crate) fn with_gone(mut item: Item, gone: impl Fn() -> bool + 'static) -> Item {
    item.gone = Some(Box::new(gone));
    item
}

#[cfg(test)]
mod tests;
