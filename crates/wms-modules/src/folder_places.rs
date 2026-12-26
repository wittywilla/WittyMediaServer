// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where to start looking: the libraries' folders, what was mounted into a container, the home folder and the drives.
//! Also whether the server runs in a container, and which user it runs as. The server's folder chooser and the modules'
//! `listPlaces` both start from this list.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// What kind of place it is, in the order they are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlaceKind {
    /// A library's own folder.
    Library,
    /// What a container was given.
    Mount,
    /// The home folder and the media folders in it.
    Home,
    /// A drive or volume.
    Drive,
    /// The top of a container.
    System,
}

impl PlaceKind {
    /// Its name in an answer.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            PlaceKind::Library => "library",
            PlaceKind::Mount => "mount",
            PlaceKind::Home => "home",
            PlaceKind::Drive => "drive",
            PlaceKind::System => "system",
        }
    }
}

/// A place to start from.
#[derive(Debug, PartialEq)]
pub struct Place {
    /// What it is called.
    pub name: String,
    /// Where it is.
    pub path: String,
    /// What kind of place it is.
    pub kind: PlaceKind,
    /// The bytes free on the disk there.
    pub free: Option<u64>,
    /// How much the disk there holds in all.
    pub size: Option<u64>,
    /// Whether nothing can be written there.
    pub read_only: Option<bool>,
    /// Whether the server can open it.
    pub readable: Option<bool>,
    /// Of no use to choose, so left out unless everything is asked for.
    pub aside: bool,
}

impl Place {
    fn new(name: impl Into<String>, path: impl Into<String>, kind: PlaceKind) -> Place {
        Place {
            name: name.into(),
            path: path.into(),
            kind,
            free: None,
            size: None,
            read_only: None,
            readable: None,
            aside: false,
        }
    }

    /// Asks the system about the place.
    fn measure(&mut self) {
        let path = Path::new(&self.path);
        // One of a Mac's private folders is not opened only to say whether it can be: that asks whoever sits there.
        if !private_folder(path) {
            self.readable = Some(fs::read_dir(path).is_ok());
        }
        if path.is_dir() {
            let disk = crate::folders::space(path);
            let bytes = |n: i64| u64::try_from(n).unwrap_or(0);
            self.free = disk.as_ref().map(|d| bytes(d.free));
            self.size = disk.map(|d| bytes(d.total));
            if self.read_only.is_none() {
                self.read_only = read_only(path);
            }
        }
        self.aside = self.readable == Some(false) || self.kind == PlaceKind::Drive && of_the_system(&self.name, path);
    }
}

#[cfg(unix)]
fn read_only(path: &Path) -> Option<bool> {
    rustix::fs::statvfs(path).ok().map(|v| v.f_flag.contains(rustix::fs::StatVfsMountFlags::RDONLY))
}

#[cfg(not(unix))]
fn read_only(_: &Path) -> Option<bool> {
    None
}

/// Whether there is a sign of a container under `root`, or in the environment `env` reads: Docker's and Podman's marker
/// files, what Podman, systemd and LXC set, what Kubernetes sets, and what our own image sets.
pub fn in_container(root: &Path, env: impl Fn(&str) -> Option<String>) -> bool {
    root.join(".dockerenv").exists()
        || root.join("run/.containerenv").exists()
        || ["container", "KUBERNETES_SERVICE_HOST", "WITTY_DOCKER"]
            .iter()
            .any(|name| env(name).is_some_and(|value| !value.is_empty() && value != "0"))
}

/// [`in_container`], of this computer.
#[must_use]
pub fn in_container_here() -> bool {
    cfg!(target_os = "linux") && in_container(Path::new("/"), |name| std::env::var(name).ok())
}

/// The user the server runs as, by name and number, to say who needs access.
#[must_use]
pub fn server_user() -> String {
    #[cfg(unix)]
    {
        let id = rustix::process::geteuid().as_raw();
        let listed = fs::read_to_string("/etc/passwd").ok().and_then(|text| {
            text.lines().find_map(|line| {
                let mut fields = line.split(':');
                let (name, _, uid) = (fields.next()?, fields.next()?, fields.next()?);
                (uid.parse() == Ok(id)).then(|| name.to_owned())
            })
        });
        // Not every user is in that file: macOS keeps them elsewhere, and a container may be given a number alone.
        match listed.or_else(|| std::env::var("USER").ok().filter(|u| !u.is_empty())) {
            Some(name) => format!("the user {name} (ID {id})"),
            None => format!("a user without a name (ID {id})"),
        }
    }
    #[cfg(not(unix))]
    {
        match std::env::var("USERNAME") {
            Ok(name) if !name.is_empty() => format!("the user {name}"),
            _ => "a user of its own".to_owned(),
        }
    }
}

/// The places to start from, in the order of [`PlaceKind`]: the `libraries` given (name and folder), then what this
/// computer has.
#[must_use]
pub fn starting_places(libraries: Vec<(String, String)>, container: bool, data: &Path) -> Vec<Place> {
    let mut found: Vec<Place> =
        libraries.into_iter().map(|(name, path)| Place::new(name, path, PlaceKind::Library)).collect();
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    // A home at the top is the top itself, which is listed already.
    let home = home.filter(|h| h.is_absolute() && h.parent().is_some() && h.is_dir());
    if let Some(home) = home.and_then(|h| h.to_str().map(str::to_owned)) {
        found.push(Place::new("Home", home.clone(), PlaceKind::Home));
        for name in ["Movies", "Videos", "Music", "Pictures"] {
            let at = Path::new(&home).join(name);
            if let Some(at) = at.to_str().filter(|_| at.is_dir()) {
                found.push(Place::new(name, at, PlaceKind::Home));
            }
        }
    }
    if container {
        let text = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
        // A single file given to the container is no place to start from.
        // Where the server keeps its own things is no place for media.
        let program = std::env::current_exe().unwrap_or_default();
        found.extend(mounted(&text).into_iter().filter(|p| {
            let at = Path::new(&p.path);
            at.is_dir() && !program.starts_with(at) && (data.as_os_str().is_empty() || !at.starts_with(data))
        }));
        found.push(Place::new("/", "/", PlaceKind::System));
    } else {
        found.extend(drives());
    }
    found.sort_by_key(|p| p.kind);
    found.iter_mut().for_each(Place::measure);
    found
}

/// Whether `path` is the desktop, documents, downloads or pictures of the server's user on a Mac, which the system asks
/// that person about before a program may look inside.
#[must_use]
pub fn private_folder(path: &Path) -> bool {
    cfg!(target_os = "macos")
        && std::env::var_os("HOME").is_some_and(|home| {
            ["Desktop", "Documents", "Downloads", "Pictures"].iter().any(|name| path == Path::new(&home).join(name))
        })
}

/// A drive that holds backups or the system's own things: a Mac's recovery and Time Machine volumes.
fn of_the_system(name: &str, path: &Path) -> bool {
    name == "Recovery"
        || name.starts_with("com.apple.")
        || name.starts_with("Backups of ")
        || path.join("Backups.backupdb").exists()
        || path.join("backup_manifest.plist").exists()
}

#[cfg(target_os = "macos")]
fn drives() -> Vec<Place> {
    let Ok(read) = fs::read_dir("/Volumes") else { return Vec::new() };
    let mut found: Vec<Place> = read
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let name = e.file_name().into_string().ok().filter(|n| !n.starts_with('.'))?;
            Some(Place::new(name, e.path().to_str()?, PlaceKind::Drive))
        })
        .collect();
    found.sort_by_cached_key(|p| p.name.to_lowercase());
    found
}

#[cfg(target_os = "linux")]
fn drives() -> Vec<Place> {
    fs::read_to_string("/proc/self/mounts").map(|text| mounts(&text)).unwrap_or_default()
}

#[cfg(windows)]
fn drives() -> Vec<Place> {
    ('A'..='Z')
        .map(|letter| format!(r"{letter}:\"))
        .filter(|root| Path::new(root).exists())
        .map(|root| Place::new(root.trim_end_matches('\\'), root.clone(), PlaceKind::Drive))
        .collect()
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn drives() -> Vec<Place> {
    Vec::new()
}

/// File systems that hold no one's files: the kernel's own, memory and containers' layers.
const NOT_DISKS: &[&str] = &[
    "autofs",
    "bpf",
    "cgroup",
    "cgroup2",
    "configfs",
    "debugfs",
    "devpts",
    "devtmpfs",
    "efivarfs",
    "fusectl",
    "hugetlbfs",
    "mqueue",
    "nsfs",
    "overlay",
    "proc",
    "pstore",
    "ramfs",
    "rpc_pipefs",
    "securityfs",
    "selinuxfs",
    "squashfs",
    "sysfs",
    "tmpfs",
    "tracefs",
    "binfmt_misc",
];

/// Whether `at` is one of `tops` or under one.
fn within(at: &str, tops: &[&str]) -> bool {
    tops.iter().any(|top| at.strip_prefix(top).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')))
}

fn named(at: &str) -> String {
    if at == "/" { "/".to_owned() } else { at.rsplit('/').next().unwrap_or(at).to_owned() }
}

/// The mount points of real file systems in what `/proc/self/mounts` says.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn mounts(text: &str) -> Vec<Place> {
    let mut found: Vec<Place> = Vec::new();
    let mut disks: Vec<&str> = Vec::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let (Some(disk), Some(at), Some(kind)) = (fields.next(), fields.next(), fields.next()) else { continue };
        if NOT_DISKS.contains(&kind) {
            continue;
        }
        let at = unescape(at);
        if within(&at, &["/proc", "/sys", "/dev"]) || found.iter().any(|p| p.path == at) {
            continue;
        }
        // Each disk once: a second mount of one (a subvolume, a folder bound elsewhere) is reached through the first.
        // What a person mounted to reach it stays.
        if disks.contains(&disk) && !within(&at, &["/mnt", "/media", "/run/media"]) {
            continue;
        }
        if disk.starts_with("/dev/") {
            disks.push(disk);
        }
        found.push(Place::new(named(&at), at, PlaceKind::Drive));
    }
    found
}

/// What a container was given, in what `/proc/self/mountinfo` says: every mount but its top folder, the kernel's and
/// memory's, and the files and secrets the container's runtime puts there itself.
fn mounted(text: &str) -> Vec<Place> {
    const OWN: &[&str] = &[
        "/proc",
        "/sys",
        "/dev",
        "/etc/hostname",
        "/etc/hosts",
        "/etc/resolv.conf",
        "/etc/localtime",
        "/etc/timezone",
        "/run/.containerenv",
        "/run/secrets",
        "/var/run/secrets",
    ];
    let mut found: Vec<Place> = Vec::new();
    for line in text.lines() {
        // "id parent device root mount-point options [more…] - type source super-options"
        let Some((before, after)) = line.split_once(" - ") else { continue };
        let mut before = before.split_whitespace().skip(4);
        let (Some(at), Some(options)) = (before.next(), before.next()) else { continue };
        let mut after = after.split_whitespace();
        let Some(kind) = after.next() else { continue };
        let above = after.nth(1).unwrap_or_default();
        let at = unescape(at);
        // What is mounted last at a place is what is seen there.
        found.retain(|p| p.path != at);
        if at == "/" || NOT_DISKS.contains(&kind) || within(&at, OWN) {
            continue;
        }
        let mut place = Place::new(named(&at), at, PlaceKind::Mount);
        place.read_only = Some([options, above].iter().any(|list| list.split(',').any(|o| o == "ro")));
        found.push(place);
    }
    found.sort_by_cached_key(|p| p.path.to_lowercase());
    found
}

/// A mount point as `/proc` writes it, with a space as `\040`.
fn unescape(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let octal = bytes
            .get(i + 1..i + 4)
            .and_then(|d| std::str::from_utf8(d).ok())
            .and_then(|d| u8::from_str_radix(d, 8).ok());
        match (bytes[i], octal) {
            (b'\\', Some(byte)) => {
                out.push(byte);
                i += 4;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn mounts_are_the_real_file_systems() {
        let text = "sysfs /sys sysfs rw 0 0\nproc /proc proc rw 0 0\n/dev/sda1 / ext4 rw 0 0\ntmpfs /run tmpfs rw 0 0\n\
                    /dev/sdb1 /mnt/My\\040Disk ext4 rw 0 0\nC:\\ /mnt/c 9p rw 0 0\n/dev/sdb1 /mnt/My\\040Disk ext4 rw 0 0\n\
                    overlay /var/lib/x overlay rw 0 0\n";
        let paths: Vec<_> = mounts(text).into_iter().map(|p| (p.name, p.path)).collect();
        assert_eq!(
            paths,
            [
                ("/".to_owned(), "/".to_owned()),
                ("My Disk".to_owned(), "/mnt/My Disk".to_owned()),
                ("c".to_owned(), "/mnt/c".to_owned())
            ]
        );
    }

    #[test]
    fn each_disk_is_listed_once() {
        let text = "/dev/sda3 / btrfs rw,subvol=/root 0 0\n/dev/sda3 /home btrfs rw,subvol=/home 0 0\n\
                    /dev/sda3 /var/lib/y btrfs rw 0 0\n/dev/sda3 /mnt/films btrfs rw 0 0\nnas:/a /srv/a nfs4 rw 0 0\n\
                    nas:/b /srv/b nfs4 rw 0 0\n";
        let paths: Vec<_> = mounts(text).into_iter().map(|p| p.path).collect();
        assert_eq!(paths, ["/", "/mnt/films", "/srv/a", "/srv/b"]);
    }

    #[test]
    fn a_containers_mounts_are_what_it_was_given() {
        let text = "\
600 500 0:50 / / rw,relatime master:1 - overlay overlay rw,lowerdir=/x\n\
601 600 0:52 / /proc rw,nosuid - proc proc rw\n\
602 600 0:53 / /dev rw,nosuid - tmpfs tmpfs rw,size=65536k\n\
603 602 0:54 / /dev/pts rw - devpts devpts rw\n\
604 600 0:55 / /sys ro - sysfs sysfs ro\n\
605 600 8:1 /c/hostname /etc/hostname rw - ext4 /dev/sda1 rw\n\
606 600 8:1 /c/hosts /etc/hosts rw - ext4 /dev/sda1 rw\n\
607 600 8:1 /c/resolv.conf /etc/resolv.conf rw - ext4 /dev/sda1 rw\n\
608 600 0:60 / /tmp rw - tmpfs tmpfs rw\n\
609 600 8:2 /films /media/My\\040Films ro,relatime shared:5 master:2 - ext4 /dev/sdb1 rw\n\
610 600 8:2 /music /music rw,relatime - btrfs /dev/sdb1 ro,space_cache\n\
611 600 0:61 / /config rw - nfs4 nas:/config rw\n\
612 600 0:62 / /run/secrets/token ro - ext4 /dev/sda1 ro\n\
613 600 8:3 / /config rw - ext4 /dev/sdc1 rw\n\
not a line\n";
        let found: Vec<_> = mounted(text).into_iter().map(|p| (p.name, p.path, p.kind, p.read_only)).collect();
        let mount = |name: &str, path: &str, ro| (name.to_owned(), path.to_owned(), PlaceKind::Mount, Some(ro));
        assert_eq!(
            found,
            [
                mount("config", "/config", false),
                mount("My Films", "/media/My Films", true),
                mount("music", "/music", true),
            ]
        );
    }

    #[test]
    fn a_container_is_told_by_its_markers_or_environment() {
        let root = tempfile::tempdir().unwrap();
        let none = |_: &str| None;
        assert!(!in_container(root.path(), none));
        assert!(!in_container(root.path(), |_| Some(String::new())));
        assert!(in_container(root.path(), |name| (name == "container").then(|| "podman".into())));
        assert!(in_container(root.path(), |name| (name == "WITTY_DOCKER").then(|| "1".into())));
        fs::write(root.path().join(".dockerenv"), "").unwrap();
        assert!(in_container(root.path(), none));
        let other = tempfile::tempdir().unwrap();
        fs::create_dir(other.path().join("run")).unwrap();
        fs::write(other.path().join("run/.containerenv"), "").unwrap();
        assert!(in_container(other.path(), none));
    }

    #[test]
    fn places_come_in_order_and_say_what_is_there() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().to_str().unwrap().to_owned();
        let gone = root.path().join("gone").to_str().unwrap().to_owned();
        let found = starting_places(vec![("Films".into(), path), ("Lost".into(), gone)], true, Path::new(""));
        assert!(found.windows(2).all(|pair| pair[0].kind <= pair[1].kind), "{found:?}");
        assert_eq!((found[0].readable, found[1].readable), (Some(true), Some(false)));
        assert_eq!(found[1].free, None);
        assert_eq!(found.last().unwrap().kind, PlaceKind::System);
    }
}
