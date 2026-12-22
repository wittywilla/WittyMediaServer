// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looking into the server's folders for an administrator who is choosing a library's folders or a disc to check.
//! Only names are read, never what is in a file.

use std::{
    fs,
    path::{Component, MAIN_SEPARATOR, Path, PathBuf},
};

use wms_diag::diagnoser::discs::{self, DiscKind, ImageFormat};

/// How many entries one answer holds.
pub(crate) const LIMIT: usize = 5000;

/// What separates the parts of a path here.
pub(crate) const SEP: char = MAIN_SEPARATOR;

/// What a listing shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Every folder and file.
    All,
    /// Only folders and disc images, with each disc marked.
    Discs,
}

/// What kind of disc an entry is, in [`Mode::Discs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Disc {
    /// A folder that is or holds `VIDEO_TS`.
    Dvd,
    /// A folder that is or holds `BDMV`.
    Bluray,
    /// A disc image, by its extension.
    Image,
}

/// One folder or file.
#[derive(Debug, PartialEq)]
pub(crate) struct Entry {
    pub name: String,
    pub path: String,
    pub dir: bool,
    /// In [`Mode::Discs`], what kind of disc it is.
    pub disc: Option<Disc>,
    /// For a disc image, its size in bytes.
    pub size: Option<u64>,
}

/// A folder, as it was found.
#[derive(Debug)]
pub(crate) struct Listing {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<Entry>,
    /// Whether there were more than [`LIMIT`].
    pub more: bool,
}

/// Why a path can't be listed. Each says it in words fit to show.
#[derive(Debug, PartialEq)]
pub(crate) enum Refused {
    NotAbsolute,
    Missing,
    NotFolder,
    NotText,
    Unreadable,
    Hidden,
}

impl Refused {
    pub(crate) fn words(&self) -> &'static str {
        match self {
            Refused::NotAbsolute => "The path has to be a whole one, starting at the top of a drive or the root.",
            Refused::Missing => "There's no such folder.",
            Refused::NotFolder => "That's a file, not a folder.",
            Refused::NotText => "That path has characters that can't be shown.",
            Refused::Unreadable => "The server isn't allowed to open that folder.",
            Refused::Hidden => "That's a name that starts with a dot, which the list never shows.",
        }
    }
}

/// The folder at `path`, with its folders first and then its files, each by name. Names that aren't text are left
/// out, and so are names that start with a dot unless `hidden` asks for them. In [`Mode::Discs`] only folders and disc
/// images are listed, and each disc is marked: a folder by whether it is or holds `VIDEO_TS` or `BDMV`, an image by its
/// extension.
pub(crate) fn list(path: &str, mode: Mode, hidden: bool) -> Result<Listing, Refused> {
    if !Path::new(path).is_absolute() {
        return Err(Refused::NotAbsolute);
    }
    let canonical = fs::canonicalize(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Refused::Missing,
        std::io::ErrorKind::NotADirectory => Refused::NotFolder,
        _ => Refused::Unreadable,
    })?;
    if !canonical.is_dir() {
        return Err(Refused::NotFolder);
    }
    let here = plain(canonical.to_str().ok_or(Refused::NotText)?);
    let parent = canonical.parent().and_then(Path::to_str).map(plain);
    let read = fs::read_dir(&canonical).map_err(|_| Refused::Unreadable)?;

    let mut entries = Vec::new();
    for entry in read.flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        if !hidden && name.starts_with('.') {
            continue;
        }
        let Ok(kind) = entry.file_type() else { continue };
        // A link is a folder only when what it leads to is one.
        let dir =
            if kind.is_symlink() { fs::canonicalize(entry.path()).is_ok_and(|to| to.is_dir()) } else { kind.is_dir() };
        let (disc, size) = match mode {
            Mode::All => (None, None),
            Mode::Discs if dir => (discs::folder_kind(&entry.path()).map(mark), None),
            Mode::Discs => {
                if ImageFormat::of_name(&name).is_none() {
                    continue;
                }
                // Through a link, as what it leads to is the image.
                (Some(Disc::Image), fs::metadata(entry.path()).ok().map(|m| m.len()))
            }
        };
        let Some(path) = entry.path().to_str().map(plain) else { continue };
        entries.push(Entry { name, path, dir, disc, size });
    }
    entries.sort_by_cached_key(|e| (!e.dir, e.name.to_lowercase(), e.name.clone()));
    let more = entries.len() > LIMIT;
    entries.truncate(LIMIT);
    Ok(Listing { path: here, parent, entries, more })
}

fn mark(kind: DiscKind) -> Disc {
    match kind {
        DiscKind::DvdFolder => Disc::Dvd,
        DiscKind::BlurayFolder => Disc::Bluray,
        DiscKind::Image(_) => Disc::Image,
    }
}

/// A folder or file an administrator picked from a listing, whole, under the same rules: an absolute path that exists
/// and can be shown, and not a name that starts with a dot, which a listing never shows. A folder it's in may have one,
/// as a listing may be asked for anywhere.
pub(crate) fn pick(path: &str) -> Result<PathBuf, Refused> {
    let asked = Path::new(path);
    if !asked.is_absolute() {
        return Err(Refused::NotAbsolute);
    }
    let canonical = fs::canonicalize(asked).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Refused::Missing,
        _ => Refused::Unreadable,
    })?;
    let dotted = |p: &Path| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.'));
    let last_asked = asked.components().next_back().filter(|c| matches!(c, Component::Normal(_)));
    if dotted(&canonical) || last_asked.is_some_and(|c| dotted(Path::new(c.as_os_str()))) {
        return Err(Refused::Hidden);
    }
    let shown = plain(canonical.to_str().ok_or(Refused::NotText)?);
    Ok(PathBuf::from(shown))
}

/// A path without Windows' `\\?\` prefix, which `canonicalize` adds and no one wants to read.
pub(crate) fn plain(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    match path.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest.to_owned(),
        _ => path.to_owned(),
    }
}

/// A place to start from.
#[derive(Debug, PartialEq)]
pub(crate) struct Place {
    pub name: String,
    pub path: String,
}

/// The server user's home folder and what is mounted, where they are folders that exist.
pub(crate) fn places() -> Vec<Place> {
    let mut found = Vec::new();
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(std::path::PathBuf::from);
    if let Some(home) = home.filter(|h| h.is_absolute() && h.is_dir()).and_then(|h| h.to_str().map(str::to_owned)) {
        found.push(Place { name: "Home".into(), path: home });
    }
    found.extend(volumes());
    found
}

#[cfg(target_os = "macos")]
fn volumes() -> Vec<Place> {
    let Ok(read) = fs::read_dir("/Volumes") else { return Vec::new() };
    let mut found: Vec<Place> = read
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let name = e.file_name().into_string().ok().filter(|n| !n.starts_with('.'))?;
            Some(Place { path: e.path().to_str()?.to_owned(), name })
        })
        .collect();
    found.sort_by_cached_key(|p| p.name.to_lowercase());
    found
}

#[cfg(target_os = "linux")]
fn volumes() -> Vec<Place> {
    fs::read_to_string("/proc/self/mounts").map(|text| mounts(&text)).unwrap_or_default()
}

#[cfg(windows)]
fn volumes() -> Vec<Place> {
    ('A'..='Z')
        .map(|letter| format!(r"{letter}:\"))
        .filter(|root| Path::new(root).exists())
        .map(|root| Place { name: root.trim_end_matches('\\').to_owned(), path: root })
        .collect()
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn volumes() -> Vec<Place> {
    Vec::new()
}

/// File systems that hold no one's files: the kernel's own, memory and containers' layers.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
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

/// The mount points of real file systems in what `/proc/self/mounts` says.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn mounts(text: &str) -> Vec<Place> {
    let mut found: Vec<Place> = Vec::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let (Some(_), Some(at), Some(kind)) = (fields.next(), fields.next(), fields.next()) else { continue };
        if NOT_DISKS.contains(&kind) {
            continue;
        }
        let at = unescape(at);
        if ["/proc", "/sys", "/dev"].iter().any(|top| at == *top || at.starts_with(&format!("{top}/"))) {
            continue;
        }
        if found.iter().any(|p| p.path == at) {
            continue;
        }
        let name = if at == "/" { "/".to_owned() } else { at.rsplit('/').next().unwrap_or(&at).to_owned() };
        found.push(Place { name, path: at });
    }
    found
}

/// A mount point as `/proc` writes it, with a space as `\040`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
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

/// What came of asking for a folder with the desktop's own window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    /// This folder.
    Folder(std::path::PathBuf),
    /// The window was closed without choosing.
    Nothing,
    /// There is no desktop to show a window on, such as for a service or in a container.
    NoDesktop,
}

/// Asks for a folder with the desktop's own window, one at a time.
#[derive(Clone)]
pub struct FolderPicker {
    ask: std::sync::Arc<dyn Fn() -> Picked + Send + Sync>,
    open: std::sync::Arc<tokio::sync::Mutex<()>>,
}

impl std::fmt::Debug for FolderPicker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FolderPicker").finish_non_exhaustive()
    }
}

impl FolderPicker {
    /// One that shows its window with `ask`, which waits until it's closed.
    pub(crate) fn new(ask: impl Fn() -> Picked + Send + Sync + 'static) -> FolderPicker {
        FolderPicker { ask: std::sync::Arc::new(ask), open: std::sync::Arc::default() }
    }

    /// What was chosen; nothing when a window is open already. The window stays "open" until it's closed, also when
    /// whoever asked is gone.
    pub(crate) async fn pick(&self) -> Option<Picked> {
        let open = self.open.clone().try_lock_owned().ok()?;
        let ask = self.ask.clone();
        let asked = tokio::task::spawn_blocking(move || {
            let _open = open;
            ask()
        });
        Some(asked.await.unwrap_or(Picked::NoDesktop))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn folders_come_first_each_by_name_and_dots_are_left_out() {
        let root = tempfile::tempdir().unwrap();
        for dir in ["beta", "Alpha", ".hidden"] {
            fs::create_dir(root.path().join(dir)).unwrap();
        }
        for file in ["zed.txt", "Apple.txt", ".secret"] {
            fs::write(root.path().join(file), "x").unwrap();
        }
        let listing = list(root.path().to_str().unwrap(), Mode::All, false).unwrap();
        let names: Vec<_> = listing.entries.iter().map(|e| (e.name.as_str(), e.dir)).collect();
        assert_eq!(names, [("Alpha", true), ("beta", true), ("Apple.txt", false), ("zed.txt", false)]);
        assert!(!listing.more);
        assert!(listing.parent.is_some());
    }

    #[test]
    fn what_cant_be_listed_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("a.txt");
        fs::write(&file, "x").unwrap();
        assert_eq!(list("relative/folder", Mode::All, false).unwrap_err(), Refused::NotAbsolute);
        assert_eq!(list("", Mode::All, false).unwrap_err(), Refused::NotAbsolute);
        assert_eq!(list(root.path().join("nope").to_str().unwrap(), Mode::All, false).unwrap_err(), Refused::Missing);
        assert_eq!(list(file.to_str().unwrap(), Mode::All, false).unwrap_err(), Refused::NotFolder);
    }

    #[test]
    fn the_list_is_cut_at_the_limit() {
        let root = tempfile::tempdir().unwrap();
        for i in 0..LIMIT + 3 {
            fs::write(root.path().join(format!("f{i:05}")), "").unwrap();
        }
        let listing = list(root.path().to_str().unwrap(), Mode::All, false).unwrap();
        assert_eq!(listing.entries.len(), LIMIT);
        assert!(listing.more);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_a_folder_only_when_it_leads_to_one_and_keeps_its_own_path() {
        #[cfg(target_os = "linux")]
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let canonical = fs::canonicalize(root.path()).unwrap();
        fs::create_dir(canonical.join("real")).unwrap();
        fs::write(canonical.join("file"), "x").unwrap();
        symlink(canonical.join("real"), canonical.join("to-folder")).unwrap();
        symlink(canonical.join("file"), canonical.join("to-file")).unwrap();
        symlink(canonical.join("gone"), canonical.join("to-nothing")).unwrap();
        // A name that isn't text is left out, not a failure. (macOS refuses to make one.)
        #[cfg(target_os = "linux")]
        fs::write(canonical.join(std::ffi::OsStr::from_bytes(b"bad-\xff")), "x").unwrap();
        let listing = list(canonical.to_str().unwrap(), Mode::All, false).unwrap();
        let find = |name: &str| listing.entries.iter().find(|e| e.name == name).unwrap();
        assert!(find("to-folder").dir);
        assert_eq!(find("to-folder").path, canonical.join("to-folder").to_str().unwrap());
        assert!(!find("to-file").dir);
        assert!(!find("to-nothing").dir);
        assert_eq!(listing.entries.len(), 5);
    }

    #[test]
    fn in_discs_mode_only_folders_and_disc_images_are_listed_and_discs_are_marked() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("A dvd").join("VIDEO_TS")).unwrap();
        fs::create_dir_all(root.path().join("A bluray").join("BDMV")).unwrap();
        fs::create_dir_all(root.path().join("BDMV")).unwrap();
        fs::create_dir_all(root.path().join("plain")).unwrap();
        fs::write(root.path().join("disc.iso"), [0u8; 2048]).unwrap();
        fs::write(root.path().join("tracks.CUE"), "x").unwrap();
        fs::write(root.path().join("notes.txt"), "x").unwrap();
        fs::write(root.path().join(".hidden.iso"), "x").unwrap();
        let listing = list(root.path().to_str().unwrap(), Mode::Discs, false).unwrap();
        let found: Vec<_> = listing.entries.iter().map(|e| (e.name.as_str(), e.dir, e.disc, e.size)).collect();
        assert_eq!(
            found,
            [
                ("A bluray", true, Some(Disc::Bluray), None),
                ("A dvd", true, Some(Disc::Dvd), None),
                ("BDMV", true, Some(Disc::Bluray), None),
                ("plain", true, None, None),
                ("disc.iso", false, Some(Disc::Image), Some(2048)),
                ("tracks.CUE", false, Some(Disc::Image), Some(1)),
            ]
        );
        // Without it, nothing is marked and every file is there.
        let all = list(root.path().to_str().unwrap(), Mode::All, false).unwrap();
        assert!(all.entries.iter().all(|e| e.disc.is_none() && e.size.is_none()));
        assert_eq!(all.entries.len(), 7);
    }

    #[test]
    fn a_pick_follows_the_listings_rules() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join(".secret").join("VIDEO_TS")).unwrap();
        fs::write(root.path().join("disc.iso"), "x").unwrap();
        let canonical = fs::canonicalize(root.path()).unwrap();
        assert_eq!(pick("relative.iso").unwrap_err(), Refused::NotAbsolute);
        assert_eq!(pick(root.path().join(".secret").to_str().unwrap()).unwrap_err(), Refused::Hidden);
        assert_eq!(pick(root.path().join("gone.iso").to_str().unwrap()).unwrap_err(), Refused::Missing);
        let shown = PathBuf::from(plain(canonical.join("disc.iso").to_str().unwrap()));
        assert_eq!(pick(root.path().join("disc.iso").to_str().unwrap()).unwrap(), shown);
        // Inside a folder with a dot, as a listing may be asked for anywhere; and through `..`, made whole.
        fs::create_dir_all(root.path().join(".secret").join("inner")).unwrap();
        fs::write(root.path().join(".secret").join("inner").join("disc.iso"), "x").unwrap();
        let inner = root.path().join(".secret").join("inner").join("..").join("inner").join("disc.iso");
        let shown = PathBuf::from(plain(canonical.join(".secret").join("inner").join("disc.iso").to_str().unwrap()));
        assert_eq!(pick(inner.to_str().unwrap()).unwrap(), shown);
    }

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
    fn windows_prefixes_are_dropped() {
        assert_eq!(plain(r"\\?\C:\Users"), r"C:\Users");
        assert_eq!(plain(r"\\?\UNC\box\share"), r"\\box\share");
        assert_eq!(plain("/home/a"), "/home/a");
    }
}
