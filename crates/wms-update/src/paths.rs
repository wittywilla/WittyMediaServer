// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Path rules shared by unpacking, swapping and cleaning up.

use std::path::{Component, Path, PathBuf};

/// The folder inside the program folder where an update is downloaded and unpacked (on the same drive, so files move
/// instantly).
pub const STAGE_DIR: &str = ".update";

/// The file that records the replaced files to remove on the next start.
pub const OLD_LIST: &str = "old-files.txt";

/// Files a package must never bring into the program folder: the data folder holds the library, accounts and
/// progress of a copy run in place, and `config.toml` is its owner's configuration.
pub fn skip_path(rel: &str) -> bool {
    let rel = rel.replace('\\', "/");
    let top = rel.split('/').next().unwrap_or("");
    top.eq_ignore_ascii_case("data")
        || top.eq_ignore_ascii_case(STAGE_DIR)
        || rel.eq_ignore_ascii_case("config.toml")
        || rel.to_ascii_lowercase().ends_with(".old")
}

/// Whether a relative path stays inside the folder it is joined to: no root, no `..`, nothing empty.
pub fn is_local(path: &Path) -> bool {
    let mut any = false;
    for part in path.components() {
        match part {
            Component::Normal(_) => any = true,
            Component::CurDir => {}
            _ => return false,
        }
    }
    any
}

fn fold(path: &Path) -> PathBuf {
    let clean: PathBuf = path.components().filter(|c| !matches!(c, Component::CurDir)).collect();
    if cfg!(any(windows, target_os = "macos")) {
        // Case-insensitive file systems: DATA/x is data/x.
        PathBuf::from(clean.to_string_lossy().to_lowercase())
    } else {
        clean
    }
}

/// Whether `path` is `dir` or inside it.
pub fn within(path: &Path, dir: &Path) -> bool {
    if dir.as_os_str().is_empty() {
        return false;
    }
    fold(path).starts_with(fold(dir))
}

/// Resolves links and relative parts so paths can be compared. A path that does not exist is only made absolute.
pub fn real_path(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    std::fs::canonicalize(&absolute).unwrap_or(absolute)
}

/// Whether a path is a plain file.
pub fn file_exists(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skipped_paths_are_the_data_the_stage_and_the_config() {
        for rel in ["data", "data/x.db", "DATA/x", ".update/work", "config.toml", "bin/a.old", "x.OLD"] {
            assert!(skip_path(rel), "{rel}");
        }
        for rel in ["bin/wittymediaserver", "database/x", "docs/config.toml.txt", "modules/a"] {
            assert!(!skip_path(rel), "{rel}");
        }
    }

    #[test]
    fn local_paths_never_climb_out() {
        assert!(is_local(Path::new("a/b")) && is_local(Path::new("./a")));
        for bad in ["", "..", "../a", "a/../../b", "/etc"] {
            assert!(!is_local(Path::new(bad)), "{bad}");
        }
    }

    #[test]
    fn within_means_the_folder_or_something_in_it() {
        assert!(within(Path::new("/a/b/c"), Path::new("/a/b")));
        assert!(within(Path::new("/a/b"), Path::new("/a/b")));
        assert!(!within(Path::new("/a/bc"), Path::new("/a/b")));
        assert!(!within(Path::new("/a"), Path::new("/a/b")));
        assert!(!within(Path::new("/a"), Path::new("")));
    }
}
