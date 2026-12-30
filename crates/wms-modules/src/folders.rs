// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's folders, for modules: what a page for administrators shows of them (`listPlaces`, `listFolder`), how
//! much room there is where a folder setting points (`getFolderSpace`), and which folders a module may be given to
//! write to. Only names, sizes and times are read, never what is in a file.

use crate::{
    Inner, LibraryFolders,
    data::Failed,
    folder_places::{self, PlaceKind},
    host::Call,
    native::apart,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{DirEntry, Metadata},
    path::{Path, PathBuf},
    time::Duration,
};
use witty_api::{
    Problem,
    host::{Drive, Folder, FolderAccess, FolderEntry, FolderSpace, ListFolderParams, Place, Places},
};
use witty_manifest::Manifest;

/// The most of a folder that is read: past this the rest is left out, so a folder of millions of files doesn't fill
/// the memory.
const MOST_READ: usize = 50_000;

/// How long a folder is waited for before it is said not to answer: a drive that sleeps needs some seconds to wake.
const OPEN_TIME: Duration = Duration::from_secs(15);
/// How long a page's entries are waited for. Past it, one that didn't answer is told by its name alone.
const DETAILS_TIME: Duration = Duration::from_secs(5);
/// How many entries are asked about at once: over a network each question waits for its own answer.
const AT_ONCE: usize = 8;

/// Whether a path is on another computer: it starts with two slashes, however they are written. Windows' own long
/// form of a drive's path (`\\?\C:\…`) is this computer's.
fn on_network(path: &str) -> bool {
    let p = path.trim().replace('/', "\\");
    if !p.starts_with(r"\\") {
        return false;
    }
    let long = p.strip_prefix(r"\\?\").or_else(|| p.strip_prefix(r"\\.\")).map(str::as_bytes);
    !long.is_some_and(|b| matches!(b, [d, b':'] | [d, b':', b'\\', ..] if d.is_ascii_alphabetic()))
}

/// Names nobody keeps media in: those with a dot or a dollar first, and what Windows keeps for itself.
fn hidden_name(name: &str) -> bool {
    const SYSTEM: [&str; 7] = [
        "system volume information",
        "recovery",
        "config.msi",
        "pagefile.sys",
        "hiberfil.sys",
        "swapfile.sys",
        "dumpstack.log.tmp",
    ];
    name.starts_with(['.', '$']) || SYSTEM.contains(&name.to_lowercase().as_str())
}

#[cfg(windows)]
fn hidden(name: &str, e: &DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    // It came with the name, so nothing more is asked of the disk.
    hidden_name(name) || e.metadata().is_ok_and(|m| m.file_attributes() & 0x2 != 0)
}

#[cfg(not(windows))]
fn hidden(name: &str, _: &DirEntry) -> bool {
    hidden_name(name)
}

fn whole_number(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// A list of places as a module is told it: the drives with their room, and the usual folders or what a container was
/// given. What is of no use to choose is left out, and so is the top of a container.
fn listed(found: Vec<folder_places::Place>) -> Places {
    let mut all = Places::default();
    for p in found.into_iter().filter(|p| !p.aside) {
        let kind = match p.kind {
            PlaceKind::Drive => {
                // An empty card reader has no room at all.
                if let (Some(free), Some(total @ 1..)) = (p.free, p.size) {
                    let (free, total) = (whole_number(free), whole_number(total));
                    all.drives.push(Drive { path: p.path, label: p.name, free, total });
                }
                continue;
            }
            PlaceKind::Home if p.name == "Home" => "home",
            PlaceKind::Home => "media",
            PlaceKind::Mount => "folder",
            PlaceKind::Library | PlaceKind::System => continue,
        };
        all.folders.push(Place { kind: kind.into(), name: p.name, path: p.path });
    }
    all
}

/// What the server is, as far as a folder it can't read depends on it.
#[derive(Debug, Clone, Default)]
struct Here {
    /// It runs in a container, where a folder that can't be read is most often one whose owner isn't the server's
    /// user, and an empty one a drive that wasn't mounted.
    container: bool,
    /// The user, the group and the other groups it runs as, where the system says.
    #[cfg_attr(not(unix), expect(dead_code, reason = "only Unix has such numbers to compare"))]
    runs_as: Option<(u32, u32, Vec<u32>)>,
}

impl Here {
    fn now() -> Here {
        let container = Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists();
        Here { container, runs_as: std::fs::read_to_string("/proc/self/status").ok().and_then(|t| runs_as(&t)) }
    }

    /// The numbers to compare, for the folder in the way.
    #[cfg(unix)]
    fn access(&self, folder: &Path) -> Option<FolderAccess> {
        use std::os::unix::fs::MetadataExt;
        let (uid, gid, groups) = self.runs_as.as_ref().filter(|_| self.container)?;
        let owner = std::fs::metadata(folder).ok()?;
        Some(FolderAccess {
            folder: folder.to_string_lossy().into_owned(),
            uid: (*uid).into(),
            gid: (*gid).into(),
            groups: groups.iter().map(|g| i64::from(*g)).collect(),
            owner_uid: owner.uid().into(),
            owner_gid: owner.gid().into(),
        })
    }

    #[cfg(not(unix))]
    fn access(&self, _: &Path) -> Option<FolderAccess> {
        None
    }
}

/// The effective user and group, and the other groups, in `/proc/self/status`.
fn runs_as(status: &str) -> Option<(u32, u32, Vec<u32>)> {
    let numbers = |name: &str| -> Option<Vec<u32>> {
        let line = status.lines().find_map(|l| l.strip_prefix(name))?;
        Some(line.split_whitespace().filter_map(|n| n.parse().ok()).collect())
    };
    let (uid, gid) = (*numbers("Uid:")?.get(1)?, *numbers("Gid:")?.get(1)?);
    let groups = numbers("Groups:").unwrap_or_default().into_iter().filter(|g| *g != gid).collect();
    Some((uid, gid, groups))
}

/// Whether something is mounted on a folder: it is on another device than the one above it.
#[cfg(unix)]
fn is_mount(folder: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let device = |p: &Path| std::fs::metadata(p).ok().map(|m| m.dev());
    let above = folder.parent().and_then(device);
    above.is_some() && device(folder).is_some_and(|d| Some(d) != above)
}

#[cfg(not(unix))]
fn is_mount(_: &Path) -> bool {
    false
}

/// A path as it was typed, without the spaces around it. On Windows a drive's letter alone is the drive.
fn typed(path: &str) -> String {
    let p = path.trim();
    if !cfg!(windows) {
        return p.to_owned();
    }
    let p = p.replace('/', "\\");
    if p.len() == 2 && p.ends_with(':') { p + "\\" } else { p }
}

/// The path that is meant: as it was typed, or with the spaces at its end where there is a folder by just that name.
fn meant(path: &str) -> String {
    let (tidy, exact) = (typed(path), path.trim_start());
    let spaced = !cfg!(windows) && exact != tidy && Path::new(exact).is_absolute();
    if spaced && std::fs::symlink_metadata(exact).is_ok() { exact.to_owned() } else { tidy }
}

/// One name in a folder.
struct Name {
    name: String,
    path: PathBuf,
    link: bool,
    /// A folder, or a link to one.
    dir: bool,
    hidden: bool,
}

/// What came of opening a folder: its names, in order, or what is said when there is nothing to list.
enum Opened {
    Names(String, Vec<Name>),
    Nothing(Folder),
}

/// Opens a folder and puts its names in order: folders first, then files, each by name. Only links are asked about, for
/// whether they lead to a folder; what kind the others are comes with their names.
fn open(path: &str, show_hidden: bool, here: &Here) -> Result<Opened, Problem> {
    use std::io::ErrorKind::{NotFound, PermissionDenied};
    let given = meant(path);
    let path = Path::new(&given);
    // Nothing to list, and why. `way` is the folder that is in the way.
    let nothing = |note: &str, way: Option<&Path>| {
        Opened::Nothing(Folder {
            path: given.clone(),
            note: Some(note.into()),
            access: way.and_then(|w| here.access(w)),
            ..Default::default()
        })
    };
    match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => {
            return Err(Problem::new(400, "WM4006", "Not a folder", format!("{given:?} isn't a folder"))
                .fix("List the folder that holds it: the path without its last name."));
        }
        // One above it can't be gone through: the nearest that can be seen is in the way.
        Err(e) if e.kind() == PermissionDenied => {
            return Ok(nothing("denied", path.ancestors().skip(1).find(|a| std::fs::metadata(a).is_ok())));
        }
        Err(e) if e.kind() == NotFound => {
            return Err(Problem::new(404, "WM4001", "It isn't there", format!("there is no folder {given:?}")));
        }
        Err(e) => return Err(Problem::mismatch(format!("{given:?}: {e}"))),
    }
    let read = match std::fs::read_dir(path) {
        Ok(r) => r,
        Err(e) if e.kind() == PermissionDenied => return Ok(nothing("denied", Some(path))),
        Err(e) => return Err(Problem::mismatch(format!("{given:?}: {e}"))),
    };
    let mut read = read.flatten().take(MOST_READ).peekable();
    if read.peek().is_none() && here.container && is_mount(path) {
        return Ok(nothing("empty-mount", Some(path)));
    }
    let mut all: Vec<Name> = read
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let hidden = hidden(&name, &e);
            let kind = e.file_type().ok().filter(|_| show_hidden || !hidden)?;
            Some(Name { name, path: e.path(), link: kind.is_symlink(), dir: kind.is_dir(), hidden })
        })
        .collect();
    let links: Vec<usize> = (0..all.len()).filter(|&i| all[i].link).collect();
    let asked = links.iter().map(|&i| (all[i].path.to_string_lossy().into_owned(), all[i].path.clone())).collect();
    let folders = folder_places::some_at_once(asked, DETAILS_TIME, AT_ONCE, |path| path.is_dir());
    for (i, dir) in links.into_iter().zip(folders) {
        all[i].dir = dir.unwrap_or(false);
    }
    all.sort_by_cached_key(|e| (!e.dir, e.name.to_lowercase(), e.name.clone()));
    Ok(Opened::Names(given, all))
}

/// One entry of a folder. One that went while the folder was read, or that doesn't answer, is told by its name alone, so
/// that a page is never shorter than what was left out of it.
fn entry(e: Name, asked: Option<(Option<Metadata>, bool)>) -> FolderEntry {
    let (m, there) = asked.unwrap_or((None, false));
    let link = e.link.then_some(match there {
        true if e.dir => "dir",
        true => "file",
        false => "missing",
    });
    FolderEntry {
        dir: e.dir,
        size: m.as_ref().filter(|m| !m.is_dir()).map(|m| whole_number(m.len())),
        modified: m.and_then(|m| m.modified().ok()).and_then(|t| jiff::Timestamp::try_from(t).ok()),
        hidden: e.hidden,
        link: link.map(Into::into),
        path: e.path.to_string_lossy().into_owned(),
        name: e.name,
    }
}

/// A page of a folder: folders first, then files, each by name.
fn folder(q: &ListFolderParams, here: &Here) -> Result<Folder, Problem> {
    if on_network(&q.path) {
        let why = format!("{:?} is on the network, and only this computer's own folders are listed", q.path);
        return Err(Problem::new(400, "WM4005", "A network path", why)
            .fix("Mount the share on this computer and give the path it has here."));
    }
    let given = typed(&q.path);
    if given.contains('\0') || !Path::new(&given).is_absolute() {
        return Err(Problem::mismatch("path must be a whole path on this computer"));
    }
    let asked = (q.path.clone(), q.show_hidden.unwrap_or(false), here.clone());
    let opened = folder_places::in_time(given.clone(), asked, OPEN_TIME, |(path, show, here)| open(&path, show, &here));
    let (path, mut all) = match opened {
        Some(Ok(Opened::Names(path, all))) => (path, all),
        Some(Ok(Opened::Nothing(folder))) => return Ok(folder),
        Some(Err(why)) => return Err(why),
        None => {
            let why = format!("{given:?} isn't answering: its drive may be asleep or disconnected");
            return Err(Problem::new(504, "WM3005", "Not ready yet", why).fix("Try again in a moment."));
        }
    };
    let total = all.len();
    let limit = usize::try_from(q.limit.unwrap_or(100).clamp(1, 500)).unwrap_or(100);
    let offset = usize::try_from(q.offset.unwrap_or(0).max(0)).unwrap_or(usize::MAX).min(total);
    let page: Vec<Name> = all.drain(offset..offset.saturating_add(limit).min(total)).collect();
    // Only what is on the page is asked about: a folder of thousands is read once for each of its pages.
    let asked = page.iter().map(|e| (e.path.to_string_lossy().into_owned(), e.path.clone())).collect();
    // What a link leads to is what counts, when it leads anywhere.
    let details = folder_places::some_at_once(asked, DETAILS_TIME, AT_ONCE, |path: PathBuf| match path.metadata() {
        Ok(m) => (Some(m), true),
        Err(_) => (path.symlink_metadata().ok(), false),
    });
    let entries: Vec<_> = page.into_iter().zip(details).map(|(e, asked)| entry(e, asked)).collect();
    let more = offset + entries.len() < total;
    Ok(Folder { path, more, total: whole_number(total as u64), entries, note: None, access: None })
}

/// The bytes free and in all on the volume a folder is on, or will be on once it's made. Free is what is plainly free
/// to the server: macOS's disk list also counts what it could clear away.
pub(crate) fn space(folder: &Path) -> Option<FolderSpace> {
    let real = folder.ancestors().find_map(|a| a.canonicalize().ok())?;
    volume(&real)
}

#[cfg(target_os = "macos")]
fn volume(real: &Path) -> Option<FolderSpace> {
    // Not statvfs: on macOS its block counts are 32 bits.
    let s = rustix::fs::statfs(real).ok()?;
    let bytes = |blocks: u64| whole_number(blocks.saturating_mul(u64::from(s.f_bsize)));
    Some(FolderSpace { free: bytes(s.f_bavail), total: bytes(s.f_blocks) })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn volume(real: &Path) -> Option<FolderSpace> {
    let s = rustix::fs::statvfs(real).ok()?;
    let bytes = |blocks: u64| whole_number(blocks.saturating_mul(s.f_frsize));
    Some(FolderSpace { free: bytes(s.f_bavail), total: bytes(s.f_blocks) })
}

#[cfg(not(unix))]
fn volume(real: &Path) -> Option<FolderSpace> {
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    // Windows writes real paths in its long form, and its mount points without.
    let plain = |p: &Path| PathBuf::from(p.to_string_lossy().trim_start_matches(r"\\?\"));
    let real = plain(real);
    let on = disks.iter().filter(|d| real.starts_with(plain(d.mount_point())));
    let d = on.max_by_key(|d| d.mount_point().as_os_str().len())?;
    Some(FolderSpace { free: whole_number(d.available_space()), total: whole_number(d.total_space()) })
}

/// The most that is ever kept free on a volume.
const MOST_KEPT_FREE: u64 = 1 << 30;

/// Whether `more` bytes can go on a volume with this much free: a twentieth of the volume, at most 1 GiB, stays free,
/// so that the database, the logs and the system never find it full.
fn fits(free: u64, total: u64, more: u64) -> bool {
    free.checked_sub(more).is_some_and(|left| left >= (total / 20).min(MOST_KEPT_FREE))
}

/// Whether `more` bytes can be written in a folder and leave the volume its reserve. A volume that can't be asked is
/// taken to have room: a write that finds none still fails.
pub fn room_for(folder: &Path, more: u64) -> bool {
    let number = |n: i64| u64::try_from(n).unwrap_or(0);
    space(folder).is_none_or(|s| fits(number(s.free), number(s.total), more))
}

/// Folders nothing is ever written to, nor to anything in them.
const SYSTEM: [&str; 19] = [
    "/etc",
    "/usr",
    "/bin",
    "/sbin",
    "/lib",
    "/lib32",
    "/lib64",
    "/boot",
    "/dev",
    "/proc",
    "/sys",
    "/system",
    "/library",
    "/applications",
    "/private/etc",
    "c:/windows",
    "c:/program files",
    "c:/program files (x86)",
    "c:/programdata",
];

/// Folders that hold other people's: not written to themselves, though a folder in them may be.
const SHARED: [&str; 10] =
    ["/home", "/users", "/volumes", "/mnt", "/media", "/var", "/opt", "/root", "/private", "c:/users"];

/// A path in one form to compare: forward slashes, `.` and `..` resolved, no slash at the end, and lower case, as
/// most computers people have don't tell cases apart.
fn one_form(path: &str) -> String {
    let p = path.trim().replace('\\', "/");
    let p = p.strip_prefix("//?/").unwrap_or(&p);
    let mut parts: Vec<&str> = Vec::new();
    for part in p.split('/') {
        match part {
            "" | "." => {}
            // Not above a drive.
            ".." if parts.last().is_some_and(|l| !l.ends_with(':')) => drop(parts.pop()),
            ".." => {}
            name => parts.push(name),
        }
    }
    let joined = parts.join("/").to_lowercase();
    if parts.first().is_some_and(|f| f.len() == 2 && f.ends_with(':')) { joined } else { format!("/{joined}") }
}

/// The forms of a path to check: as written, and where its links lead.
fn forms(path: &str) -> Vec<String> {
    let mut all = vec![one_form(path)];
    if let Ok(real) = Path::new(path.trim()).canonicalize() {
        all.push(one_form(&real.to_string_lossy()));
    }
    all
}

/// Why a module can't be given a folder to write to, when it can't: it is a system folder, one of the server's own or
/// a library's, or has one of those in it.
fn not_to_write(path: &str, own: &[String], libraries: &[String]) -> Option<&'static str> {
    let within =
        |child: &str, parent: &str| child.strip_prefix(parent).is_some_and(|r| r.is_empty() || r.starts_with('/'));
    let touches =
        |f: &str, others: &[String]| others.iter().flat_map(|o| forms(o)).any(|o| within(f, &o) || within(&o, f));
    forms(path).iter().find_map(|f| {
        if f == "/" || (f.len() == 2 && f.ends_with(':')) {
            Some("the root of a drive")
        } else if SHARED.contains(&f.as_str()) || SYSTEM.iter().any(|s| within(f, s)) {
            Some("a system folder")
        } else if touches(f, own) {
            Some("the server's own folder, or has it inside")
        } else if touches(f, libraries) {
            Some("a library's folder, or has one inside")
        } else {
            None
        }
    })
}

/// Why a module can't be given a folder to read, when it can't: the server's passwords and keys would be in it.
fn not_to_read(path: &str, own: &[String]) -> Option<&'static str> {
    let within =
        |child: &str, parent: &str| child.strip_prefix(parent).is_some_and(|r| r.is_empty() || r.starts_with('/'));
    let own: Vec<String> = own.iter().flat_map(|o| forms(o)).collect();
    forms(path).iter().find_map(|f| {
        if f == "/" || (f.len() == 2 && f.ends_with(':')) {
            Some("the root of a drive")
        } else {
            own.iter().any(|o| within(f, o) || within(o, f)).then_some("the server's own folder, or has it inside")
        }
    })
}

/// The folder under the server's own where the libraries modules hold have theirs.
pub(crate) const LIBRARY_STORAGE: &str = "library-storage";

/// A library's folder as the disk has it now, links followed, when a module may be let into it: never the server's own
/// folder, one inside it, or one that has it inside. Only the libraries' own storage there is a library's.
pub(crate) fn library_folder(folder: &Path, own: &Path) -> Option<PathBuf> {
    let real = dunce::canonicalize(folder).ok()?;
    let storage = dunce::canonicalize(own.join(LIBRARY_STORAGE));
    if storage.is_ok_and(|s| real != s && real.starts_with(&s)) {
        return Some(real);
    }
    not_to_read(&real.to_string_lossy(), &[own.to_string_lossy().into_owned()]).is_none().then_some(real)
}

/// The folders of the libraries a module is for: those of a kind it scans or brings, and those it holds. A module that
/// names no kind is for none but its own.
fn opened(all: Vec<LibraryFolders>, kinds: &BTreeSet<String>, held: &BTreeSet<i64>, own: &Path) -> Vec<PathBuf> {
    let its = all.into_iter().filter(|l| kinds.contains(&l.kind) || held.contains(&l.id));
    let found: BTreeSet<PathBuf> =
        its.flat_map(|l| l.folders).filter_map(|f| library_folder(Path::new(&f), own)).collect();
    found.into_iter().collect()
}

/// What a module may do with the folder of a setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    Read,
    Write,
}

/// What a module may do with the folder of this setting. `None` for one that is no folder.
pub(crate) fn access(schema: &Value, key: &str) -> Option<Access> {
    let p = schema["properties"].get(key).filter(|p| p["format"] == "folder")?;
    Some(if p["x-witty-access"] == "write" { Access::Write } else { Access::Read })
}

/// The folders an administrator picked in a module's settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Picked {
    pub(crate) read: Vec<PathBuf>,
    pub(crate) write: Vec<PathBuf>,
    /// Not picked: the folders of the libraries the module is for, which a helper granted `media.read.direct` reads.
    pub(crate) libraries: Vec<PathBuf>,
}

impl crate::Modules {
    /// The folders an administrator picked for a module. A default in its own schema is nobody's choice, so it is none.
    pub(crate) async fn picked(&self, row: &crate::Row) -> Result<Picked, crate::Error> {
        let dir = self.0.root.join(&row.id).join(&row.version);
        let Some(schema) = crate::schema(&dir, &self.manifest(&row.id, &row.version)?)? else {
            return Ok(Picked::default());
        };
        let id = row.id.clone();
        let kept = self.0.db.read(move |c| crate::data::server_kept(c, &id)).await.map_err(|f| match f {
            Failed::Db(e) => e,
            Failed::Said(p) => crate::Error::Invalid(p.detail),
        })?;
        let mut picked = Picked::default();
        for (key, value) in &kept {
            let Some(access) = access(&schema.0, key) else { continue };
            let Some(folder) = value.as_str().map(typed).map(PathBuf::from).filter(|f| f.is_absolute()) else {
                continue;
            };
            match access {
                Access::Read => picked.read.push(folder),
                Access::Write => {
                    // What isn't there can't be let through. Only the last folder is made: when the ones above are
                    // missing too, their drive may be away.
                    if let Err(error) = std::fs::create_dir(&folder)
                        && error.kind() != std::io::ErrorKind::AlreadyExists
                    {
                        tracing::warn!(module = row.id, folder = %folder.display(), %error, "a module's folder isn't there");
                    }
                    picked.write.push(folder);
                }
            }
        }
        Ok(picked)
    }

    /// Starts a module that runs again, in the background, so that it can use the folders that were picked now: what a
    /// program may reach is settled as it starts.
    pub(crate) fn start_again(&self, id: &str) {
        let (m, id) = (self.clone(), id.to_owned());
        tokio::spawn(async move {
            let _one = m.0.changing.lock().await;
            if !m.0.running.read().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(&id) {
                return;
            }
            m.halt(&id).await;
            if let Err(error) = m.start_if_on(&id).await {
                tracing::warn!(module = id, %error, "a module couldn't start again with its new folders");
            }
        });
    }
}

/// Only an administrator is shown the server's folders.
fn for_admins(c: &Call) -> Result<(), Problem> {
    if c.person.as_ref().is_some_and(|p| p.admin) {
        return Ok(());
    }
    let why = "browsing the server's folders is for an administrator";
    Err(Problem::new(403, "WM4004", "Only for administrators", why)
        .fix("Call it for an administrator, from a route marked x-witty-auth admin."))
}

impl Inner {
    /// The server's own folder, with its database and keys in it.
    pub(crate) fn own_folder(&self) -> PathBuf {
        self.root.parent().unwrap_or(&self.root).to_path_buf()
    }

    /// The folders a helper of this module that was granted `media.read.direct` may read, and nothing else of the
    /// libraries: those of the libraries the module is for.
    pub(crate) async fn opened_libraries(&self, module: &str, m: &Manifest) -> Result<Vec<PathBuf>, Problem> {
        let all = self.server().await?.library_folders().await?;
        let id = module.to_owned();
        let held = self.db.read(move |c| {
            let mut q = c.prepare_cached("SELECT library FROM module_libraries WHERE module = ?1")?;
            let held = q.query_map([id], |r| r.get::<_, i64>(0))?.collect::<Result<BTreeSet<_>, _>>()?;
            Ok::<_, Failed>(held)
        });
        let held = held.await?;
        let scanned = m.extends.scan.iter().flat_map(|s| s.library_kinds.iter());
        let kinds = scanned.chain(m.declares.library_kinds.iter().map(|k| &k.id)).cloned().collect();
        let own = self.own_folder();
        apart(move || opened(all, &kinds, &held, &own)).await
    }

    /// `listPlaces`.
    pub(crate) async fn list_places(&self, c: &Call) -> Result<Places, Problem> {
        for_admins(c)?;
        let data = self.own_folder();
        apart(move || listed(folder_places::starting_places(Vec::new(), folder_places::in_container_here(), &data)))
            .await
    }

    /// `listFolder`.
    pub(crate) async fn list_folder(&self, c: &Call, q: ListFolderParams) -> Result<Folder, Problem> {
        for_admins(c)?;
        apart(move || folder(&q, &Here::now())).await?
    }

    /// `getFolderSpace`: the room where one of the module's folder settings points.
    pub(crate) async fn folder_space(&self, c: &Call, setting: String) -> Result<FolderSpace, Problem> {
        let m = self.module_of(c)?;
        let is_folder = m.settings.as_ref().is_some_and(|s| s.0["properties"][&setting]["format"] == "folder");
        if !is_folder {
            return Err(Problem::mismatch(format!("{setting} isn't a setting with format folder")));
        }
        let (module, schema) = (c.module.clone(), m.settings.clone());
        let read = self.db.read(move |db| crate::data::settings(db, &module, schema.as_deref(), None)).await?;
        let set = read.values.get(&setting).and_then(Value::as_str).map(str::trim).filter(|f| !f.is_empty());
        let folder = PathBuf::from(set.ok_or_else(|| {
            Problem::new(404, "WM4001", "It isn't there", format!("the setting {setting} has no folder set"))
        })?);
        apart(move || space(&folder)).await?.ok_or_else(|| {
            let why = format!("the volume of {setting} can't be read");
            Problem::new(500, "WM3004", "The server couldn't do that. Try again, or check Settings, Logs.", why)
        })
    }

    /// Refuses folder settings that would let the module write where it mustn't (`x-witty-access`: `write`), or read
    /// what the server keeps for itself.
    pub(crate) async fn check_folders(
        &self,
        schema: Option<&Value>,
        changed: &BTreeMap<String, Value>,
    ) -> Result<(), Failed> {
        // An empty one is the module's own data folder.
        let folders: Vec<(String, String, bool)> = changed
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned(), access(schema?, k)? == Access::Write)))
            .filter(|(_, f, _)| !f.trim().is_empty())
            .collect();
        if folders.is_empty() {
            return Ok(());
        }
        let libraries = match folders.iter().any(|(_, _, write)| *write) {
            true => self.server().await?.library_folders().await?.into_iter().flat_map(|l| l.folders).collect(),
            false => Vec::new(),
        };
        let own = self.root.parent().map(|p| p.to_string_lossy().into_owned()).into_iter().collect::<Vec<_>>();
        let refused = apart(move || {
            folders.into_iter().find_map(|(k, f, write)| {
                let why = if write { not_to_write(&f, &own, &libraries) } else { not_to_read(&f, &own) };
                why.map(|why| (k, f, write, why))
            })
        });
        match refused.await? {
            None => Ok(()),
            Some((key, folder, false, why)) => {
                let why = format!("{key}: {folder:?} is {why}");
                Err(Failed::Said(
                    Problem::new(400, "WM4020", "That folder can't be read", why)
                        .fix("Pick a folder away from the server's own."),
                ))
            }
            Some((key, folder, true, why)) => {
                let why = format!("{key}: {folder:?} is {why}");
                Err(Failed::Said(
                    Problem::new(400, "WM4020", "That folder can't be written to", why)
                        .fix("Pick a folder of its own, away from the system, the server and the libraries."),
                ))
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_helper_opens_only_the_libraries_its_module_is_for() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| {
            let folder = dir.path().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            dunce::canonicalize(folder).unwrap()
        };
        let own = at("server");
        let (discs, films, mine) = (at("discs"), at("films"), at("server/library-storage/one"));
        let library = |id, kind: &str, folder: &Path| LibraryFolders {
            id,
            kind: kind.into(),
            folders: vec![folder.to_string_lossy().into_owned()],
        };
        let all = || {
            vec![
                library(1, "discs", &discs),
                library(2, "movies", &films),
                library(3, "music", &mine),
                // An administrator's mistake never opens the server's own folder, nor what has it inside.
                library(4, "discs", &own),
                library(5, "discs", dir.path()),
                library(6, "discs", &at("server/config")),
                library(7, "discs", &at("server/library-storage")),
                library(8, "discs", Path::new("/not/there")),
            ]
        };
        let kinds = |k: &[&str]| k.iter().map(|k| (*k).to_owned()).collect::<BTreeSet<_>>();
        assert_eq!(opened(all(), &kinds(&["discs"]), &BTreeSet::new(), &own), std::slice::from_ref(&discs));
        assert_eq!(opened(all(), &kinds(&[]), &BTreeSet::from([3]), &own), std::slice::from_ref(&mine));
        assert!(opened(all(), &kinds(&[]), &BTreeSet::new(), &own).is_empty(), "no kind is none, not all");
        #[cfg(unix)]
        {
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(&own, &link).unwrap();
            assert!(opened(vec![library(9, "discs", &link)], &kinds(&["discs"]), &BTreeSet::new(), &own).is_empty());
        }
    }

    fn asked(path: &Path) -> ListFolderParams {
        ListFolderParams { path: path.to_string_lossy().into_owned(), ..Default::default() }
    }

    #[test]
    fn another_computers_folders_are_refused_however_they_are_written() {
        for p in [
            r"\\nas\share",
            "//nas/share",
            " //nas/share",
            r"\/nas/share",
            r"\\?\UNC\nas\share",
            r"\\.\UNC\nas",
            r"\\?\C",
            r"\\?\C:x",
        ] {
            assert!(on_network(p), "{p}");
            let q = ListFolderParams { path: p.into(), ..Default::default() };
            assert_eq!(folder(&q, &Here::default()).unwrap_err().code, "WM4005", "{p}");
        }
        for p in [r"C:\Music", "/srv/media", "/a//b", "", r"\\?\C:\Users", "//?/E:/m", r"\\?\C:"] {
            assert!(!on_network(p), "{p}");
        }
    }

    #[test]
    fn a_module_reads_no_folder_the_server_keeps_its_own_in() {
        let t = tempfile::tempdir().unwrap();
        let at = |p: &str| t.path().join(p).to_string_lossy().into_owned();
        let own = [at("srv/data")];
        for bad in ["/", "/srv/..", &at("srv/data"), &at("srv/data/keys"), &at("srv"), &at("srv/x/../data")] {
            assert!(not_to_read(bad, &own).is_some(), "{bad}");
        }
        for fine in [at("films"), at("srv/data-of-others")] {
            assert_eq!(not_to_read(&fine, &own), None, "{fine}");
        }
        #[cfg(unix)]
        {
            std::fs::create_dir_all(at("srv/data")).unwrap();
            std::os::unix::fs::symlink(at("srv/data"), at("link")).unwrap();
            assert!(not_to_read(&at("link"), &own).is_some(), "where a link leads counts");
        }
    }

    #[test]
    fn a_module_is_told_no_place_of_no_use_and_no_top_of_a_container() {
        let at = |name: &str, kind, aside| folder_places::Place {
            name: name.into(),
            path: format!("/{name}"),
            kind,
            free: Some(1),
            size: Some(2),
            read_only: None,
            readable: None,
            aside,
        };
        let found = vec![
            at("films", PlaceKind::Library, false),
            at("given", PlaceKind::Mount, false),
            at("shut", PlaceKind::Mount, true),
            at("Home", PlaceKind::Home, false),
            at("Music", PlaceKind::Home, false),
            at("disk", PlaceKind::Drive, false),
            at("Recovery", PlaceKind::Drive, true),
            at("", PlaceKind::System, false),
        ];
        let told = listed(found);
        let folders: Vec<_> = told.folders.iter().map(|p| (p.kind.as_str(), p.name.as_str())).collect();
        assert_eq!(folders, [("folder", "given"), ("home", "Home"), ("media", "Music")]);
        let drives: Vec<_> = told.drives.iter().map(|d| (d.label.as_str(), d.free, d.total)).collect();
        assert_eq!(drives, [("disk", 1, 2)]);
    }

    #[test]
    fn a_folder_is_listed_a_page_at_a_time() {
        let t = tempfile::tempdir().unwrap();
        for d in ["beta", "Alpha", ".cache", "$RECYCLE.BIN"] {
            std::fs::create_dir(t.path().join(d)).unwrap();
        }
        for f in ["zed.mkv", "Apple.mkv", ".hidden"] {
            std::fs::write(t.path().join(f), b"four").unwrap();
        }
        let names = |f: &Folder| f.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        let all = folder(&asked(t.path()), &Here::default()).unwrap();
        assert_eq!(names(&all), ["Alpha", "beta", "Apple.mkv", "zed.mkv"]);
        assert_eq!((all.total, all.more, all.entries[0].size, all.entries[2].size), (4, false, None, Some(4)));
        let page = ListFolderParams { limit: Some(2), offset: Some(1), ..asked(t.path()) };
        let page = folder(&page, &Here::default()).unwrap();
        assert_eq!((names(&page), page.total, page.more), (vec!["beta".into(), "Apple.mkv".into()], 4, true));
        let shown = ListFolderParams { show_hidden: Some(true), ..asked(t.path()) };
        assert_eq!(folder(&shown, &Here::default()).unwrap().total, 7);

        let code = |p: &Path| folder(&asked(p), &Here::default()).unwrap_err().code;
        assert_eq!(code(&t.path().join("zed.mkv")), "WM4006");
        assert_eq!(code(&t.path().join("nope")), "WM4001");
        assert_eq!(code(Path::new("some/where")), "WM3002");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_with_a_space_at_its_end_is_opened_and_a_typed_one_too_many_is_forgiven() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir(t.path().join("Films ")).unwrap();
        std::fs::write(t.path().join("Films ").join("a.mkv"), b"").unwrap();
        let at =
            |p: &str| ListFolderParams { path: format!("{}/{p}", t.path().to_string_lossy()), ..Default::default() };
        let found = folder(&at("Films "), &Here::default()).unwrap();
        assert_eq!((found.total, found.path.ends_with("Films ")), (1, true));
        std::fs::create_dir(t.path().join("Shows")).unwrap();
        assert!(folder(&at("Shows  "), &Here::default()).unwrap().path.ends_with("Shows"));
    }

    #[cfg(unix)]
    #[test]
    fn links_say_what_they_lead_to_and_a_closed_folder_says_who_owns_it() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
        let t = tempfile::tempdir().unwrap();
        let shut = t.path().join("shut");
        std::fs::create_dir_all(shut.join("in")).unwrap();
        std::fs::write(t.path().join("file"), b"").unwrap();
        for (name, to) in [("a", "shut"), ("b", "file"), ("c", "gone")] {
            symlink(t.path().join(to), t.path().join(name)).unwrap();
        }
        let all = folder(&asked(t.path()), &Here::default()).unwrap();
        let link = |n: &str| all.entries.iter().find(|e| e.name == n).unwrap().link.clone().unwrap();
        assert_eq!((link("a"), link("b"), link("c")), ("dir".into(), "file".into(), "missing".into()));

        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o0)).unwrap();
        // Root may read it all the same.
        if std::fs::read_dir(&shut).is_err() {
            let here = Here { container: true, runs_as: Some((12, 34, vec![56])) };
            for path in [shut.clone(), shut.join("in")] {
                let f = folder(&asked(&path), &here).unwrap();
                assert_eq!((f.note.as_deref(), f.entries.len()), (Some("denied"), 0));
                let a = f.access.unwrap();
                let owner = std::fs::metadata(&shut).unwrap().uid();
                assert_eq!((a.folder, a.uid, a.groups), (shut.to_string_lossy().into_owned(), 12, vec![56]));
                assert_eq!(a.owner_uid, i64::from(owner));
            }
            assert!(folder(&asked(&shut), &Here::default()).unwrap().access.is_none(), "only in a container");
        }
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn who_the_server_runs_as_is_read() {
        let text = "Name:\tx\nUid:\t1\t1000\t1\t1\nGid:\t2\t1001\t2\t2\nGroups:\t10 1001 20 \n";
        assert_eq!(runs_as(text), Some((1000, 1001, vec![10, 20])));
        assert_eq!(runs_as("Name:\tx\n"), None);
    }

    #[test]
    fn a_module_writes_only_where_nobody_elses_things_are() {
        let (own, libraries) = (["/srv/witty".to_owned()], ["/srv/films".to_owned(), "D:\\Films".to_owned()]);
        for bad in [
            "/",
            "C:\\",
            "/etc/witty",
            "/ETC",
            "/home",
            "/srv/x/../../etc",
            "C:\\Windows\\Temp",
            "/srv/witty/modules",
            "/srv",
            "/srv/films/new",
            "d:/films",
            "D:\\",
        ] {
            assert!(not_to_write(bad, &own, &libraries).is_some(), "{bad}");
        }
        for fine in ["/srv/recordings", "/home/ada/tv", "/srv/films-new", "D:\\Recordings", "/mnt/disk"] {
            assert_eq!(not_to_write(fine, &own, &libraries), None, "{fine}");
        }
    }

    #[test]
    fn a_folder_that_isnt_there_yet_has_the_room_of_where_it_will_be() {
        let t = tempfile::tempdir().unwrap();
        let s = space(&t.path().join("not/yet")).unwrap();
        assert!(s.total > 0 && s.free <= s.total);
    }
}

#[cfg(test)]
mod room_tests {
    use super::fits;

    #[test]
    fn a_volume_keeps_its_reserve() {
        const GIB: u64 = 1 << 30;
        // A large volume keeps 1 GiB, a small one a twentieth.
        assert!(fits(10 * GIB, 1000 * GIB, 9 * GIB));
        assert!(!fits(10 * GIB, 1000 * GIB, 9 * GIB + 1));
        assert!(fits(2_000, 20_000, 1_000));
        assert!(!fits(2_000, 20_000, 1_001));
        assert!(!fits(0, 20_000, 0));
        assert!(!fits(GIB, 1000 * GIB, u64::MAX));
    }
}
