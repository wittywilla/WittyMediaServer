// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Putting an unpacked release in place of the running files, and tidying up after.
//!
//! A file that is replaced is first renamed to `<name>.old` (Windows lets a running program be renamed, not
//! overwritten) and deleted on the next start by [`cleanup`]. Nothing inside a protected folder, the data folder or
//! `config.toml` is ever written, and files that are not in the package are left alone. If a step fails, every file is
//! put back as it was.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use crate::{
    Error,
    layout::MARKER,
    paths::{OLD_LIST, STAGE_DIR, is_local, skip_path, within},
};

struct Move {
    src: PathBuf,
    dst: PathBuf,
    old: Option<PathBuf>,
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            walk(&entry.path(), out)?;
        } else {
            out.push(entry.path());
        }
    }
    Ok(())
}

/// Moves every file under `staged` into `dir`. Returns the `.old` files set aside, relative to `dir`.
pub fn swap(dir: &Path, staged: &Path, protect: &[PathBuf]) -> Result<Vec<String>, Error> {
    let mut files = Vec::new();
    walk(staged, &mut files)?;
    let mut plan: Vec<Move> = Vec::new();
    for src in files {
        let meta = std::fs::symlink_metadata(&src)?;
        let rel =
            src.strip_prefix(staged).map_err(|_| Error::say("The update holds a file it shouldn't."))?.to_path_buf();
        if !meta.is_file() || !is_local(&rel) {
            return Err(Error::Message(format!("The update holds an unexpected file: {}", src.display())));
        }
        let rel_text = rel.to_string_lossy().replace('\\', "/");
        if skip_path(&rel_text) {
            continue;
        }
        let dst = dir.join(&rel);
        // How this copy was installed stays true after an update.
        if rel_text == MARKER && dst.is_file() {
            continue;
        }
        if let Some(p) = protect.iter().find(|p| within(&dst, p)) {
            return Err(Error::Message(format!(
                "The update would write {}, inside {}. Nothing was changed.",
                dst.display(),
                p.display()
            )));
        }
        if let Ok(m) = std::fs::symlink_metadata(&dst)
            && !m.is_file()
        {
            return Err(Error::Message(format!("{} is not a plain file. Nothing was changed.", dst.display())));
        }
        plan.push(Move { src, dst, old: None });
    }
    if plan.is_empty() {
        return Err(Error::say("The update holds no files."));
    }

    let mut done = 0;
    let rollback = |plan: &[Move], done: usize| {
        for m in plan[..done].iter().rev() {
            let _ = std::fs::rename(&m.dst, &m.src);
            if let Some(old) = &m.old {
                let _ = std::fs::rename(old, &m.dst);
            }
        }
    };
    for i in 0..plan.len() {
        let step = (|| -> Result<(), Error> {
            let m = &mut plan[i];
            if let Some(parent) = m.dst.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if std::fs::symlink_metadata(&m.dst).is_ok() {
                let old = old_name(&m.dst)?;
                std::fs::rename(&m.dst, &old)
                    .map_err(|e| Error::Message(format!("{} could not be set aside: {e}", m.dst.display())))?;
                m.old = Some(old);
            }
            if let Err(e) = std::fs::rename(&m.src, &m.dst) {
                if let Some(old) = &m.old {
                    let _ = std::fs::rename(old, &m.dst);
                }
                m.old = None;
                return Err(Error::Message(format!("{} could not be put in place: {e}", m.dst.display())));
            }
            Ok(())
        })();
        if let Err(e) = step {
            rollback(&plan, done);
            return Err(e);
        }
        done += 1;
    }
    Ok(plan
        .iter()
        .filter_map(|m| m.old.as_ref())
        .filter_map(|old| old.strip_prefix(dir).ok())
        .map(|r| r.to_string_lossy().replace('\\', "/"))
        .collect())
}

/// Finds a free `<file>.old` name, removing a leftover one when it is no longer in use.
fn old_name(path: &Path) -> Result<PathBuf, Error> {
    for i in 0..10 {
        let mut name = path.as_os_str().to_owned();
        if i == 0 {
            name.push(".old");
        } else {
            name.push(format!(".{i}.old"));
        }
        let candidate = PathBuf::from(name);
        if std::fs::symlink_metadata(&candidate).is_err() || std::fs::remove_file(&candidate).is_ok() {
            return Ok(candidate);
        }
    }
    Err(Error::Message(format!("{} could not be set aside: too many old copies are still in use.", path.display())))
}

/// Adds replaced files to the list [`cleanup`] removes.
pub fn record_old(dir: &Path, olds: &[String]) -> std::io::Result<()> {
    let stage = dir.join(STAGE_DIR);
    std::fs::create_dir_all(&stage)?;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(stage.join(OLD_LIST))?;
    for old in olds {
        writeln!(file, "{old}")?;
    }
    Ok(())
}

/// Runs at start: deletes the files an update set aside (those still in use stay listed for next time) and anything
/// left in the staging folder by an update that did not finish. It only ever deletes `*.old` files it recorded and its
/// own staging folder.
pub fn cleanup(dir: &Path) {
    let stage = dir.join(STAGE_DIR);
    if !std::fs::symlink_metadata(&stage).is_ok_and(|m| m.is_dir()) {
        return;
    }
    let mut keep: Vec<String> = Vec::new();
    if let Ok(text) = std::fs::read_to_string(stage.join(OLD_LIST)) {
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let rel = Path::new(line);
            if !is_local(rel) || !line.ends_with(".old") || within(&dir.join(rel), &dir.join("data")) {
                continue;
            }
            match std::fs::remove_file(dir.join(rel)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => keep.push(line.to_owned()),
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(&stage) {
        for entry in entries.flatten() {
            if entry.file_name() != OLD_LIST {
                let path = entry.path();
                let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
            }
        }
    }
    if keep.is_empty() {
        let _ = std::fs::remove_file(stage.join(OLD_LIST));
        let _ = std::fs::remove_dir(&stage);
    } else {
        let _ = std::fs::write(stage.join(OLD_LIST), keep.join("\n") + "\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(path: &Path, body: &str) {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        std::fs::write(path, body).expect("write");
    }

    #[test]
    fn a_swap_replaces_program_files_and_keeps_data_and_the_marker() {
        let root = tempfile::tempdir().expect("folder");
        let (dir, staged) = (root.path().join("app"), root.path().join("new"));
        put(&dir.join("bin/wittymediaserver"), "old");
        put(&dir.join("data/server.db"), "mine");
        put(&dir.join(MARKER), "old marker");
        put(&dir.join("untouched.txt"), "stays");
        put(&staged.join("bin/wittymediaserver"), "new");
        put(&staged.join("docs/new.txt"), "n");
        put(&staged.join(MARKER), "new marker");
        let olds = swap(&dir, &staged, &[]).expect("swap");
        assert_eq!(std::fs::read_to_string(dir.join("bin/wittymediaserver")).expect("exe"), "new");
        assert_eq!(std::fs::read_to_string(dir.join("data/server.db")).expect("db"), "mine");
        assert_eq!(std::fs::read_to_string(dir.join(MARKER)).expect("marker"), "old marker");
        assert!(dir.join("untouched.txt").exists() && dir.join("docs/new.txt").exists());
        assert_eq!(olds, ["bin/wittymediaserver.old"]);
        record_old(&dir, &olds).expect("record");
        cleanup(&dir);
        assert!(!dir.join("bin/wittymediaserver.old").exists());
        assert!(!dir.join(STAGE_DIR).exists());
    }

    #[test]
    fn a_swap_never_writes_inside_a_protected_folder() {
        let root = tempfile::tempdir().expect("folder");
        let (dir, staged) = (root.path().join("app"), root.path().join("new"));
        put(&staged.join("shared/x"), "x");
        std::fs::create_dir_all(&dir).expect("dir");
        let error = swap(&dir, &staged, &[dir.join("shared")]).expect_err("refused");
        assert!(error.to_string().contains("Nothing was changed"));
        assert!(!dir.join("shared").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_step_puts_every_file_back() {
        let root = tempfile::tempdir().expect("folder");
        let (dir, staged) = (root.path().join("app"), root.path().join("new"));
        put(&dir.join("a"), "old a");
        put(&staged.join("a"), "new a");
        // The second file's folder can't be made: a plain file is where the folder should be.
        put(&dir.join("blocked"), "file");
        put(&staged.join("blocked/b"), "new b");
        assert!(swap(&dir, &staged, &[]).is_err());
        assert_eq!(std::fs::read_to_string(dir.join("a")).expect("a"), "old a");
        assert_eq!(std::fs::read_to_string(dir.join("blocked")).expect("blocked"), "file");
        assert!(!dir.join("a.old").exists());
    }

    #[test]
    fn cleanup_only_removes_what_was_recorded() {
        let root = tempfile::tempdir().expect("folder");
        let dir = root.path();
        put(&dir.join("bin/x.old"), "o");
        put(&dir.join("bin/y.txt"), "keep");
        put(&dir.join("data/z.old"), "keep");
        put(&dir.join(STAGE_DIR).join("work/leftover"), "l");
        record_old(dir, &["bin/x.old".into(), "bin/y.txt".into(), "../escape.old".into(), "data/z.old".into()])
            .expect("record");
        cleanup(dir);
        assert!(!dir.join("bin/x.old").exists() && !dir.join(STAGE_DIR).exists());
        assert!(dir.join("bin/y.txt").exists() && dir.join("data/z.old").exists());
    }

    #[test]
    fn an_empty_update_is_refused() {
        let root = tempfile::tempdir().expect("folder");
        std::fs::create_dir_all(root.path().join("new/data")).expect("dir");
        put(&root.path().join("new/data/x"), "x");
        assert!(swap(&root.path().join("app"), &root.path().join("new"), &[]).is_err());
    }
}
