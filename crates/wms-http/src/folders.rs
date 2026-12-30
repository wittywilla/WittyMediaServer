// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looking into the server's folders for an administrator who is choosing a library's folders or a disc to check.
//! Only names, sizes and times are read, never what is in a file.

pub(crate) mod admin;
mod look;
mod make;

use std::{
    fs,
    path::{Component, MAIN_SEPARATOR, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use serde::{Deserialize, Serialize};
use wms_diag::diagnoser::discs::{self, DiscKind, ImageFormat};
use wms_modules::folder_places as places;

/// How many entries one answer holds.
pub(crate) const LIMIT: usize = 5000;

/// How many names are read of one folder. Past this the rest is left out, so a folder of millions of files doesn't fill
/// the memory.
const MOST_READ: usize = 200_000;

/// How long a folder is waited for before it is said not to answer: a drive that sleeps needs some seconds to wake.
const OPEN_TIME: Duration = Duration::from_secs(15);
/// How long is spent on what a listing says besides the names. Past it, the names are answered without the rest.
const DETAILS_TIME: Duration = Duration::from_secs(5);
/// How many entries are asked about at once: over a network each question waits for its own answer.
const AT_ONCE: usize = 8;

/// How far one folder's entries are counted.
const ITEMS_EACH: i32 = 1000;
/// How many entries one answer counts in all its folders together, and for how long. Past either, a folder's count is
/// left out.
const ITEMS_ALL: usize = 20_000;
const ITEMS_TIME: Duration = Duration::from_secs(2);

pub(crate) use admin::NotRaised;
pub use admin::{FolderRights, Raising};
pub(crate) use look::look;
pub(crate) use make::{NotMade, make};
pub(crate) use places::{in_container_here, starting_places};

/// What separates the parts of a path here.
pub(crate) const SEP: char = MAIN_SEPARATOR;

/// What a listing shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Mode {
    /// Every folder and file.
    All,
    /// Only folders and disc images, with each disc marked.
    Discs,
}

/// What kind of disc an entry is, in [`Mode::Discs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Disc {
    /// A folder that is or holds `VIDEO_TS`.
    Dvd,
    /// A folder that is or holds `BDMV`.
    Bluray,
    /// A disc image, by its extension.
    Image,
}

/// One folder or file.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub name: String,
    pub path: String,
    pub dir: bool,
    /// In [`Mode::Discs`], what kind of disc it is.
    pub disc: Option<Disc>,
    /// For a file, its size in bytes.
    pub size: Option<u64>,
    /// Whether it can be opened, when it is a folder.
    pub readable: bool,
    /// For a link that leads out of the listed folder, where it leads.
    pub link: Option<String>,
    /// For a folder, how many entries it has, up to [`ITEMS_EACH`].
    pub items: Option<i32>,
    pub modified: Option<SystemTime>,
}

/// A folder, as it was found.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Listing {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<Entry>,
    /// Whether there were more than [`LIMIT`].
    pub more: bool,
}

/// Why a path can't be listed. Each says it in words fit to show.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Refused {
    NotAbsolute,
    Missing,
    NotFolder,
    NotText,
    Unreadable,
    Hidden,
    /// Its drive didn't answer in time.
    Slow,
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
            Refused::Slow => {
                "The folder isn't answering. Its drive may be asleep, or a network drive may be disconnected. Try again \
                 in a moment."
            }
        }
    }

    /// [`Refused::words`], and for a folder that can't be opened also who the server is and what to change.
    pub(crate) fn detail(&self) -> String {
        match self {
            Refused::Unreadable => not_opened(&places::server_user(), places::in_container_here()),
            other => other.words().to_owned(),
        }
    }
}

/// Who the server is, and what to change so that it may open a folder. In a container that is done outside it, where
/// the container is started.
fn not_opened(user: &str, container: bool) -> String {
    if container {
        format!(
            "The server runs in a container, as {user}, and isn't allowed to open that folder. On the computer the \
             container runs on, let that user read the folder, or run the container as the folder's owner: the user and \
             group in its settings, such as user: in Docker Compose. Then start the container again."
        )
    } else {
        format!(
            "The server runs as {user} and isn't allowed to open that folder. Give that user read access to it, or run \
             the server as the folder's owner."
        )
    }
}

/// What reading a folder's names found, before anything more is asked about each.
struct Names {
    canonical: PathBuf,
    found: Vec<Name>,
    more: bool,
}

/// One name in a folder.
struct Name {
    name: String,
    /// A link: whether it leads to a folder isn't known yet.
    link: bool,
    dir: bool,
}

/// The names in the folder at `path`: its folders and links first, each by name, no more than [`LIMIT`]. Nothing is asked
/// about each but what kind it is, which comes with the name, so a very large folder costs little.
fn names(path: &str, mode: Mode, hidden: bool) -> Result<Names, Refused> {
    let canonical = folder(path)?;
    let read = fs::read_dir(&canonical).map_err(|_| Refused::Unreadable)?;
    let mut found = Vec::new();
    let mut failed = false;
    for entry in read.take(MOST_READ) {
        let Ok(entry) = entry else {
            failed = true;
            continue;
        };
        let Ok(name) = entry.file_name().into_string() else { continue };
        if !hidden && name.starts_with('.') {
            continue;
        }
        let Ok(kind) = entry.file_type() else { continue };
        let (link, dir) = (kind.is_symlink(), kind.is_dir());
        if mode == Mode::Discs && !dir && !link && ImageFormat::of_name(&name).is_none() {
            continue;
        }
        found.push(Name { name, link, dir });
    }
    // Never an empty list for a folder that couldn't be read.
    if failed && found.is_empty() {
        return Err(Refused::Unreadable);
    }
    found.sort_by_cached_key(|e| (!e.dir && !e.link, e.name.to_lowercase(), e.name.clone()));
    let more = found.len() > LIMIT;
    found.truncate(LIMIT);
    Ok(Names { canonical, found, more })
}

/// The folder at `path`, with its folders first and then its files, each by name. Names that aren't text are left
/// out, and so are names that start with a dot unless `hidden` asks for them. In [`Mode::Discs`] only folders and disc
/// images are listed, and each disc is marked: a folder by whether it is or holds `VIDEO_TS` or `BDMV`, an image by its
/// extension.
///
/// A folder that doesn't answer is refused as [`Refused::Slow`] rather than waited for, and one entry that doesn't, such
/// as a network drive that is away in a folder of mounts, is listed by its name alone.
pub(crate) fn list(path: &str, mode: Mode, hidden: bool) -> Result<Listing, Refused> {
    let asked = (path.to_owned(), mode, hidden);
    let Names { canonical, found, more } =
        places::in_time(path.to_owned(), asked, OPEN_TIME, |(path, mode, hidden)| names(&path, mode, hidden))
            .unwrap_or(Err(Refused::Slow))?;
    let here = plain(canonical.to_str().ok_or(Refused::NotText)?);
    let parent = canonical.parent().and_then(Path::to_str).map(plain);

    let folder = Arc::new(canonical);
    let budget = Arc::new(Budget { start: Instant::now(), left: AtomicUsize::new(ITEMS_ALL) });
    let questions = found
        .iter()
        .map(|e| {
            let path = folder.join(&e.name);
            let question =
                Question { path, folder: folder.clone(), link: e.link, dir: e.dir, mode, budget: budget.clone() };
            (question.path.to_string_lossy().into_owned(), question)
        })
        .collect();
    let answers = places::some_at_once(questions, DETAILS_TIME, AT_ONCE, details);
    let mut entries: Vec<Entry> = found
        .into_iter()
        .zip(answers)
        .filter_map(|(e, answer)| {
            // A link nobody could follow in time is taken for a folder, so that it can be tried.
            let d = answer.unwrap_or(Details { dir: e.dir || e.link, readable: true, ..Details::default() });
            let disc = if mode == Mode::Discs && !d.dir {
                // A link to a file that is no disc image.
                ImageFormat::of_name(&e.name)?;
                Some(Disc::Image)
            } else {
                d.disc
            };
            let path = plain(folder.join(&e.name).to_str()?);
            let Details { dir, size, readable, link, items, modified, .. } = d;
            Some(Entry { name: e.name, path, dir, disc, size, readable, link, items, modified })
        })
        .collect();
    // Now it is known which links are folders.
    entries.sort_by_cached_key(|e| (!e.dir, e.name.to_lowercase(), e.name.clone()));
    Ok(Listing { path: here, parent, entries, more })
}

/// The folder at `path`, made whole.
pub(crate) fn folder(path: &str) -> Result<PathBuf, Refused> {
    if !Path::new(path).is_absolute() {
        return Err(Refused::NotAbsolute);
    }
    if path.contains('\0') {
        return Err(Refused::NotText);
    }
    let canonical = fs::canonicalize(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Refused::Missing,
        std::io::ErrorKind::NotADirectory => Refused::NotFolder,
        _ => Refused::Unreadable,
    })?;
    if !canonical.is_dir() {
        return Err(Refused::NotFolder);
    }
    Ok(canonical)
}

/// How much more of what is in the folders of one listing may be counted.
struct Budget {
    start: Instant,
    left: AtomicUsize,
}

impl Budget {
    fn in_time(&self) -> bool {
        self.start.elapsed() <= ITEMS_TIME
    }

    /// Takes one; false when there is none.
    fn take(&self) -> bool {
        self.left.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)).is_ok()
    }
}

/// What is asked about one entry.
struct Question {
    path: PathBuf,
    /// The folder it is in.
    folder: Arc<PathBuf>,
    link: bool,
    dir: bool,
    mode: Mode,
    budget: Arc<Budget>,
}

/// What a listing says of an entry besides its name.
#[derive(Default)]
struct Details {
    dir: bool,
    disc: Option<Disc>,
    size: Option<u64>,
    readable: bool,
    link: Option<String>,
    items: Option<i32>,
    modified: Option<SystemTime>,
}

/// Asks the system about one entry.
fn details(q: Question) -> Details {
    // What a link leads to, and whether that is out of this folder.
    let mut link = None;
    let mut dir = q.dir;
    if q.link {
        let target = fs::canonicalize(&q.path).ok();
        let to = target.clone().or_else(|| fs::read_link(&q.path).ok().map(|to| q.folder.join(to)));
        link = to.filter(|to| !to.starts_with(q.folder.as_path())).and_then(|to| to.to_str().map(plain));
        // A link is a folder only when what it leads to is one.
        dir = target.is_some_and(|to| to.is_dir());
    }
    // Through a link, as what it leads to is the file.
    let found = fs::metadata(&q.path).ok();
    let size = found.as_ref().filter(|m| m.is_file()).map(fs::Metadata::len);
    let modified = found.and_then(|m| m.modified().ok());
    let disc = if dir && q.mode == Mode::Discs { discs::folder_kind(&q.path).map(mark) } else { None };
    let (readable, items) = if dir { look_inside(&q.path, link.is_some(), &q.budget) } else { (true, None) };
    Details { dir, disc, size, readable, link, items, modified }
}

/// Whether a folder can be opened, and how much is in it while the answer's budget lasts. Past the time, it isn't tried.
/// A folder a link leads out to is not counted.
fn look_inside(path: &Path, away: bool, budget: &Budget) -> (bool, Option<i32>) {
    if places::private_folder(path) || !budget.in_time() {
        return (true, None);
    }
    let Ok(mut read) = fs::read_dir(path) else { return (false, None) };
    if away {
        return (true, None);
    }
    let mut count = 0;
    while count < ITEMS_EACH {
        let Some(child) = read.next() else { break };
        // Cut short, the number would be wrong.
        if !budget.take() || !budget.in_time() {
            return (true, None);
        }
        let Ok(child) = child else { continue };
        if !child.file_name().to_string_lossy().starts_with('.') {
            count += 1;
        }
    }
    (true, Some(count))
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
    fn a_link_to_a_folder_is_kept_when_files_are_cut_off() {
        let root = tempfile::tempdir().unwrap();
        for i in 0..LIMIT + 3 {
            fs::write(root.path().join(format!("f{i:05}")), "").unwrap();
        }
        let elsewhere = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), root.path().join("zz")).unwrap();
        let listing = list(root.path().to_str().unwrap(), Mode::All, false).unwrap();
        assert_eq!((listing.entries.len(), listing.more), (LIMIT, true));
        assert_eq!((listing.entries[0].name.as_str(), listing.entries[0].dir), ("zz", true));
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
        let elsewhere = tempfile::tempdir().unwrap();
        let elsewhere = fs::canonicalize(elsewhere.path()).unwrap();
        fs::write(elsewhere.join("a"), "x").unwrap();
        symlink(&elsewhere, canonical.join("out")).unwrap();
        // A name that isn't text is left out, not a failure. (macOS refuses to make one.)
        #[cfg(target_os = "linux")]
        fs::write(canonical.join(std::ffi::OsStr::from_bytes(b"bad-\xff")), "x").unwrap();
        let listing = list(canonical.to_str().unwrap(), Mode::All, false).unwrap();
        let find = |name: &str| listing.entries.iter().find(|e| e.name == name).unwrap();
        assert!(find("to-folder").dir);
        assert_eq!(find("to-folder").path, canonical.join("to-folder").to_str().unwrap());
        assert!(!find("to-file").dir);
        assert!(!find("to-nothing").dir);
        assert_eq!(listing.entries.len(), 6);
        // Only a link that leads out of the folder says where to, and what is there is not counted.
        assert_eq!(find("to-folder").link, None);
        assert_eq!(find("out").link.as_deref(), elsewhere.to_str());
        assert_eq!((find("out").dir, find("out").items), (true, None));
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
        assert!(listing.entries.iter().all(|e| e.modified.is_some() && e.readable));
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
        assert!(all.entries.iter().all(|e| e.disc.is_none() && e.size.is_some() != e.dir));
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
    fn folders_say_how_many_entries_they_have_without_the_hidden_ones() {
        let root = tempfile::tempdir().unwrap();
        let full = root.path().join("full");
        fs::create_dir(&full).unwrap();
        for name in ["a", "b", ".c"] {
            fs::write(full.join(name), "").unwrap();
        }
        let big = root.path().join("big");
        fs::create_dir(&big).unwrap();
        for i in 0..ITEMS_EACH + 5 {
            fs::write(big.join(i.to_string()), "").unwrap();
        }
        let listing = list(root.path().to_str().unwrap(), Mode::All, false).unwrap();
        let items: Vec<_> = listing.entries.iter().map(|e| (e.name.as_str(), e.items)).collect();
        assert_eq!(items, [("big", Some(ITEMS_EACH)), ("full", Some(2))]);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cant_be_opened_is_refused_and_says_who_the_server_is() {
        use std::os::unix::fs::PermissionsExt;
        if rustix::process::geteuid().is_root() {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let shut = root.path().join("shut");
        fs::create_dir(&shut).unwrap();
        fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).unwrap();
        let listing = list(root.path().to_str().unwrap(), Mode::All, false).unwrap();
        let why = list(shut.to_str().unwrap(), Mode::All, false).unwrap_err();
        fs::set_permissions(&shut, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(!listing.entries[0].readable);
        assert_eq!(why, Refused::Unreadable);
        let id = format!("(ID {})", rustix::process::geteuid().as_raw());
        assert!(why.detail().contains(&id), "{}", why.detail());
    }

    #[test]
    fn what_to_change_is_said_for_a_container_or_for_a_computer() {
        let (inside, outside) =
            (not_opened("the user wms (ID 1000)", true), not_opened("the user wms (ID 1000)", false));
        assert!(inside.contains("container") && inside.contains("Docker Compose") && inside.contains("(ID 1000)"));
        assert!(!outside.contains("container") && outside.contains("(ID 1000)"));
    }

    #[test]
    fn windows_prefixes_are_dropped() {
        assert_eq!(plain(r"\\?\C:\Users"), r"C:\Users");
        assert_eq!(plain(r"\\?\UNC\box\share"), r"\\box\share");
        assert_eq!(plain("/home/a"), "/home/a");
    }
}
