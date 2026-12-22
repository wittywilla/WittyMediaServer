// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Watching the libraries' folders (LIB-008): a change on the disk is scanned as it happens, not at the next scan.
//!
//! The operating system tells of changes (inotify, FSEvents, ReadDirectoryChangesW, through `notify`). What it tells is
//! gathered per library until the folders have been still for a settle time, then the folders and titles it touched are
//! scanned, and only those, through the scanner's one-at-a-time slot. A file that moved keeps its title (the scan finds
//! it by its file id, or by its size and time). A part that is gone has its titles kept as missing, unless the library
//! folder itself can't be reached, which keeps everything as it was (LIB-010).
//!
//! A change to what is in a file that is already known is looked at before it is scanned: when the file has the size
//! and the time the library holds for it, nothing changed. Windows tells of a file's size and time again when the
//! file is next opened, which the scan itself does, so without this every scan would start another.
//!
//! Nothing runs while nothing changes: the operating system's watch, and one task asleep until it is told of a change.
//! A library that would take more folders than the server's share of watches, one on a network share (whose changes
//! made elsewhere are never told), and one whose watch can't be set up are scanned every few hours instead, as before.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use notify::event::{CreateKind, EventKind, MetadataKind, ModifyKind};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::Notify;

use crate::scan::{Scanner, Scope, Started};
use crate::{Error, Library};

/// How long the folders must have been still before what changed is scanned.
pub const SETTLE: Duration = Duration::from_secs(2);
/// The most places a library's changes are kept apart as; past it, the whole library is scanned for changes.
const MAX_SCOPES: usize = 512;

/// How watching goes.
#[derive(Debug, Clone)]
pub struct WatchConfig {
    /// How long the folders must be still before a change is scanned.
    pub settle: Duration,
    /// The most folders watched across every library. A library that would go past it is scanned every few hours
    /// instead.
    pub max_folders: usize,
}

impl Default for WatchConfig {
    fn default() -> WatchConfig {
        WatchConfig { settle: SETTLE, max_folders: default_max_folders() }
    }
}

/// The server's share of the system's watches. On Linux each folder takes one of a limited number, shared with every
/// other program, so half of them at most; elsewhere a library takes one watch whatever its size, and the count only
/// keeps a huge library from being followed in memory.
pub fn default_max_folders() -> usize {
    const ELSEWHERE: usize = 262_144;
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/sys/fs/inotify/max_user_watches")
            .ok()
            .and_then(|t| t.trim().parse::<usize>().ok())
            .map_or(8192, |max| (max / 2).min(ELSEWHERE))
    }
    #[cfg(not(target_os = "linux"))]
    ELSEWHERE
}

/// Whether a library's folders are watched, and if not, why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchState {
    /// Its folders are watched.
    Watching {
        /// How many folders.
        folders: usize,
    },
    /// Watching is turned off for it.
    Off,
    /// It's scanned every few hours instead.
    Periodic(Fallback),
}

/// Why a library is scanned every few hours instead of watched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fallback {
    /// The server isn't watching folders (it hasn't started to).
    NotStarted,
    /// It has more folders than the watches left.
    TooManyFolders {
        /// At least this many.
        folders: usize,
        /// The watches left for it.
        left: usize,
    },
    /// A folder is on a network share, whose changes made elsewhere are never told.
    NetworkShare(PathBuf),
    /// The watch couldn't be set up.
    Failed(String),
}

impl WatchState {
    /// The state in a person's words, when it isn't plain watching.
    pub fn reason(&self) -> Option<String> {
        match self {
            WatchState::Watching { .. } => None,
            WatchState::Off => Some("Watching is turned off for this library. It's scanned every few hours.".into()),
            WatchState::Periodic(Fallback::NotStarted) => {
                Some("The server isn't watching folders yet. This library is scanned every few hours.".into())
            }
            WatchState::Periodic(Fallback::TooManyFolders { folders, left }) => Some(format!(
                "This library has more folders ({folders} or more) than can be watched ({left} left), so it's \
                 scanned every few hours instead."
            )),
            WatchState::Periodic(Fallback::NetworkShare(path)) => Some(format!(
                "{} is on a network share, which doesn't tell of changes made elsewhere, so this library is \
                 scanned every few hours instead.",
                path.display()
            )),
            WatchState::Periodic(Fallback::Failed(why)) => Some(format!(
                "This library's folders couldn't be watched ({why}), so it's scanned every few hours instead."
            )),
        }
    }
}

/// What a library's watch told, not yet scanned.
#[derive(Debug, Default)]
struct Pending {
    scopes: BTreeSet<Scope>,
    /// Files and folders that were only told of as changed inside, not made, moved or removed.
    touched: BTreeSet<PathBuf>,
    /// Scan the whole library for changes: the system lost track, or too much changed to keep apart.
    whole: bool,
    /// When it was last told of a change.
    last: Option<Instant>,
}

struct Watched {
    state: WatchState,
    /// Dropping it ends the watch.
    _watcher: Option<RecommendedWatcher>,
}

struct Inner {
    scanner: Scanner,
    library: Library,
    cfg: WatchConfig,
    started: Mutex<bool>,
    watched: Mutex<HashMap<i64, Watched>>,
    pending: Mutex<HashMap<i64, Pending>>,
    wake: Notify,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Refreshes one at a time, so two can't set up the same watches.
    refreshing: tokio::sync::Mutex<()>,
}

/// Watches the libraries' folders and scans what changes. Cloning it is cheap.
#[derive(Clone)]
pub struct Watch {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Watch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watch").finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Watch {
    /// Watching for this scanner's libraries. Nothing is watched until [`Watch::start`].
    pub fn new(scanner: Scanner, cfg: WatchConfig) -> Watch {
        let library = scanner.inner.library.clone();
        Watch {
            inner: Arc::new(Inner {
                scanner,
                library,
                cfg,
                started: Mutex::new(false),
                watched: Mutex::new(HashMap::new()),
                pending: Mutex::new(HashMap::new()),
                wake: Notify::new(),
                task: Mutex::new(None),
                refreshing: tokio::sync::Mutex::new(()),
            }),
        }
    }

    /// Starts watching every library that may be, and scanning what changes.
    pub async fn start(&self) -> Result<(), Error> {
        {
            *lock(&self.inner.started) = true;
            let mut task = lock(&self.inner.task);
            if task.is_none() {
                let me = self.clone();
                *task = Some(tokio::spawn(async move { me.settle_and_scan().await }));
            }
        }
        self.refresh().await
    }

    /// Stops watching: the server is stopping.
    pub fn stop(&self) {
        *lock(&self.inner.started) = false;
        if let Some(task) = lock(&self.inner.task).take() {
            task.abort();
        }
        lock(&self.inner.watched).clear();
        lock(&self.inner.pending).clear();
    }

    /// Sets up the watches again, after a library was added, changed, removed, or had watching turned on or off.
    /// Nothing happens before [`Watch::start`].
    pub async fn refresh(&self) -> Result<(), Error> {
        let _one = self.inner.refreshing.lock().await;
        if !*lock(&self.inner.started) {
            return Ok(());
        }
        let libraries = self
            .inner
            .library
            .core
            .libraries_for_server()
            .await
            .map_err(|e| Error::invalid("library", e.to_string()))?;
        // Every watch is set up again, so the folders left are counted from all of them; the old ones end as the new
        // ones are put in their place.
        let mut left = self.inner.cfg.max_folders;
        let mut next: HashMap<i64, Watched> = HashMap::new();
        for l in libraries {
            let on = self.inner.library.switches(l.id).await.map(|s| s.watch).unwrap_or(true);
            if !on {
                next.insert(l.id, Watched { state: WatchState::Off, _watcher: None });
                continue;
            }
            let roots: Vec<PathBuf> = l.folders.iter().map(PathBuf::from).collect();
            let me = self.clone();
            let id = l.id;
            let set_up = tokio::task::spawn_blocking(move || me.set_up(id, roots, left)).await;
            let watched = set_up.unwrap_or_else(|e| Watched {
                state: WatchState::Periodic(Fallback::Failed(e.to_string())),
                _watcher: None,
            });
            if let WatchState::Watching { folders } = watched.state {
                left = left.saturating_sub(folders);
            } else {
                tracing::info!(library = id, reason = ?watched.state, "a library's folders aren't watched");
            }
            next.insert(l.id, watched);
        }
        let gone: Vec<i64> = {
            let mut watched = lock(&self.inner.watched);
            *watched = next;
            lock(&self.inner.pending).keys().filter(|id| !watched.contains_key(id)).copied().collect()
        };
        let mut pending = lock(&self.inner.pending);
        for id in gone {
            pending.remove(&id);
        }
        Ok(())
    }

    /// Whether a library's folders are watched.
    pub fn state(&self, library: i64) -> WatchState {
        if !*lock(&self.inner.started) {
            return WatchState::Periodic(Fallback::NotStarted);
        }
        lock(&self.inner.watched).get(&library).map_or(WatchState::Periodic(Fallback::NotStarted), |w| w.state.clone())
    }

    /// Sets up one library's watch, on a thread that may wait on the disk.
    fn set_up(&self, library: i64, roots: Vec<PathBuf>, left: usize) -> Watched {
        let periodic = |why| Watched { state: WatchState::Periodic(why), _watcher: None };
        if let Some(share) = roots.iter().find(|r| on_network_share(r)) {
            return periodic(Fallback::NetworkShare(share.clone()));
        }
        let mut folders = 0usize;
        for root in &roots {
            folders += count_folders(root, left.saturating_sub(folders) + 1);
            if folders > left {
                return periodic(Fallback::TooManyFolders { folders, left });
            }
        }
        let inner = Arc::downgrade(&self.inner);
        // A system may tell of a change by the folder's real path (behind a link, such as a temporary folder on a Mac),
        // which is put back under the library folder as it is written.
        let held: Vec<(PathBuf, PathBuf)> =
            roots.iter().map(|r| (r.clone(), std::fs::canonicalize(r).unwrap_or_else(|_| r.clone()))).collect();
        let handler = move |event: notify::Result<notify::Event>| {
            let Some(inner) = inner.upgrade() else { return };
            told(&inner, library, &held, event);
        };
        let mut watcher = match notify::recommended_watcher(handler) {
            Ok(w) => w,
            Err(e) => return periodic(Fallback::Failed(e.to_string())),
        };
        for root in &roots {
            if let Err(e) = watcher.watch(root, RecursiveMode::Recursive) {
                return periodic(Fallback::Failed(e.to_string()));
            }
        }
        Watched { state: WatchState::Watching { folders }, _watcher: Some(watcher) }
    }

    /// Waits for changes, lets them settle, and scans them. Asleep while nothing changes.
    async fn settle_and_scan(self) {
        let settle = self.inner.cfg.settle;
        loop {
            let due: Option<Instant> = lock(&self.inner.pending).values().filter_map(|p| p.last).min();
            let Some(first) = due else {
                self.inner.wake.notified().await;
                continue;
            };
            let at = first + settle;
            if at > Instant::now() {
                tokio::select! {
                    () = tokio::time::sleep_until(at.into()) => {}
                    () = self.inner.wake.notified() => {}
                }
                continue;
            }
            let ready: Vec<(i64, Pending)> = {
                let mut pending = lock(&self.inner.pending);
                let now = Instant::now();
                let ids: Vec<i64> = pending
                    .iter()
                    .filter(|(_, p)| p.last.is_some_and(|l| now.duration_since(l) >= settle))
                    .map(|(id, _)| *id)
                    .collect();
                ids.into_iter().filter_map(|id| pending.remove(&id).map(|p| (id, p))).collect()
            };
            for (library, p) in ready {
                let started = if p.whole {
                    self.inner.scanner.start(library, crate::ScanMode::Changes).await
                } else {
                    let scopes = self.changed(library, &p).await;
                    if scopes.is_empty() {
                        tracing::debug!(library, "what was told of is as the library has it: nothing to scan");
                        continue;
                    }
                    self.inner.scanner.start_in(library, scopes).await
                };
                match started {
                    Ok(Started::AlreadyRunning) => {
                        // Tried again once the folders have been still a while longer: the running scan may not have
                        // seen it. What was only touched is looked at again then, when that scan may have read it.
                        let mut pending = lock(&self.inner.pending);
                        let again = pending.entry(library).or_default();
                        again.whole |= p.whole;
                        again.scopes.extend(p.scopes);
                        again.touched.extend(p.touched);
                        again.last = Some(Instant::now());
                    }
                    Ok(Started::Started) => {
                        tracing::debug!(library, whole = p.whole, "a watched change is being scanned");
                    }
                    Ok(why) => tracing::debug!(library, ?why, "a watched change isn't scanned"),
                    Err(error) => tracing::warn!(%error, library, "a watched change couldn't be scanned"),
                }
            }
        }
    }
}

impl Watch {
    /// The places to scan for what was told: every place something was made, moved or removed, and the places of
    /// touched files that aren't as the library has them.
    async fn changed(&self, library: i64, p: &Pending) -> Vec<Scope> {
        let mut scopes = p.scopes.clone();
        let Ok(lib) = self.inner.library.core.library_for_server(library).await else {
            return scopes.into_iter().collect();
        };
        let roots: Vec<PathBuf> = lib.folders.iter().map(PathBuf::from).collect();
        // Not yet in a place that is scanned anyway.
        let touched: Vec<(PathBuf, Scope)> = p
            .touched
            .iter()
            .filter_map(|path| Some((path.clone(), scope_of(&roots, path)??)))
            .filter(|(_, scope)| !scopes.iter().any(|s| s.covers(scope)))
            .collect();
        if touched.is_empty() {
            return scopes.into_iter().collect();
        }
        let look = touched.iter().map(|(path, _)| path.clone()).collect();
        let same = self.inner.scanner.as_known(look).await.unwrap_or_default();
        scopes.extend(touched.into_iter().filter(|(path, _)| !same.contains(path)).map(|(_, scope)| scope));
        tidy_scopes(&mut scopes);
        scopes.into_iter().collect()
    }
}

/// What a watch told: kept with the library's other changes until the folders are still.
fn told(inner: &Inner, library: i64, held: &[(PathBuf, PathBuf)], event: notify::Result<notify::Event>) {
    let roots: Vec<PathBuf> = held.iter().map(|(r, _)| r.clone()).collect();
    let as_written = |path: &Path| -> PathBuf {
        held.iter()
            .find(|(r, real)| !path.starts_with(r) && path.starts_with(real))
            .and_then(|(r, real)| path.strip_prefix(real).ok().map(|rest| r.join(rest)))
            .unwrap_or_else(|| path.to_path_buf())
    };
    let mut whole = false;
    let mut scopes = Vec::new();
    let mut touched = Vec::new();
    match event {
        Err(error) => {
            tracing::debug!(%error, library, "a watch lost track: the library is scanned for changes");
            whole = true;
        }
        Ok(event) => {
            if matches!(
                event.kind,
                EventKind::Access(_) | EventKind::Modify(ModifyKind::Metadata(MetadataKind::AccessTime))
            ) {
                return; // reading a file changes nothing
            }
            if event.need_rescan() {
                whole = true;
            }
            // A change inside a file: what it holds, or its size and time. Not a new name, which is a move. A file
            // said to be made counts too: macOS says so again with the next thing that happens to a file it was told of
            // lately, and a file that really is new is not as the library has it, so it is scanned all the same.
            let inside = matches!(
                event.kind,
                EventKind::Modify(ModifyKind::Any | ModifyKind::Data(_) | ModifyKind::Metadata(_) | ModifyKind::Other)
                    | EventKind::Create(CreateKind::File)
            );
            for path in &event.paths {
                let path = as_written(path);
                match scope_of(&roots, &path) {
                    Some(Some(_)) if inside => touched.push(path),
                    Some(Some(scope)) => scopes.push(scope),
                    Some(None) if inside => {}
                    Some(None) => whole = true,
                    None => {}
                }
            }
        }
    }
    if !whole && scopes.is_empty() && touched.is_empty() {
        return;
    }
    {
        let mut pending = lock(&inner.pending);
        let p = pending.entry(library).or_default();
        p.whole |= whole;
        if !p.whole {
            p.scopes.extend(scopes);
            p.touched.extend(touched);
            if p.scopes.len() > MAX_SCOPES || p.touched.len() > MAX_SCOPES {
                p.whole = true;
            }
        }
        if p.whole {
            p.scopes.clear();
            p.touched.clear();
        } else {
            tidy_scopes(&mut p.scopes);
        }
        p.last = Some(Instant::now());
    }
    inner.wake.notify_one();
}

/// The part of the library a changed path asks to be scanned again: the folder that holds a file, a folder itself, or
/// a path that is gone. `None` for a path outside the library's folders; `Some(None)` for a library folder itself,
/// which is the whole library. A change inside a disc's structure is the whole disc's.
pub fn scope_of(roots: &[PathBuf], path: &Path) -> Option<Option<Scope>> {
    let root = roots.iter().filter(|r| path.starts_with(r)).max_by_key(|r| r.as_os_str().len())?;
    if path == root {
        return Some(None);
    }
    // A disc is scanned from the folder that holds its structure.
    let rel = path.strip_prefix(root).ok()?;
    let mut at = root.clone();
    for part in rel.components() {
        if wms_scan::names::discs::is_structure_name(&part.as_os_str().to_string_lossy()) {
            return Some((at != *root).then_some(Scope::Tree(at)));
        }
        at.push(part);
    }
    let meta = std::fs::symlink_metadata(path);
    let scope = match meta {
        Ok(m) if m.is_dir() => Scope::Tree(path.to_path_buf()),
        Ok(_) => match path.parent() {
            Some(dir) if dir == root.as_path() => Scope::Files(dir.to_path_buf()),
            Some(dir) => Scope::Tree(dir.to_path_buf()),
            None => return Some(None),
        },
        // Gone: whatever it was, what lay at or under it.
        Err(_) => Scope::Tree(path.to_path_buf()),
    };
    Some(Some(scope))
}

/// Leaves out a part another part holds.
fn tidy_scopes(scopes: &mut BTreeSet<Scope>) {
    let trees: Vec<PathBuf> = scopes
        .iter()
        .filter_map(|s| match s {
            Scope::Tree(p) => Some(p.clone()),
            Scope::Files(_) => None,
        })
        .collect();
    scopes.retain(|s| {
        let p = s.path();
        !trees.iter().any(|t| p.starts_with(t) && (p != t.as_path() || matches!(s, Scope::Files(_))))
    });
}

/// How many folders a library folder has, itself included, counting no further than `stop`. Links are not followed,
/// as the scan doesn't follow them into folders.
fn count_folders(root: &Path, stop: usize) -> usize {
    let mut n = 0usize;
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        n += 1;
        if n >= stop {
            return n;
        }
        let Ok(list) = std::fs::read_dir(&dir) else { continue };
        for entry in list.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                todo.push(entry.path());
            }
        }
    }
    n
}

/// The kinds of file system that are a share on another machine, as Linux names them. A FUSE system backed by a disk
/// here (`fuseblk`, such as NTFS) tells of changes; one that reaches elsewhere (`fuse.sshfs`, `fuse.rclone`) doesn't.
#[cfg(any(target_os = "linux", test))]
fn network_kind(kind: &str) -> bool {
    const SHARES: [&str; 14] = [
        "nfs",
        "nfs4",
        "cifs",
        "smb3",
        "smbfs",
        "ncpfs",
        "9p",
        "afs",
        "ceph",
        "glusterfs",
        "davfs",
        "lustre",
        "gpfs",
        "beegfs",
    ];
    SHARES.contains(&kind) || kind.starts_with("fuse.") || kind == "fuse"
}

/// Whether a folder is on a network share, from the mounts Linux lists: the deepest mount point that holds it.
#[cfg(target_os = "linux")]
fn on_network_share(path: &Path) -> bool {
    let Ok(real) = std::fs::canonicalize(path) else { return false };
    let Ok(mounts) = std::fs::read_to_string("/proc/self/mountinfo") else { return false };
    mount_kind(&mounts, &real).is_some_and(network_kind)
}

/// The kind of file system the deepest mount holding `path` has, from `/proc/self/mountinfo`.
#[cfg(any(target_os = "linux", test))]
fn mount_kind<'a>(mountinfo: &'a str, path: &Path) -> Option<&'a str> {
    // "36 35 98:0 /mnt1 /mnt/parent rw,noatime master:1 - ext3 /dev/root rw": the fifth field is where it's mounted
    // (with spaces written \040), and the kind follows the " - ".
    let unescape = |s: &str| s.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\");
    mountinfo
        .lines()
        .filter_map(|line| {
            let (left, right) = line.split_once(" - ")?;
            let point = unescape(left.split(' ').nth(4)?);
            let kind = right.split(' ').next()?;
            path.starts_with(&point).then_some((point.len(), kind))
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, kind)| kind)
}

/// Whether a folder is on a network share: a mounted share's kind of file system says.
#[cfg(target_os = "macos")]
fn on_network_share(path: &Path) -> bool {
    let Ok(fs) = rustix::fs::statfs(path) else { return false };
    let name: String =
        fs.f_fstypename.iter().take_while(|c| **c != 0).map(|c| char::from(*c as u8)).collect::<String>();
    ["nfs", "smbfs", "afpfs", "webdav", "cifs", "ftp"].contains(&name.as_str())
}

/// Whether a folder is on a network share: a `\\server\share` path, or a drive letter that isn't one of this
/// machine's disks (a mapped share).
#[cfg(windows)]
fn on_network_share(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => true,
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                let disks = sysinfo::Disks::new_with_refreshed_list().ok();
                let root = format!("{}:\\", char::from(letter).to_ascii_uppercase());
                !disks.iter().flatten().any(|d| d.mount_point().to_string_lossy().eq_ignore_ascii_case(&root))
            }
            _ => false,
        },
        _ => false,
    }
}

/// Elsewhere every folder is taken to tell of its changes.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn on_network_share(_path: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_kept_to_the_title_it_touched() {
        let dir = tempfile::tempdir().expect("a folder");
        let root = dir.path().to_path_buf();
        let roots = vec![root.clone()];
        std::fs::create_dir_all(root.join("Film (2001)/Extras")).expect("folders");
        std::fs::write(root.join("Film (2001)/Film (2001).mkv"), b"x").expect("a file");
        std::fs::write(root.join("Loose (1999).mkv"), b"x").expect("a file");
        std::fs::create_dir_all(root.join("Disc (2003)/VIDEO_TS")).expect("a disc");
        let tree = |p: &str| Some(Some(Scope::Tree(root.join(p))));
        assert_eq!(scope_of(&roots, &root.join("Film (2001)/Film (2001).mkv")), tree("Film (2001)"));
        assert_eq!(scope_of(&roots, &root.join("Film (2001)/Extras")), tree("Film (2001)/Extras"));
        assert_eq!(scope_of(&roots, &root.join("Loose (1999).mkv")), Some(Some(Scope::Files(root.clone()))));
        assert_eq!(scope_of(&roots, &root.join("Gone (2005)")), tree("Gone (2005)"), "what is gone");
        assert_eq!(scope_of(&roots, &root.join("Disc (2003)/VIDEO_TS/VTS_01_1.VOB")), tree("Disc (2003)"));
        assert_eq!(scope_of(&roots, &root), Some(None), "the library folder is the whole library");
        assert_eq!(scope_of(&roots, Path::new("/elsewhere/a.mkv")), None);

        let mut scopes = BTreeSet::from([
            Scope::Tree(root.join("Film (2001)")),
            Scope::Tree(root.join("Film (2001)/Extras")),
            Scope::Files(root.join("Film (2001)")),
            Scope::Files(root.clone()),
        ]);
        tidy_scopes(&mut scopes);
        assert_eq!(scopes, BTreeSet::from([Scope::Tree(root.join("Film (2001)")), Scope::Files(root.clone())]));
        assert!(Scope::Files(root.clone()).holds(&root.join("Loose (1999).mkv")));
        assert!(!Scope::Files(root.clone()).holds(&root.join("Film (2001)/Film (2001).mkv")));
        assert!(Scope::Tree(root.join("Gone.flac")).holds(&root.join("Gone.flac#track=2")));
    }

    #[test]
    fn folders_are_counted_no_further_than_asked() {
        let dir = tempfile::tempdir().expect("a folder");
        for n in 0..5 {
            std::fs::create_dir_all(dir.path().join(format!("t{n}/s"))).expect("folders");
        }
        assert_eq!(count_folders(dir.path(), 100), 11);
        assert_eq!(count_folders(dir.path(), 4), 4);
    }

    #[test]
    fn shares_are_told_from_disks() {
        let mounts = "22 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
                      40 22 0:50 / /srv/media rw - nfs4 nas:/media rw\n\
                      41 22 0:51 / /mnt/usb\\040drive rw - fuseblk /dev/sdb1 rw\n\
                      42 22 0:52 / /mnt/c rw - 9p drvfs rw\n\
                      43 22 0:53 / /mnt/cloud rw - fuse.rclone remote: rw";
        let kind = |p: &str| mount_kind(mounts, Path::new(p));
        assert_eq!(kind("/home/films"), Some("ext4"));
        assert_eq!(kind("/srv/media/films"), Some("nfs4"));
        assert_eq!(kind("/mnt/usb drive/films"), Some("fuseblk"));
        assert!(network_kind("nfs4") && network_kind("9p") && network_kind("fuse.rclone") && network_kind("cifs"));
        assert!(!network_kind("ext4") && !network_kind("fuseblk") && !network_kind("btrfs"));
    }
}
