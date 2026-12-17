// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Safety copies. Nothing a fix changes is lost: before the first fix the database is copied to a folder in
//! `<data>/backups`, and anything a fix would remove moves there instead of being deleted. The newest few of these
//! folders are kept.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use time::{OffsetDateTime, macros::format_description};
use wms_db::rusqlite::{self, Connection, MAIN_DB, OpenFlags};

use super::{DoctorEnv, FixError};

/// What a safety copy's folder is called, before its time.
pub(crate) const PREFIX: &str = "before-repair-";
/// How many are kept.
pub(crate) const KEEP: usize = 5;

/// Where safety copies go.
pub fn backups_dir(data: &Path) -> PathBuf {
    data.join("backups")
}

/// What one batch of fixes shares: the safety copy, made the first time it's needed.
#[derive(Debug, Default)]
pub struct FixContext {
    copy_dir: Option<PathBuf>,
    /// The other way of fixing a person chose, if any.
    pub option: String,
    /// The fix takes over at the server's next start.
    pub restart: bool,
}

impl FixContext {
    /// A new context with the other way of fixing a person chose, or an empty word.
    pub fn new(option: &str) -> FixContext {
        FixContext { copy_dir: None, option: option.into(), restart: false }
    }

    /// Where the safety copy is, once it has been made.
    pub fn copy_dir(&self) -> Option<&Path> {
        self.copy_dir.as_deref()
    }

    /// Makes the safety copy, the first time it's needed.
    pub fn ensure_copy(&mut self, env: &DoctorEnv) -> Result<(), FixError> {
        if self.copy_dir.is_some() {
            return Ok(());
        }
        let root = backups_dir(&env.data);
        fs::create_dir_all(&root)?;
        let stamp = OffsetDateTime::now_utc()
            .format(format_description!("[year][month][day]-[hour][minute][second]"))
            .map_err(|e| FixError::said(e.to_string()))?;
        let mut dir = root.join(format!("{PREFIX}{stamp}"));
        for n in 1.. {
            match fs::create_dir(&dir) {
                Ok(()) => break,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n <= 50 => {
                    dir = root.join(format!("{PREFIX}{stamp}-{n}"));
                }
                Err(e) => return Err(e.into()),
            }
        }
        if let Err(e) = copy_database(env, &dir) {
            let _ = fs::remove_dir_all(&dir);
            return Err(e);
        }
        // What else a fix may rewrite.
        for name in [Path::new("modules").join("state.json"), PathBuf::from("reset-request.json")] {
            let from = env.data.join(&name);
            if from.is_file() {
                let _ = copy_file(&from, &dir.join("files").join(&name));
            }
        }
        prune(&root, KEEP, &dir);
        self.copy_dir = Some(dir);
        Ok(())
    }

    /// Moves a file or folder into the safety copy, keeping where it came from recognisable. A fix must use this
    /// instead of deleting anything.
    pub fn remove(&self, env: &DoctorEnv, path: &Path) -> Result<(), FixError> {
        let Some(copy) = &self.copy_dir else { return Err(FixError::said("no safety copy was made")) };
        let dst = copy.join("removed").join(relative_inside(&env.data, path));
        move_into(path, &dst)
    }
}

fn move_into(path: &Path, dst: &Path) -> Result<(), FixError> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    match fs::rename(path, dst) {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => {}
    }
    // Another drive: copy, and only then remove.
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        copy_tree(path, dst)?;
        fs::remove_dir_all(path)?;
    } else {
        copy_file(path, dst)?;
        fs::remove_file(path)?;
    }
    Ok(())
}

/// `path` as a name under the safety copy: relative to the data folder, or, for a folder set elsewhere, its own name
/// under `outside`.
fn relative_inside(data: &Path, path: &Path) -> PathBuf {
    if let Ok(rel) = path.strip_prefix(data) {
        return rel.to_path_buf();
    }
    let parent = path.parent().and_then(Path::file_name).map(PathBuf::from).unwrap_or_default();
    Path::new("outside").join(parent).join(path.file_name().unwrap_or_default())
}

/// Copies a file in pieces, so a big one never sits in memory.
pub(crate) fn copy_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut input = fs::File::open(from)?;
    let mut out = fs::File::create(to)?;
    std::io::copy(&mut input.by_ref(), &mut out)?;
    out.sync_all()
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            copy_file(&entry.path(), &target)?;
        }
    }
    Ok(())
}

/// A clean, consistent copy from SQLite's online backup. A damaged file can't give one, so then the files themselves
/// are copied, as they are. No database yet is fine: there's nothing to keep.
fn copy_database(env: &DoctorEnv, dir: &Path) -> Result<(), FixError> {
    let src = env.db_path();
    let size = match fs::metadata(&src) {
        Ok(m) => m.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    // Room for the copy, and a little over.
    if let Some(free) = crate::machine::free_bytes(&env.data)
        && free < size + size / 5
    {
        return Err(FixError::said(format!(
            "the disk has {} MB free and the database is {} MB",
            free >> 20,
            size >> 20
        )));
    }
    let target = dir.join(wms_db::FILE);
    let online = (|| -> rusqlite::Result<()> {
        let c = Connection::open_with_flags(&src, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        c.busy_timeout(std::time::Duration::from_secs(5))?;
        c.backup(MAIN_DB, &target, None::<fn(rusqlite::backup::Progress)>)
    })();
    if online.is_ok() {
        return Ok(());
    }
    let _ = fs::remove_file(&target);
    for name in [wms_db::FILE.to_string(), format!("{}-wal", wms_db::FILE), format!("{}-shm", wms_db::FILE)] {
        match copy_file(&env.data.join(&name), &dir.join(&name)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(FixError::said(format!("{name} couldn't be copied: {e}"))),
        }
    }
    Ok(())
}

fn copy_names(root: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(root) else { return vec![] };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with(PREFIX))
        .collect();
    names.sort_by(|a, b| b.cmp(a));
    names
}

/// Removes the oldest, and never the one just made. The time in a name sorts by age.
fn prune(root: &Path, keep: usize, current: &Path) {
    for (n, name) in copy_names(root).iter().enumerate() {
        let path = root.join(name);
        if n >= keep && path != current {
            let _ = fs::remove_dir_all(path);
        }
    }
}

/// Lists the kept copies, newest first.
pub fn safety_copies(data: &Path) -> Vec<String> {
    copy_names(&backups_dir(data))
}

/// A file old enough that nothing can still be writing it.
pub(crate) fn older_than(path: &Path, age: std::time::Duration) -> bool {
    fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e > age)
}
