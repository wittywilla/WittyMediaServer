// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an installed WittyMediaServer looks like, and how it was installed.
//!
//! A package has one folder a person looks in, the root. The server and its helpers sit in `bin` beside it:
//!
//! ```text
//! <root>/WittyMediaServer(.exe)         the app, with the tray or menu-bar icon
//! <root>/package-info.json              how this copy was installed
//! <root>/bin/wittymediaserver(.exe)     the server and its command line
//! ```
//!
//! On a Mac the same parts sit where Apple wants them, inside `WittyMediaServer.app/Contents`. A program built from
//! source has no `package-info.json`: its root and its bin are simply the folder it is in.

use std::path::{Path, PathBuf};

/// What a person opens: the tray or menu-bar app.
pub const DESKTOP_APP: &str = "WittyMediaServer";
/// The server and its command line.
pub const SERVER_COMMAND: &str = "wittymediaserver";
/// The file that says a folder is an installed package.
pub const MARKER: &str = "package-info.json";

/// How a copy was installed. The kind decides who may replace its files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Built from source.
    Source,
    /// A `.zip` or `.tar.gz` someone unpacked.
    Archive,
    /// The Windows installer.
    Msi,
    /// Debian, Ubuntu and relatives.
    Deb,
    /// Fedora, RHEL, openSUSE and relatives.
    Rpm,
    /// The macOS installer.
    Pkg,
    /// FreeBSD's pkg.
    FreeBsdPkg,
    /// An AppImage someone downloaded and runs. One read-only file: nothing inside can be replaced.
    AppImage,
    /// A Flatpak bundle.
    Flatpak,
    /// A Snap.
    Snap,
}

impl Kind {
    /// The word `package-info.json` uses.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Source => "",
            Kind::Archive => "archive",
            Kind::Msi => "msi",
            Kind::Deb => "deb",
            Kind::Rpm => "rpm",
            Kind::Pkg => "pkg",
            Kind::FreeBsdPkg => "freebsd-pkg",
            Kind::AppImage => "appimage",
            Kind::Flatpak => "flatpak",
            Kind::Snap => "snap",
        }
    }

    /// Reads the word `package-info.json` uses. A word we don't know is a copy we can't vouch for.
    pub fn from_word(word: &str) -> Kind {
        match word.to_ascii_lowercase().as_str() {
            "archive" => Kind::Archive,
            "msi" => Kind::Msi,
            "deb" => Kind::Deb,
            "rpm" => Kind::Rpm,
            "pkg" => Kind::Pkg,
            "freebsd-pkg" => Kind::FreeBsdPkg,
            "appimage" => Kind::AppImage,
            "flatpak" => Kind::Flatpak,
            "snap" => Kind::Snap,
            _ => Kind::Source,
        }
    }
}

/// Where a copy of the server is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    /// The folder a person looks in, and where portable files go.
    pub root: PathBuf,
    /// The server and its helpers.
    pub bin: PathBuf,
    /// How it was installed.
    pub kind: Kind,
}

/// A program's file name on this system.
pub fn exe(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() }
}

/// Reads the marker file: the kind, when it is ours.
fn read_kind(path: &Path) -> Option<Kind> {
    let text = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    if value.get("product")?.as_str()? != DESKTOP_APP {
        return None;
    }
    Some(Kind::from_word(value.get("kind").and_then(|k| k.as_str()).unwrap_or("")))
}

impl Package {
    /// Works out the package that the program at `exe` belongs to.
    pub fn find(exe: &Path) -> Package {
        let dir = exe.parent().unwrap_or(Path::new(".")).to_path_buf();
        let parent = dir.parent().map(Path::to_path_buf).unwrap_or_default();
        let base = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if parent.file_name().is_some_and(|n| n == "Contents")
            && (base == "MacOS" || base == "Helpers")
            && let Some(kind) = read_kind(&parent.join("Resources").join(MARKER))
        {
            return Package { bin: parent.join("Helpers"), root: parent, kind };
        }
        if base == "bin"
            && let Some(kind) = read_kind(&parent.join(MARKER))
        {
            return Package { root: parent, bin: dir, kind };
        }
        if let Some(kind) = read_kind(&dir.join(MARKER)) {
            return Package { bin: dir.join("bin"), root: dir, kind };
        }
        Package { root: dir.clone(), bin: dir, kind: Kind::Source }
    }

    /// The package the running program belongs to.
    pub fn current() -> Package {
        let Ok(exe) = std::env::current_exe() else {
            return Package { root: ".".into(), bin: ".".into(), kind: Kind::Source };
        };
        Package::find(&std::fs::canonicalize(&exe).unwrap_or(exe))
    }

    /// This package's server program.
    pub fn server_path(&self) -> PathBuf {
        self.bin.join(exe(SERVER_COMMAND))
    }

    /// This package's marker file.
    pub fn marker_path(&self) -> PathBuf {
        if self.root.file_name().is_some_and(|n| n == "Contents") {
            self.root.join("Resources").join(MARKER)
        } else {
            self.root.join(MARKER)
        }
    }

    /// The signed module packages that came with this copy, its starter set, by name. Most copies have none.
    pub fn starter_set(&self) -> Vec<PathBuf> {
        let in_app = self.root.file_name().is_some_and(|n| n == "Contents");
        let folder = if in_app { self.root.join("Resources").join("modules") } else { self.root.join("modules") };
        let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
        let packages = entries.flatten().map(|e| e.path());
        let mut out: Vec<PathBuf> =
            packages.filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "wmod")).collect();
        out.sort();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, body: &str) {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        std::fs::write(path, body).expect("write");
    }

    #[test]
    fn a_starter_set_is_found_in_an_app_and_beside_a_server() {
        let dir = tempfile::tempdir().expect("folder");
        let package = |root: PathBuf| Package { bin: root.join("bin"), root, kind: Kind::Source };
        let app = package(dir.path().join("Player.app/Contents"));
        let server = package(dir.path().join("server"));
        assert!(app.starter_set().is_empty() && server.starter_set().is_empty(), "most copies have none");
        for name in ["b.wmod", "a.wmod", "readme.txt"] {
            write(&app.root.join("Resources/modules").join(name), "x");
            write(&server.root.join("modules").join(name), "x");
        }
        let names = |p: &Package| -> Vec<String> {
            p.starter_set().iter().map(|p| p.file_name().expect("a name").to_string_lossy().into_owned()).collect()
        };
        assert_eq!(names(&app), ["a.wmod", "b.wmod"]);
        assert_eq!(names(&server), ["a.wmod", "b.wmod"]);
    }

    #[test]
    fn a_package_is_found_from_its_app_or_its_server() {
        let root = tempfile::tempdir().expect("folder").keep().join("WittyMediaServer");
        write(&root.join(MARKER), r#"{"product":"WittyMediaServer","kind":"msi"}"#);
        for exe in [root.join("bin").join("wittymediaserver"), root.join("WittyMediaServer")] {
            let found = Package::find(&exe);
            assert_eq!(
                (found.root.clone(), found.bin.clone(), found.kind),
                (root.clone(), root.join("bin"), Kind::Msi)
            );
        }
        std::fs::remove_dir_all(root.parent().expect("parent")).expect("clean");
    }

    #[test]
    fn a_mac_app_keeps_its_marker_in_resources() {
        let contents = tempfile::tempdir().expect("folder").keep().join("WittyMediaServer.app").join("Contents");
        write(&contents.join("Resources").join(MARKER), r#"{"product":"WittyMediaServer","kind":"pkg"}"#);
        let found = Package::find(&contents.join("MacOS").join("WittyMediaServer"));
        assert_eq!((found.kind, found.bin.clone()), (Kind::Pkg, contents.join("Helpers")));
        assert_eq!(found.marker_path(), contents.join("Resources").join(MARKER));
        std::fs::remove_dir_all(contents.parent().and_then(Path::parent).expect("top")).expect("clean");
    }

    #[test]
    fn a_bin_folder_or_someone_elses_marker_is_not_a_package() {
        let home = tempfile::tempdir().expect("folder");
        let exe = home.path().join("go").join("bin").join("wittymediaserver");
        assert_eq!(Package::find(&exe).kind, Kind::Source);
        write(&home.path().join(MARKER), r#"{"product":"another program","kind":"msi"}"#);
        let found = Package::find(&home.path().join("bin").join("x"));
        assert_eq!(found.kind, Kind::Source);
        assert_eq!(found.root, home.path().join("bin"));
    }

    #[test]
    fn kinds_round_trip_through_their_words() {
        for kind in [
            Kind::Archive,
            Kind::Msi,
            Kind::Deb,
            Kind::Rpm,
            Kind::Pkg,
            Kind::FreeBsdPkg,
            Kind::AppImage,
            Kind::Flatpak,
            Kind::Snap,
        ] {
            assert_eq!(Kind::from_word(kind.word()), kind);
        }
        assert_eq!(Kind::from_word("something new"), Kind::Source);
    }
}
