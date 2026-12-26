// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Choosing the data folder: where one may be set up, which can be moved from Settings, the README written in it, the
//! default place on each system, and the folders the server keeps beside it.

use std::path::{Path, PathBuf};

use crate::movedata::check_target;

/// Where the data folder's place came from: the configuration decides it.
pub use wms_config::DataFrom;

/// Whether the data folder can be moved from Settings, and if not, why: a folder set on the command line, in an
/// environment variable or in a config file is changed there.
pub fn movable(from: DataFrom) -> Result<(), &'static str> {
    match from {
        DataFrom::Pointer | DataFrom::Install | DataFrom::Default => Ok(()),
        DataFrom::Flag => Err(
            "The data folder is set with --data where the server is started (the service or a shortcut), so it's changed there.",
        ),
        DataFrom::Env => {
            Err("The data folder is set by the WITTY_DATA_DIR environment variable, so it's changed there.")
        }
        DataFrom::Config | DataFrom::Portable => {
            Err("The data folder is set in the config file, so it's changed there.")
        }
        DataFrom::Container => {
            Err("In a container the data folder is the /config volume: change it where the container is set up.")
        }
        DataFrom::Service => Err("This is the system service's data folder, which the package set up."),
    }
}

/// How this copy of the program was installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallKind {
    /// Built from source, or an archive that was unpacked: the folder is the person's own.
    Archive,
    /// A Mac app bundle.
    MacApp,
    /// An AppImage.
    AppImage,
    /// A Flatpak.
    Flatpak,
    /// A Snap.
    Snap,
    /// A deb package.
    Deb,
    /// An rpm package.
    Rpm,
    /// A FreeBSD package.
    FreeBsd,
}

/// Where setup offers a data folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// `WittyMediaServer` in the Documents folder.
    Documents,
    /// `data` in the install folder.
    Install,
}

/// One of the places setup offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// Which place.
    pub choice: Choice,
    /// The folder.
    pub path: PathBuf,
    /// It can be used.
    pub available: bool,
    /// Why not, in a sentence.
    pub why: String,
    /// It is the data folder now.
    pub current: bool,
}

/// What the places depend on.
pub struct Surroundings<'a> {
    /// The account's Documents folder, when it has one.
    pub documents: Option<PathBuf>,
    /// The folder the program is installed in.
    pub install_dir: PathBuf,
    /// How it was installed.
    pub kind: InstallKind,
    /// Whether this is a Mac.
    pub macos: bool,
    /// Whether the account can make files in a folder.
    pub writable: &'a dyn Fn(&Path) -> bool,
}

/// The places setup offers, besides one someone types: Documents, then the install folder. `data` is the folder now.
pub fn options(data: &Path, around: &Surroundings<'_>) -> Vec<Place> {
    vec![documents_place(data, around), install_place(data, around)]
}

fn documents_place(data: &Path, around: &Surroundings<'_>) -> Place {
    let Some(docs) = &around.documents else {
        return Place {
            choice: Choice::Documents,
            path: PathBuf::new(),
            available: false,
            why: "This account has no Documents folder.".into(),
            current: false,
        };
    };
    let path = docs.join("WittyMediaServer");
    judge(Choice::Documents, path, data, None)
}

fn install_place(data: &Path, around: &Surroundings<'_>) -> Place {
    let path = around.install_dir.join("data");
    let refusal = match around.kind {
        InstallKind::MacApp if around.macos => Some(
            "A Mac app can't keep files inside itself: changing what's in it breaks its signature, and the Mac would refuse to open it.",
        ),
        InstallKind::AppImage | InstallKind::Flatpak | InstallKind::Snap => {
            Some("This copy of WittyMediaServer is one read-only file, so nothing can be kept inside it.")
        }
        InstallKind::Deb | InstallKind::Rpm | InstallKind::FreeBsd => {
            Some("The system's package manager looks after the install folder, and nothing else belongs in it.")
        }
        _ => None,
    };
    let current = same(&path, data);
    if let Some(why) = refusal.filter(|_| !current) {
        return Place { choice: Choice::Install, path, available: false, why: why.into(), current };
    }
    if !current && !(around.writable)(&around.install_dir) {
        let why = format!(
            "This account can't make files in the install folder, {}. A program installed for everyone usually can't. Choose Documents or a folder of your own, or install WittyMediaServer for this account only.",
            around.install_dir.display()
        );
        return Place { choice: Choice::Install, path, available: false, why, current };
    }
    judge(Choice::Install, path, data, None)
}

fn judge(choice: Choice, path: PathBuf, data: &Path, _: Option<()>) -> Place {
    let current = same(&path, data);
    let why = if current { None } else { check_target(data, &path) };
    Place { choice, path, available: why.is_none(), why: why.unwrap_or_default(), current }
}

/// Whether two paths are one folder.
pub fn same(a: &Path, b: &Path) -> bool {
    if a.as_os_str().is_empty() || b.as_os_str().is_empty() {
        return false;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ if cfg!(any(windows, target_os = "macos")) => {
            a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
        }
        _ => a == b,
    }
}

/// A size as people say it: `700 KB`, `2.4 GB`.
pub fn size_words(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 { format!("{bytes} bytes") } else { format!("{value:.1} {}", UNITS[unit]) }
}

// ---------------------------------------------------------------- the README

/// Starts the README the server writes: one that starts otherwise is someone's own, and stays.
const README_FIRST: &str = "WittyMediaServer's data folder";

const README: &str = "WittyMediaServer's data folder
==============================

This folder holds WittyMediaServer's settings, database and everything it makes.
Stop the server before you copy, move or delete anything in it. To move the whole
folder, use Settings, Data folder: it copies, checks and switches.

Settings and library (back these up; Settings, Backup does it for you)
  server.db, -wal, -shm            your libraries, accounts, watch history and settings
  config.toml                      the port and folders, as you or Settings set them
  certs                            HTTPS certificates

Things you made or added (keep)
  branding, themes, bumpers, channel-logos, metadata, media-extras
  recordings                       recorded TV, when it's kept here
  backups                          backups the server made

Modules
  modules, module-data             modules you added, and what each one keeps
  module-data-before               what they kept before their last update
  library-storage                  the files of libraries your modules made (keep)

Logs and reports (safe to delete; useful when something goes wrong)
  logs, crash, diagnostics, run

Safe to delete while the server is stopped (made again when needed)
  cache                            artwork, subtitles, lyrics and lists, downloaded again
  transcode                        temporary video for players that need it converted
  module-cache, module-native, module-pictures, module-stores, module-tmp
  separator                        songs split for karaoke, which takes a while to redo

The server's own bookkeeping (leave alone)
  server.lock, tray.lock, instance.lock, instance.pid, instance.json, setup-code.txt,
  data-location.toml, statistics.json, low-drives.json, weekly-letter, running,
  module-events, *-request.json, *-result.json, moved-from.json,
  update-withdrawn.json, restore-staged, before-reset-*
";

/// Puts the README in the data folder, or brings the server's own up to date. One someone wrote themselves stays.
pub fn write_readme(data: &Path) -> std::io::Result<()> {
    let path = data.join("README.txt");
    let text = if cfg!(windows) { README.replace('\n', "\r\n") } else { README.to_owned() };
    if let Ok(existing) = std::fs::read_to_string(&path)
        && (!existing.starts_with(README_FIRST) || existing == text)
    {
        return Ok(());
    }
    std::fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movable_sources() {
        for from in [DataFrom::Pointer, DataFrom::Install, DataFrom::Default] {
            assert!(movable(from).is_ok());
        }
        for from in [
            DataFrom::Flag,
            DataFrom::Env,
            DataFrom::Config,
            DataFrom::Portable,
            DataFrom::Container,
            DataFrom::Service,
        ] {
            assert!(movable(from).is_err(), "{from:?}");
        }
        assert!(movable(DataFrom::Env).unwrap_err().contains("WITTY_DATA_DIR"));
    }

    fn around<'a>(
        docs: Option<PathBuf>,
        install: &Path,
        kind: InstallKind,
        macos: bool,
        writable: &'a dyn Fn(&Path) -> bool,
    ) -> Surroundings<'a> {
        Surroundings { documents: docs, install_dir: install.to_owned(), kind, macos, writable }
    }

    #[test]
    fn where_a_data_folder_may_be_set_up() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data-now");
        std::fs::create_dir_all(&data).unwrap();
        let docs = root.path().join("Documents");
        std::fs::create_dir_all(&docs).unwrap();
        let install = root.path().join("program");
        std::fs::create_dir_all(&install).unwrap();
        let yes = |_: &Path| true;
        let no = |_: &Path| false;
        let place = |a: &Surroundings<'_>, c: Choice| options(&data, a).into_iter().find(|p| p.choice == c).unwrap();
        let a = around(Some(docs.clone()), &install, InstallKind::Archive, false, &yes);
        assert!(place(&a, Choice::Documents).available);
        assert_eq!(place(&a, Choice::Documents).path, docs.join("WittyMediaServer"));
        assert!(place(&a, Choice::Install).available);
        // No Documents folder.
        let a = around(None, &install, InstallKind::Archive, false, &yes);
        assert!(place(&a, Choice::Documents).why.contains("no Documents"));
        // Refused install places.
        for (kind, macos, words) in [
            (InstallKind::MacApp, true, "signature"),
            (InstallKind::AppImage, false, "read-only"),
            (InstallKind::Flatpak, false, "read-only"),
            (InstallKind::Snap, false, "read-only"),
            (InstallKind::Deb, false, "package manager"),
            (InstallKind::Rpm, false, "package manager"),
            (InstallKind::FreeBsd, false, "package manager"),
        ] {
            let a = around(Some(docs.clone()), &install, kind, macos, &yes);
            let p = place(&a, Choice::Install);
            assert!(!p.available && p.why.contains(words), "{kind:?}: {}", p.why);
        }
        // An install folder the account can't write to.
        let a = around(Some(docs.clone()), &install, InstallKind::Archive, false, &no);
        assert!(place(&a, Choice::Install).why.contains("can't make files"));
        // The current place is always available, and a place with something in it isn't.
        let a = around(Some(docs.clone()), &install, InstallKind::Archive, false, &yes);
        let current = install.join("data");
        std::fs::create_dir_all(&current).unwrap();
        let places = options(&current, &a);
        assert!(places[1].current && places[1].available);
        std::fs::create_dir_all(docs.join("WittyMediaServer")).unwrap();
        std::fs::write(docs.join("WittyMediaServer/x"), "").unwrap();
        assert!(places[0].available);
        assert!(!options(&current, &a)[0].available);
    }

    #[test]
    fn the_readme_is_written_and_kept_current_but_not_over_someones_own() {
        let dir = tempfile::tempdir().unwrap();
        write_readme(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join("README.txt")).unwrap();
        for part in
            ["server.db", "certs", "backups", "modules", "crash", "cache", "transcode", "separator", "instance.lock"]
        {
            assert!(text.contains(part), "{part}");
        }
        std::fs::write(dir.path().join("README.txt"), format!("{README_FIRST}\nold version")).unwrap();
        write_readme(dir.path()).unwrap();
        assert!(std::fs::read_to_string(dir.path().join("README.txt")).unwrap().contains("Settings and library"));
        std::fs::write(dir.path().join("README.txt"), "my own notes").unwrap();
        write_readme(dir.path()).unwrap();
        assert_eq!(std::fs::read_to_string(dir.path().join("README.txt")).unwrap(), "my own notes");
    }

    #[test]
    fn sizes_in_words() {
        assert_eq!(size_words(500), "500 bytes");
        assert_eq!(size_words(2048), "2.0 KB");
        assert_eq!(size_words(3 << 30), "3.0 GB");
    }
}
