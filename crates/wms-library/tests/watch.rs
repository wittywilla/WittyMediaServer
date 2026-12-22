// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Watching the libraries' folders (LIB-008), with real files changed on a real disk and the system's own watch. Files
//! are sparse: nothing is read from them.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use wms_core::{Core, LibraryDraft, LibraryKind};
use wms_db::Db;
use wms_library::{Fallback, Library, NoHooks, ScanConfig, ScanMode, Scanner, Started, Watch, WatchConfig, WatchState};

const HERE: wms_core::Origin = wms_core::Origin {
    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
    here: true,
    home: true,
    secure: false,
    proxied: false,
};
const MB6: u64 = 6 << 20;
const SETTLE: Duration = Duration::from_millis(400);

struct World {
    dir: tempfile::TempDir,
    db: Db,
    core: Core,
    library: Library,
    scanner: Scanner,
    scans: Arc<AtomicU32>,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let scans = Arc::new(AtomicU32::new(0));
    let counted = Arc::clone(&scans);
    let cfg = ScanConfig {
        ended: Arc::new(move |_, _| {
            counted.fetch_add(1, Ordering::SeqCst);
        }),
        ..ScanConfig::default()
    };
    let scanner = Scanner::new(library.clone(), NoHooks, cfg);
    World { dir, db, core, library, scanner, scans }
}

impl World {
    fn folder(&self, name: &str) -> PathBuf {
        let p = self.dir.path().join(name);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    async fn add(&self, name: &str, root: &Path) -> i64 {
        let draft =
            LibraryDraft { name: name.into(), kind: LibraryKind::Movies, folders: vec![root.to_string_lossy().into()] };
        self.core.create_library(draft).await.unwrap().id
    }

    async fn scan(&self, library: i64) {
        assert_eq!(self.scanner.start(library, ScanMode::Full).await.unwrap(), Started::Started);
        self.idle(library).await;
    }

    async fn idle(&self, library: i64) {
        for _ in 0..1500 {
            if !self.scanner.running(library) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the scan never ended");
    }

    fn watch(&self, max_folders: usize) -> Watch {
        Watch::new(self.scanner.clone(), WatchConfig { settle: SETTLE, max_folders })
    }

    /// The title a file is in, whether it is missing, and the file's size, as the database has them.
    async fn file(&self, path: &Path) -> Option<(i64, bool, i64)> {
        let path = path.to_string_lossy().into_owned();
        self.db
            .read(move |c| {
                let sql = "SELECT i.id, i.missing, m.size FROM media_files m JOIN items i ON i.id = m.item_id
                           WHERE m.path = ?1";
                Ok::<_, wms_library::Error>(
                    c.query_row(sql, [path], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? == 1, r.get(2)?))).ok(),
                )
            })
            .await
            .unwrap()
    }

    async fn read_at(&self, path: &Path) -> i64 {
        let path = path.to_string_lossy().into_owned();
        self.db
            .read(move |c| {
                Ok::<_, wms_library::Error>(
                    c.query_row("SELECT read_at FROM media_files WHERE path = ?1", [path], |r| r.get(0)).unwrap(),
                )
            })
            .await
            .unwrap()
    }

    /// Waits until the database says what's wanted of a file: the scan the watch started has run.
    async fn until(&self, path: &Path, what: &str, want: impl Fn(Option<(i64, bool, i64)>) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while Instant::now() < end {
            if want(self.file(path).await) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("{what}: {} is {:?}", path.display(), self.file(path).await);
    }

    /// Waits until the folders have been still long enough that any scan they started has run and ended.
    async fn quiet(&self, library: i64) {
        tokio::time::sleep(SETTLE * 4).await;
        self.idle(library).await;
    }
}

/// A path under a folder, written with `/` between its parts: each part is joined, so Windows gets its own separator.
fn at(dir: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(dir.to_path_buf(), |p, part| p.join(part))
}

/// A file of this size that holds nothing.
fn big(path: &Path, bytes: u64) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::File::create(path).unwrap().set_len(bytes).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn files_added_changed_renamed_moved_and_deleted_are_scanned_as_it_happens() {
    let w = world().await;
    let root = w.folder("films");
    let still = at(&root, "Quiet Harbour (1987)/Quiet Harbour (1987).mkv");
    big(&still, MB6);
    big(&at(&root, "Paper Kite (2011)/Paper Kite (2011).mkv"), MB6);
    let lib = w.add("Films", &root).await;
    w.scan(lib).await;
    let untouched = w.read_at(&still).await;
    let watch = w.watch(10_000);
    watch.start().await.unwrap();
    assert!(matches!(watch.state(lib), WatchState::Watching { folders: 3 }), "{:?}", watch.state(lib));

    // Added: the new title is found, and only its folder is read.
    let added = at(&root, "Bright Lantern (2004)/Bright Lantern (2004).mkv");
    big(&added, MB6);
    w.until(&added, "added", |f| f.is_some_and(|(_, missing, _)| !missing)).await;
    let id = w.file(&added).await.unwrap().0;

    // Changed: read again.
    std::fs::OpenOptions::new().write(true).open(&added).unwrap().set_len(MB6 * 2).unwrap();
    w.until(&added, "changed", |f| f.is_some_and(|(_, _, size)| size == (MB6 * 2) as i64)).await;

    // Renamed: the same title, at its new name.
    let renamed = at(&root, "Bright Lantern (2004)/Bright Lantern (2004) Remastered.mkv");
    std::fs::rename(&added, &renamed).unwrap();
    w.until(&renamed, "renamed", |f| f.is_some_and(|(item, missing, _)| item == id && !missing)).await;
    assert!(w.file(&added).await.is_none(), "not a title gone and another come");

    // Moved to another folder: still the same title, with its history.
    let moved = at(&root, "Moved Here/Bright Lantern (2004).mkv");
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(&renamed, &moved).unwrap();
    w.until(&moved, "moved", |f| f.is_some_and(|(item, missing, _)| item == id && !missing)).await;

    // Deleted: kept as missing, while the library folder is there.
    std::fs::remove_dir_all(root.join("Paper Kite (2011)")).unwrap();
    let kite = at(&root, "Paper Kite (2011)/Paper Kite (2011).mkv");
    w.until(&kite, "deleted", |f| f.is_some_and(|(_, missing, _)| missing)).await;

    w.quiet(lib).await;
    assert_eq!(w.read_at(&still).await, untouched, "a title nothing touched is never read again");
    assert!(!w.file(&still).await.unwrap().1);
    watch.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_burst_of_changes_settles_into_one_scan() {
    let w = world().await;
    let root = w.folder("films");
    big(&at(&root, "First Light (1990)/First Light (1990).mkv"), MB6);
    let lib = w.add("Films", &root).await;
    w.scan(lib).await;
    // A longer settle time than the other tests: on a machine that is very busy, making thirty folders can pause for
    // longer than theirs, and what came after the pause would rightly be a second scan.
    let settle = SETTLE * 5;
    let watch = Watch::new(w.scanner.clone(), WatchConfig { settle, max_folders: 10_000 });
    watch.start().await.unwrap();
    let before = w.scans.load(Ordering::SeqCst);
    let mut made = Vec::new();
    for n in 0..30 {
        let path = at(&root, &format!("Burst Title {n} (2010)/Burst Title {n} (2010).mkv"));
        big(&path, MB6);
        made.push(path);
    }
    for path in &made {
        w.until(path, "added in the burst", |f| f.is_some()).await;
    }
    tokio::time::sleep(settle * 3).await;
    w.idle(lib).await;
    assert_eq!(w.scans.load(Ordering::SeqCst) - before, 1, "thirty titles, one scan");
    watch.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_told_of_that_is_as_the_library_has_it_starts_no_scan() {
    let w = world().await;
    let root = w.folder("films");
    let film = at(&root, "Slow River (2001)/Slow River (2001).mkv");
    big(&film, MB6);
    let lib = w.add("Films", &root).await;
    w.scan(lib).await;
    let watch = w.watch(10_000);
    watch.start().await.unwrap();
    let before = w.scans.load(Ordering::SeqCst);
    // Told of, with its size and time as they were: who may write it changes, and changes back.
    let mut may = std::fs::metadata(&film).unwrap().permissions();
    may.set_readonly(true);
    std::fs::set_permissions(&film, may.clone()).unwrap();
    #[allow(clippy::permissions_set_readonly_false, reason = "the file is this test's own, in its own folder")]
    may.set_readonly(false);
    std::fs::set_permissions(&film, may).unwrap();
    w.quiet(lib).await;
    assert_eq!(w.scans.load(Ordering::SeqCst), before, "nothing changed, so nothing is scanned");
    // What it holds changes: that is scanned.
    std::fs::File::options().write(true).open(&film).unwrap().set_len(MB6 + 4096).unwrap();
    w.until(&film, "grown", |f| f.is_some_and(|(_, _, size)| size == (MB6 + 4096) as i64)).await;
    w.quiet(lib).await;
    // One scan, or two where the system tells of the change in two goes, as macOS may.
    let scans = w.scans.load(Ordering::SeqCst) - before;
    assert!((1..=2).contains(&scans), "{scans}");
    watch.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_library_with_more_folders_than_can_be_watched_is_scanned_every_few_hours() {
    let w = world().await;
    let small = w.folder("small");
    let large = w.folder("large");
    for n in 0..6 {
        big(&at(&large, &format!("Wide Title {n} (2000)/Wide Title {n} (2000).mkv")), MB6);
    }
    big(&at(&small, "Narrow (2001)/Narrow (2001).mkv"), MB6);
    let small_lib = w.add("First", &small).await;
    let large_lib = w.add("Second", &large).await;
    w.scan(small_lib).await;
    w.scan(large_lib).await;
    // Two folders for the small library, which comes first; four left, and the large one has seven.
    let watch = w.watch(6);
    watch.start().await.unwrap();
    assert_eq!(watch.state(small_lib), WatchState::Watching { folders: 2 });
    let WatchState::Periodic(Fallback::TooManyFolders { left, .. }) = watch.state(large_lib) else {
        panic!("{:?}", watch.state(large_lib));
    };
    assert_eq!(left, 4);
    assert!(watch.state(large_lib).reason().is_some_and(|r| r.contains("every few hours")));
    let before = w.scans.load(Ordering::SeqCst);
    let unseen = at(&large, "Wide Title 9 (2009)/Wide Title 9 (2009).mkv");
    big(&unseen, MB6);
    w.quiet(large_lib).await;
    assert!(w.file(&unseen).await.is_none(), "waits for the periodic scan");
    assert_eq!(w.scans.load(Ordering::SeqCst), before);
    // The periodic scan finds it.
    assert_eq!(w.scanner.tick().await.unwrap().len(), 2);
    w.idle(large_lib).await;
    w.idle(small_lib).await;
    assert!(w.file(&unseen).await.is_some());
    watch.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn watching_can_be_turned_off() {
    let w = world().await;
    let root = w.folder("films");
    big(&at(&root, "Kept Still (1999)/Kept Still (1999).mkv"), MB6);
    let lib = w.add("Films", &root).await;
    w.scan(lib).await;
    let watch = w.watch(10_000);
    assert_eq!(watch.state(lib), WatchState::Periodic(Fallback::NotStarted));
    watch.start().await.unwrap();
    assert!(w.library.switches(lib).await.unwrap().watch, "on unless turned off");
    w.library.set_switch(lib, "watch", false).await.unwrap();
    watch.refresh().await.unwrap();
    assert_eq!(watch.state(lib), WatchState::Off);
    let before = w.scans.load(Ordering::SeqCst);
    let unseen = at(&root, "Not Watched (2003)/Not Watched (2003).mkv");
    big(&unseen, MB6);
    w.quiet(lib).await;
    assert!(w.file(&unseen).await.is_none());
    assert_eq!(w.scans.load(Ordering::SeqCst), before, "nothing was scanned");
    // On again: what changes from now is scanned.
    w.library.set_switch(lib, "watch", true).await.unwrap();
    watch.refresh().await.unwrap();
    assert!(matches!(watch.state(lib), WatchState::Watching { .. }));
    let seen = at(&root, "Watched Again (2004)/Watched Again (2004).mkv");
    big(&seen, MB6);
    w.until(&seen, "watched again", |f| f.is_some()).await;
    watch.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_library_folder_emptied_keeps_what_it_held() {
    let w = world().await;
    let root = w.folder("films");
    let one = at(&root, "Held One (2001)/Held One (2001).mkv");
    let two = at(&root, "Held Two (2002)/Held Two (2002).mkv");
    big(&one, MB6);
    big(&two, MB6);
    let lib = w.add("Films", &root).await;
    w.scan(lib).await;
    let watch = w.watch(10_000);
    watch.start().await.unwrap();
    let before = w.scans.load(Ordering::SeqCst);
    // Everything goes at once, as when a drive's folder is unmounted under the library.
    std::fs::remove_dir_all(root.join("Held One (2001)")).unwrap();
    std::fs::remove_dir_all(root.join("Held Two (2002)")).unwrap();
    let end = Instant::now() + Duration::from_secs(30);
    while w.scans.load(Ordering::SeqCst) == before && Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    w.quiet(lib).await;
    assert!(w.scans.load(Ordering::SeqCst) > before, "the change was scanned");
    for file in [&one, &two] {
        assert_eq!(w.file(file).await.map(|f| f.1), Some(false), "kept: the library folder is empty");
    }
    watch.stop();
}
