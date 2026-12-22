// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server reads from the computer it runs on: variables, folders and who it runs as.
//!
//! It is read once, into one value, so that the rest of this crate decides from a value and tests can play any
//! computer without touching the real one.

use std::{
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
};

/// How the server was started and what the computer around it looks like.
#[derive(Debug, Clone, Default)]
pub struct Environment {
    /// Every environment variable, by name.
    pub vars: HashMap<String, OsString>,
    /// The folder the program is installed in: the package's own folder, not its `bin`, which an uninstall clears. A
    /// `config.toml` here makes the server portable.
    pub program_dir: PathBuf,
    /// The folder the server was started in. Relative paths on the command line are taken from it.
    pub cwd: PathBuf,
    /// The user's home folder.
    pub home: Option<PathBuf>,
    /// Whether this is the system's administrator account (root).
    pub root: bool,
    /// Whether `/config` is a folder: a container's conventional volume.
    pub config_volume: bool,
    /// Whether a package's service folder is there (`/var/lib/wittymediaserver`, or `/var/db/...` on FreeBSD).
    pub service_dir: Option<PathBuf>,
    /// Whether a file at the root says this is a container (`/.dockerenv`, `/run/.containerenv`).
    pub container_files: bool,
    /// Whether the program was installed by a package, which puts it under `/usr`.
    pub packaged: bool,
}

/// The folder a program is installed in: the one above `bin` when that is a package of ours, else its own.
fn installed_in(exe: &Path) -> PathBuf {
    let Some(own) = exe.parent() else { return PathBuf::new() };
    match own.parent() {
        Some(package) if own.ends_with("bin") && package.join("package-info.json").is_file() => package.into(),
        _ => own.into(),
    }
}

impl Environment {
    /// What this computer looks like now.
    pub fn current() -> Environment {
        let exe = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok().or(Some(p)));
        let program_dir = exe.as_deref().map(installed_in).unwrap_or_default();
        let unix = cfg!(unix);
        let service =
            if cfg!(target_os = "freebsd") { "/var/db/wittymediaserver" } else { "/var/lib/wittymediaserver" };
        let service_dir = Some(PathBuf::from(service)).filter(|d| unix && d.is_dir());
        Environment {
            vars: std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v))).collect(),
            packaged: unix && program_dir.starts_with("/usr"),
            program_dir,
            cwd: std::env::current_dir().unwrap_or_default(),
            home: std::env::home_dir().filter(|h| !h.as_os_str().is_empty()),
            // Only asked when it can matter: a service folder is there.
            root: service_dir.is_some() && ids().is_some_and(|(uid, _)| uid == 0),
            config_volume: unix && Path::new("/config").is_dir(),
            service_dir,
            container_files: unix && ["/.dockerenv", "/run/.containerenv"].iter().any(|f| Path::new(f).exists()),
        }
    }

    /// A computer that has nothing set, with the program in `program_dir`: for tests.
    pub fn empty(program_dir: impl Into<PathBuf>) -> Environment {
        Environment { program_dir: program_dir.into(), ..Environment::default() }
    }

    /// Sets a variable, for tests.
    #[must_use]
    pub fn with(mut self, name: &str, value: &str) -> Environment {
        self.vars.insert(name.into(), value.into());
        self
    }

    /// A variable's text. One that's empty is the same as one that isn't set.
    pub fn var(&self, name: &str) -> Option<String> {
        self.vars.get(name).and_then(|v| v.to_str()).filter(|v| !v.is_empty()).map(str::to_owned)
    }

    /// A variable that names a folder or file.
    pub fn path(&self, name: &str) -> Option<PathBuf> {
        self.vars.get(name).filter(|v| !v.is_empty()).map(PathBuf::from)
    }

    /// Whether a variable is `1`, which is how the switches that aren't flags are turned on.
    pub fn is_on(&self, name: &str) -> bool {
        self.var(name).as_deref() == Some("1")
    }
}

/// The user and group the server runs as, where the system tells without a library: Linux through `/proc`, other
/// Unix systems through the `id` program.
pub fn ids() -> Option<(u32, u32)> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::metadata("/proc/self").ok()?;
        Some((meta.uid(), meta.gid()))
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        let id = |flag: &str| {
            let out = std::process::Command::new("id").arg(flag).output().ok()?;
            String::from_utf8(out.stdout).ok()?.trim().parse::<u32>().ok()
        };
        Some((id("-u")?, id("-g")?))
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// Says what is wrong when `PUID` or `PGID` is set for a container that runs as someone else: this image never
/// starts as root, so the compose file's `user:` does what those variables do elsewhere. Empty when neither is set
/// or both match.
pub fn puid_mismatch(puid: Option<&str>, pgid: Option<&str>, uid: u32, gid: u32) -> Option<String> {
    let differs = |want: Option<&str>, have: u32| want.is_some_and(|w| !w.is_empty() && w != have.to_string());
    if !differs(puid, uid) && !differs(pgid, gid) {
        return None;
    }
    let want_uid = puid.filter(|v| !v.is_empty()).map_or(uid.to_string(), str::to_owned);
    let want_gid = pgid.filter(|v| !v.is_empty()).map_or(gid.to_string(), str::to_owned);
    Some(format!(
        "PUID and PGID aren't used by this image, and the server runs as {uid}:{gid}. To run as {want_uid}:{want_gid}, \
         set user: \"{want_uid}:{want_gid}\" in the compose file (--user with docker run) and recreate the container. \
         The Docker guide in Help says more, under User and group IDs."
    ))
}

/// Tries to make and remove a file in the data folder, making the folder first if it isn't there.
fn try_folder(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let file = dir.join(format!(".write-test-{}", std::process::id()));
    std::fs::OpenOptions::new().write(true).create_new(true).open(&file)?;
    std::fs::remove_file(&file)
}

/// Whose folder it is, as a sentence, where the system tells.
fn owner_of(dir: &Path) -> String {
    #[cfg(unix)]
    if let Ok(meta) = std::fs::metadata(dir) {
        use std::os::unix::fs::MetadataExt;
        return format!("It belongs to user {} (group {}). ", meta.uid(), meta.gid());
    }
    let _ = dir;
    String::new()
}

impl Environment {
    /// Says what to do about a data folder the server isn't allowed to write, which is the usual trouble at the first
    /// start of a container: the folder belongs to another account than the one in `user:`. None when it can be
    /// written, outside a container, and for any other trouble, which the start itself reports. `ids` is who the
    /// server runs as.
    pub fn unwritable_data(&self, dir: &Path, ids: Option<(u32, u32)>) -> Option<String> {
        if !self.in_container() {
            return None;
        }
        let (uid, gid) = ids?;
        let refused = try_folder(dir).is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied);
        refused.then(|| {
            let (owner, dir) = (owner_of(dir), dir.display());
            format!(
                "The server runs as user {uid} (group {gid}) and can't write {dir}. {owner}Give that folder to this \
                 user on the host (sudo chown -R {uid}:{gid} <the folder mounted at {dir}>), or set user: in the \
                 compose file to the folder's owner. The Docker guide in Help says more, under Folders."
            )
        })
    }

    /// The warning to log at the start when this is a container whose `PUID` or `PGID` doesn't match who the server
    /// runs as. None elsewhere. `ids` is who the server runs as.
    pub fn user_warning(&self, ids: Option<(u32, u32)>) -> Option<String> {
        if !self.in_container() {
            return None;
        }
        let (uid, gid) = ids?;
        puid_mismatch(self.var("PUID").as_deref(), self.var("PGID").as_deref(), uid, gid)
    }

    /// Whether the server runs in a container: `WITTY_DOCKER=1`, or a file at the root that containers leave.
    pub fn in_container(&self) -> bool {
        self.is_on("WITTY_DOCKER") || self.container_files
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_keeps_its_data_beside_bin_and_not_in_it() {
        let dir = tempfile::tempdir().expect("folder");
        let exe = dir.path().join("bin/wittymediaserver");
        assert_eq!(installed_in(&exe), dir.path().join("bin"), "a program on its own");
        std::fs::write(dir.path().join("package-info.json"), "{}").expect("write");
        assert_eq!(installed_in(&exe), dir.path());
        assert_eq!(installed_in(&dir.path().join("WittyMediaServer")), dir.path(), "the desktop app");
    }

    #[test]
    fn nothing_set_or_matching_is_fine() {
        assert_eq!(puid_mismatch(None, None, 1000, 1000), None);
        assert_eq!(puid_mismatch(Some("1000"), Some("1000"), 1000, 1000), None);
        assert_eq!(puid_mismatch(Some(""), Some(""), 1000, 1000), None);
    }

    #[test]
    fn a_different_user_is_explained() {
        let both = puid_mismatch(Some("1026"), Some("100"), 1000, 1000).expect("a warning");
        assert!(both.contains("user: \"1026:100\""), "{both}");
        let only_group = puid_mismatch(None, Some("100"), 1026, 1000).expect("a warning");
        assert!(only_group.contains("user: \"1026:100\""), "{only_group}");
    }

    #[test]
    fn only_a_container_is_checked() {
        let plain = Environment::empty("/p").with("PUID", "5");
        assert_eq!(plain.user_warning(Some((1000, 1000))), None);
        let container = plain.with("WITTY_DOCKER", "1");
        assert!(container.user_warning(Some((1000, 1000))).is_some());
        assert_eq!(container.user_warning(None), None);
    }

    #[test]
    fn a_folder_that_can_be_written_needs_no_words() {
        let dir = tempfile::tempdir().expect("folder");
        let container = Environment::empty("/p").with("WITTY_DOCKER", "1");
        let data = dir.path().join("config");
        assert_eq!(container.unwritable_data(&data, Some((1000, 1000))), None);
        assert_eq!(std::fs::read_dir(&data).expect("made").count(), 0, "nothing is left behind");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_of_someone_else_is_explained_in_a_container() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("folder");
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).expect("permissions");
        if try_folder(dir.path()).is_ok() {
            return; // Root may write anywhere.
        }
        let plain = Environment::empty("/p");
        assert_eq!(plain.unwritable_data(dir.path(), Some((4243, 4243))), None);
        let said = plain.with("WITTY_DOCKER", "1").unwritable_data(dir.path(), Some((4243, 4243))).expect("words");
        let start = format!("The server runs as user 4243 (group 4243) and can't write {}.", dir.path().display());
        assert!(
            said.starts_with(&start) && said.contains("chown -R 4243:4243") && said.contains("belongs to"),
            "{said}"
        );
    }

    #[test]
    fn an_empty_variable_is_not_set() {
        let env = Environment::empty("/p").with("A", "").with("B", "1");
        assert_eq!((env.var("A"), env.is_on("A"), env.is_on("B")), (None, false, true));
    }
}
