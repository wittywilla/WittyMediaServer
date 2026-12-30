// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where to start looking: the libraries' folders, what was mounted into a container, the home folder and the drives.
//! Also whether the server runs in a container, and which user it runs as. The server's folder chooser and the modules'
//! `listPlaces` both start from this list.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::{Duration, Instant},
};

/// How long the places are waited for. One that takes longer, such as a network drive that is away, is not measured.
const WAIT: Duration = Duration::from_secs(3);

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
#[derive(Debug, Clone, PartialEq)]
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
}

/// Asks the system about a place. `None` when there is no folder to list there.
fn look(mut place: Place) -> Option<Place> {
    let path = PathBuf::from(&place.path);
    let there = fs::metadata(&path);
    if matches!(place.kind, PlaceKind::Mount | PlaceKind::Home | PlaceKind::Drive) {
        match &there {
            // A single file given to a container is no place to start from.
            Ok(m) if !m.is_dir() => return None,
            Ok(_) => {}
            // An empty card reader or disc drive answers with a fault of its own.
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound
                    || place.kind == PlaceKind::Home
                    || cfg!(windows) && place.kind == PlaceKind::Drive =>
            {
                return None;
            }
            Err(_) => {}
        }
    }
    #[cfg_attr(not(target_os = "macos"), expect(unused_mut, reason = "only a Mac has more to ask about"))]
    let mut asks = private_folder(&path);
    #[cfg(target_os = "macos")]
    if place.kind == PlaceKind::Drive {
        use std::os::unix::fs::MetadataExt;
        let own = fs::symlink_metadata(&path).ok()?;
        // A folder left in /Volumes with nothing mounted on it is no drive.
        if own.is_dir() && fs::metadata("/Volumes").is_ok_and(|above| above.dev() == own.dev()) {
            return None;
        }
        // Opening a removable or network volume asks whoever sits there.
        asks |= there.as_ref().ok().map(MetadataExt::dev) != fs::metadata("/").ok().map(|m| m.dev());
    }
    // A private folder is not opened only to say whether it can be.
    if !asks {
        place.readable = Some(fs::read_dir(&path).is_ok());
    }
    if there.is_ok_and(|m| m.is_dir()) {
        // Windows' drives have their room already, from the drive list.
        if !(cfg!(windows) && place.kind == PlaceKind::Drive) {
            let disk = crate::folders::space(&path);
            let bytes = |n: i64| u64::try_from(n).unwrap_or(0);
            place.free = disk.as_ref().map(|d| bytes(d.free));
            place.size = disk.map(|d| bytes(d.total));
        }
        if place.read_only.is_none() {
            place.read_only = read_only(&path);
        }
    }
    place.aside |= place.readable == Some(false) || place.kind == PlaceKind::Drive && of_the_system(&place.name, &path);
    Some(place)
}

/// The questions not answered yet, by what was asked about, and since when.
static ASKING: Mutex<BTreeMap<String, Instant>> = Mutex::new(BTreeMap::new());

fn asking() -> std::sync::MutexGuard<'static, BTreeMap<String, Instant>> {
    ASKING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `ask` about each item, each on a thread of its own, for at most `wait` in all. The answers come in the items'
/// order; `None` for one that didn't answer in time. One that has not answered an earlier question for that long is not
/// asked again, so that stuck threads don't pile up.
fn each<I, T>(items: Vec<(String, I)>, wait: Duration, ask: fn(I) -> T) -> Vec<Option<T>>
where
    I: Send + 'static,
    T: Send + 'static,
{
    let most = items.len();
    some_at_once(items, wait, most, ask)
}

/// Like [`each`], with at most `most` threads: for what may be thousands of items, such as what is in a folder. One item
/// that hangs, such as a network folder that is away, holds up one thread and the others go on.
pub fn some_at_once<I, T>(items: Vec<(String, I)>, wait: Duration, most: usize, ask: fn(I) -> T) -> Vec<Option<T>>
where
    I: Send + 'static,
    T: Send + 'static,
{
    let mut answers: Vec<Option<T>> = items.iter().map(|_| None).collect();
    let until = Instant::now() + wait;
    let threads = most.min(items.len());
    let queue = Arc::new(Mutex::new(items.into_iter().enumerate()));
    let (send, answered) = mpsc::channel();
    for _ in 0..threads {
        let (queue, send) = (queue.clone(), send.clone());
        let work = move || {
            // What isn't begun in time is not begun: nobody waits for it any more.
            while Instant::now() < until {
                let next = queue.lock().unwrap_or_else(PoisonError::into_inner).next();
                let Some((at, (key, item))) = next else { return };
                {
                    let mut asking = asking();
                    if asking.get(&key).is_some_and(|since| since.elapsed() >= wait) {
                        continue;
                    }
                    asking.entry(key.clone()).or_insert_with(Instant::now);
                }
                let answer = ask(item);
                asking().remove(&key);
                if send.send((at, answer)).is_err() {
                    return;
                }
            }
        };
        // With no thread to be had, those that did start take the rest.
        if std::thread::Builder::new().name("place".into()).spawn(work).is_err() {
            break;
        }
    }
    drop(send);
    while let Ok((at, answer)) = answered.recv_timeout(until.saturating_duration_since(Instant::now())) {
        answers[at] = Some(answer);
    }
    answers
}

/// `ask` about one item, for at most `wait`; `None` when it doesn't answer in time. As in [`each`], one that is still
/// stuck since an earlier question is not asked again, so the answer is there at once.
pub fn in_time<I, T>(key: String, item: I, wait: Duration, ask: fn(I) -> T) -> Option<T>
where
    I: Send + 'static,
    T: Send + 'static,
{
    each(vec![(key, item)], wait, ask).pop().flatten()
}

/// [`look`] at every place, all at once. A library or a mount that doesn't answer in time is listed without what
/// wasn't learned; a drive or a folder of the home that doesn't is left out, as it may not be there.
fn measured(places: Vec<Place>) -> Vec<Place> {
    let asked = places.iter().map(|p| (p.path.clone(), p.clone())).collect();
    each(asked, WAIT, look)
        .into_iter()
        .zip(places)
        .filter_map(|(answer, place)| {
            answer.unwrap_or_else(|| {
                matches!(place.kind, PlaceKind::Library | PlaceKind::Mount | PlaceKind::System).then_some(place)
            })
        })
        .collect()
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
    let home = home.filter(|h| h.is_absolute() && h.parent().is_some());
    if let Some(home) = home.and_then(|h| h.to_str().map(str::to_owned)) {
        found.push(Place::new("Home", home.clone(), PlaceKind::Home));
        for name in ["Movies", "Videos", "Music", "Pictures"] {
            let at = Path::new(&home).join(name);
            if let Some(at) = at.to_str() {
                found.push(Place::new(name, at, PlaceKind::Home));
            }
        }
    }
    if container {
        let text = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
        // Where the server keeps its own things is no place for media.
        let program = std::env::current_exe().unwrap_or_default();
        found.extend(mounted(&text).into_iter().filter(|p| {
            let at = Path::new(&p.path);
            !program.starts_with(at) && (data.as_os_str().is_empty() || !at.starts_with(data))
        }));
        found.push(Place::new("/", "/", PlaceKind::System));
    } else {
        found.extend(drives());
    }
    found.sort_by_key(|p| p.kind);
    measured(found)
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
    fs::read_to_string("/proc/self/mountinfo").map(|text| mounts(&text)).unwrap_or_default()
}

/// Every drive letter, with the name and the room of those in the system's drive list. A network drive isn't in that
/// list, so each letter is still looked at, within the deadline.
#[cfg(windows)]
fn drives() -> Vec<Place> {
    /// The volumes by where they are mounted: their label, free bytes and size.
    fn volumes(_: ()) -> BTreeMap<String, (String, u64, u64)> {
        let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() else { return BTreeMap::new() };
        disks
            .iter()
            .map(|d| {
                let at = d.mount_point().to_string_lossy().to_uppercase();
                let label = d.name().to_string_lossy().into_owned();
                (at, (label, d.available_space(), d.total_space()))
            })
            .collect()
    }
    let listed = each(vec![("the volumes".to_owned(), ())], WAIT, volumes);
    let listed = listed.into_iter().flatten().next().unwrap_or_default();
    ('A'..='Z')
        .map(|letter| {
            let root = windows_root(letter);
            let volume = listed.get(&root);
            let label = volume.map_or("", |v| v.0.as_str());
            let mut place = Place::new(windows_name(label, letter), root.clone(), PlaceKind::Drive);
            // An empty card reader may be listed with no room at all.
            if let Some((_, free, total)) = volume.filter(|v| v.2 > 0) {
                (place.free, place.size) = (Some(*free), Some(*total));
            }
            place.aside = label.eq_ignore_ascii_case("Recovery");
            place
        })
        .collect()
}

/// The top folder of a Windows drive, written as the drive list writes it.
#[cfg(any(windows, test))]
fn windows_root(letter: char) -> String {
    format!("{letter}:\\")
}

/// A Windows drive as people know it: its label with its letter, or the letter alone.
#[cfg(any(windows, test))]
fn windows_name(label: &str, letter: char) -> String {
    if label.is_empty() { format!("{letter}:") } else { format!("{label} ({letter}:)") }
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
    "fuse.gvfsd-fuse",
    "fuse.lxcfs",
    "fuse.portal",
    "fuse.snapfuse",
    "fusectl",
    "hugetlbfs",
    "mqueue",
    "nfsd",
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

/// One mount in what `/proc/self/mountinfo` says.
struct Mount<'a> {
    at: String,
    /// The disk's numbers, the same for every mount of one disk.
    disk: &'a str,
    /// The folder of the disk that is mounted.
    root: &'a str,
    kind: &'a str,
    read_only: bool,
}

/// What is seen at each mount point: what was mounted there last.
fn mount_table(text: &str) -> Vec<Mount<'_>> {
    let mut found: Vec<Mount<'_>> = Vec::new();
    for line in text.lines() {
        // "id parent device root mount-point options [more…] - type source super-options"
        let Some((before, after)) = line.split_once(" - ") else { continue };
        let mut before = before.split_whitespace().skip(2);
        let (Some(disk), Some(root), Some(at), Some(options)) =
            (before.next(), before.next(), before.next(), before.next())
        else {
            continue;
        };
        let mut after = after.split_whitespace();
        let Some(kind) = after.next() else { continue };
        let above = after.nth(1).unwrap_or_default();
        let at = unescape(at);
        let read_only = [options, above].iter().any(|list| list.split(',').any(|o| o == "ro"));
        found.retain(|m| m.at != at);
        found.push(Mount { at, disk, root, kind, read_only });
    }
    found
}

/// Whether a Linux mount point is one of the system's own. A disk mounted further down under /var, such as one of the
/// people's, is not.
fn system_mount(at: &str) -> bool {
    const TREES: &[&str] = &[
        "/boot",
        "/efi",
        "/recovery",
        "/etc",
        "/usr",
        "/sysroot",
        "/nix/store",
        "/snap",
        "/tmp",
        "/var/tmp",
        "/var/log",
        "/var/cache",
        "/var/lib/docker",
        "/var/lib/containers",
        "/var/lib/snapd",
    ];
    at == "/var" || within(at, TREES)
}

/// How useful a mount point is of one disk: the smallest is kept.
fn rank<'a>(m: &'a Mount<'_>) -> (bool, u8, bool, usize, &'a str) {
    let at = m.at.as_str();
    let system = system_mount(at);
    let class = if at == "/" {
        0
    } else if within(at, &["/mnt", "/media", "/run/media", "/var/mnt", "/var/run/media"]) {
        1
    } else if within(at, &["/home", "/var/home", "/srv"]) {
        2
    } else {
        3
    };
    (system, class, m.root != "/", at.len(), at)
}

/// The mount points of real file systems, each disk once at its most useful one, the system's own set aside.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn mounts(text: &str) -> Vec<Place> {
    let mut table = mount_table(text);
    table.retain(|m| !NOT_DISKS.contains(&m.kind) && !within(&m.at, &["/proc", "/sys", "/dev"]));
    let mut best: BTreeMap<&str, &Mount<'_>> = BTreeMap::new();
    for m in &table {
        let kept = best.entry(m.disk).or_insert(m);
        if rank(m) < rank(kept) {
            *kept = m;
        }
    }
    table
        .iter()
        .filter(|m| best[m.disk].at == m.at)
        .map(|m| {
            let mut place = Place::new(named(&m.at), m.at.clone(), PlaceKind::Drive);
            place.read_only = Some(m.read_only);
            place.aside = system_mount(&m.at);
            place
        })
        .collect()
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
    let mut found: Vec<Place> = mount_table(text)
        .into_iter()
        .filter(|m| m.at != "/" && !NOT_DISKS.contains(&m.kind) && !within(&m.at, OWN))
        .map(|m| {
            let mut place = Place::new(named(&m.at), m.at, PlaceKind::Mount);
            place.read_only = Some(m.read_only);
            place
        })
        .collect();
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

    fn paths(places: &[Place]) -> Vec<(&str, &str, bool)> {
        places.iter().map(|p| (p.name.as_str(), p.path.as_str(), p.aside)).collect()
    }

    #[test]
    fn mounts_are_the_real_file_systems() {
        let text = "\
20 1 0:20 / /sys rw - sysfs sysfs rw\n\
21 1 0:21 / /proc rw - proc proc rw\n\
22 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
23 22 0:25 / /run rw - tmpfs tmpfs rw\n\
24 22 8:17 / /mnt/My\\040Disk rw - ext4 /dev/sdb1 rw\n\
25 22 0:40 / /mnt/c rw - 9p C:\\ rw\n\
26 22 0:41 / /var/lib/x rw - overlay overlay rw\n\
27 23 0:42 / /run/user/1000/doc rw - fuse.portal portal rw\n\
28 22 8:33 / /media/card ro - vfat /dev/sdc1 rw\n";
        let found = mounts(text);
        assert_eq!(
            paths(&found),
            [
                ("/", "/", false),
                ("My Disk", "/mnt/My Disk", false),
                ("c", "/mnt/c", false),
                ("card", "/media/card", false)
            ]
        );
        assert_eq!(found[3].read_only, Some(true));
    }

    #[test]
    fn a_disk_mounted_several_times_is_listed_once_at_its_most_useful_place() {
        // Subvolumes of one disk, a disk bound a second time elsewhere, and a disk seen only through folders.
        let text = "\
30 1 0:30 /root / rw - btrfs /dev/sda3 rw\n\
31 30 0:30 /home /home rw - btrfs /dev/sda3 rw\n\
32 30 0:30 /log /var/log rw - btrfs /dev/sda3 rw\n\
33 30 8:17 /shows /srv/shows rw - ext4 /dev/sdb1 rw\n\
34 30 8:17 / /mnt/data rw - ext4 /dev/sdb1 rw\n\
35 30 8:33 /one /opt/a-long-way/one rw - ext4 /dev/sdc1 rw\n\
36 30 8:33 /two /opt/two rw - ext4 /dev/sdc1 rw\n";
        assert_eq!(paths(&mounts(text)), [("/", "/", false), ("data", "/mnt/data", false), ("two", "/opt/two", false)]);
    }

    #[test]
    fn the_systems_own_volumes_are_aside_and_no_other_disk_is_hidden() {
        // An image-based system: its top folder is a layer, and one disk is under several of its folders.
        let text = "\
40 1 0:50 / / rw - overlay composefs ro\n\
41 40 0:30 / /sysroot ro - btrfs /dev/sda3 rw\n\
42 40 0:30 /etc /etc rw - btrfs /dev/sda3 rw\n\
43 40 0:30 /var /var rw - btrfs /dev/sda3 rw\n\
44 40 0:30 /home /var/home rw - btrfs /dev/sda3 rw\n\
45 40 259:2 / /boot rw - ext4 /dev/sda2 rw\n\
46 45 259:1 / /boot/efi rw - vfat /dev/sda1 rw\n\
47 40 8:17 / /var/lib/films rw - xfs /dev/sdb1 rw\n\
48 40 8:33 / /var rw - xfs /dev/sdc1 rw\n";
        assert_eq!(
            paths(&mounts(text)),
            [
                ("home", "/var/home", false),
                ("boot", "/boot", true),
                ("efi", "/boot/efi", true),
                ("films", "/var/lib/films", false),
                ("var", "/var", true),
            ]
        );
    }

    #[test]
    fn a_windows_drive_is_written_as_the_drive_list_writes_it() {
        assert_eq!(windows_root('C'), "C:\\");
        assert_eq!(windows_root('D').chars().count(), 3);
    }

    fn nap(milliseconds: u64) -> u64 {
        std::thread::sleep(Duration::from_millis(milliseconds));
        milliseconds
    }

    #[test]
    fn a_place_that_hangs_holds_up_nothing_and_is_not_asked_again() {
        let wait = Duration::from_millis(500);
        let items = || vec![("test: quick".to_owned(), 0), ("test: stuck".to_owned(), 60_000)];
        let started = Instant::now();
        assert_eq!(each(items(), wait, nap), [Some(0), None]);
        assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());
        // Still stuck: only the quick one is asked, so the answer is there at once.
        let again = Instant::now();
        assert_eq!(each(items(), Duration::from_millis(400), nap), [Some(0), None]);
        assert!(again.elapsed() < wait, "{:?}", again.elapsed());
    }

    #[test]
    fn many_are_asked_by_a_few_threads_and_one_that_hangs_costs_only_itself() {
        let mut items: Vec<_> = (0..300).map(|i| (format!("test: many {i}"), 0)).collect();
        items[1].1 = 60_000;
        let answers = some_at_once(items, Duration::from_secs(2), 3, nap);
        assert_eq!(answers.iter().filter(|a| a.is_some()).count(), 299);
        assert_eq!(answers[1], None);
        assert_eq!(in_time("test: many 1".into(), 0, Duration::from_secs(1), nap), None, "still stuck, so not asked");
        assert_eq!(in_time("test: one".into(), 0, Duration::from_secs(5), nap), Some(0));
    }

    #[test]
    fn what_is_no_folder_is_no_place_unless_it_is_a_librarys() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("file"), "x").unwrap();
        for name in ["file", "gone"] {
            let at = root.path().join(name);
            for kind in [PlaceKind::Mount, PlaceKind::Home, PlaceKind::Drive] {
                assert_eq!(look(Place::new(name, at.to_str().unwrap(), kind)), None, "{name} {kind:?}");
            }
            assert!(look(Place::new(name, at.to_str().unwrap(), PlaceKind::Library)).is_some());
        }
    }

    #[test]
    fn a_windows_drive_is_known_by_its_label_and_letter() {
        assert_eq!(windows_name("", 'C'), "C:");
        assert_eq!(windows_name("Spare", 'D'), "Spare (D:)");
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
