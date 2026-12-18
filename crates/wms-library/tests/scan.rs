// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The scan job over a real database and real folders. Big files are sparse (nothing is read from them); the one test
//! that probes makes a silent clip with the system FFmpeg and skips without it.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use wms_core::{Core, LibraryDraft, LibraryKind, Viewer};
use wms_db::Db;
use wms_library::{
    Library, ModuleFile, ModuleInfo, ModuleItem, ScanConfig, ScanHooks, ScanMode, ScanModules, Scanner, Started, State,
};

const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

#[derive(Default)]
struct Rec {
    described: Mutex<Vec<(Vec<i64>, bool)>>,
    finished: Mutex<u32>,
}

struct Hook(Arc<Rec>);

impl ScanHooks for Hook {
    async fn describe(&self, _library: i64, items: Vec<i64>, full: bool) {
        self.0.described.lock().unwrap().push((items, full));
    }
    async fn finished(&self, _library: i64) {
        *self.0.finished.lock().unwrap() += 1;
    }
}

struct World {
    dir: tempfile::TempDir,
    db: Db,
    core: Core,
    library: Library,
    admin: Viewer,
    rec: Arc<Rec>,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let signed =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let admin = core.viewer(&signed.token).await.unwrap().unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    World { dir, db, core, library, admin, rec: Arc::new(Rec::default()) }
}

impl World {
    fn scanner(&self, cfg: ScanConfig) -> Scanner {
        Scanner::new(self.library.clone(), self.admin.clone(), Hook(Arc::clone(&self.rec)), cfg)
    }

    fn folder(&self, name: &str) -> PathBuf {
        let p = self.dir.path().join(name);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    async fn add(&self, kind: LibraryKind, folders: &[&Path]) -> i64 {
        let folders = folders.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        self.core.create_library(LibraryDraft { name: "Lib".into(), kind, folders }).await.unwrap().id
    }

    async fn rows(&self, sql: &'static str) -> Vec<Vec<String>> {
        self.db
            .read(move |c| {
                let mut q = c.prepare(sql)?;
                let n = q.column_count();
                let rows = q.query_map([], |r| {
                    (0..n)
                        .map(|i| {
                            r.get::<_, wms_db::rusqlite::types::Value>(i).map(|v| match v {
                                wms_db::rusqlite::types::Value::Text(t) => t,
                                wms_db::rusqlite::types::Value::Integer(i) => i.to_string(),
                                wms_db::rusqlite::types::Value::Null => "-".into(),
                                other => format!("{other:?}"),
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()
                })?;
                Ok::<_, wms_library::Error>(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }
}

/// A file of this size that holds nothing (sparse, so the disk isn't used).
fn big(path: &Path, bytes: u64) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let f = std::fs::File::create(path).unwrap();
    f.set_len(bytes).unwrap();
}

async fn scan(s: &Scanner, library: i64, mode: ScanMode) {
    assert_eq!(s.start(library, mode).await.unwrap(), Started::Started);
    wait(s, library).await;
}

async fn wait(s: &Scanner, library: i64) {
    for _ in 0..1500 {
        if !s.running(library) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the scan never ended");
}

const MB6: u64 = 6 << 20;

#[tokio::test]
async fn a_film_library_is_scanned_and_unchanged_files_are_left_alone() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("The Paper Lantern (2011)/The Paper Lantern (2011).mkv"), MB6);
    big(&root.join("The Paper Lantern (2011)/Sample-Lantern.mkv"), MB6);
    big(&root.join("Quiet Pier (1987)/movie.mkv"), 1000); // under 5 MB: a sample
    big(&root.join("Quiet Pier (1987)/._movie.mkv"), MB6); // a Mac companion file
    big(&root.join("Quiet Pier (1987)/pier.wms-converted.mkv"), MB6); // a converted copy
    big(&root.join(".hidden/Hidden (2001).mkv"), MB6);
    big(&root.join("extras/Bonus (2002).mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let rows = w.rows("SELECT kind, title, year, sort_title FROM items ORDER BY id").await;
    assert_eq!(rows, vec![vec!["movie", "The Paper Lantern", "2011", "Paper Lantern"]]);
    // New items were handed to be described, and the scan said it was over.
    assert_eq!(w.rec.described.lock().unwrap().len(), 1);
    assert_eq!(*w.rec.finished.lock().unwrap(), 1);
    let updated = w.rows("SELECT updated_at FROM items").await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT updated_at FROM items").await, updated, "an unchanged file is not saved again");
    assert_eq!(w.rec.described.lock().unwrap().len(), 1, "nothing new, nothing to describe");
    // A full rescan reads again and describes everything.
    scan(&s, id, ScanMode::Full).await;
    let d = w.rec.described.lock().unwrap().clone();
    assert_eq!(d.len(), 2);
    assert!(d[1].1, "the describe was a full one");
    assert_eq!(s.status(id).state, State::Idle);
}

#[tokio::test]
async fn what_has_gone_is_kept_as_missing_and_comes_back() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("A Film (2000).mkv"), MB6);
    big(&root.join("B Film (2001).mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    std::fs::rename(root.join("B Film (2001).mkv"), w.dir.path().join("B.tmp")).unwrap();
    scan(&s, id, ScanMode::Changes).await;
    let rows = w.rows("SELECT title, missing FROM items ORDER BY title").await;
    assert_eq!(rows, vec![vec!["A Film", "0"], vec!["B Film", "1"]]);
    std::fs::rename(w.dir.path().join("B.tmp"), root.join("B Film (2001).mkv")).unwrap();
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT missing FROM items").await, vec![vec!["0"], vec!["0"]]);
}

#[tokio::test]
async fn a_folder_that_is_away_keeps_its_items() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("A Film (2000).mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    std::fs::remove_dir_all(&root).unwrap();
    std::fs::create_dir_all(&root).unwrap(); // an unmounted drive reads as an empty folder
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT missing FROM items").await, vec![vec!["0"]]);
    let st = s.status(id);
    assert!(st.problems.iter().any(|p| p.message.contains("empty or can't be reached")), "{st:?}");
}

#[tokio::test]
async fn split_films_extras_and_moved_files() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("Film (2004)/Film (2004) CD1.avi"), MB6);
    big(&root.join("Film (2004)/Film (2004) CD2.avi"), MB6);
    big(&root.join("Film (2004)/Trailers/teaser.mkv"), MB6);
    big(&root.join("Film (2004)/Film (2004)-featurette.mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let films = w.rows("SELECT id, title, (SELECT count(*) FROM media_files m WHERE m.item_id = items.id) FROM items WHERE kind = 'movie'").await;
    assert_eq!(films.len(), 1, "{films:?}");
    assert_eq!(films[0][2], "2", "two parts of one film");
    let extras = w
        .rows("SELECT parent_id, json_extract(extra, '$.extraType') FROM items WHERE kind = 'extra' ORDER BY id")
        .await;
    assert_eq!(extras.len(), 2, "{extras:?}");
    assert!(extras.iter().all(|e| e[0] == films[0][0]), "both go with the film: {extras:?}");
    // A moved file keeps its item.
    let before =
        w.rows("SELECT id FROM items WHERE kind = 'extra' AND json_extract(extra, '$.extraType') = 'trailer'").await;
    std::fs::create_dir_all(root.join("Film (2004)/Featurettes")).unwrap();
    std::fs::rename(root.join("Film (2004)/Trailers/teaser.mkv"), root.join("Film (2004)/Trailers/teaser2.mkv"))
        .unwrap();
    scan(&s, id, ScanMode::Changes).await;
    let after = w.rows("SELECT id FROM items WHERE kind = 'extra' AND json_extract(extra, '$.extraType') = 'trailer' AND missing = 0").await;
    assert_eq!(before, after);
}

#[tokio::test]
async fn shows_hold_seasons_and_episodes() {
    let w = world().await;
    let root = w.folder("shows");
    for f in [
        "Harbour Lights (2002)/Season 1/Harbour Lights - S01E01 - Arrival.mkv",
        "Harbour Lights (2002)/Season 1/Harbour Lights - S01E02-E03 - Tides.mkv",
        "Harbour Lights (2002)/Season 2/Harbour Lights - S02E01.mkv",
        "Harbour Lights (2002)/Specials/Harbour Lights - S00E01 - Extra.mkv",
    ] {
        big(&root.join(f), MB6);
    }
    let id = w.add(LibraryKind::Shows, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let rows = w.rows("SELECT kind, title, number, number_end FROM items ORDER BY kind, number, id").await;
    assert!(rows.contains(&vec!["show".into(), "Harbour Lights".into(), "-".into(), "-".into()]), "{rows:?}");
    assert!(rows.contains(&vec!["episode".into(), "Tides".into(), "2".into(), "3".into()]), "{rows:?}");
    assert_eq!(rows.iter().filter(|r| r[0] == "season").count(), 3);
    // The tree: every episode is under a season, every season under the show.
    assert_eq!(w.rows("SELECT count(*) FROM items e JOIN items s ON s.id = e.parent_id JOIN items sh ON sh.id = s.parent_id WHERE e.kind = 'episode' AND sh.kind = 'show'").await, vec![vec!["4"]]);
    // A show with no episodes left is missing too.
    std::fs::remove_dir_all(root.join("Harbour Lights (2002)/Season 2")).unwrap();
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT missing FROM items WHERE kind = 'season' AND number = 2").await, vec![vec!["1"]]);
    assert_eq!(w.rows("SELECT missing FROM items WHERE kind = 'show'").await, vec![vec!["0"]]);
    std::fs::remove_dir_all(root.join("Harbour Lights (2002)")).unwrap();
    big(&root.join("Other (2010)/Season 1/Other - S01E01.mkv"), MB6);
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(
        w.rows("SELECT missing FROM items WHERE kind = 'show' AND title = 'Harbour Lights'").await,
        vec![vec!["1"]]
    );
}

#[tokio::test]
async fn music_albums_artists_and_playlists() {
    let w = world().await;
    let root = w.folder("music");
    // No tags: names and folders say what the songs are.
    for f in [
        "Ada Lowe/First Light/01 Dawn.mp3",
        "Ada Lowe/First Light/02 Noon.mp3",
        "ada lowe/Second/01 Dusk.mp3",
        "Compilation/01 One.mp3",
        "Compilation/02 Two.mp3",
    ] {
        big(&root.join(f), 4096);
    }
    std::fs::write(
        root.join("Mix.m3u"),
        "Ada Lowe/First Light/02 Noon.mp3\nhttp://example.test/x.mp3\n../outside.mp3\nada lowe/Second/01 Dusk.mp3\n",
    )
    .unwrap();
    let id = w.add(LibraryKind::Music, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let artists = w.rows("SELECT title FROM items WHERE kind = 'artist' ORDER BY title COLLATE NOCASE").await;
    assert_eq!(
        artists.iter().filter(|a| a[0].eq_ignore_ascii_case("ada lowe")).count(),
        1,
        "differing only in case: one artist: {artists:?}"
    );
    assert_eq!(w.rows("SELECT count(*) FROM items WHERE kind = 'track'").await, vec![vec!["5"]]);
    let one =
        w.rows("SELECT title, number, album, album_artist FROM items WHERE kind = 'track' AND title = 'Noon'").await;
    assert_eq!(one, vec![vec!["Noon", "2", "First Light", "Ada Lowe"]]);
    // The playlist names only songs in the library, in order.
    let songs =
        w.rows("SELECT t.title FROM playlist_songs p JOIN items t ON t.id = p.item_id ORDER BY p.position").await;
    assert_eq!(songs, vec![vec!["Noon"], vec!["Dusk"]]);
}

#[tokio::test]
async fn one_album_folder_is_one_album_even_when_tags_split_it() {
    let w = world().await;
    let root = w.folder("music");
    // Three songs in one folder, named "Moon River", and a stem that isn't a song.
    for f in ["Dan Vale/Moon River/01 A.mp3", "Dan Vale/Moon River/02 B.mp3", "Dan Vale/Moon River/03 C.mp3"] {
        big(&root.join(f), 4096);
    }
    big(&root.join("Dan Vale/Moon River/01 A.vocals.mp3"), 4096);
    let id = w.add(LibraryKind::Music, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    // Split the album the way different tags would.
    w.db.write(|tx| {
        tx.execute("UPDATE items SET album = 'moon river ' WHERE kind = 'track' AND title = 'B'", [])?;
        tx.execute("UPDATE items SET album_artist = 'Someone Else' WHERE kind = 'track' AND title = 'C'", [])?;
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    assert_eq!(
        w.rows("SELECT count(*) FROM items WHERE kind = 'track'").await,
        vec![vec!["3"]],
        "the stem isn't a song"
    );
    scan(&s, id, ScanMode::Full).await;
    let albums = w.rows("SELECT count(DISTINCT parent_id) FROM items WHERE kind = 'track' AND missing = 0").await;
    assert_eq!(albums, vec![vec!["1"]]);
}

#[tokio::test]
async fn photos_pair_a_raw_with_its_jpeg() {
    let w = world().await;
    let root = w.folder("photos");
    for f in ["2020/IMG_1.jpg", "2020/IMG_1.CR2", "2020/IMG_2.jpg", "2020/IMG_2.mov", "2020/solo.png"] {
        big(&root.join(f), 2048);
    }
    let id = w.add(LibraryKind::Photos, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let rows = w.rows("SELECT title, kind, (SELECT count(*) FROM media_files m WHERE m.item_id = items.id), json_extract(extra, '$.pair') FROM items ORDER BY title").await;
    assert_eq!(
        rows,
        vec![
            vec!["IMG_1", "photo", "2", "raw"],
            vec!["IMG_2", "photo", "2", "motion"],
            vec!["solo", "photo", "1", "-"],
        ]
    );
}

#[tokio::test]
async fn books_in_several_formats_are_one_book() {
    let w = world().await;
    let root = w.folder("books");
    let stem = "Mashle - Magic and Muscles 145 (2023) (Digital)";
    for n in [".cbz", ".epub", ".pdf", "_lcp.epub", "_jp2.zip", "_djvu.txt"] {
        big(&root.join("Mashle (Manga)").join(format!("{stem}{n}")), 100);
    }
    big(&root.join("Moby.epub"), 100);
    let id = w.add(LibraryKind::Books, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let rows = w.rows("SELECT kind, title, number, json_extract(extra, '$.format') FROM items ORDER BY title").await;
    assert_eq!(
        rows,
        vec![vec!["comic", "Mashle - Magic and Muscles", "145", "cbz"], vec!["book", "Moby", "-", "epub"]]
    );
}

#[tokio::test]
async fn creator_videos_know_their_creator() {
    let w = world().await;
    let root = w.folder("channel");
    big(&root.join("Maker/Series/A Day Out [abc123XYZ_-].mp4"), 2000);
    big(&root.join("Maker/Solo.mp4"), 2000);
    let id = w.add(LibraryKind::Channels, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let rows = w.rows("SELECT title, artist, album FROM items ORDER BY title").await;
    assert_eq!(rows, vec![vec!["A Day Out", "Maker", "Series"], vec!["Solo", "Maker", "-"]]);
}

#[tokio::test]
async fn commercials_keep_small_files_and_stay_hidden() {
    let w = world().await;
    let root = w.folder("ads");
    big(&root.join("2000 Hearthside Sale.mp4"), 2000);
    let id = w.add(LibraryKind::Commercials, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT title, year, hidden FROM items").await, vec![vec!["2000 Hearthside Sale", "2000", "1"]]);
}

#[tokio::test]
async fn disc_folders_are_one_disc_and_not_disc_images_are_refused() {
    let w = world().await;
    let root = w.folder("discs");
    big(&root.join("Film (1999)/video_ts/VIDEO_TS.IFO"), 2000);
    big(&root.join("Film (1999)/VIDEO_TS/VTS_01_1.VOB"), MB6);
    big(&root.join("Notes/data.iso"), 100_000);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let rows = w.rows("SELECT title, json_extract(extra, '$.disc.format') FROM items").await;
    assert_eq!(rows, vec![vec!["Film", "dvd-folder"]], "{rows:?}");
}

#[tokio::test]
async fn pause_stops_at_the_next_file_and_cancel_ends_it() {
    let w = world().await;
    let root = w.folder("films");
    for i in 0..40 {
        big(&root.join(format!("Film {i:02} (2000).mkv")), MB6);
    }
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    // While anyone is being served the scan waits; with this it can be paused first.
    let busy = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let b = Arc::clone(&busy);
    let s = w.scanner(ScanConfig {
        busy: Arc::new(move || b.load(std::sync::atomic::Ordering::SeqCst)),
        busy_wait: Duration::from_millis(10),
        ..ScanConfig::default()
    });
    assert_eq!(s.start(id, ScanMode::Changes).await.unwrap(), Started::Started);
    assert_eq!(s.start(id, ScanMode::Changes).await.unwrap(), Started::AlreadyRunning);
    assert!(s.pause(id));
    busy.store(false, std::sync::atomic::Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(s.status(id).state, State::Paused);
    assert_eq!(w.rows("SELECT count(*) FROM items").await, vec![vec!["0"]], "paused before the first file");
    assert!(s.resume(id));
    assert!(s.cancel(id));
    wait(&s, id).await;
    let st = s.status(id);
    assert!(st.result.unwrap().contains("cancelled"));
    assert!(w.rows("SELECT * FROM library_scans").await.is_empty(), "a cancelled scan is over");
}

struct Hangs;

impl ScanModules for Hangs {
    fn scan_module(&self, kind: &str) -> Option<ModuleInfo> {
        (kind == "games").then(|| ModuleInfo { id: "play".into(), name: "The play module".into(), on: true })
    }
    fn identify<'a>(
        &'a self,
        _module: &'a str,
        _library: i64,
        _files: Vec<ModuleFile>,
        _done: bool,
    ) -> wms_library_boxed::Boxed<'a, Result<Vec<ModuleItem>, String>> {
        Box::pin(std::future::pending())
    }
}

mod wms_library_boxed {
    pub type Boxed<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;
}

#[tokio::test]
async fn a_scan_that_goes_nowhere_is_ended_as_stuck() {
    let w = world().await;
    let root = w.folder("games");
    big(&root.join("a.rom"), 100);
    let id = w.add(LibraryKind::Games, &[&root]).await;
    let s = w.scanner(ScanConfig {
        modules: Some(Arc::new(Hangs)),
        stuck_after: Duration::from_millis(300),
        stuck_check: Duration::from_millis(50),
        ..ScanConfig::default()
    });
    scan(&s, id, ScanMode::Changes).await;
    let r = s.status(id).result.unwrap();
    assert!(r.contains("stopped as stuck"), "{r}");
}

#[tokio::test]
async fn a_restart_carries_on_what_it_cut_short() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("A Film (2000).mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let gone = w.add(LibraryKind::Movies, &[&root]).await;
    let (a, b) = (gone, id);
    w.db.write(move |tx| {
        tx.execute("INSERT INTO library_scans (library_id, mode, started_at, queued) VALUES (?1, 'full', 5, 0)", [a])?;
        tx.execute("INSERT INTO library_scans (library_id, mode, started_at, queued) VALUES (?1, 'full', 6, 0)", [b])?;
        // That library is gone: its run is dropped. (The row is kept by the foreign key, so delete the library last.)
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    w.core.delete_library(gone).await.unwrap();
    let s = w.scanner(ScanConfig::default());
    assert_eq!(s.resume_unfinished().await.unwrap(), 1);
    wait(&s, id).await;
    assert!(w.rows("SELECT * FROM library_scans").await.is_empty());
    // It was a full rescan: everything was described again.
    assert!(w.rec.described.lock().unwrap().iter().all(|d| d.1));
}

#[tokio::test]
async fn the_periodic_tick_scans_every_library() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("A Film (2000).mkv"), MB6);
    let a = w.add(LibraryKind::Movies, &[&root]).await;
    let b = w.add(LibraryKind::Videos, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    let started = s.tick().await.unwrap();
    assert_eq!(started.len(), 2);
    wait(&s, a).await;
    wait(&s, b).await;
    assert!(w.rows("SELECT last_scan_at FROM library_options").await.len() >= 2);
}

#[tokio::test]
async fn nothing_to_scan_for_a_radio() {
    let w = world().await;
    let root = w.folder("radio");
    let id = w.add(LibraryKind::Radio, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    assert_eq!(s.start(id, ScanMode::Changes).await.unwrap(), Started::NothingToScan);
}

#[tokio::test]
async fn probing_gives_length_chapters_and_markers() {
    let Some(tools) = wms_media::Tools::locate(wms_media::Locate::from_env()).await.ok() else { return };
    let w = world().await;
    let root = w.folder("clips");
    let meta = root.join("chapters.txt");
    std::fs::write(&meta, ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1000\ntitle=Intro\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=1000\nEND=3000\ntitle=Story\n").unwrap();
    let out = root.join("Clip (2015).mkv");
    let ok = std::process::Command::new(&tools.ffmpeg)
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=black:s=64x64:d=3:r=10", "-i"])
        .arg(&meta)
        .args(["-map_metadata", "1", "-an", "-c:v", "mpeg4"])
        .arg(&out)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        return;
    }
    let id = w.add(LibraryKind::Videos, &[&root]).await;
    let s = w.scanner(ScanConfig { tools: Some(tools), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    let rows = w
        .rows(
            "SELECT runtime_ms >= 2900, json_extract(extra, '$.width'), json_extract(extra, '$.container') FROM items",
        )
        .await;
    assert_eq!(rows, vec![vec!["1", "64", "matroska"]]);
    let m = w.rows("SELECT kind, source, start_ms, end_ms FROM markers").await;
    assert_eq!(m, vec![vec!["intro", "chapters", "0", "1000"]]);
    assert_eq!(w.rows("SELECT count(*) FROM media_files WHERE probe IS NOT NULL").await, vec![vec!["1"]]);
}

#[tokio::test]
async fn a_locked_book_gives_way_to_a_format_that_opens() {
    use std::io::Write;
    let w = world().await;
    let root = w.folder("books");
    let locked = root.join("Tale.epub");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&locked).unwrap());
    z.start_file("META-INF/encryption.xml", zip::write::SimpleFileOptions::default()).unwrap();
    z.write_all(
        b"<encryption><EncryptedData><EncryptionMethod Algorithm=\"http://www.w3.org/2001/04/xmlenc#aes128-cbc\"/><CipherData><CipherReference URI=\"OEBPS/ch1.xhtml\"/></CipherData></EncryptedData></encryption>",
    )
    .unwrap();
    z.finish().unwrap();
    std::fs::write(root.join("Tale.pdf"), b"%PDF-1.4\n<< /Title (A Tale) >>\n%%EOF").unwrap();
    std::fs::write(root.join("Other.pdf"), b"%PDF-1.4\n<< /Encrypt 1 0 R >>\n%%EOF").unwrap();
    let id = w.add(LibraryKind::Books, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let rows = w.rows("SELECT title, json_extract(extra, '$.format'), json_extract(extra, '$.protected') FROM items ORDER BY title").await;
    assert_eq!(rows, vec![vec!["A Tale", "pdf", "-"], vec!["Other", "pdf", "1"]]);
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_that_leaves_the_library_is_not_followed() {
    let w = world().await;
    let root = w.folder("films");
    let outside = w.folder("elsewhere");
    big(&outside.join("Secret (2001).mkv"), MB6);
    big(&root.join("Inside (2002).mkv"), MB6);
    std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT title FROM items").await, vec![vec!["Inside"]]);
}

#[tokio::test]
async fn a_cd_image_with_a_track_sheet_is_one_disc() {
    let w = world().await;
    let root = w.folder("music");
    std::fs::write(
        root.join("Album One.cue"),
        "FILE \"Album One.bin\" BINARY\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n",
    )
    .unwrap();
    big(&root.join("Album One.bin"), 2352 * 100);
    std::fs::write(root.join("Not A Disc.cue"), "hello").unwrap();
    let id = w.add(LibraryKind::Music, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let rows = w.rows("SELECT count(*) FROM items WHERE kind = 'track'").await;
    assert_eq!(rows, vec![vec!["1"]], "the sheet is the disc, the raw file beside it is not another");
    assert!(s.status(id).problems.iter().any(|p| p.path.ends_with("Not A Disc.cue")));
}
