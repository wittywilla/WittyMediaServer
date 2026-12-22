// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What moving the data folder depends on: where it is, who decided that, and how the program was installed. Also the
//! paths an administrator may name from another device.

use std::path::{Path, PathBuf};

use wms_config::{Config, DataFrom, Environment};
use wms_instance::datahome::{self, InstallKind, Surroundings};

/// Where the server keeps its data, for moving it from Settings.
#[derive(Debug, Clone)]
pub struct DataPlace {
    /// The data folder.
    pub data: PathBuf,
    /// What decided it.
    pub from: DataFrom,
    /// Folders set outside it, which a move leaves alone.
    pub apart: Vec<PathBuf>,
    /// Whether there's a desktop, where setup can ask for the folder.
    pub desktop: bool,
    /// The folder the program is installed in.
    pub install_dir: PathBuf,
    /// How it was installed.
    pub kind: InstallKind,
    /// The computer, for the Documents folder and the file that points at the data.
    pub environment: Environment,
    /// The server's settings file, whether it's there or not.
    pub settings_file: PathBuf,
}

impl DataPlace {
    /// The place this server runs with.
    pub fn new(config: &Config) -> DataPlace {
        use wms_update::layout::{Kind, Package};
        let package = Package::current();
        let folders = [&config.cache_dir, &config.metadata_dir, &config.transcode_dir, &config.log_dir];
        DataPlace {
            data: config.data_dir.clone(),
            from: config.data_from,
            apart: folders.into_iter().filter(|d| !d.starts_with(&config.data_dir)).cloned().collect(),
            desktop: config.started.desktop && !config.started.supervised && !config.started.docker,
            install_dir: package.root,
            kind: match package.kind {
                Kind::Source | Kind::Archive | Kind::Msi => InstallKind::Archive,
                Kind::Pkg => InstallKind::MacApp,
                Kind::AppImage => InstallKind::AppImage,
                Kind::Flatpak => InstallKind::Flatpak,
                Kind::Snap => InstallKind::Snap,
                Kind::Deb => InstallKind::Deb,
                Kind::Rpm => InstallKind::Rpm,
                Kind::FreeBsdPkg => InstallKind::FreeBsd,
            },
            environment: Environment::current(),
            settings_file: config.file.clone(),
        }
    }

    /// The places setup offers.
    pub(crate) fn options(&self) -> Vec<datahome::Place> {
        let around = Surroundings {
            documents: wms_config::documents_dir(&self.environment),
            install_dir: self.install_dir.clone(),
            kind: self.kind,
            macos: cfg!(target_os = "macos"),
            writable: &writable,
        };
        datahome::options(&self.data, &around)
    }
}

/// Whether the server's account can make files in `dir`. Trying is the only answer that holds on every system.
fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".wms-write-{}", std::process::id()));
    let made = std::fs::File::create_new(&probe).is_ok();
    if made {
        let _ = std::fs::remove_file(&probe);
    }
    made
}

/// Whether Windows takes `path` to another machine or a device: `\\host\share`, `//host/share`, `\\?\UNC\…`, `\\.\pipe\…`
/// and the `\??\` spelling of the same. Opening one signs in there with the server's own account, so an administrator
/// may name one only at the server's own computer, or when the config file allows it.
pub(crate) fn other_machine(path: &str) -> bool {
    let path = path.trim().replace('\\', "/");
    path.starts_with("//") || path.starts_with("/??/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_on_another_machine() {
        for p in
            [r"\\host\share", "//host/share", r"\/host/share", r"\\?\UNC\host\share", r"\\.\pipe\x", r" \??\UNC\h\s"]
        {
            assert!(other_machine(p), "{p}");
        }
        for p in [r"C:\Media", "/srv/media", "/srv//media", ""] {
            assert!(!other_machine(p), "{p}");
        }
    }
}
