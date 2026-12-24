// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a start names that only the server can find: the file of an item, when the module may read it for whom it
//! calls, and a native file that was accepted. Neither is given when a link inside a library leads to it.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Weak},
};

use witty_api::Problem;

use super::Find;
use crate::{Inner, Running, host::Call, native::apart};

pub(super) fn refused(why: impl Into<String>) -> Problem {
    Problem::new(403, "WM4067", "A room can't have that file", why).fix(
        "Name a file in the module's data or package, a file of an item it may read, or a native file verifyNative accepted.",
    )
}

/// Finds files for one call of a module.
pub struct Finder {
    inner: Weak<Inner>,
    call: Call,
    running: Arc<Running>,
}

impl std::fmt::Debug for Finder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Finder").field("module", &self.call.module).finish_non_exhaustive()
    }
}

impl Finder {
    pub(super) fn new(inner: Weak<Inner>, c: &Call, running: Arc<Running>) -> Finder {
        Finder { inner, call: Call::of(c.claims.clone(), c.came()), running }
    }

    fn may(&self, capability: &str) -> bool {
        self.call.capabilities.iter().any(|c| c == capability)
    }
}

impl Find for Finder {
    async fn item(&self, item: &str, file: i64) -> Result<PathBuf, Problem> {
        if !self.may("media.read") {
            return Err(refused("the module may not read the library's files"));
        }
        let inner = self.inner.upgrade().ok_or_else(|| super::off(&self.call.module))?;
        let none = || refused(format!("there is no file {file} of the item {item:?}"));
        // As for the module's own reads: what whoever it calls for may not see isn't there.
        let found = inner.found(&self.call, item).await.map_err(|p| if p.status == 404 { none() } else { p })?;
        let at = found.item.files.iter().position(|f| f.index == file).ok_or_else(none)?;
        let place = found.places.get(at).ok_or_else(none)?.clone();
        if place.offset > 0 {
            // The room would get the whole image.
            return Err(refused("that file is inside a disc image"));
        }
        let folders = inner.opened_libraries(&self.call.module, &self.running.manifest).await?;
        let direct = apart(move || direct(&place.path, &folders)).await?;
        direct.ok_or_else(|| refused("the item's file isn't in a library the module is for, or is behind a link"))
    }

    async fn native(&self, name: &str) -> Result<(PathBuf, [u8; 32]), Problem> {
        let native = self.running.native.clone().filter(|_| self.may("native.run"));
        let native = native.ok_or_else(|| refused("the module has no native files it may run"))?;
        let asked = name.to_owned();
        let found = apart(move || native.accepted(&asked)).await?;
        found.ok_or_else(|| refused(format!("verifyNative accepted no {name:?} for this system")))
    }
}

/// The real path of a file in one of these folders, when no link inside the folder leads to it.
fn direct(file: &Path, folders: &[PathBuf]) -> Option<PathBuf> {
    let real = dunce::canonicalize(file).ok()?;
    let root = folders.iter().filter(|f| real.starts_with(f)).max_by_key(|f| f.components().count())?;
    let inside = real.strip_prefix(root).ok()?;
    (!inside.as_os_str().is_empty() && file.ends_with(inside)).then_some(real)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::direct;

    #[test]
    fn an_items_file_is_in_a_folder_the_module_may_read() {
        let dir = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(dir.path()).unwrap();
        for folder in ["books/a", "films"] {
            std::fs::create_dir_all(base.join(folder)).unwrap();
        }
        for file in ["books/a/one", "films/two"] {
            std::fs::write(base.join(file), "x").unwrap();
        }
        let may = [base.join("books")];
        let one = base.join("books").join("a").join("one");
        assert_eq!(direct(&one, &may), Some(one.clone()));
        for not in ["films/two", "books/a/gone", "books"] {
            assert_eq!(direct(&base.join(not), &may), None, "{not}");
        }
        assert_eq!(direct(&one, &[]), None);
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(base.join("films/two"), base.join("books/out")).unwrap();
            symlink(&one, base.join("books/in")).unwrap();
            for link in ["books/out", "books/in"] {
                assert_eq!(direct(&base.join(link), &may), None, "{link}");
            }
        }
    }
}
