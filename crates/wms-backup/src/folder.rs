// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A folder of one's own for backups, such as a second drive or a share. Only finished archives (and the work of
//! making one) go there. A restore's journal, safety copies and checks stay in the data folder's own backups folder.
//!
//! A drive that isn't plugged in, or a mount point with nothing mounted on it, mustn't be written to by mistake: the
//! folder gets a marker file when it's chosen, and a backup is only made there while the marker is still there.

use std::{
    fs,
    path::{Component, Path, PathBuf},
};

use crate::{DIR_NAME, Error, Folders};

/// The file that says a folder is the one chosen for backups.
pub const MARKER_NAME: &str = ".wittymediaserver-backups";

const MARKER_TEXT: &str = "WittyMediaServer keeps its backups in this folder. Leave this file here: without it, backups stop, in case this is a drive that isn't plugged in.\n";

pub(crate) fn store_ready(f: &Folders) -> Result<(), Error> {
    let Some(store) = &f.store else { return Ok(()) };
    if !fs::metadata(store).is_ok_and(|m| m.is_dir()) {
        return Err(Error::Failed(format!(
            "The backup folder {} isn't there. Is the drive plugged in?",
            store.display()
        )));
    }
    if !fs::symlink_metadata(store.join(MARKER_NAME)).is_ok_and(|m| m.is_file()) {
        return Err(Error::Failed(format!(
            "The backup folder {} is missing its {MARKER_NAME} file, so it may not be the drive you chose. Is the \
             drive plugged in? Choose the folder again to carry on.",
            store.display()
        )));
    }
    Ok(())
}

/// The places a chosen folder mustn't be in, or hold.
#[derive(Debug, Clone, Default)]
pub struct FolderRules {
    /// The data folder: its own backups folder is the default, so not chosen.
    pub data: Option<PathBuf>,
    /// The program, cache, logs and other folders of this server.
    pub protect: Vec<PathBuf>,
    /// Library folders: a scan would find the archives.
    pub media: Vec<PathBuf>,
}

/// Checks a typed folder, and marks it as chosen. An empty path means the data folder's own, and comes back `None`.
/// The folder must already exist: making one on a drive that isn't there would write to the wrong disk.
pub fn check_folder(path: &str, rules: &FolderRules) -> Result<Option<PathBuf>, Error> {
    let fail = |m: String| Err(Error::Failed(m));
    let path = path.trim();
    if path.is_empty() {
        return Ok(None);
    }
    if path.len() > 1024 || path.contains('\0') {
        return fail("That isn't a folder.".into());
    }
    let path = PathBuf::from(path);
    if !path.is_absolute() {
        return fail("Type the whole path, from the drive or the top folder.".into());
    }
    let path = clean(&path);
    if let Some(data) = &rules.data
        && same_path(&path, &data.join(DIR_NAME))
    {
        return Ok(None);
    }
    let Ok(meta) = fs::metadata(&path) else {
        return fail(format!("There's no folder at {}. Make it first, then type it here.", path.display()));
    };
    if !meta.is_dir() {
        return fail(format!("{} is a file, not a folder.", path.display()));
    }
    let path = fs::canonicalize(&path).unwrap_or(path);
    if path.parent().is_none() {
        return fail("Choose a folder on that drive, not the whole drive.".into());
    }
    let inside = |list: &[PathBuf], what: &str| -> Result<(), Error> {
        for p in list.iter().filter(|p| !p.as_os_str().is_empty()) {
            let p = fs::canonicalize(p).unwrap_or_else(|_| p.clone());
            if within(&path, &p) || within(&p, &path) {
                return Err(Error::Failed(format!("That folder is {what}. Choose one of its own.")));
            }
        }
        Ok(())
    };
    inside(rules.data.as_slice(), "part of the server's data folder, or holds it")?;
    inside(&rules.protect, "one the server already uses, or holds one")?;
    inside(&rules.media, "in a library, or holds one: a scan would find the backups")?;
    let marker = path.join(MARKER_NAME);
    if fs::symlink_metadata(&marker).is_ok_and(|m| !m.is_file()) {
        return fail(format!("{MARKER_NAME} in that folder isn't an ordinary file."));
    }
    fs::write(&marker, MARKER_TEXT)
        .map_err(|e| Error::Failed(format!("The server can't write to {}: {e}.", path.display())))?;
    Ok(Some(path))
}

/// A path with `.` and `..` worked out, without looking at the disk.
fn clean(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// Whether `p` is `dir` or inside it.
pub(crate) fn within(p: &Path, dir: &Path) -> bool {
    if cfg!(windows) {
        let (p, dir) = (p.to_string_lossy().to_lowercase(), dir.to_string_lossy().to_lowercase());
        return Path::new(&p).starts_with(Path::new(&dir));
    }
    p.starts_with(dir)
}

pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    let (a, b) = (clean(a), clean(b));
    if cfg!(windows) { a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()) } else { a == b }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_folder_is_checked_and_marked() {
        let root = tempfile::tempdir().expect("root");
        let data = root.path().join("data");
        let media = root.path().join("media");
        let drive = root.path().join("drive");
        for d in [&data, &media, &drive] {
            fs::create_dir_all(d).expect("make");
        }
        let rules = FolderRules { data: Some(data.clone()), protect: vec![], media: vec![media.clone()] };
        assert_eq!(check_folder("  ", &rules).expect("empty"), None);
        assert_eq!(check_folder(data.join("backups").to_str().expect("utf8"), &rules).expect("default"), None);
        for bad in ["relative/path", "/definitely/not/there", data.to_str().expect("u"), media.to_str().expect("u")] {
            assert!(check_folder(bad, &rules).is_err(), "{bad}");
        }
        let inside_media = media.join("sub");
        fs::create_dir_all(&inside_media).expect("sub");
        assert!(check_folder(inside_media.to_str().expect("u"), &rules).is_err());
        let chosen = check_folder(drive.to_str().expect("u"), &rules).expect("fine").expect("chosen");
        assert!(chosen.join(MARKER_NAME).is_file());
    }

    #[test]
    fn a_folder_without_its_marker_takes_no_backup() {
        let root = tempfile::tempdir().expect("root");
        let mut f = Folders::new(root.path().join("data"));
        assert!(f.store_ready().is_ok());
        f.store = Some(root.path().join("gone"));
        assert!(f.store_ready().is_err(), "a drive that isn't there");
        fs::create_dir_all(root.path().join("gone")).expect("make");
        assert!(f.store_ready().is_err(), "a mount point with nothing on it");
        fs::write(root.path().join("gone").join(MARKER_NAME), "x").expect("marker");
        assert!(f.store_ready().is_ok());
        assert_eq!(f.archive_dir(), root.path().join("gone"));
    }
}
