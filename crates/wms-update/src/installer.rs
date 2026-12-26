// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Installers for copies the server can't replace by itself.
//!
//! The Windows installer for everyone, the macOS, Linux and FreeBSD packages: the right file for the system and
//! processor is downloaded here in the background, checked against the release's signed checksum list, and kept for
//! the admin to run.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::{
    Error,
    layout::Kind,
    paths::file_exists,
    release::{Asset, Release, installer_name},
    updater::{Inner, Updater},
    verify::file_sha256,
    version::{channel_of, newer, valid},
};

/// Where an installer download stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallerPhase {
    /// Not started.
    #[default]
    Idle,
    /// The file is coming.
    Downloading,
    /// Its signature and checksum are being checked.
    Verifying,
    /// Checked and kept.
    Ready,
    /// It didn't work.
    Failed,
}

/// The installer for this copy and where its download stands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Installer {
    /// The release file's name.
    pub name: String,
    /// Its size in bytes.
    pub size: u64,
    /// Where the download stands.
    pub phase: InstallerPhase,
    /// Bytes downloaded.
    pub done: u64,
    /// Why it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Once it is checked: where it is on the server's computer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// For packages a package manager installs, the command that installs it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

/// The installer for this copy in `rel`, when there is one and somewhere to keep it.
pub(crate) fn installer_for(inner: &Inner, rel: Option<&Release>, kind: Kind) -> Option<Asset> {
    let rel = rel?;
    inner.download_dir.as_ref()?;
    let name = installer_name(&rel.version, inner.platform, kind)?;
    rel.assets.get(&name).cloned()
}

/// Whether a package manager takes `version` for an older one than `current`, although it's the later release: going
/// from a build named by its date to a numbered release.
pub(crate) fn looks_older(version: &str, current: &str) -> bool {
    channel_of(current).in_progress() && !channel_of(version).in_progress()
}

/// What installs a package the package manager owns. The server never runs it: it needs the computer's administrator.
/// `lower`: the package's number is a lower one than what is installed has, see [`looks_older`].
pub fn install_command(kind: Kind, path: &Path, lower: bool) -> Option<String> {
    let quoted = shell_quote(&path.to_string_lossy());
    Some(match kind {
        Kind::Deb if lower => format!("sudo apt install --allow-downgrades {quoted}"),
        Kind::Rpm if lower => format!("sudo dnf downgrade {quoted}"),
        Kind::Deb => format!("sudo apt install {quoted}"),
        Kind::Rpm => format!("sudo dnf install {quoted}"),
        Kind::FreeBsdPkg => format!("pkg add -f {quoted}"),
        Kind::Pkg => format!("sudo installer -pkg {quoted} -target /"),
        Kind::AppImage => format!("chmod +x {quoted}"),
        Kind::Flatpak => format!("flatpak install {quoted}"),
        // --dangerous: a file from the release, not from the store, so snap can't check who made it. The server
        // checked its signed checksum when it downloaded it.
        Kind::Snap => format!("sudo snap install --dangerous {quoted}"),
        Kind::Msi | Kind::Archive | Kind::Source => return None,
    })
}

fn shell_quote(text: &str) -> String {
    if !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+:".contains(c)) {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// Reads the version out of a release file's name, or `None`.
fn installer_version(name: &str) -> Option<String> {
    let rest = name.strip_prefix("wittymediaserver-")?;
    if name.ends_with(".part") {
        return None;
    }
    ["-windows-", "-macos-", "-darwin-", "-linux-", "-freebsd-"]
        .iter()
        .find_map(|sys| rest.find(sys).filter(|i| *i > 0 && valid(&rest[..*i])).map(|i| rest[..i].to_owned()))
}

impl Updater {
    /// Starts downloading the newest release's installer in the background. Progress is in `status().installer`.
    /// Needs a running tokio runtime.
    pub fn fetch_installer(&self) -> Result<(), Error> {
        let (rel, asset) = {
            let mut s = self.lock();
            let Some(rel) = s.rel.clone() else {
                return Err(Error::say("No newer version is known. Check for updates first."));
            };
            if !rel.signed() {
                return Err(Error::say("This release is not signed, so its installer can't be checked here."));
            }
            let Some(asset) = installer_for(&self.0, Some(&rel), self.kind()) else {
                return Err(Error::say("This release has no installer for this system."));
            };
            if s.dl_busy {
                return Err(Error::say("The installer is already being downloaded."));
            }
            if s.dl.name == asset.name
                && s.dl.phase == InstallerPhase::Ready
                && s.dl.path.as_deref().is_some_and(file_exists)
            {
                return Ok(());
            }
            s.dl_busy = true;
            s.dl = Installer {
                name: asset.name.clone(),
                size: asset.size,
                phase: InstallerPhase::Downloading,
                ..Installer::default()
            };
            (rel, asset)
        };
        tracing::info!(cat = "update", version = %rel.version, file = %asset.name, "the installer download started");
        let me = self.clone();
        tokio::spawn(async move {
            let result = me.fetch_installer_file(&rel, &asset).await;
            let mut s = me.lock();
            s.dl_busy = false;
            match result {
                Err(e) => {
                    s.dl.phase = InstallerPhase::Failed;
                    s.dl.error = Some(e.to_string());
                    drop(s);
                    tracing::error!(cat = "update", error = %e, "the installer download failed");
                }
                Ok(path) => {
                    s.dl.phase = InstallerPhase::Ready;
                    s.dl.command = install_command(me.kind(), &path, looks_older(&rel.version, &me.0.current));
                    s.dl.path = Some(path.clone());
                    s.dl.done = asset.size;
                    drop(s);
                    tracing::info!(cat = "update", path = %path.display(), "the installer is downloaded and checked");
                }
            }
        });
        Ok(())
    }

    async fn fetch_installer_file(&self, rel: &Release, asset: &Asset) -> Result<PathBuf, Error> {
        let Some(dir) = self.0.download_dir.clone() else {
            return Err(Error::say("There is nowhere to keep an installer."));
        };
        // The checksum list and its signature come first, as for an update.
        self.set_installer_phase(InstallerPhase::Verifying, "Checking its signature");
        let want = self.signed_digest(rel, &asset.name).await?;
        std::fs::create_dir_all(&dir)?;
        let dst = dir.join(&asset.name);
        // One already here from an earlier try counts only if it still matches.
        if file_sha256(&dst).is_ok_and(|got| got == want) {
            self.drop_other_downloads(&asset.name);
            return Ok(dst);
        }
        self.set_installer_phase(InstallerPhase::Downloading, "Downloading");
        let part = dir.join(format!("{}.part", asset.name));
        let me = self.clone();
        let total = asset.size;
        let result = self
            .download(asset, &part, &want, move |n| {
                let done = {
                    let mut s = me.lock();
                    s.dl.done += n;
                    s.dl.done
                };
                me.report("Downloading", done, total);
            })
            .await;
        if let Err(e) = result {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        std::fs::rename(&part, &dst)?;
        self.drop_other_downloads(&asset.name);
        Ok(dst)
    }

    fn set_installer_phase(&self, phase: InstallerPhase, words: &'static str) {
        self.lock().dl.phase = phase;
        self.report(words, 0, 0);
    }

    /// Removes installers of other versions, so only one is ever kept.
    fn drop_other_downloads(&self, keep: &str) {
        let Some(dir) = &self.0.download_dir else { return };
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry.file_name() != keep && entry.file_type().is_ok_and(|t| !t.is_dir()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// At start, removes installers that are no longer newer than what runs, and leftovers of downloads.
    pub fn clean_downloads(&self) {
        let Some(dir) = &self.0.download_dir else { return };
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let stale = entry.file_type().is_ok_and(|t| t.is_dir())
                || installer_version(&name).is_none_or(|v| !valid(&v) || newer(&v, &self.0.current) == Some(false));
            if stale {
                let path = entry.path();
                let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
            }
        }
    }

    /// The checked installer, once it's ready, and only while it's the one for the newest version found.
    pub fn installer_file(&self) -> Option<(PathBuf, String)> {
        let s = self.lock();
        let asset = installer_for(&self.0, s.rel.as_ref(), self.kind())?;
        let path = s.dl.path.clone()?;
        (asset.name == s.dl.name && s.dl.phase == InstallerPhase::Ready && file_exists(&path))
            .then(|| (path, s.dl.name.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release::Platform;

    const LINUX: Platform = Platform { os: "linux", arch: "amd64" };

    #[test]
    fn each_kind_gets_its_installer_or_none() {
        let name = |os, arch, kind| installer_name("1.2.3", Platform { os, arch }, kind);
        assert_eq!(name("windows", "arm64", Kind::Msi).as_deref(), Some("wittymediaserver-1.2.3-windows-arm64.msi"));
        assert_eq!(name("windows", "arm", Kind::Msi), None);
        assert_eq!(name("darwin", "arm64", Kind::Pkg).as_deref(), Some("wittymediaserver-1.2.3-macos-arm64.pkg"));
        assert_eq!(name("linux", "arm", Kind::Deb).as_deref(), Some("wittymediaserver-1.2.3-linux-armv7.deb"));
        assert_eq!(name("linux", "arm64", Kind::Rpm).as_deref(), Some("wittymediaserver-1.2.3-linux-arm64.rpm"));
        assert_eq!(
            name("freebsd", "amd64", Kind::FreeBsdPkg).as_deref(),
            Some("wittymediaserver-1.2.3-freebsd-amd64.pkg")
        );
        assert_eq!(
            name("linux", "amd64", Kind::AppImage).as_deref(),
            Some("wittymediaserver-1.2.3-linux-amd64.AppImage")
        );
        assert_eq!(name("linux", "arm", Kind::Snap), None);
        assert_eq!(name("linux", "amd64", Kind::Archive).as_deref(), Some("wittymediaserver-1.2.3-linux-amd64.tar.gz"));
        assert_eq!(
            name("windows", "amd64", Kind::Archive).as_deref(),
            Some("wittymediaserver-1.2.3-windows-amd64.zip")
        );
        assert_eq!(name("darwin", "arm64", Kind::Deb), None);
        let _ = LINUX;
    }

    #[test]
    fn install_commands_quote_the_path() {
        let p = Path::new("/home/a b/it's.deb");
        assert_eq!(install_command(Kind::Deb, p, false).as_deref(), Some(r"sudo apt install '/home/a b/it'\''s.deb'"));
        assert_eq!(
            install_command(Kind::Snap, Path::new("/x/y.snap"), true).as_deref(),
            Some("sudo snap install --dangerous /x/y.snap")
        );
        assert_eq!(install_command(Kind::Msi, p, false), None);
        // A date is a higher number than a release has, whichever came later.
        assert!(looks_older("0.10.0-alpha", "2026.12.22-testing.1"));
        assert!(!looks_older("2026.12.22-testing.1", "0.10.0-alpha") && !looks_older("0.10.1", "0.10.0"));
        let rpm = install_command(Kind::Rpm, Path::new("/x/y.rpm"), true);
        assert_eq!(rpm.as_deref(), Some("sudo dnf downgrade /x/y.rpm"));
    }

    #[test]
    fn a_version_is_read_from_an_installer_name() {
        assert_eq!(installer_version("wittymediaserver-0.10.0-alpha-linux-amd64.deb").as_deref(), Some("0.10.0-alpha"));
        assert_eq!(installer_version("wittymediaserver-1.0.0-macos-arm64.pkg").as_deref(), Some("1.0.0"));
        for v in ["2026.12.31-testing.1", "2026.12.31-nightly.12"] {
            assert_eq!(installer_version(&format!("wittymediaserver-{v}-linux-amd64.rpm")).as_deref(), Some(v));
            assert_eq!(installer_version(&format!("wittymediaserver-{v}-windows-amd64.msi")).as_deref(), Some(v));
        }
        assert_eq!(installer_version("wittymediaserver-1.0.0-macos-arm64.pkg.part"), None);
        assert_eq!(installer_version("notes.txt"), None);
    }
}
