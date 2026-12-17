// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What every system's plan needs: program folders, other people's homes.

use std::path::{Path, PathBuf};

use super::{Env, Group, Plan, data::plan_data_folder, empty_folder_item, exists, file_item, inside, is_dir};
use crate::layout::MARKER;

/// What a program folder holds, and what goes from it. A data folder someone keeps there is the data question's, and
/// anything else isn't ours.
fn program_entry(name: &str) -> bool {
    let lower = name.to_lowercase();
    matches!(
        lower.as_str(),
        "bin"
            | "modules"
            | "docs"
            | "share"
            | ".update"
            | "package-info.json"
            | "install.sh"
            | "readme.txt"
            | "wittymediaserver.exe"
            | "wittymediaserver"
            | "uninstall wittymediaserver.exe"
            | "wittymediaserver-uninstall"
            | "wittymediaserver-uninstall.exe"
    ) || lower.ends_with(".old")
}

/// Never a folder we can't vouch for, even with the right name.
fn looks_like_program_folder(dir: &Path) -> bool {
    exists(&dir.join(MARKER))
}

/// Adds what's ours in a folder holding the program. A portable copy keeps its data here too.
pub(crate) fn plan_program_folder(e: &Env, pl: &mut Plan, dir: &Path, admin: bool) {
    if !is_dir(dir) || !looks_like_program_folder(dir) || !pl.first(dir) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut names: Vec<_> = entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for name in names {
        let p = dir.join(&name);
        if name.eq_ignore_ascii_case("data") {
            plan_data_folder(e, pl, &p, true, admin);
        } else if program_entry(&name) {
            pl.add(file_item("program file", &p, Group::Program, admin));
        } else {
            pl.keep(p.to_string_lossy(), "it wasn't made by WittyMediaServer");
        }
    }
    pl.add(empty_folder_item(dir, Group::Program, admin));
}

/// The people on this machine whose settings can be cleared: the one running this, the one behind sudo, and when
/// root, everyone under the home base.
pub(crate) fn homes(e: &Env, base: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut add = |h: PathBuf| {
        if !h.as_os_str().is_empty() && !out.contains(&h) {
            out.push(h);
        }
    };
    add(e.home.clone());
    if !e.is_admin {
        return out;
    }
    let sudo = e.var("SUDO_USER");
    if !sudo.is_empty() && sudo != "root" {
        add(base.join(sudo));
    }
    let mut names: Vec<PathBuf> =
        std::fs::read_dir(base).into_iter().flatten().flatten().map(|d| d.path()).filter(|p| p.is_dir()).collect();
    names.sort();
    for n in names {
        add(n);
    }
    out
}

/// Says a path in someone else's folder is really in it. They can make anything there a link, so as an administrator
/// nothing is cleared by following what they left: their link to /var would take /var/cache with it. A path that
/// isn't there can't be followed anywhere.
pub(crate) fn stays_in_home(home: &Path, p: &Path) -> bool {
    let Ok(real_home) = std::fs::canonicalize(home) else { return false };
    match std::fs::canonicalize(p) {
        Ok(real) => inside(&real, &real_home),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if std::fs::symlink_metadata(p).is_ok() {
                return false; // a link to nothing, that could lead anywhere by the time it's used
            }
            match p.parent() {
                Some(parent) if parent != p && !parent.as_os_str().is_empty() => stays_in_home(home, parent),
                _ => true,
            }
        }
        Err(_) => false,
    }
}
