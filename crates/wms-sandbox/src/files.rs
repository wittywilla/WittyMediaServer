// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Whether the files a module is installed with are still those its publisher signed. It is asked before each start of
//! one of its programs, and reads every file once, in small pieces.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

/// The list of every file's digest, in an installed package.
pub const DIGESTS: &str = "META-INF/DIGESTS";
/// The publisher's signature of that list.
pub const SIGNATURE: &str = "META-INF/SIGNATURE";

/// The files that are checked before a program starts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Files {
    /// The installed package.
    pub package: PathBuf,
    /// The digest of its list of files, whose signature was checked.
    pub list: String,
    /// The native files the module downloaded, when it may run any.
    pub native: Option<NativeFiles>,
}

/// The native files of a module.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeFiles {
    /// The list of them, a file of the package.
    pub list: PathBuf,
    /// Where they are kept.
    pub folder: PathBuf,
}

/// Why files didn't pass.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unfit {
    /// They aren't what was signed.
    #[error("{0}")]
    Damaged(String),
    /// They couldn't be read, which says nothing about them.
    #[error("{0}")]
    Unread(String),
}

/// What is read of an entry of a list of native files.
#[derive(Deserialize)]
struct Entry {
    name: String,
    sha256: String,
    os: String,
    arch: String,
}

fn damaged(name: &str, why: &str) -> Unfit {
    Unfit::Damaged(format!("{name} {why}"))
}

fn unread(name: &str, e: &std::io::Error) -> Unfit {
    if e.kind() == std::io::ErrorKind::NotFound {
        return damaged(name, "is missing");
    }
    Unfit::Unread(format!("{name} can't be read: {e}"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The digest of a list of files, as [`Files::list`] holds it.
pub fn digest(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn digest_of(path: &Path) -> std::io::Result<String> {
    let (mut file, mut hash, mut piece) = (File::open(path)?, Sha256::new(), vec![0; 256 << 10]);
    loop {
        let n = file.read(&mut piece)?;
        if n == 0 {
            return Ok(hex(&hash.finalize()));
        }
        hash.update(&piece[..n]);
    }
}

/// What the system's own file managers leave in a folder somebody looked at.
fn left_behind(name: &str) -> bool {
    [".DS_Store", "Thumbs.db", "desktop.ini"].contains(&name) || name.starts_with("._")
}

/// The files below a folder, with forward slashes. Anything that is neither a file nor a folder isn't as it was
/// installed.
fn walk(folder: &Path, under: &str, found: &mut Vec<String>) -> Result<(), Unfit> {
    let here = if under.is_empty() { "the module's folder" } else { under };
    for entry in std::fs::read_dir(folder).map_err(|e| unread(here, &e))? {
        let entry = entry.map_err(|e| unread(here, &e))?;
        let name = entry.file_name();
        let name = name.to_str().ok_or_else(|| damaged(&name.to_string_lossy(), "doesn't belong there"))?;
        let path = if under.is_empty() { name.to_owned() } else { format!("{under}/{name}") };
        // The kind of the entry itself: a link is never followed.
        let kind = entry.file_type().map_err(|e| unread(&path, &e))?;
        if kind.is_dir() {
            walk(&entry.path(), &path, found)?;
        } else if !kind.is_file() {
            return Err(damaged(&path, "isn't a plain file"));
        } else {
            found.push(path);
        }
    }
    Ok(())
}

impl Files {
    /// Checks every file against what was signed.
    pub fn check(&self) -> Result<(), Unfit> {
        let list = std::fs::read(self.package.join(DIGESTS)).map_err(|e| unread(DIGESTS, &e))?;
        if digest(&list) != self.list {
            return Err(damaged(DIGESTS, "isn't the list its publisher signed"));
        }
        let list = String::from_utf8(list).map_err(|_| damaged(DIGESTS, "isn't text"))?;
        let mut listed: BTreeMap<&str, &str> =
            list.lines().filter_map(|l| l.split_once("  ").map(|(digest, name)| (name, digest))).collect();
        let mut there = Vec::new();
        walk(&self.package, "", &mut there)?;
        for name in there.iter().filter(|n| ![DIGESTS, SIGNATURE].contains(&n.as_str())) {
            let Some(want) = listed.remove(name.as_str()) else {
                if left_behind(name.rsplit('/').next().unwrap_or(name)) {
                    continue;
                }
                return Err(damaged(name, "doesn't belong there"));
            };
            if !digest_of(&self.package.join(name)).map_err(|e| unread(name, &e))?.eq_ignore_ascii_case(want) {
                return Err(damaged(name, "was changed"));
            }
        }
        if let Some(name) = listed.keys().next() {
            return Err(damaged(name, "is missing"));
        }
        self.native.as_ref().map_or(Ok(()), NativeFiles::check)
    }

    /// How many bytes a check reads, about: what says how long it may take.
    pub fn size(&self) -> u64 {
        let mut there = Vec::new();
        // What can't be read is said by the check.
        let _ = walk(&self.package, "", &mut there);
        let native = self.native.iter().flat_map(|n| std::fs::read_dir(&n.folder)).flatten().flatten();
        let paths = there.into_iter().map(|n| self.package.join(n)).chain(native.map(|e| e.path()));
        paths.filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum()
    }
}

impl NativeFiles {
    /// The files kept that aren't what the package lists for this computer, by path, and what is wrong with each.
    pub fn wrong(&self) -> Result<Vec<(PathBuf, Unfit)>, Unfit> {
        let text = std::fs::read(&self.list).map_err(|e| unread("the list of native files", &e))?;
        let all: Vec<Entry> = serde_json::from_slice(&text)
            .map_err(|e| damaged("the list of native files", &format!("is wrong: {e}")))?;
        let here = |e: &&Entry| e.os == std::env::consts::OS && e.arch == std::env::consts::ARCH;
        let listed: BTreeMap<&str, &str> =
            all.iter().filter(here).map(|e| (e.name.as_str(), e.sha256.as_str())).collect();
        let mut wrong = Vec::new();
        let entries = match std::fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            // Nothing was downloaded yet.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(wrong),
            Err(e) => return Err(unread("the folder of native files", &e)),
        };
        for entry in entries {
            let entry = entry.map_err(|e| unread("the folder of native files", &e))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            // One on its way in: it can't be run before it was checked, and gets its name then.
            if name.starts_with('.') || left_behind(&name) {
                continue;
            }
            let plain = entry.file_type().map_err(|e| unread(&name, &e))?.is_file();
            let why = match listed.get(name.as_str()).filter(|_| plain) {
                None => damaged(&name, "doesn't belong there"),
                Some(want) => match digest_of(&entry.path()) {
                    Ok(is) if is.eq_ignore_ascii_case(want) => continue,
                    Ok(_) => damaged(&name, "was changed"),
                    Err(e) => return Err(unread(&name, &e)),
                },
            };
            wrong.push((entry.path(), why));
        }
        Ok(wrong)
    }

    fn check(&self) -> Result<(), Unfit> {
        self.wrong()?.into_iter().next().map_or(Ok(()), |(_, why)| Err(why))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    struct Package(tempfile::TempDir);

    impl Package {
        fn new() -> (Self, Files) {
            let dir = tempfile::tempdir().unwrap();
            let package = dir.path().join("package");
            let native = json(&[("engine", b"runs", std::env::consts::OS), ("other", b"elsewhere", "another")]);
            let files = [("bin/main", &b"program"[..]), ("web/app.js", b"page"), ("native.json", native.as_bytes())];
            let mut list = String::new();
            for (name, bytes) in files {
                std::fs::create_dir_all(package.join(name).parent().unwrap()).unwrap();
                std::fs::write(package.join(name), bytes).unwrap();
                list += &format!("{}  {name}\n", digest(bytes));
            }
            std::fs::create_dir(package.join("META-INF")).unwrap();
            std::fs::write(package.join(DIGESTS), &list).unwrap();
            std::fs::write(package.join(SIGNATURE), "by someone").unwrap();
            let folder = dir.path().join("native");
            std::fs::create_dir(&folder).unwrap();
            std::fs::write(folder.join("engine"), "runs").unwrap();
            let native = NativeFiles { list: package.join("native.json"), folder };
            let files = Files { package, list: digest(list.as_bytes()), native: Some(native) };
            (Self(dir), files)
        }

        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.0.path().join(name), text).unwrap();
        }
    }

    fn json(entries: &[(&str, &[u8], &str)]) -> String {
        let one = |(name, bytes, os): &(&str, &[u8], &str)| serde_json::json!({"name": name, "sha256": digest(bytes), "os": os, "arch": std::env::consts::ARCH});
        serde_json::Value::from(entries.iter().map(one).collect::<Vec<_>>()).to_string()
    }

    fn why(f: &Files) -> String {
        match f.check() {
            Err(Unfit::Damaged(why)) => why,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn files_as_they_were_signed_pass() {
        let (p, files) = Package::new();
        assert_eq!(files.check(), Ok(()));
        assert!(files.size() > 0);
        p.write("package/.DS_Store", "left by the system");
        p.write("native/.part-x", "on its way");
        assert_eq!(files.check(), Ok(()));
    }

    #[test]
    fn a_change_of_the_same_size_is_found() {
        let (p, files) = Package::new();
        p.write("package/bin/main", "prograM");
        assert_eq!(why(&files), "bin/main was changed");
    }

    #[test]
    fn what_is_missing_or_added_is_found() {
        let (p, files) = Package::new();
        std::fs::remove_file(p.0.path().join("package/web/app.js")).unwrap();
        assert_eq!(why(&files), "web/app.js is missing");
        let (p, files) = Package::new();
        p.write("package/bin/more", "x");
        assert_eq!(why(&files), "bin/more doesn't belong there");
    }

    #[test]
    fn a_list_that_isnt_the_signed_one_is_found() {
        let (p, files) = Package::new();
        p.write("package/bin/main", "another");
        p.write(&format!("package/{DIGESTS}"), &format!("{}  bin/main\n", digest(b"another")));
        assert!(why(&files).contains("signed"));
    }

    #[test]
    fn native_files_are_checked_too() {
        let (p, files) = Package::new();
        p.write("native/engine", "ruNs");
        assert_eq!(why(&files), "engine was changed");
        let (p, files) = Package::new();
        p.write("native/other", "elsewhere");
        assert_eq!(why(&files), "other doesn't belong there", "it is for another system");
        assert_eq!(files.native.unwrap().wrong().unwrap().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_never_followed() {
        let (p, files) = Package::new();
        let main = p.0.path().join("package/bin/main");
        std::fs::rename(&main, p.0.path().join("main")).unwrap();
        std::os::unix::fs::symlink(p.0.path().join("main"), &main).unwrap();
        assert_eq!(why(&files), "bin/main isn't a plain file");
    }
}
