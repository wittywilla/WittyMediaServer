// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `findLibrary`: where a shared library that a module's `libraries` permission lists is installed on this machine.
//! Only the system's own library folders are looked in, and the module never gives a path.

use std::path::{Path, PathBuf};

use witty_api::{Problem, host::FoundLibrary};

use crate::{Inner, host::Call, native::apart};

/// The folders this system keeps its libraries in, the ones for this processor first.
fn folders() -> Vec<PathBuf> {
    if cfg!(windows) {
        let system = std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32"));
        let path = std::env::var_os("PATH").unwrap_or_default();
        return system.into_iter().chain(std::env::split_paths(&path)).filter(|p| p.is_absolute()).collect();
    }
    if cfg!(target_os = "macos") {
        return ["/opt/homebrew/lib", "/usr/local/lib", "/usr/lib"].map(PathBuf::from).into();
    }
    let arch = std::env::consts::ARCH;
    let several = [format!("/usr/lib/{arch}-linux-gnu"), format!("/lib/{arch}-linux-gnu")];
    several
        .into_iter()
        .chain(["/usr/lib64", "/lib64", "/usr/lib", "/lib"].map(String::from))
        .map(PathBuf::from)
        .collect()
}

/// The version in a library's file name, when it is the library `name` as `system` writes it: `lib<name>.so.2`,
/// `lib<name>.2.dylib`, `<name>-2.dll` or `<name>.dll` (which counts as the oldest).
fn version_of(file: &str, name: &str, system: &str) -> Option<u32> {
    let bare = name.strip_prefix("lib").filter(|n| !n.is_empty()).unwrap_or(name);
    let number = |v: &str| v.parse().ok();
    match system {
        "windows" => {
            let stem = file.to_ascii_lowercase();
            let stem = stem.strip_suffix(".dll")?;
            let rest = stem.strip_prefix(&name.to_ascii_lowercase())?;
            if rest.is_empty() { Some(0) } else { number(rest.strip_prefix('-')?) }
        }
        "macos" => number(file.strip_prefix("lib")?.strip_prefix(bare)?.strip_prefix('.')?.strip_suffix(".dylib")?),
        _ => number(file.strip_prefix("lib")?.strip_prefix(bare)?.strip_prefix(".so.")?),
    }
}

/// Whether a library is for this process's word size: a 64-bit Linux keeps 32-bit libraries too, some of them in the
/// same folders. What isn't told that way counts as fitting.
fn fits(file: &Path) -> bool {
    if !cfg!(target_os = "linux") {
        return true;
    }
    let mut head = [0; 5];
    let read = std::fs::File::open(file).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head));
    let want = if cfg!(target_pointer_width = "64") { 2 } else { 1 };
    read.is_ok() && head.starts_with(b"\x7fELF") && head[4] == want
}

/// The newest version of a library in the first of these folders that has it.
fn find(name: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    folders.iter().find_map(|folder| {
        let files = std::fs::read_dir(folder).ok()?.flatten().filter_map(|f| {
            let version = version_of(f.file_name().to_str()?, name, std::env::consts::OS)?;
            Some((version, f.path()))
        });
        files.filter(|(_, p)| p.is_file() && fits(p)).max().map(|(_, p)| p)
    })
}

impl Inner {
    /// `findLibrary`.
    pub(crate) async fn find_library(&self, c: &Call, name: String) -> Result<FoundLibrary, Problem> {
        let m = self.module_of(c)?;
        let listed = m.manifest.permission("libraries").is_some_and(|p| p.libraries.contains(&name));
        if !listed || !c.capabilities.iter().any(|x| x == "libraries") {
            let why = format!("{name} isn't a library the module lists, or it was refused");
            return Err(Problem::new(403, "WM2003", "Capability not granted", why));
        }
        let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || "+-_.".contains(c));
        let asked = name.clone();
        let found = apart(move || if plain { find(&asked, &folders()) } else { None }).await?;
        let path = found.ok_or_else(|| {
            Problem::new(404, "WM4024", "Library not installed", format!("{name} isn't installed on this machine"))
        })?;
        Ok(FoundLibrary { path: path.to_string_lossy().into_owned() })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_library_is_known_by_its_versioned_name_on_each_system() {
        for (system, file, name, want) in [
            ("linux", "libsample.so.2", "libsample", Some(2)),
            ("linux", "libsample.so.2", "sample", Some(2)),
            ("linux", "libsample.so", "libsample", None),
            ("linux", "libsample.so.2.4.1", "libsample", None),
            ("linux", "libsamples.so.2", "libsample", None),
            ("macos", "libsample.3.dylib", "libsample", Some(3)),
            ("macos", "libsample.dylib", "libsample", None),
            ("windows", "libsample-2.dll", "libsample", Some(2)),
            ("windows", "Sample.DLL", "sample", Some(0)),
            ("windows", "sample-extra.dll", "sample", None),
        ] {
            assert_eq!(version_of(file, name, system), want, "{system} {file}");
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn the_newest_that_fits_this_process_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let word = if cfg!(target_pointer_width = "64") { 2 } else { 1 };
        let put = |name: &str, class: u8| {
            std::fs::write(dir.path().join(name), [0x7f, b'E', b'L', b'F', class, 0]).unwrap();
        };
        put("libsample.so.2", word);
        put("libsample.so.10", word);
        put("libsample.so.11", 3 - word);
        std::fs::write(dir.path().join("libsample.so.12"), "not a library").unwrap();
        let folders = [dir.path().join("none"), dir.path().to_owned()];
        assert_eq!(find("libsample", &folders), Some(dir.path().join("libsample.so.10")));
        assert_eq!(find("libother", &folders), None);
    }
}
