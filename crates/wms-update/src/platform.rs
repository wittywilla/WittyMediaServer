// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What only one system needs after an update.

use std::path::Path;

/// Updates the version shown in Installed apps when this copy was installed by the Windows setup. The registry is
/// read and written with the system's own `reg.exe`, which keeps this crate free of unsafe code.
#[cfg(windows)]
pub(crate) fn note_installed(dir: &Path, version: &str) {
    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\WittyMediaServer";
    let Ok(out) = std::process::Command::new("reg").args(["query", KEY, "/v", "InstallLocation"]).output() else {
        return;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let Some(location) = text.lines().find_map(|l| l.split_once("REG_SZ").map(|(_, v)| v.trim().to_owned())) else {
        return;
    };
    if crate::paths::real_path(Path::new(&location)) == crate::paths::real_path(dir) {
        let _ =
            std::process::Command::new("reg").args(["add", KEY, "/v", "DisplayVersion", "/d", version, "/f"]).output();
    }
}

/// Nothing to note: only Windows keeps a version in a registry.
#[cfg(not(windows))]
pub(crate) fn note_installed(_dir: &Path, _version: &str) {}
