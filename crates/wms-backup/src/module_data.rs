// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules keep in folders of their own (`module-data/<id>`), as a backup takes it. As the Module API has it, a
//! backup holds a module's `db` and `files` folders and what else the module names when it is told that a backup is
//! about to be made; a module whose manifest says `data.backup: none` is left out. A restore replaces a module's folder
//! whole, and leaves the folders of modules the backup says nothing about.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use wms_db::rusqlite::OptionalExtension;

use crate::{
    Folders,
    create::open_read_only,
    parts::{not_a_program, walk_regular},
};

/// Where they are in the data folder and in an archive.
pub(crate) const NAME: &str = "module-data";

/// What a module said when it was told that a backup is about to be made.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModuleFiles {
    /// The module's id.
    pub module: String,
    /// Files and folders to take besides `db` and `files`, from its data folder.
    pub also: Vec<String>,
}

/// The modules of a running server, told before a backup is made so that what they hold in memory is written.
pub trait ModulesTold: Send + Sync {
    /// Tells every module that is on, and gives what each said. One that doesn't answer isn't waited for.
    fn before_backup(&self) -> std::pin::Pin<Box<dyn Future<Output = Vec<ModuleFiles>> + Send + '_>>;
    /// Tells them that it is over, and whether it worked. Always called after [`ModulesTold::before_backup`].
    fn after_backup(&self, worked: bool) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    /// Tells them to close their files, before the server stops for a restore. An error is why one said no, and then
    /// nothing is restored.
    fn before_restore(&self) -> std::pin::Pin<Box<dyn Future<Output = Result<(), String>> + Send + '_>>;
}

fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && !id.starts_with('.')
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.'))
}

/// The rule for a file of a module's in an archive.
pub(crate) fn check(rel: &str, head: &[u8]) -> Result<(), &'static str> {
    match rel.split_once('/') {
        Some((id, rest)) if is_id(id) && !rest.is_empty() => not_a_program(rel, head),
        _ => Err("it isn't in a module's folder"),
    }
}

/// Whether a module's manifest says that its data isn't for backups. One that isn't installed any more has left data
/// someone chose to keep, and that is backed up.
fn left_out(f: &Folders, id: &str) -> bool {
    let version = open_read_only(&f.data.join(wms_db::FILE)).ok().and_then(|c| {
        c.query_row("SELECT version FROM modules WHERE id = ?1", [id], |r| r.get::<_, String>(0)).optional().ok()?
    });
    let Some(version) = version.filter(|v| !v.is_empty() && !v.contains(['/', '\\']) && !v.starts_with('.')) else {
        return false;
    };
    fs::read(f.data.join("modules").join(id).join(version).join("witty.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .is_some_and(|m| m["data"]["backup"] == "none")
}

/// SQLite's own files beside a database: what is in them is in the copy that is made of it.
fn beside_database(root: &Path, rel: &str) -> bool {
    ["-wal", "-shm", "-journal"].iter().filter_map(|end| rel.strip_suffix(end)).any(|db| is_database(&root.join(db)))
}

/// Whether a file is a SQLite database.
pub(crate) fn is_database(file: &Path) -> bool {
    crate::parts::read_head(file).starts_with(b"SQLite format 3")
}

/// The files of modules a backup takes: each by its path under [`NAME`], and its size.
pub(crate) fn files(f: &Folders, told: &[ModuleFiles]) -> Vec<(String, u64)> {
    let root = f.data.join(NAME);
    let Ok(read) = fs::read_dir(&root) else { return Vec::new() };
    let mut ids: Vec<String> = read
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|id| is_id(id) && !left_out(f, id))
        .collect();
    ids.sort();
    let mut out = Vec::new();
    for id in ids {
        let own = root.join(&id);
        let also: Vec<&str> = told
            .iter()
            .filter(|t| t.module == id)
            .flat_map(|t| &t.also)
            .map(|p| p.trim_end_matches('/'))
            .filter(|p| !p.is_empty())
            .collect();
        let _ = walk_regular(&own, |rel, size| {
            let named = |p: &str| rel == p || rel.strip_prefix(p).is_some_and(|rest| rest.starts_with('/'));
            if (named("db") || named("files") || also.iter().any(|p| named(p))) && !beside_database(&own, rel) {
                out.push((format!("{id}/{rel}"), size));
            }
            Ok(())
        });
    }
    out
}

/// The modules whose data a restore is about to bring, by the folders that were unpacked.
pub(crate) fn coming(staged: &Path) -> BTreeSet<String> {
    let Ok(read) = fs::read_dir(staged.join(NAME)) else { return BTreeSet::new() };
    read.filter_map(Result::ok).filter_map(|e| e.file_name().into_string().ok()).filter(|id| is_id(id)).collect()
}

/// Where the folder is.
pub(crate) fn root(f: &Folders) -> PathBuf {
    f.data.join(NAME)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_in_a_modules_own_folder_are_taken_and_no_programs() {
        assert!(check("notes/db/notes.db", b"SQLite format 3\0").is_ok());
        assert!(check("notes/saves/1.bin", b"abc").is_ok());
        for (rel, head) in [
            ("notes", &b"abc"[..]),
            ("notes/", b"abc"),
            ("../db/x", b"abc"),
            (".in-x/db/x", b"abc"),
            ("Notes/db/x", b"abc"),
            ("notes/files/run.sh", b"abc"),
            ("notes/files/run", b"\x7fELF"),
        ] {
            assert!(check(rel, head).is_err(), "{rel}");
        }
    }
}
