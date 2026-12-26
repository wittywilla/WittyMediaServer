// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The scan job over a real database and real folders. Big files are sparse (nothing is read from them); the one test
//! that probes makes a silent clip with the system FFmpeg and skips without it.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use wms_core::{AgeLimit, Core, Feature, KindAges, LibraryDraft, LibraryKind, Limits, Role};
use wms_db::Db;
use wms_library::{
    Boxed, HealthQuery, ItemKind, Library, ModuleFile, ModuleInfo, ModuleItem, Query, ScanConfig, ScanHooks, ScanMode,
    ScanModules, ScanNotes, Scanner, Stage, Started, State,
};
use wms_media::{Locate, Tools};

const HERE: wms_core::Origin = wms_core::Origin {
    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
    here: true,
    home: true,
    secure: false,
    proxied: false,
};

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
    rec: Arc<Rec>,
    admin: wms_core::Viewer,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let signed =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let admin = core.viewer(&signed.token).await.unwrap().unwrap();
    core.finish_first_run("0.10.0").await.unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    World { dir, db, core, library, rec: Arc::new(Rec::default()), admin }
}

impl World {
    fn scanner(&self, cfg: ScanConfig) -> Scanner {
        Scanner::new(self.library.clone(), Hook(Arc::clone(&self.rec)), cfg)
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

    async fn exec(&self, sql: String) {
        self.db
            .write(move |tx| {
                tx.execute_batch(&sql)?;
                Ok::<_, wms_library::Error>(())
            })
            .await
            .unwrap();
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
    let said = s.status(id).result.unwrap();
    assert!(said.ends_with("1 video under 5 MB was left out as a sample."), "{said}");
    let updated = w.rows("SELECT updated_at FROM items").await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT updated_at FROM items").await, updated, "an unchanged file is not saved again");
    assert_eq!(w.rec.described.lock().unwrap().len(), 1, "nothing new, nothing to describe");
    // A full rescan reads again and describes everything.
    let read = w.rows("SELECT read_at FROM media_files").await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    scan(&s, id, ScanMode::Full).await;
    assert_ne!(w.rows("SELECT read_at FROM media_files").await, read, "a full rescan reads every file again");
    let d = w.rec.described.lock().unwrap().clone();
    assert_eq!(d.len(), 2);
    assert!(d[1].1, "the describe was a full one");
    let all: Vec<String> = w.rows("SELECT id FROM items").await.into_iter().flatten().collect();
    let told: Vec<String> = d[1].0.iter().map(ToString::to_string).collect();
    assert_eq!(told, all, "every title is described again, not only the new ones");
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
    // LIB-011: what is missing is not shown when browsing, and its details are kept.
    let shown = w.library.items(&w.admin, Query::default()).await.unwrap();
    assert_eq!(shown.items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["A Film"]);
    assert_eq!(w.rows("SELECT year FROM items WHERE title = 'B Film'").await, vec![vec!["2001"]]);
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

/// Two files of one folder that would have the same title keep what tells them apart, and an extra still finds its film.
#[tokio::test]
async fn titles_that_would_be_the_same_are_told_apart() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("Formats/Harbour Lights - H.264.mp4"), MB6);
    big(&root.join("Formats/Harbour Lights - HEVC.mkv"), MB6);
    big(&root.join("Formats/Harbour Lights - HEVC-trailer.mkv"), MB6);
    big(&root.join("Formats/Quiet Pier.mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let films = w.rows("SELECT title, id FROM items WHERE kind = 'movie' ORDER BY title").await;
    let titles: Vec<&str> = films.iter().map(|f| f[0].as_str()).collect();
    assert_eq!(titles, ["Harbour Lights - H.264", "Harbour Lights - HEVC", "Quiet Pier"]);
    let extras = w.rows("SELECT parent_id FROM items WHERE kind = 'extra'").await;
    assert_eq!(extras, [[films[1][1].clone()]]);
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
    // It is a shared collection of those songs, and another scan keeps one, under the name it has been given.
    let held = "SELECT c.name, c.shared, t.title FROM collections c JOIN collection_items i ON i.collection_id = c.id
                JOIN items t ON t.id = i.item_id ORDER BY i.rowid";
    assert_eq!(w.rows(held).await, vec![vec!["Mix", "1", "Noon"], vec!["Mix", "1", "Dusk"]]);
    w.exec("UPDATE collections SET name = 'Evenings'".into()).await;
    // An album's own track list, beside its songs only, is not a playlist.
    std::fs::write(root.join("Ada Lowe/First Light/00 tracks.m3u"), "01 Dawn.mp3\n02 Noon.mp3\n").unwrap();
    scan(&s, id, ScanMode::Full).await;
    assert_eq!(w.rows(held).await, vec![vec!["Evenings", "1", "Noon"], vec!["Evenings", "1", "Dusk"]]);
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
    let stem = "Paper Lanterns - Night Market 145 (2023) (Digital)";
    for n in [".cbz", ".epub", ".pdf", "_lcp.epub", "_jp2.zip", "_djvu.txt"] {
        big(&root.join("Paper Lanterns (Manga)").join(format!("{stem}{n}")), 100);
    }
    big(&root.join("Moby.epub"), 100);
    let id = w.add(LibraryKind::Books, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let rows = w.rows("SELECT kind, title, number, json_extract(extra, '$.format') FROM items ORDER BY title").await;
    assert_eq!(
        rows,
        vec![vec!["book", "Moby", "-", "epub"], vec!["comic", "Paper Lanterns - Night Market", "145", "cbz"]]
    );
}

// LIB-092: a comic split into numbered volumes is one comic of those files; without its first volume it is left.
#[tokio::test]
async fn a_comic_split_into_volumes_is_one_comic() {
    let w = world().await;
    let root = w.folder("books");
    for n in ["Lantern 2.cb7.002", "Lantern 2.cb7.001", "Stray 1.cbz.002"] {
        big(&root.join(n), 100);
    }
    let id = w.add(LibraryKind::Books, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let sql = "SELECT kind, json_extract(extra, '$.format'), (SELECT count(*) FROM media_files m WHERE m.item_id = items.id) FROM items";
    assert_eq!(w.rows(sql).await, vec![vec!["comic", "cb7", "2"]]);
    // A volume added later joins it.
    big(&root.join("Lantern 2.cb7.003"), 100);
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows(sql).await, vec![vec!["comic", "cb7", "3"]]);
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

// LIB-098: shorts and music videos are grouped with their creator too; a music video's name may say who.
#[tokio::test]
async fn shorts_and_music_videos_know_their_creator() {
    let w = world().await;
    let (shorts, videos) = (w.folder("shorts"), w.folder("musicvideos"));
    big(&shorts.join("Maker/A Short One.mp4"), 2000);
    big(&videos.join("Ada Lowe - Dawn.mp4"), MB6);
    let a = w.add(LibraryKind::Shorts, &[&shorts]).await;
    let b = w.add(LibraryKind::MusicVideos, &[&videos]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, a, ScanMode::Changes).await;
    scan(&s, b, ScanMode::Changes).await;
    assert_eq!(
        w.rows("SELECT title, artist FROM items ORDER BY title").await,
        vec![vec!["A Short One", "Maker"], vec!["Dawn", "Ada Lowe"]]
    );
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
    let browsed = w.library.items(&w.admin, Query::default()).await.unwrap();
    let searched = w.library.items(&w.admin, Query { search: Some("Hearthside".into()), ..Query::default() }).await;
    assert_eq!((browsed.total, searched.unwrap().total), (0, 0));
    // The owner can show them with the rest: those that are there at once, and those a scan finds later.
    w.library.show_commercials(id, true).await.unwrap();
    assert_eq!(w.library.items(&w.admin, Query::default()).await.unwrap().total, 1);
    big(&root.join("2001 Lantern Fair.mp4"), 2000);
    scan(&s, id, ScanMode::Full).await;
    assert_eq!(w.library.items(&w.admin, Query::default()).await.unwrap().total, 2);
    w.library.show_commercials(id, false).await.unwrap();
    assert_eq!(w.library.items(&w.admin, Query::default()).await.unwrap().total, 0);
}

#[tokio::test]
async fn a_commercial_named_a_trailer_is_a_clip_like_the_others() {
    let w = world().await;
    let root = w.folder("ads");
    for name in ["Paper Lantern trailer.mp4", "Paper Lantern.mp4", "Quiet Pier-teaser.mp4"] {
        big(&root.join(name), 2000);
    }
    let id = w.add(LibraryKind::Commercials, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let kinds = "SELECT count(*) FROM items WHERE kind = 'movie' AND parent_id IS NULL AND missing = 0";
    assert_eq!(w.rows(kinds).await, vec![vec!["3"]]);
    let clips = async || {
        let all = wms_library::Browse { libraries: vec![id], off_the_menus: true, limit: 10, ..Default::default() };
        let found = w.library.browse(&w.admin, all).await.unwrap();
        (found.total, found.items.iter().map(|i| i.id).collect::<BTreeSet<_>>())
    };
    let before = clips().await;
    assert_eq!((before.0, before.1.len()), (3, 3));

    // Those an older scan filed as extras are put right by the next one, and stay the items they were.
    w.db.write(|tx| {
        tx.execute(
            "UPDATE items SET kind = 'extra', extra = json_set(extra, '$.extraType', 'trailer'),
               parent_id = (SELECT id FROM items WHERE title = 'Paper Lantern')
             WHERE title != 'Paper Lantern'",
            [],
        )?;
        Ok::<_, wms_db::Error>(())
    })
    .await
    .unwrap();
    assert_eq!(clips().await.0, 1);
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(clips().await, before);
    assert_eq!(w.library.title_counts(&w.admin).await.unwrap()[&id], 3);
    let film = w.rows("SELECT id FROM items WHERE title = 'Paper Lantern'").await[0][0].parse().unwrap();
    let place = wms_library::NeighbourPlace::Library;
    let (_, next) = w.library.neighbours(&w.admin, film, place, None, false).await.unwrap();
    assert_eq!(next.unwrap().title, "Paper Lantern trailer");
    assert_eq!(
        w.rows("SELECT count(*) FROM items WHERE json_extract(extra, '$.extraType') IS NOT NULL").await,
        [["0"]]
    );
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
async fn a_disc_has_its_own_length_and_a_wrong_one_is_put_right_at_the_next_scan() {
    let w = world().await;
    let root = w.folder("discs");
    let disc = root.join("Film (1999)/BDMV");
    big(&disc.join("index.bdmv"), 100);
    big(&disc.join("STREAM/00001.m2ts"), MB6);
    // One playlist with one piece of ten and a half minutes.
    let mut list = b"MPLS0200".to_vec();
    list.extend(20u32.to_be_bytes());
    list.extend([0; 14]);
    list.extend([0, 1, 0, 0, 0, 20]);
    list.extend(b"00001M2TS\0\0\0");
    list.extend(0u32.to_be_bytes());
    list.extend((45_000u32 * 630).to_be_bytes());
    std::fs::create_dir_all(disc.join("PLAYLIST")).unwrap();
    std::fs::write(disc.join("PLAYLIST/00800.mpls"), list).unwrap();
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let length = "SELECT runtime_ms FROM items WHERE kind = 'movie'";
    assert_eq!(w.rows(length).await, vec![vec!["630000"]]);
    // As a server of before has it: a length from elsewhere, and a disc that was never asked.
    w.exec("UPDATE items SET runtime_ms = 38100000, extra = json_remove(extra, '$.discLength')".into()).await;
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows(length).await, vec![vec!["630000"]]);
}

#[tokio::test]
async fn a_read_only_library_is_scanned_and_nothing_is_written_beside_its_media() {
    // LIB-001: read-only does not skip the scan (only a rig, which is the WittyRigs module's, is skipped): what the
    // scan finds is kept, and no file is written into the library's folders.
    let w = world().await;
    let root = w.folder("locked");
    big(&root.join("Film (1999).mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    w.library.set_switch(id, "readOnly", true).await.unwrap();
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT title FROM items WHERE kind = 'movie'").await, vec![vec!["Film"]]);
    let files: Vec<String> =
        std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(files, vec!["Film (1999).mkv"], "nothing was written beside the media");
}

#[tokio::test]
async fn a_disc_in_a_shows_library_is_one_disc_with_its_menus_and_no_episodes() {
    // LIB-100: a series on DVD is a disc, not episodes.
    let w = world().await;
    let root = w.folder("series");
    big(&root.join("Harbour Nights S01/VIDEO_TS/VIDEO_TS.IFO"), 2000);
    big(&root.join("Harbour Nights S01/VIDEO_TS/VTS_01_1.VOB"), MB6);
    big(&root.join("Harbour Nights/Season 1/Harbour Nights S01E01.mkv"), MB6);
    let id = w.add(LibraryKind::Shows, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let discs = w.rows("SELECT kind, json_extract(extra, '$.disc.format') FROM items WHERE json_extract(extra, '$.disc.format') IS NOT NULL").await;
    assert_eq!(discs.len(), 1, "{discs:?}");
    assert_eq!(discs[0][1], "dvd-folder");
    assert_ne!(discs[0][0], "episode", "the disc is not an episode");
    let episodes = w.rows("SELECT count(*) FROM items WHERE kind = 'episode'").await;
    assert_eq!(episodes, vec![vec!["1"]], "only the loose file is an episode");
}

#[tokio::test]
async fn videos_copied_from_a_disc_take_the_discs_remote() {
    // LIB-023: a VOB or M2TS copied out of a disc's folders, or a rip named for its disc, keeps the disc's kind so
    // players give it that disc's remote. A VIDEO_TS or BDMV folder that isn't a whole disc is no disc (LIB-021).
    let w = world().await;
    let root = w.folder("copies");
    big(&root.join("Film (1999)/VTS_01_1.VOB"), MB6);
    big(&root.join("Other (2004)/00001.m2ts"), MB6);
    big(&root.join("Third (2008) BluRay.mkv"), MB6);
    big(&root.join("Plain (2010).mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let mut rows = w.rows("SELECT title, coalesce(json_extract(extra, '$.discSource'), '-') FROM items").await;
    rows.sort();
    assert_eq!(
        rows,
        vec![vec!["Film", "dvd"], vec!["Other", "bluray"], vec!["Plain", "-"], vec!["Third", "bluray"]],
        "{rows:?}"
    );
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
    assert!(st.result.unwrap().contains("canceled"));
    assert!(w.rows("SELECT * FROM library_scans").await.is_empty(), "a canceled scan is over");
}

#[tokio::test]
async fn a_scan_waits_for_people_being_served_but_not_for_ever() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("Film (2000).mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let a = Arc::clone(&asked);
    let s = w.scanner(ScanConfig {
        busy: Arc::new(move || {
            a.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            true
        }),
        busy_wait: Duration::from_millis(10),
        busy_max: Duration::from_millis(100),
        ..ScanConfig::default()
    });
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT count(*) FROM items").await, vec![vec!["1"]], "it went through in the end");
    assert!(asked.load(std::sync::atomic::Ordering::SeqCst) >= 10, "it looked again and again while they were served");
}

#[tokio::test]
async fn a_paused_scan_lets_another_library_have_its_turn() {
    let w = world().await;
    let (one, two) = (w.folder("one"), w.folder("two"));
    for i in 0..5 {
        big(&one.join(format!("First {i} (2000).mkv")), MB6);
    }
    big(&two.join("Second (2001).mkv"), MB6);
    let first = w.add(LibraryKind::Movies, &[&one]).await;
    let second = w.add(LibraryKind::Movies, &[&two]).await;
    let busy = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let b = Arc::clone(&busy);
    let s = w.scanner(ScanConfig {
        busy: Arc::new(move || b.load(std::sync::atomic::Ordering::SeqCst)),
        busy_wait: Duration::from_millis(10),
        busy_max: Duration::from_secs(60),
        ..ScanConfig::default()
    });
    assert_eq!(s.start(first, ScanMode::Changes).await.unwrap(), Started::Started);
    assert!(s.pause(first));
    busy.store(false, std::sync::atomic::Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(s.status(first).state, State::Paused);
    // The paused scan gave up its turn, so the other library is scanned meanwhile.
    scan(&s, second, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT title FROM items").await, vec![vec!["Second"]]);
    assert_eq!(s.status(first).state, State::Paused);
    assert!(s.cancel(first));
    wait(&s, first).await;
}

#[tokio::test]
async fn sound_formats_are_filled_for_old_titles_two_hundred_to_a_scan() {
    let w = world().await;
    let root = w.folder("films");
    for i in 0..205 {
        big(&root.join(format!("Film {i:03} (2000).mkv")), MB6);
    }
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    // As if scanned before sound formats were kept: probed, with no format.
    let probe =
        r#"{"container":"matroska,webm","streams":[{"index":1,"kind":"audio","codec":"ac3","audio":{"channels":6}}]}"#;
    w.exec(format!("UPDATE media_files SET probe = '{probe}'")).await;
    w.exec("UPDATE items SET extra = json_set(extra, '$.container', 'matroska')".into()).await;
    scan(&s, id, ScanMode::Changes).await;
    let filled = w.rows("SELECT count(*) FROM items WHERE json_extract(extra, '$.audioFormat') = 'AC-3 5.1'").await;
    assert_eq!(filled, vec![vec!["200"]], "no more than two hundred in one scan");
    scan(&s, id, ScanMode::Changes).await;
    let filled = w.rows("SELECT count(*) FROM items WHERE json_extract(extra, '$.audioFormat') = 'AC-3 5.1'").await;
    assert_eq!(filled, vec![vec!["205"]], "the rest wait for the next scan");
}

#[tokio::test]
async fn one_library_is_scanned_at_a_time_and_the_next_waits_its_turn() {
    let w = world().await;
    let (one, two) = (w.folder("one"), w.folder("two"));
    big(&one.join("First (2000).mkv"), MB6);
    big(&two.join("Second (2001).mkv"), MB6);
    let first = w.add(LibraryKind::Movies, &[&one]).await;
    let second = w.add(LibraryKind::Movies, &[&two]).await;
    let busy = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let b = Arc::clone(&busy);
    let s = w.scanner(ScanConfig {
        busy: Arc::new(move || b.load(std::sync::atomic::Ordering::SeqCst)),
        busy_wait: Duration::from_millis(10),
        busy_max: Duration::from_secs(60),
        ..ScanConfig::default()
    });
    assert_eq!(s.start(first, ScanMode::Changes).await.unwrap(), Started::Started);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(s.start(second, ScanMode::Changes).await.unwrap(), Started::Started);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(s.status(second).state, State::Queued, "the second waits for the first");
    busy.store(false, std::sync::atomic::Ordering::SeqCst);
    wait(&s, first).await;
    wait(&s, second).await;
    assert_eq!(w.rows("SELECT count(*) FROM items").await, vec![vec!["2"]]);
}

/// Made-up sound at the rate the listener uses: notes that change twice a second, or noise.
fn tone(seed: u64, sec: f64, notes: bool) -> Vec<i16> {
    let rate = 5512usize;
    let mut state = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut freqs = [0.0f64; 4];
    (0..(sec * rate as f64) as usize)
        .map(|i| {
            if notes && i % (rate / 2) == 0 {
                for f in &mut freqs {
                    *f = 300.0 * 2f64.powf(next() * 2.7);
                }
            }
            let t = i as f64 / rate as f64;
            let v = if notes {
                freqs.iter().enumerate().map(|(k, f)| (2.0 * std::f64::consts::PI * f * t).sin() / (k + 1) as f64).sum()
            } else {
                (next() * 2.0 - 1.0) * 0.5
            };
            (v * 6000.0).clamp(-32768.0, 32767.0) as i16
        })
        .collect()
}

#[cfg(unix)]
#[tokio::test]
async fn episodes_of_a_season_are_listened_to_and_what_they_share_is_kept_once() {
    let w = world().await;
    let root = w.folder("shows");
    let id = w.add(LibraryKind::Shows, &[&root]).await;
    // A fake FFmpeg that "decodes" two episodes into sound made here: both open with the same theme.
    let bin = w.folder("bin");
    let bytes = |parts: Vec<Vec<i16>>| -> Vec<u8> { parts.into_iter().flatten().flat_map(i16::to_le_bytes).collect() };
    let theme = tone(1, 30.0, true);
    std::fs::write(bin.join("a.pcm"), bytes(vec![tone(10, 8.0, false), theme.clone(), tone(11, 20.0, false)])).unwrap();
    std::fs::write(bin.join("b.pcm"), bytes(vec![tone(20, 14.0, false), theme, tone(21, 10.0, false)])).unwrap();
    let script = bin.join("ffmpeg");
    wms_media::proc::write_program(
        &script,
        &format!(
            "#!/bin/sh\nfor a in \"$@\"; do case \"$a\" in\n*/a.mkv) cat {d}/a.pcm; exit 0;;\n*/b.mkv) cat {d}/b.pcm; exit 0;;\nesac; done\nexit 1\n",
            d = bin.display()
        ),
    )
    .unwrap();
    let sql = format!(
        "INSERT INTO items (id, library_id, parent_id, kind, key, title, sort_title, number, added_at, updated_at) VALUES
           (100, {id}, NULL, 'show', 'show', 'A Show', 'a show', NULL, 1, 1),
           (101, {id}, 100, 'season', 'season1', 'Season 1', 'season 1', 1, 1, 1),
           (102, {id}, 101, 'episode', 'e1', 'One', 'one', 1, 1, 1),
           (103, {id}, 101, 'episode', 'e2', 'Two', 'two', 2, 1, 1);
         INSERT INTO media_files (item_id, part, path, size, modified) VALUES
           (102, 0, '{r}/a.mkv', 1, 1), (103, 0, '{r}/b.mkv', 1, 1);",
        r = root.display()
    );
    w.exec(sql).await;
    let lib = w.library.clone();
    assert_eq!(lib.shows_to_listen(id).await.unwrap(), vec![100]);
    assert_eq!(lib.listenable(100, None).await.unwrap(), (2, 1));
    let run = wms_library::Listening { stop: Arc::new(|| false), busy: Arc::new(|| false) };
    let heard = lib.find_intros(100, None, script, &run, &|| {}).await.unwrap();
    assert_eq!((heard.episodes, heard.intros), (2, 2));
    let rows = w.rows("SELECT item_id, kind, source, start_ms / 1000 FROM markers ORDER BY item_id").await;
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!((rows[0][1].as_str(), rows[0][2].as_str()), ("intro", "detected"));
    let (a, b): (i64, i64) = (rows[0][3].parse().unwrap(), rows[1][3].parse().unwrap());
    assert!((a - 8).abs() <= 2 && (b - 14).abs() <= 2, "the theme starts at 8 s and 14 s: {rows:?}");
    // Every episode counts as listened to, so a scan does not listen again.
    assert!(lib.shows_to_listen(id).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_rule_makes_a_bonus_feature_only_where_the_film_is_alone_in_its_folder() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("One (2001)/One (2001).mkv"), MB6);
    big(&root.join("One (2001)/bonus-reel.mkv"), MB6);
    big(&root.join("Two (2002)/Two (2002).mkv"), MB6);
    big(&root.join("Two (2002)/Two Again (2003).mkv"), MB6);
    big(&root.join("Two (2002)/bonus-cut.mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    w.exec(format!(
        "INSERT INTO library_rules (library_id, position, pattern, lookup, tags, extra, enabled)
         VALUES ({id}, 0, 'bonus-*', 'none', '[]', 'featurette', 1)"
    ))
    .await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let extras = w.rows("SELECT json_extract(extra, '$.extraType'), (SELECT title FROM items p WHERE p.id = items.parent_id) FROM items WHERE kind = 'extra'").await;
    assert_eq!(extras, vec![vec!["featurette", "One"]], "the one beside a lone film is its bonus feature");
    let films = w.rows("SELECT count(*) FROM items WHERE kind = 'movie'").await;
    assert_eq!(films, vec![vec!["4"]], "beside two films it stays a film of its own");
}

#[tokio::test]
async fn songs_are_tied_to_their_music_videos_and_what_a_person_decides_stays() {
    let w = world().await;
    let (songs, videos) = (w.folder("songs"), w.folder("videos"));
    let (m, v) = (w.add(LibraryKind::Music, &[&songs]).await, w.add(LibraryKind::MusicVideos, &[&videos]).await);
    let item = |library: i64, id: i64, kind: &str, title: &str, artist: &str, extra: &str| {
        format!(
            "INSERT INTO items (id, library_id, kind, key, title, sort_title, artist, studios, extra, runtime_ms, added_at, updated_at)
             VALUES ({id}, {library}, '{kind}', 'k{id}', '{title}', '{title}', '{artist}', '[\"{artist}\"]', '{extra}', 200000, 1, 1);"
        )
    };
    w.exec(
        [
            item(m, 1, "track", "Harbour Lights", "The Foxes", r#"{"isrc":"GBAAA2412345"}"#),
            item(m, 2, "track", "Quiet Rooms", "The Foxes", "{}"),
            item(v, 3, "video", "Harbour Lights (Official Video)", "The Foxes", r#"{"isrc":"GBAAA2412345"}"#),
            item(v, 4, "video", "Quiet Rooms", "The Foxes", "{}"),
        ]
        .join("\n"),
    )
    .await;

    // The same ISRC is sure; the same artist and title, with one song that fits, is sure too.
    let first = w.library.rematch_music().await.unwrap();
    assert_eq!((first.tied, first.suggested), (2, 0));
    let link = w.library.music_link(1, 3).await.unwrap().unwrap();
    assert_eq!((link.state.as_str(), link.how.as_str(), link.by.as_str()), ("tied", "isrc", ""));
    assert_eq!(w.library.music_link(2, 4).await.unwrap().unwrap().how, "name");
    assert_eq!(w.library.music_links_of(3, true).await.unwrap().len(), 1);

    // A person parts a pair: no round ties it again, and nothing else of theirs is touched.
    w.library.untie_music(1, 3, "owner").await.unwrap();
    let again = w.library.rematch_music().await.unwrap();
    assert_eq!((again.tied, again.suggested), (1, 0));
    assert_eq!(w.rows("SELECT state FROM music_links WHERE song_id = 1 AND video_id = 3").await, vec![vec!["untied"]]);
    assert!(w.library.music_links_of(3, true).await.unwrap().is_empty());

    // Tying by hand keeps the offset, within ten minutes either way, and a video has one song.
    w.library.tie_music(1, 3, Some(4_500), false, "owner").await.unwrap();
    let hand = w.library.music_link(1, 3).await.unwrap().unwrap();
    assert_eq!((hand.state.as_str(), hand.sync_ms, hand.by.as_str()), ("tied", Some(4_500), "owner"));
    assert!(w.library.tie_music(1, 3, Some(11 * 60 * 1000), false, "owner").await.is_err());
    w.library.tie_music(2, 3, None, true, "owner").await.unwrap();
    assert_eq!(w.rows("SELECT state FROM music_links WHERE song_id = 1 AND video_id = 3").await, vec![vec!["untied"]]);
    w.library.rematch_music().await.unwrap();
    assert_eq!(w.library.music_link(2, 3).await.unwrap().unwrap().state, "tied", "a round leaves a hand-made tie");

    // Only a song and a video can be tied, and what to choose from is the other side.
    assert!(w.library.tie_music(1, 2, None, true, "owner").await.is_err());
    assert_eq!(w.library.music_candidates(1, "harbour", 10).await.unwrap(), vec![3]);
    assert_eq!(w.library.music_candidates(4, "quiet", 10).await.unwrap(), vec![2]);
    assert!(w.library.is_music_library(m).await.unwrap());
}

struct Hangs;

impl ScanModules for Hangs {
    fn scan_module<'a>(&'a self, kind: &'a str) -> Boxed<'a, Result<Option<ModuleInfo>, String>> {
        let module = (kind == "games").then(|| ModuleInfo {
            id: "play".into(),
            name: "The play module".into(),
            on: true,
            ..ModuleInfo::default()
        });
        Box::pin(async move { Ok(module) })
    }
    fn identify<'a>(
        &'a self,
        _module: &'a str,
        _library: i64,
        _folder: &'a str,
        _files: Vec<ModuleFile>,
        _done: bool,
        _heard: &'a dyn ScanNotes,
    ) -> Boxed<'a, Result<Vec<ModuleItem>, String>> {
        Box::pin(std::future::pending())
    }
}

/// A module that says every file it is shown is a rom, and one more that is nowhere in the library.
struct Plays(Mutex<Vec<ModuleFile>>, bool);

impl ScanModules for Plays {
    fn scan_module<'a>(&'a self, kind: &'a str) -> Boxed<'a, Result<Option<ModuleInfo>, String>> {
        let module = (kind == "games").then(|| ModuleInfo {
            id: "play".into(),
            name: "The play module".into(),
            on: self.1,
            ..ModuleInfo::default()
        });
        Box::pin(async move { Ok(module) })
    }
    fn identify<'a>(
        &'a self,
        _module: &'a str,
        _library: i64,
        _folder: &'a str,
        files: Vec<ModuleFile>,
        done: bool,
        _heard: &'a dyn ScanNotes,
    ) -> Boxed<'a, Result<Vec<ModuleItem>, String>> {
        let seen = {
            let mut held = self.0.lock().unwrap();
            held.extend(files);
            if done { held.clone() } else { Vec::new() }
        };
        Box::pin(async move {
            let mut items: Vec<ModuleItem> = seen
                .iter()
                .map(|f| ModuleItem {
                    kind: "rom".into(),
                    title: f.path.file_stem().unwrap().to_string_lossy().into_owned(),
                    files: vec![f.path.clone()],
                    size: f.size,
                    mtime: f.mtime,
                    container: "ROM".into(),
                    ..ModuleItem::default()
                })
                .collect();
            if done {
                items.push(ModuleItem {
                    kind: "rom".into(),
                    title: "Elsewhere".into(),
                    files: vec![PathBuf::from("/nowhere/else.rom")],
                    ..ModuleItem::default()
                });
            }
            Ok(items)
        })
    }
}

#[tokio::test]
async fn a_library_a_module_scans_is_kept_as_the_module_says_and_only_inside_its_folders() {
    // LIB-001: the server walks, the module says what the files are; nothing off the library is believed, and a
    // module that is off leaves the items as they were.
    let w = world().await;
    let games = w.folder("games");
    big(&games.join("Harbour Run.rom"), 100);
    let id = w.add(LibraryKind::Games, &[&games]).await;
    let s =
        w.scanner(ScanConfig { modules: Some(Arc::new(Plays(Mutex::new(Vec::new()), true))), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    let rows = w.rows("SELECT title, json_extract(extra, '$.moduleKind'), identified_by FROM items").await;
    assert_eq!(rows, vec![vec!["Harbour Run", "rom", "play"]], "{rows:?}");

    let off = w
        .scanner(ScanConfig { modules: Some(Arc::new(Plays(Mutex::new(Vec::new()), false))), ..ScanConfig::default() });
    let started = off.start(id, ScanMode::Full).await.unwrap();
    assert_eq!(started, Started::ModuleOff { id: "play".into(), name: "The play module".into() });
    assert!(!off.running(id));
    assert_eq!(w.rows("SELECT count(*) FROM items WHERE missing = 0").await, vec![vec!["1"]], "kept as they are");
}

/// A games module that says every file it is shown is a game. It can be on, off, or not installed at all.
struct Games(Mutex<Option<bool>>, Mutex<Vec<ModuleFile>>);

impl Games {
    fn on() -> Arc<Games> {
        Arc::new(Games(Mutex::new(Some(true)), Mutex::default()))
    }

    /// On, off (`Some(false)`), or removed (`None`).
    fn set(&self, there: Option<bool>) {
        *self.0.lock().unwrap() = there;
    }
}

impl ScanModules for Games {
    fn scan_module<'a>(&'a self, kind: &'a str) -> Boxed<'a, Result<Option<ModuleInfo>, String>> {
        let there = self.0.lock().unwrap().filter(|_| kind == "games");
        let module = there.map(|on| ModuleInfo {
            id: "play".into(),
            name: "The play module".into(),
            on,
            ..ModuleInfo::default()
        });
        Box::pin(async move { Ok(module) })
    }
    fn identify<'a>(
        &'a self,
        _module: &'a str,
        _library: i64,
        _folder: &'a str,
        files: Vec<ModuleFile>,
        done: bool,
        _heard: &'a dyn ScanNotes,
    ) -> Boxed<'a, Result<Vec<ModuleItem>, String>> {
        let seen = {
            let mut held = self.1.lock().unwrap();
            held.extend(files);
            if done { std::mem::take(&mut *held) } else { Vec::new() }
        };
        let items = seen
            .into_iter()
            .map(|f| ModuleItem {
                kind: "game".into(),
                title: f.path.file_stem().unwrap().to_string_lossy().into_owned(),
                files: vec![f.path],
                size: f.size,
                mtime: f.mtime,
                ..ModuleItem::default()
            })
            .collect();
        Box::pin(async move { Ok(items) })
    }
}

/// Someone with these limits, signed in.
async fn profile(w: &World, name: &str, limits: Limits) -> wms_core::Viewer {
    let made = w.core.create_account(&w.admin, name, Role::Kids, None, None).await.unwrap();
    w.core.set_limits(&w.admin, made.id, limits).await.unwrap();
    let signed = w.core.sign_in(name, None, None, "test".into(), HERE).await.unwrap();
    w.core.viewer(&signed.token).await.unwrap().unwrap()
}

/// The titles a person is listed, and those a search for `words` finds them.
async fn listed(w: &World, viewer: &wms_core::Viewer, words: &str) -> (Vec<String>, Vec<String>) {
    let titles = |page: wms_library::Page| page.items.into_iter().map(|i| i.title).collect::<Vec<_>>();
    let all = w.library.items(viewer, Query::default()).await.unwrap();
    assert_eq!(all.total as usize, all.items.len());
    let found = w.library.items(viewer, Query { search: Some(words.into()), ..Query::default() }).await.unwrap();
    (titles(all), titles(found))
}

#[tokio::test]
async fn a_profile_with_games_off_is_never_shown_a_game_a_module_scanned() {
    let w = world().await;
    let games = w.folder("games");
    big(&games.join("Harbour Run.rom"), 100);
    let id = w.add(LibraryKind::Games, &[&games]).await;
    let s = w.scanner(ScanConfig { modules: Some(Games::on()), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    let game = vec!["Harbour Run".to_owned()];
    assert_eq!(listed(&w, &w.admin, "harbour").await, (game.clone(), game));
    let item: i64 = w.rows("SELECT id FROM items").await[0][0].parse().unwrap();

    let off = Limits { off: BTreeSet::from([Feature::Games]), ..Limits::default() };
    let no_games = profile(&w, "No Games", off).await;
    assert_eq!(listed(&w, &no_games, "harbour").await, (vec![], vec![]), "games are off for this profile");
    assert!(matches!(w.library.item(&no_games, item).await, Err(wms_library::Error::NotFound)));
}

#[tokio::test]
async fn games_stay_hidden_and_age_limited_while_their_module_is_on_off_and_removed() {
    let w = world().await;
    let (games, films) = (w.folder("games"), w.folder("films"));
    for name in ["Harbour Run.rom", "Kite Club.rom", "Paper Boat.rom"] {
        big(&games.join(name), 100);
    }
    big(&films.join("Quiet Pier (1987).mkv"), MB6);
    let id = w.add(LibraryKind::Games, &[&games]).await;
    let film_library = w.add(LibraryKind::Movies, &[&films]).await;
    let module = Games::on();
    let s = w.scanner(ScanConfig { modules: Some(module.clone()), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    scan(&s, film_library, ScanMode::Changes).await;
    // One game for small children, one for adults, one with no rating; and a film for adults.
    w.exec(
        "UPDATE items SET min_age = 3 WHERE title = 'Harbour Run';
         UPDATE items SET min_age = 18 WHERE title = 'Kite Club';
         UPDATE items SET min_age = 18 WHERE title = 'Quiet Pier';"
            .into(),
    )
    .await;
    let ids = w.rows("SELECT id FROM items ORDER BY title").await;
    let ids: Vec<i64> = ids.iter().map(|r| r[0].parse().unwrap()).collect();
    let of = |module: Option<&str>, word: Option<&str>| Query {
        module: module.map(Into::into),
        module_kind: word.map(Into::into),
        ..Query::default()
    };
    let by_module = w.library.items(&w.admin, of(Some("play"), None)).await.unwrap();
    assert_eq!(
        by_module.items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(),
        ["Harbour Run", "Kite Club", "Paper Boat"]
    );
    let first = &by_module.items[0];
    assert_eq!(
        (first.kind, first.module.as_deref(), first.module_kind.as_deref()),
        (ItemKind::Video, Some("play"), Some("game"))
    );
    assert_eq!(w.library.items(&w.admin, of(None, Some("game"))).await.unwrap().total, 3);
    assert_eq!(w.library.items(&w.admin, of(Some("other"), None)).await.unwrap().total, 0);
    assert_eq!(w.library.items(&w.admin, of(None, Some("rom"))).await.unwrap().total, 0);
    let film = w.library.item(&w.admin, ids[3]).await.unwrap();
    assert_eq!((film.module, film.module_kind), (None, None), "the server's own");

    let age = |age, unrated| Some(AgeLimit { age, unrated });
    let no_games = profile(&w, "No Games", Limits { off: BTreeSet::from([Feature::Games]), ..Limits::default() }).await;
    // The limit for games is its own: films have none here.
    let young = Limits { kinds: KindAges { game: age(7, false), ..KindAges::default() }, ..Limits::default() };
    let young = profile(&w, "Young", young).await;
    let lenient = Limits { kinds: KindAges { game: age(7, true), ..KindAges::default() }, ..Limits::default() };
    let lenient = profile(&w, "Lenient", lenient).await;
    // No limit for games of their own: the limit for everything is theirs too.
    let plain = profile(&w, "Plain", Limits { ages: age(7, false), ..Limits::default() }).await;

    let people = People { no_games, young, lenient, plain, ids };
    people.check(&w, "the module is on").await;

    module.set(Some(false));
    assert!(matches!(s.start(id, ScanMode::Full).await.unwrap(), Started::ModuleOff { .. }));
    people.check(&w, "the module is off").await;

    module.set(None);
    scan(&s, id, ScanMode::Full).await;
    assert!(s.status(id).problems[0].message.starts_with("No installed module scans games libraries"));
    assert!(
        s.status(id).problems[0].message.contains("scanned this one before"),
        "it names the module that is missing"
    );
    assert_eq!(w.rows("SELECT count(*) FROM items WHERE missing = 0").await, vec![vec!["4"]], "kept as they are");
    people.check(&w, "the module is removed").await;

    // A games library holds games, whoever named its items or whatever they are called.
    w.exec("UPDATE items SET identified_by = NULL, extra = '{}' WHERE title = 'Harbour Run'".into()).await;
    people.check(&w, "an item no module has").await;
}

/// People with limits on games, and the titles there are: three games and a film, in the order of their names.
struct People {
    no_games: wms_core::Viewer,
    young: wms_core::Viewer,
    lenient: wms_core::Viewer,
    plain: wms_core::Viewer,
    ids: Vec<i64>,
}

impl People {
    /// The titles a person is listed, which are the ones they get by asking for each.
    async fn seen(&self, w: &World, viewer: &wms_core::Viewer, state: &str) -> Vec<String> {
        let (all, _) = listed(w, viewer, "run").await;
        let mut by_id = Vec::new();
        for id in &self.ids {
            if let Ok(item) = w.library.item(viewer, *id).await {
                by_id.push(item.title);
            }
        }
        assert_eq!(all, by_id, "{state}: a list and asking by id agree");
        all
    }

    /// Each sees what their limits allow, and no more.
    async fn check(&self, w: &World, state: &str) {
        assert_eq!(self.seen(w, &w.admin, state).await.len(), 4, "{state}");
        assert_eq!(self.seen(w, &self.no_games, state).await, ["Quiet Pier"], "{state}: games are off");
        let young = self.seen(w, &self.young, state).await;
        assert_eq!(young, ["Harbour Run", "Quiet Pier"], "{state}: games up to 7, rated only");
        let lenient = self.seen(w, &self.lenient, state).await;
        assert_eq!(lenient, ["Harbour Run", "Paper Boat", "Quiet Pier"], "{state}: games up to 7, and unrated ones");
        assert_eq!(self.seen(w, &self.plain, state).await, ["Harbour Run"], "{state}: everything up to 7, rated only");
        let none: Vec<String> = Vec::new();
        assert_eq!(listed(w, &self.no_games, "harbour").await.1, none, "{state}: a search finds no game");
        assert_eq!(listed(w, &self.young, "kite").await.1, none, "{state}: a search finds no game too old");
    }
}

/// A module that takes the files of one ending in film libraries, each as an item it calls by its word.
struct Calls(&'static str, &'static str, Mutex<Vec<ModuleFile>>);

impl ScanModules for Calls {
    fn scan_module<'a>(&'a self, _kind: &'a str) -> Boxed<'a, Result<Option<ModuleInfo>, String>> {
        Box::pin(async { Ok(None) })
    }
    fn claimers<'a>(&'a self, kind: &'a str) -> Boxed<'a, Result<Vec<wms_library::Claimer>, String>> {
        let module = ModuleInfo { id: "taker".into(), name: "The taker".into(), on: true, ..ModuleInfo::default() };
        let found = (kind == "movies").then(|| wms_library::Claimer { module, endings: vec![self.0.into()] });
        Box::pin(async move { Ok(found.into_iter().collect()) })
    }
    fn identify<'a>(
        &'a self,
        _module: &'a str,
        _library: i64,
        _folder: &'a str,
        files: Vec<ModuleFile>,
        done: bool,
        _heard: &'a dyn ScanNotes,
    ) -> Boxed<'a, Result<Vec<ModuleItem>, String>> {
        let seen = {
            let mut held = self.2.lock().unwrap();
            held.extend(files);
            if done { std::mem::take(&mut *held) } else { Vec::new() }
        };
        let items = seen
            .into_iter()
            .map(|f| ModuleItem {
                kind: self.1.into(),
                files: vec![f.path],
                size: f.size,
                mtime: f.mtime,
                ..ModuleItem::default()
            })
            .collect();
        Box::pin(async move { Ok(items) })
    }
}

#[tokio::test]
async fn a_game_a_module_takes_among_films_is_a_game_to_the_limits() {
    let w = world().await;
    let films = w.folder("films");
    big(&films.join("Quiet Pier (1987).mkv"), MB6);
    big(&films.join("Harbour Run.rom"), 100);
    let id = w.add(LibraryKind::Movies, &[&films]).await;
    let module = Arc::new(Calls("rom", "game", Mutex::default()));
    let s = w.scanner(ScanConfig { modules: Some(module), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    let both = vec!["Harbour Run".to_owned(), "Quiet Pier".to_owned()];
    assert_eq!(listed(&w, &w.admin, "harbour").await.0, both);
    let game = w.library.items(&w.admin, Query { module_kind: Some("game".into()), ..Query::default() }).await.unwrap();
    let game = &game.items[0];
    assert_eq!(
        (game.kind, game.module.as_deref(), game.module_kind.as_deref()),
        (ItemKind::Movie, Some("taker"), Some("game"))
    );

    let off = Limits { off: BTreeSet::from([Feature::Games]), ..Limits::default() };
    let no_games = profile(&w, "No Games", off).await;
    assert_eq!(listed(&w, &no_games, "harbour").await, (vec!["Quiet Pier".to_owned()], vec![]));
    assert!(matches!(w.library.item(&no_games, game.id).await, Err(wms_library::Error::NotFound)));
    let limit = KindAges { game: Some(AgeLimit { age: 18, unrated: false }), ..KindAges::default() };
    let rated_only = profile(&w, "Rated Only", Limits { kinds: limit, ..Limits::default() }).await;
    assert_eq!(listed(&w, &rated_only, "harbour").await.0, ["Quiet Pier"], "a game with no rating, as any title");
}

#[tokio::test]
async fn a_disc_image_a_module_takes_is_a_disc_of_the_kind_its_word_names() {
    let w = world().await;
    let films = w.folder("films");
    big(&films.join("Night Songs (1999).img"), 2352 * 4);
    let id = w.add(LibraryKind::Movies, &[&films]).await;
    let module = Arc::new(Calls("img", "cd", Mutex::default()));
    let s = w.scanner(ScanConfig { modules: Some(module), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    assert!(s.status(id).problems.is_empty(), "{:?}", s.status(id).problems);
    let found = w.library.items(&w.admin, Query::default()).await.unwrap().items;
    assert_eq!(found.len(), 1, "{found:?}");
    let disc = &found[0];
    assert_eq!(
        (disc.title.as_str(), disc.year, disc.kind),
        ("Night Songs", Some(1999), ItemKind::Track),
        "a CD is music, never a film to look up"
    );
    assert_eq!((disc.module.as_deref(), disc.module_kind.as_deref()), (Some("taker"), Some("cd")));
    let from = w.library.item_source(disc.id).await.unwrap();
    assert_eq!((from.source, from.disc_kind.as_deref()), ("disc-image", Some("cd")));
    assert_eq!(
        w.rows("SELECT json_extract(extra, '$.disc.format'), json_extract(extra, '$.disc.source') FROM items").await,
        vec![vec!["cd", "image"]],
        "as the server's own scan writes a disc"
    );
}

/// The module that plays discs is told of each the server found itself, by the word a module would give it, whether it
/// is a folder or an image. An audio CD is not one of them.
#[tokio::test]
async fn the_servers_own_discs_are_told_by_their_whole_word() {
    let w = world().await;
    let films = w.folder("films");
    let id = w.add(LibraryKind::Discs, &[&films]).await;
    let one = async |n: i64, format: &str, how: &str| {
        let extra = serde_json::json!({"disc": {"format": format, "source": how}});
        w.exec(format!(
            "INSERT INTO items (id, library_id, kind, key, title, sort_title, extra, added_at, updated_at)
             VALUES ({n}, {id}, 'movie', 'd{n}', 'D', 'd', '{extra}', 1, 1)"
        ))
        .await;
        let path = films.join(format!("{n}")).to_string_lossy().into_owned();
        w.exec(format!(
            "INSERT INTO media_files (item_id, part, path, size, modified) VALUES ({n}, 0, '{path}', 1, 1)"
        ))
        .await;
    };
    for (n, format, how) in
        [(901, "dvd", "image"), (902, "bluray", "image"), (903, "dvd-folder", "folder"), (904, "cd", "image")]
    {
        one(n, format, how).await;
    }
    let (kind, found) = w.library.own_discs(id, vec![901, 902, 903, 904]).await.unwrap();
    assert_eq!(kind, "discs");
    let words: Vec<_> = found.iter().map(|(n, word, _)| (*n, word.as_str())).collect();
    assert_eq!(words, [(901, "dvd-iso"), (902, "bluray-iso"), (903, "dvd-folder")]);
}

/// A module turned off after the scan was asked for: on the first time it is looked for, off after.
struct Quits(std::sync::atomic::AtomicBool);

impl ScanModules for Quits {
    fn scan_module<'a>(&'a self, _kind: &'a str) -> Boxed<'a, Result<Option<ModuleInfo>, String>> {
        let on = !self.0.swap(true, std::sync::atomic::Ordering::SeqCst);
        let module = ModuleInfo { id: "play".into(), name: "The play module".into(), on, ..ModuleInfo::default() };
        Box::pin(async move { Ok(Some(module)) })
    }
    fn identify<'a>(
        &'a self,
        _module: &'a str,
        _library: i64,
        _folder: &'a str,
        _files: Vec<ModuleFile>,
        _done: bool,
        _heard: &'a dyn ScanNotes,
    ) -> Boxed<'a, Result<Vec<ModuleItem>, String>> {
        Box::pin(async { Err("it is off".into()) })
    }
}

#[tokio::test]
async fn a_module_turned_off_while_its_scan_waited_leaves_the_items_and_says_so() {
    let w = world().await;
    let games = w.folder("games");
    big(&games.join("Harbour Run.rom"), 100);
    let id = w.add(LibraryKind::Games, &[&games]).await;
    let on = Plays(Mutex::new(Vec::new()), true);
    scan(&w.scanner(ScanConfig { modules: Some(Arc::new(on)), ..ScanConfig::default() }), id, ScanMode::Changes).await;
    let s = w.scanner(ScanConfig { modules: Some(Arc::new(Quits(false.into()))), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Full).await;
    assert_eq!(w.rows("SELECT count(*) FROM items WHERE missing = 0").await, vec![vec!["1"]], "kept as they are");
    assert!(s.status(id).problems.iter().any(|p| p.message.contains("isn't installed or is turned off")));
}

#[tokio::test]
async fn a_kind_the_server_walks_itself_is_never_handed_to_a_module() {
    let w = world().await;
    let films = w.folder("films");
    big(&films.join("Paper Lantern (2011).mkv"), 6 << 20);
    let id = w.add(LibraryKind::Movies, &[&films]).await;
    // A module that says it scans every kind, and is off.
    let s = w.scanner(ScanConfig { modules: Some(Arc::new(Quits(true.into()))), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT title FROM items").await, vec![vec!["Paper Lantern"]]);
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
async fn the_timer_carries_on_cut_short_scans_and_then_scans_every_library_each_time_it_rings() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("A Film (2000).mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    // A restart cut a scan short.
    w.exec(format!("INSERT INTO library_scans (library_id, mode, started_at, queued) VALUES ({id}, 'full', 5, 0)"))
        .await;
    let s = w.scanner(ScanConfig::default());
    let task = s.keep_going(Duration::from_millis(250));
    let ended = |w: &World| *w.rec.finished.lock().unwrap();
    // The cut-short one first, then nothing until the timer rings.
    for _ in 0..100 {
        if ended(&w) >= 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(ended(&w), 1, "the scan a restart cut short was carried on");
    for _ in 0..200 {
        if ended(&w) >= 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    task.abort();
    assert!(ended(&w) >= 3, "every ring of the timer scanned the library again");
    let after = ended(&w);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(ended(&w), after, "an aborted timer scans nothing more");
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
async fn a_games_library_with_no_module_makes_no_items_and_says_which_module_is_missing() {
    let w = world().await;
    let root = w.folder("games");
    big(&root.join("Harbour Run.rom"), 100);
    big(&root.join("Kite Club.mkv"), MB6);
    let id = w.add(LibraryKind::Games, &[&root]).await;
    // With no modules at all, and with modules of which none scans games.
    let none = Games::on();
    none.set(None);
    for cfg in [ScanConfig::default(), ScanConfig { modules: Some(none), ..ScanConfig::default() }] {
        let s = w.scanner(cfg);
        scan(&s, id, ScanMode::Changes).await;
        assert_eq!(w.rows("SELECT count(*) FROM items").await, vec![vec!["0"]], "nothing here is the server's to name");
        let problems = s.status(id).problems;
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].path.is_empty());
        assert!(problems[0].message.starts_with("No installed module scans games libraries"), "{problems:?}");
    }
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
        .stdin(std::process::Stdio::null())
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
    // It is told as what it is: an audio CD, not a film disc.
    let track: i64 = w.rows("SELECT id FROM items WHERE kind = 'track'").await[0][0].parse().unwrap();
    let from = w.library.item_source(track).await.unwrap();
    assert_eq!((from.source, from.disc_kind.as_deref()), ("disc-image", Some("cd")));
    assert!(s.status(id).problems.iter().any(|p| p.path.ends_with("Not A Disc.cue")));
}

// ---------------------------------------------------------------------------------------------- more scan-side rows

async fn tools() -> Option<wms_media::Tools> {
    wms_media::Tools::locate(wms_media::Locate::from_env()).await.ok()
}

/// A silent clip made by FFmpeg; `chapters` is an FFMETADATA body. `None` when FFmpeg can't make it.
fn clip(tools: &wms_media::Tools, out: &Path, seconds: u32, chapters: Option<&str>) -> Option<()> {
    std::fs::create_dir_all(out.parent()?).ok()?;
    let mut cmd = std::process::Command::new(&tools.ffmpeg);
    cmd.stdin(std::process::Stdio::null())
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("testsrc=s=320x240:r=25:d={seconds}"));
    if let Some(body) = chapters {
        let meta = out.with_extension("meta.txt");
        std::fs::write(&meta, body).ok()?;
        cmd.arg("-i").arg(&meta).args(["-map_metadata", "1"]);
    }
    cmd.args(["-an", "-c:v", "mpeg4"]).arg(out);
    cmd.status().ok()?.success().then_some(())
}

#[cfg(unix)]
#[tokio::test]
async fn a_file_that_cannot_be_read_is_skipped_and_the_scan_goes_on() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("Good (2000).mkv"), MB6);
    std::os::unix::fs::symlink(root.join("nowhere.mkv"), root.join("Broken (2001).mkv")).unwrap();
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT title FROM items").await, vec![vec!["Good"]]);
    let r = s.status(id).result;
    assert!(r.is_none_or(|r| !r.contains("stopped")), "the scan was not cut short");
}

#[tokio::test]
async fn a_file_gone_since_it_was_listed_does_not_end_the_scan() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("Stays (2000).mkv"), MB6);
    big(&root.join("Goes (2001).mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let hold = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let h = Arc::clone(&hold);
    let s = w.scanner(ScanConfig {
        busy: Arc::new(move || h.load(std::sync::atomic::Ordering::SeqCst)),
        busy_wait: Duration::from_millis(10),
        ..ScanConfig::default()
    });
    assert_eq!(s.start(id, ScanMode::Changes).await.unwrap(), Started::Started);
    tokio::time::sleep(Duration::from_millis(200)).await; // the folder is listed by now
    std::fs::remove_file(root.join("Goes (2001).mkv")).unwrap();
    hold.store(false, std::sync::atomic::Ordering::SeqCst);
    wait(&s, id).await;
    assert!(s.status(id).result.is_none_or(|r| !r.contains("stopped")));
    scan(&s, id, ScanMode::Changes).await;
    // Whether the listing had it or not, it is not there now, and the one that is stays.
    assert_eq!(w.rows("SELECT title FROM items WHERE missing = 0").await, vec![vec!["Stays"]]);
}

#[tokio::test]
async fn a_file_that_cannot_be_probed_is_still_listed_and_a_slow_one_is_given_up() {
    assert_eq!(ScanConfig::default().probe_timeout, Duration::from_secs(60), "the limit is 60 s");
    let Some(tools) = tools().await else { return };
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("Garbage (2000).mkv"), MB6); // zeros: no reader can make sense of it
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig { tools: Some(tools.clone()), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT title FROM items").await, vec![vec!["Garbage"]]);
    assert!(s.status(id).problems.iter().any(|p| p.message.contains("can't make sense of it")), "{:?}", s.status(id));
    // A limit nothing can meet: the file is still listed, and the problem says it took too long.
    let w2 = world().await;
    let root2 = w2.folder("clips");
    if clip(&tools, &root2.join("Slow (2000).mkv"), 2, None).is_none() {
        return;
    }
    let id2 = w2.add(LibraryKind::Videos, &[&root2]).await;
    let s2 =
        w2.scanner(ScanConfig { tools: Some(tools), probe_timeout: Duration::from_nanos(1), ..ScanConfig::default() });
    scan(&s2, id2, ScanMode::Changes).await;
    assert_eq!(w2.rows("SELECT count(*) FROM items").await, vec![vec!["1"]]);
    assert!(s2.status(id2).problems.iter().any(|p| p.message.contains("too long")), "{:?}", s2.status(id2));
}

#[tokio::test]
async fn an_album_takes_the_cover_in_its_folder() {
    let w = world().await;
    let root = w.folder("music");
    big(&root.join("Ada Lowe/First Light/01 Dawn.mp3"), 4096);
    std::fs::write(root.join("Ada Lowe/First Light/cover.jpg"), b"\xFF\xD8\xFF\xE0 not really a picture").unwrap();
    big(&root.join("Ada Lowe/Bare/01 Nothing.mp3"), 4096);
    let id = w.add(LibraryKind::Music, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let rows = w
        .rows("SELECT a.title, p.role, p.source, p.location FROM items a JOIN item_pictures p ON p.item_id = a.id WHERE a.kind = 'album'")
        .await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(&rows[0][..3], ["First Light", "cover", "beside"]);
    assert!(rows[0][3].ends_with("cover.jpg"));
}

#[tokio::test]
async fn markers_a_person_made_or_a_detector_found_are_never_rewritten() {
    let Some(tools) = tools().await else { return };
    let w = world().await;
    let root = w.folder("clips");
    let chapters = ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1000\ntitle=Intro\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=1000\nEND=3000\ntitle=Story\n";
    if clip(&tools, &root.join("Clip (2015).mkv"), 3, Some(chapters)).is_none() {
        return;
    }
    let id = w.add(LibraryKind::Videos, &[&root]).await;
    let s = w.scanner(ScanConfig { tools: Some(tools), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    w.db.write(|tx| {
        tx.execute("INSERT INTO markers (item_id, kind, source, start_ms, end_ms) SELECT id, 'intro', 'manual', 100, 900 FROM items", [])?;
        tx.execute("INSERT INTO markers (item_id, kind, source, start_ms, end_ms) SELECT id, 'credits', 'detected', 2000, 3000 FROM items", [])?;
        tx.execute("UPDATE markers SET end_ms = 1 WHERE source = 'chapters'", [])?; // stale: the scan puts it right again
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await; // a full rescan reads what was read before it began
    scan(&s, id, ScanMode::Full).await;
    let m = w.rows("SELECT kind, source, start_ms, end_ms FROM markers ORDER BY source").await;
    assert_eq!(
        m,
        vec![
            vec!["intro", "chapters", "0", "1000"],
            vec!["credits", "detected", "2000", "3000"],
            vec!["intro", "manual", "100", "900"],
        ]
    );
}

#[tokio::test]
async fn a_file_that_ends_before_its_header_says_is_given_where_it_really_ends() {
    let Some(tools) = tools().await else { return };
    let w = world().await;
    let root = w.folder("clips");
    let file = root.join("Cut (2015).mkv");
    if clip(&tools, &file, 20, None).is_none() {
        return;
    }
    let len = std::fs::metadata(&file).unwrap().len();
    std::fs::OpenOptions::new().write(true).open(&file).unwrap().set_len(len / 2).unwrap();
    let id = w.add(LibraryKind::Videos, &[&root]).await;
    let s = w.scanner(ScanConfig { tools: Some(tools), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    let rows = w
        .rows("SELECT runtime_ms, json_extract(extra, '$.endsEarly.endMs'), json_extract(extra, '$.endsEarly.saysMs') FROM items")
        .await;
    assert_eq!(rows.len(), 1);
    let n = |i: usize| rows[0][i].parse::<i64>().unwrap_or(-1);
    assert!(n(2) >= 19_000, "the header says about 20 s: {rows:?}");
    assert!(n(1) > 3_000 && n(1) < 15_000, "the picture ends part way: {rows:?}");
    assert_eq!(n(0), n(1), "the runtime is where it really ends");
}

#[tokio::test]
async fn canvases_are_never_titles() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("Film (2004)/Film (2004).mkv"), MB6);
    big(&root.join("Film (2004)/Film (2004).canvas.mp4"), MB6);
    big(&root.join("Film (2004)/canvas.mp4"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT title FROM items").await, vec![vec!["Film"]]);
}

#[tokio::test]
async fn a_stuck_scan_stops_and_the_next_library_still_scans() {
    let w = world().await;
    let games = w.folder("games");
    big(&games.join("a.rom"), 100);
    let films = w.folder("films");
    big(&films.join("A Film (2000).mkv"), MB6);
    let stuck = w.add(LibraryKind::Games, &[&games]).await;
    let fine = w.add(LibraryKind::Movies, &[&films]).await;
    let s = w.scanner(ScanConfig {
        modules: Some(Arc::new(Hangs)),
        stuck_after: Duration::from_millis(300),
        stuck_check: Duration::from_millis(50),
        ..ScanConfig::default()
    });
    assert_eq!(s.start(stuck, ScanMode::Changes).await.unwrap(), Started::Started);
    assert_eq!(s.start(fine, ScanMode::Changes).await.unwrap(), Started::Started);
    wait(&s, stuck).await;
    wait(&s, fine).await;
    assert!(s.status(stuck).result.unwrap().contains("stopped as stuck"));
    assert_eq!(w.rows("SELECT title FROM items").await, vec![vec!["A Film"]], "the other one kept going");
}

#[tokio::test]
async fn only_new_files_are_read_again() {
    let Some(tools) = tools().await else { return };
    let w = world().await;
    let root = w.folder("clips");
    if clip(&tools, &root.join("Old (2015).mkv"), 2, None).is_none() {
        return;
    }
    let id = w.add(LibraryKind::Videos, &[&root]).await;
    let s = w.scanner(ScanConfig { tools: Some(tools.clone()), lookahead: 2, ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    w.db.write(|tx| {
        tx.execute("UPDATE media_files SET probe = '{\"kept\":true}'", [])?;
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    clip(&tools, &root.join("New (2016).mkv"), 2, None).unwrap();
    scan(&s, id, ScanMode::Changes).await;
    let rows = w.rows("SELECT i.title, m.probe LIKE '%kept%' FROM media_files m JOIN items i ON i.id = m.item_id ORDER BY i.title").await;
    assert_eq!(rows, vec![vec!["New", "0"], vec!["Old", "1"]], "the old one was not read again, the new one was");
}

#[tokio::test]
async fn mac_companion_files_beside_discs_are_no_videos() {
    let w = world().await;
    let root = w.folder("discs");
    big(&root.join("Film (1999)/VIDEO_TS/VIDEO_TS.IFO"), 2000);
    big(&root.join("Film (1999)/VIDEO_TS/VTS_01_1.VOB"), MB6);
    big(&root.join("Film (1999)/VIDEO_TS/._VTS_01_1.VOB"), 4096);
    big(&root.join("Film (1999)/._VIDEO_TS"), 4096);
    big(&root.join("._Film (1999).iso"), 4096);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT title FROM items").await, vec![vec!["Film"]]);
}

#[tokio::test]
async fn parts_of_a_film_stack_and_a_lone_part_does_not() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("Two Parts (2001)/Two Parts (2001) - part1.mkv"), MB6);
    big(&root.join("Two Parts (2001)/Two Parts (2001) - part2.mkv"), MB6);
    big(&root.join("Lone (2002) cd1.mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let rows = w
        .rows("SELECT title, (SELECT count(*) FROM media_files m WHERE m.item_id = items.id) FROM items ORDER BY title")
        .await;
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[1], vec!["Two Parts", "2"]);
    assert_eq!(rows[0][1], "1");
}

#[tokio::test]
async fn extras_and_versions_stay_out_of_the_film_list() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("Film (2004)/Film (2004).mkv"), MB6);
    big(&root.join("Film (2004)/Featurettes/Making of.mkv"), MB6);
    big(&root.join("Film (2004)/Film (2004)-trailer.mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let films = w.rows("SELECT id FROM items WHERE kind = 'movie' AND parent_id IS NULL").await;
    assert_eq!(films.len(), 1, "one film, the extras are not films: {films:?}");
    let extras = w.rows("SELECT parent_id FROM items WHERE kind = 'extra'").await;
    assert_eq!(extras.len(), 2);
    let all = w.rows("SELECT id, kind, title, parent_id, key FROM items").await;
    assert!(extras.iter().all(|e| e[0] == films[0][0]), "{all:?}");
}

#[tokio::test]
async fn the_first_song_makes_its_album_and_artist() {
    let w = world().await;
    let root = w.folder("music");
    big(&root.join("Ada Lowe/First Light/01 Dawn.mp3"), 4096);
    big(&root.join("Ada Lowe/First Light/02 Noon.mp3"), 4096);
    let id = w.add(LibraryKind::Music, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let rows = w
        .rows("SELECT a.title, ar.title, (SELECT count(*) FROM items t WHERE t.parent_id = a.id) FROM items a JOIN items ar ON ar.id = a.parent_id WHERE a.kind = 'album'")
        .await;
    assert_eq!(rows, vec![vec!["First Light", "Ada Lowe", "2"]]);
}

#[tokio::test]
async fn stems_and_canvases_are_left_out_of_a_music_scan() {
    let w = world().await;
    let root = w.folder("music");
    for f in ["Ada/Alb/01 Song.mp3", "Ada/Alb/01 Song.vocals.mp3", "Ada/Alb/01 Song.drums.mp3"] {
        big(&root.join(f), 4096);
    }
    big(&root.join("Ada/Alb/01 Song.canvas.mp4"), 4096);
    big(&root.join("Ada/Alb/canvas.mp4"), 4096);
    let id = w.add(LibraryKind::Music, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT title FROM items WHERE kind = 'track'").await, vec![vec!["Song"]]);
}

#[tokio::test]
async fn a_rescan_drops_stems_that_were_once_listed_as_songs() {
    let w = world().await;
    let root = w.folder("music");
    big(&root.join("Ada/Alb/01 Song.mp3"), 4096);
    let id = w.add(LibraryKind::Music, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    // An older scan took the stem for a song.
    big(&root.join("Ada/Alb/01 Song.vocals.mp3"), 4096);
    let stem = root.join("Ada/Alb/01 Song.vocals.mp3").to_string_lossy().into_owned();
    w.db.write(move |tx| {
        tx.execute(
            "INSERT INTO items (library_id, kind, key, title, sort_title, parent_id, added_at, updated_at)
             SELECT library_id, 'track', ?1, 'Song vocals', 'song vocals', parent_id, 1, 1 FROM items WHERE kind = 'track'",
            [&stem],
        )?;
        tx.execute(
            "INSERT INTO media_files (item_id, path, size, modified) SELECT id, ?1, 4096, 0 FROM items WHERE key = ?1",
            [&stem],
        )?;
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    scan(&s, id, ScanMode::Full).await;
    assert_eq!(w.rows("SELECT title FROM items WHERE kind = 'track' AND missing = 0").await, vec![vec!["Song"]]);
}

#[tokio::test]
async fn two_shows_in_one_library_each_have_their_own_season_one() {
    let w = world().await;
    let root = w.folder("shows");
    big(&root.join("Harbour Lights (2002)/Season 1/Harbour Lights - S01E01.mkv"), MB6);
    big(&root.join("Quiet Pier (1999)/Season 1/Quiet Pier - S01E01.mkv"), MB6);
    let id = w.add(LibraryKind::Shows, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let rows = w
        .rows("SELECT sh.title, se.key, count(e.id) FROM items se JOIN items sh ON sh.id = se.parent_id LEFT JOIN items e ON e.parent_id = se.id WHERE se.kind = 'season' GROUP BY se.id ORDER BY sh.title")
        .await;
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_ne!(rows[0][1], rows[1][1], "the keys differ");
    assert!(rows.iter().all(|r| r[1].ends_with("\nseason:1") && r[2] == "1"), "{rows:?}");
}

#[tokio::test]
async fn a_wittyinfo_is_used_on_the_cut_it_was_made_for_and_its_show_and_season_give_defaults() {
    // LIB-057: the file says which cut it was made for; another cut is not used unless someone says so; what playing
    // takes from the files is skips, chapters, filters and where to start; a show's file is the fallback.
    use witty_format::{Package, WITTYINFO};
    let w = world().await;
    let root = w.folder("series");
    big(&root.join("Harbour Nights/Season 1/Harbour Nights S01E01.mkv"), MB6);
    let id = w.add(LibraryKind::Shows, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let one = |sql: &'static str| {
        let w = &w;
        async move { w.rows(sql).await[0][0].parse::<i64>().unwrap() }
    };
    let episode = one("SELECT id FROM items WHERE kind = 'episode'").await;
    let show = one("SELECT id FROM items WHERE kind = 'show'").await;
    w.exec(format!("UPDATE items SET runtime_ms = 3000000 WHERE id = {episode}")).await;
    w.exec(format!(
        "UPDATE media_files SET probe = '{{\"container\":\"matroska\",\"chapters\":[{{\"startMs\":0,\"endMs\":1000,\"title\":\"Start\"}},{{\"startMs\":60000,\"endMs\":90000}}]}}' WHERE item_id = {episode}"
    ))
    .await;
    let chapters = w.library.info_chapters(episode).await.unwrap();
    assert_eq!(chapters.len(), 2);
    assert_eq!((chapters[1].start_sec, chapters[0].title.as_str()), (60.0, "Start"));

    let filled = |manifest: serde_json::Value| {
        let mut file = Package::new(&WITTYINFO);
        file.change(|m| m.extend(manifest.as_object().cloned().unwrap_or_default())).unwrap();
        assert_eq!(file.doc.report.problems, vec![]);
        file
    };
    let file = filled(serde_json::json!({
        "cuts": [{"id": "main", "duration": 3000}],
        "segments": [{"id": "s1", "type": "intro", "start": 10, "end": 40}],
        "chapters": [{"title": "One", "start": 0}, {"title": "Two", "start": "10:00", "thumbnailAt": 605}],
        "filters": [{"category": "violence", "level": 2, "start": 100, "end": 110, "action": "mute"}],
        "playback": {"startAt": 5, "volumeDb": 3, "subtitleMode": "forced"}
    }));
    let at = "2026-12-18T10:00:00Z";
    w.library.info_save(wms_library::InfoTarget::Item(episode), file, "Someone", "1", at, true).await.unwrap();

    // The same cut: its skips, chapters, filters and start are used.
    let p = w.library.wittyinfo_playback(episode).await.unwrap();
    assert_eq!(p.fit.as_ref().map(|m| (m.result.as_str(), m.usable)), Some(("same-cut", true)));
    assert_eq!(p.segments.len(), 1);
    assert_eq!(p.segments[0].markers[0].start_ms, 10_000);
    assert_eq!(p.scenes.len(), 2);
    assert_eq!((p.scenes[1].start_ms, p.scenes[1].thumbnail_ms), (600_000, Some(605_000)));
    assert_eq!((p.filters.len(), p.filters[0].action.as_str(), p.filters[0].end_ms), (1, "mute", 110_000));
    assert_eq!((p.start_at_ms, p.volume_db, p.subtitle_mode.as_str()), (Some(5000), Some(3.0), "forced"));
    assert!(!p.defaults);

    // Another cut gives nothing, until someone says to use it anyway.
    w.exec(format!("UPDATE items SET runtime_ms = 3600000 WHERE id = {episode}")).await;
    let p = w.library.wittyinfo_playback(episode).await.unwrap();
    let fit = p.fit.unwrap();
    assert_eq!((fit.result.as_str(), fit.usable), ("other-cut", false));
    assert!(fit.message.contains("50:00") && fit.message.contains("1:00:00"), "{}", fit.message);
    assert!(p.segments.is_empty() && p.scenes.is_empty() && p.start_at_ms.is_none());
    w.library.set_info_force(wms_library::InfoTarget::Item(episode), true).await.unwrap();
    let p = w.library.wittyinfo_playback(episode).await.unwrap();
    assert_eq!(p.fit.as_ref().map(|m| (m.result.as_str(), m.usable)), Some(("forced", true)));
    assert_eq!(p.scenes.len(), 2);

    // A show's file adds times for every episode, after the episode's own.
    let shows =
        filled(serde_json::json!({"scope": "show", "segments": [{"id": "c", "type": "credits", "start": 2900}]}));
    w.library.info_save(wms_library::InfoTarget::Show(show), shows, "Someone", "1", at, true).await.unwrap();
    let infos = w.library.item_infos(episode).await.unwrap();
    assert!(
        infos.show.as_ref().is_some_and(|l| l.archive.is_some())
            && infos.season.as_ref().is_some_and(|l| l.archive.is_none())
    );
    let p = w.library.wittyinfo_playback(episode).await.unwrap();
    assert!(p.defaults);
    assert_eq!(p.segments.iter().map(|l| l.source.as_str()).collect::<Vec<_>>(), vec!["wittyinfo", "wittyinfo-show"]);

    // A file of the first version is refused in plain words; wrong entries of a good one are set aside, each with
    // where.
    let old = br#"{"format":"wittyinfo","version":1}"#;
    let error = Package::load(old).unwrap_err().to_string();
    assert!(error.contains("older test version"), "{error}");
    let bad = br#"{"format":"wittyinfo","version":2,"segments":[{"type":"intro","start":9,"end":3}],"playback":{"volumeDb":99}}"#;
    let problems = wms_scan::sidecars::wittyinfo::problems_of(bad);
    let mut places: Vec<&str> = problems.iter().map(|p| p.place.as_str()).collect();
    places.sort_unstable();
    assert_eq!(places, vec!["/playback/volumeDb", "/segments/0"], "{problems:?}");
}

#[tokio::test]
async fn a_song_and_an_album_have_a_wittyaudio_beside_the_music_with_music_details_checked() {
    // LIB-057: the same container for music: Song.wittyaudio beside the file, album.wittyaudio in its folder.
    use witty_format::Package;
    use wms_library::InfoTarget;
    let w = world().await;
    let root = w.folder("music");
    let album_dir = root.join("The Foxes/Harbour Lights");
    std::fs::create_dir_all(&album_dir).unwrap();
    let song = album_dir.join("01 Harbour Lights.flac");
    std::fs::write(&song, b"fLaC").unwrap();
    let lib = w.add(LibraryKind::Music, &[&root]).await;
    w.exec(format!(
        "INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at) VALUES (10, {lib}, 'album', 'a', 'Harbour Lights', 'Harbour Lights', 1, 1);
         INSERT INTO items (id, library_id, parent_id, kind, key, number, title, sort_title, runtime_ms, added_at, updated_at) VALUES (11, {lib}, 10, 'track', 't', 1, 'Harbour Lights', 'Harbour Lights', 200000, 1, 1);
         INSERT INTO media_files (item_id, part, path, size, modified) VALUES (11, 0, '{}', 4, 1);",
        song.to_string_lossy().replace('\'', "''")
    ))
    .await;
    let at = "2026-12-18T10:00:00Z";

    let fill = |file: &mut Package, manifest: serde_json::Value| {
        file.change(|m| m.extend(manifest.as_object().cloned().unwrap_or_default()))
    };
    let mut file = w.library.info_blank(InfoTarget::Item(11)).await.unwrap();
    assert!(file.doc.is_audio() && file.doc.scope() == "song");
    fill(&mut file, serde_json::json!({"details": {"artists": ["The Foxes"], "bpm": 120}})).unwrap();
    let saved = w.library.info_save(InfoTarget::Item(11), file, "Someone", "1", at, true).await.unwrap();
    assert!(saved.beside);
    let beside = album_dir.join("01 Harbour Lights.wittyaudio");
    let read = Package::load(&std::fs::read(&beside).unwrap()).unwrap();
    assert!(read.doc.is_audio() && read.doc.manifest["details"]["bpm"] == 120);

    // Music details are checked.
    let mut bad = w.library.info_blank(InfoTarget::Item(11)).await.unwrap();
    let error = fill(&mut bad, serde_json::json!({"details": {"year": 99}})).unwrap_err().to_string();
    assert!(error.contains("/details/year"), "{error}");

    // The album's file is in its folder, and a song names it too.
    assert_eq!(w.library.album_of(11).await.unwrap(), 10);
    assert_eq!(w.library.album_of(10).await.unwrap(), 10);
    let mut album = w.library.info_blank(InfoTarget::Album(10)).await.unwrap();
    assert_eq!(album.doc.scope(), "album");
    fill(&mut album, serde_json::json!({"details": {"album": "Harbour Lights", "albumArtist": "The Foxes"}})).unwrap();
    w.library.info_save(InfoTarget::Album(10), album, "Someone", "1", at, true).await.unwrap();
    assert!(album_dir.join("album.wittyaudio").is_file());
    let loaded = w.library.info_load(InfoTarget::Album(10)).await.unwrap();
    assert!(loaded.audio && loaded.archive.is_some_and(|a| a.doc.manifest["details"]["albumArtist"] == "The Foxes"));
}

/// A module that claims every `.bin` and says which files belong to it, by the names a sheet spells them.
struct Claims(Mutex<Vec<ModuleFile>>);

impl ScanModules for Claims {
    fn scan_module<'a>(&'a self, kind: &'a str) -> Boxed<'a, Result<Option<ModuleInfo>, String>> {
        let module = (kind == "games").then(|| ModuleInfo {
            id: "play".into(),
            name: "The play module".into(),
            on: true,
            ..ModuleInfo::default()
        });
        Box::pin(async move { Ok(module) })
    }
    fn identify<'a>(
        &'a self,
        _module: &'a str,
        _library: i64,
        _folder: &'a str,
        files: Vec<ModuleFile>,
        done: bool,
        _heard: &'a dyn ScanNotes,
    ) -> Boxed<'a, Result<Vec<ModuleItem>, String>> {
        // Every file is offered as an item of its own (a module that says what it sees), and the .bin claims its sheet.
        let seen = {
            let mut held = self.0.lock().unwrap();
            held.extend(files);
            if done { held.clone() } else { Vec::new() }
        };
        let items: Vec<ModuleItem> = {
            seen.iter()
                .map(|f| {
                    let name = f.path.file_name().unwrap().to_string_lossy().into_owned();
                    let members = if name == "Disc.bin" {
                        [
                            "disc.CUE",
                            "Disc.bin",
                            "track02.wav",
                            "TRACK3.WAV",
                            "Same.wav",
                            "gone.wav",
                            "sub/other.wav",
                            "../out.wav",
                            "",
                            "..",
                        ]
                        .map(String::from)
                        .to_vec()
                    } else {
                        Vec::new()
                    };
                    ModuleItem {
                        kind: "disc".into(),
                        title: name,
                        files: vec![f.path.clone()],
                        size: f.size,
                        mtime: f.mtime,
                        container: "ROM".into(),
                        members,
                        ..ModuleItem::default()
                    }
                })
                .collect()
        };
        Box::pin(async move { Ok(items) })
    }
}

#[tokio::test]
async fn a_claim_is_one_item_with_its_files_found_by_name_and_its_members_are_not_items_of_their_own() {
    // The rules of a module's claim: the claimed file first and then the named ones in order, in one folder; names
    // match exactly, else the one case-insensitive match, none or two leaves the file out; members are no items.
    let w = world().await;
    let games = w.folder("games");
    for name in ["Disc.bin", "DISC.cue", "track02.wav", "Track3.wav", "Alone.bin"] {
        big(&games.join(name), 10);
    }
    big(&games.join("sub/other.wav"), 10);
    let id = w.add(LibraryKind::Games, &[&games]).await;
    let s = w.scanner(ScanConfig { modules: Some(Arc::new(Claims(Mutex::default()))), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;

    let items = w.rows("SELECT title FROM items WHERE missing = 0 ORDER BY title").await;
    let titles: Vec<&str> = items.iter().map(|r| r[0].as_str()).collect();
    assert!(titles.contains(&"Disc.bin") && titles.contains(&"Alone.bin"), "{titles:?}");
    for member in ["DISC.cue", "track02.wav", "Track3.wav"] {
        assert!(!titles.contains(&member), "{member} is part of the claim, not an item: {titles:?}");
    }
    // The ones the claim left out are still items of their own.
    assert!(titles.contains(&"sub/other.wav") || titles.contains(&"other.wav"), "{titles:?}");

    // The claimed file first, then the named ones in order, with the names the files really have; two that differ
    // only in case, one that isn't there, another folder and the claimed file itself are left out.
    let files = w.rows("SELECT part, path FROM media_files WHERE item_id = (SELECT id FROM items WHERE title = 'Disc.bin') ORDER BY part").await;
    let names: Vec<String> =
        files.iter().map(|r| std::path::Path::new(&r[1]).file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, vec!["Disc.bin", "DISC.cue", "track02.wav", "Track3.wav"], "{files:?}");

    // The files are served by index, the claimed file at 0.
    let item = w.rows("SELECT id FROM items WHERE title = 'Disc.bin'").await[0][0].parse::<i64>().unwrap();
    let at = |n: u32| {
        let w = &w;
        async move {
            w.library
                .item_file_at(&w.admin, item, n)
                .await
                .unwrap()
                .map(|f| f.path.rsplit(['/', '\\']).next().unwrap().to_owned())
        }
    };
    assert_eq!(at(0).await.as_deref(), Some("Disc.bin"));
    assert_eq!(at(1).await.as_deref(), Some("DISC.cue"));
    assert_eq!(at(3).await.as_deref(), Some("Track3.wav"));
    assert_eq!(at(4).await, None);
}

#[tokio::test]
async fn converting_gathers_what_lies_beside_the_media_into_wittyinfo_files_and_never_replaces_what_they_say() {
    // RT4-162 to RT4-164: an NFO's details, a skip file and the pictures go into the title's own file; what the file
    // says is kept; retiring renames what was taken in to .bak; a second run finds nothing to do.
    use wms_library::{ConvertOptions, InfoTarget, StopFlag};
    let w = world().await;
    let root = w.folder("series");
    let show = root.join("Harbour Nights");
    big(&show.join("Season 1/Harbour Nights S01E01.mkv"), MB6);
    big(&show.join("Season 1/Harbour Nights S01E02.mkv"), MB6);
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(4, 6, image::Rgba([9, 9, 9, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    std::fs::write(show.join("poster.png"), &png).unwrap();
    std::fs::write(show.join("tvshow.nfo"), "<tvshow><title>Harbour Nights</title><plot>Boats.</plot></tvshow>")
        .unwrap();
    let one = show.join("Season 1/Harbour Nights S01E01");
    std::fs::write(
        format!("{}.nfo", one.display()),
        "<episodedetails><title>Pilot Night</title><season>1</season><episode>1</episode></episodedetails>",
    )
    .unwrap();
    std::fs::write(format!("{}.skip.json", one.display()), r#"{"intro":{"start":10,"end":40}}"#).unwrap();
    let id = w.add(LibraryKind::Shows, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let episode = w.rows("SELECT id FROM items WHERE kind = 'episode' ORDER BY id").await[0][0].parse::<i64>().unwrap();
    let shows = w.rows("SELECT id FROM items WHERE kind = 'show'").await[0][0].parse::<i64>().unwrap();

    let counts = w.library.convert_counts(&[id]).await.unwrap();
    assert_eq!(
        (counts.titles, counts.with_nfo, counts.with_skips, counts.shows, counts.shows_with_nfo),
        (2, 1, 1, 1, 1)
    );

    let options = ConvertOptions {
        retire: true,
        beside: true,
        author: "Someone".into(),
        tool_version: "1".into(),
        at: "2026-12-18T10:00:00Z".into(),
        ..ConvertOptions::default()
    };
    let told = |_: usize, _: usize, _: &str| {};
    let rep = w.library.gather_info(&[id], &options, &StopFlag::default(), &told).await.unwrap();
    assert_eq!((rep.titles, rep.titles_converted, rep.shows_converted, rep.failed), (2, 1, 1, 0), "{rep:?}");
    assert!(rep.retired >= 3, "the NFO, the skips and the show's files: {rep:?}");

    let file = w.library.info_load(InfoTarget::Item(episode)).await.unwrap().archive.unwrap();
    assert_eq!(file.doc.manifest["details"]["title"], "Pilot Night");
    assert_eq!(file.doc.manifest["segments"][0]["type"], "intro");
    let show_file = w.library.info_load(InfoTarget::Show(shows)).await.unwrap().archive.unwrap();
    assert_eq!(show_file.doc.manifest["details"]["title"], "Harbour Nights");
    assert!(!show_file.pictures_of("poster").is_empty(), "the poster went in");
    // Retired: renamed, not deleted.
    assert!(!Path::new(&format!("{}.nfo", one.display())).exists());
    assert!(Path::new(&format!("{}.nfo.bak", one.display())).is_file());
    assert!(!show.join("tvshow.nfo").exists() && show.join("tvshow.nfo.bak").is_file());

    // Nothing left beside the media: a second run changes nothing.
    let again = w.library.gather_info(&[id], &options, &StopFlag::default(), &told).await.unwrap();
    assert_eq!((again.converted, again.failed), (0, 0), "{again:?}");
}

fn heard(rx: &mut tokio::sync::broadcast::Receiver<Arc<wms_library::LibraryEvent>>) -> Vec<wms_library::LibraryEvent> {
    let mut out = Vec::new();
    while let Ok(e) = rx.try_recv() {
        out.push((*e).clone());
    }
    out
}

#[tokio::test]
async fn a_scan_and_an_edit_tell_listeners_which_titles_changed_in_order() {
    use wms_library::{ItemChange, LibraryEvent};
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("A Film (2000).mkv"), MB6);
    big(&root.join("B Film (2001).mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    let mut rx = w.library.events();
    scan(&s, id, ScanMode::Changes).await;
    let ids = w.rows("SELECT id FROM items ORDER BY title").await;
    let (a, b) = (ids[0][0].clone(), ids[1][0].clone());
    let told = heard(&mut rx);
    // It starts first, then the titles it finds come as added, in one go for the folder.
    let LibraryEvent::ScanStarted { library, scan: run } = &told[0] else { panic!("{told:?}") };
    assert_eq!((*library, run.is_empty()), (id, false));
    let film = |id: &str| wms_library::ChangedItem { id: id.to_owned(), kind: "movie".into() };
    let added: Vec<&Vec<wms_library::ChangedItem>> = told
        .iter()
        .filter_map(|e| match e {
            LibraryEvent::Items { library, change: ItemChange::Added, items } if *library == id => Some(items),
            _ => None,
        })
        .collect();
    assert_eq!(added.len(), 1, "{told:?}");
    assert_eq!(added[0], &vec![film(&a), film(&b)]);
    // Nothing changed: nothing is told for the titles.
    scan(&s, id, ScanMode::Changes).await;
    let told = heard(&mut rx);
    assert!(told.iter().all(|e| !matches!(e, LibraryEvent::Items { .. })), "{told:?}");
    // A title that is gone is told as removed.
    std::fs::rename(root.join("B Film (2001).mkv"), w.dir.path().join("B.tmp")).unwrap();
    scan(&s, id, ScanMode::Changes).await;
    let told = heard(&mut rx);
    assert!(
        told.contains(&LibraryEvent::Items { library: id, change: ItemChange::Removed, items: vec![film(&b)] }),
        "{told:?}"
    );
    // A person's edit is told for the title it changed.
    let fields = std::collections::BTreeMap::from([("overview".to_owned(), "A lamp.".to_owned())]);
    w.library.edit_item(a.parse().unwrap(), fields, true, None).await.unwrap();
    assert_eq!(
        heard(&mut rx),
        vec![LibraryEvent::Items { library: id, change: ItemChange::Changed, items: vec![film(&a)] }]
    );
    // So is taking a title out of the library, bringing it back, and undoing a group of changes.
    let (path, _) = w.library.remove_title(a.parse().unwrap()).await.unwrap();
    w.library.restore_removed(&path).await.unwrap();
    let left = w.library.leave_title(a.parse().unwrap(), true, None).await.unwrap();
    w.library.undo_batch(&left).await.unwrap();
    let told = |change| LibraryEvent::Items { library: id, change, items: vec![film(&a)] };
    assert_eq!(
        heard(&mut rx),
        [ItemChange::Removed, ItemChange::Added, ItemChange::Changed, ItemChange::Changed].map(told)
    );
    // What modules are given: one event for each title, ids as text.
    let e = LibraryEvent::Items { library: id, change: ItemChange::Changed, items: vec![film("7"), film("8")] };
    assert_eq!(
        e.for_modules(),
        vec![
            ("library.item.changed", serde_json::json!({"item": "7", "library": id.to_string(), "kind": "movie"})),
            ("library.item.changed", serde_json::json!({"item": "8", "library": id.to_string(), "kind": "movie"})),
        ]
    );
    // A listener that is gone costs the scan nothing.
    drop(rx);
    scan(&s, id, ScanMode::Changes).await;
}

/// A module that takes folders and hashes, and names a picture beside each file; it writes down what it was sent.
struct Takes(Mutex<Vec<Sent>>);

/// A folder, and the files in it with their hashes.
type Sent = (String, Vec<(String, Option<wms_library::Hashes>)>);

impl ScanModules for Takes {
    fn scan_module<'a>(&'a self, kind: &'a str) -> Boxed<'a, Result<Option<ModuleInfo>, String>> {
        let module = (kind == "games").then(|| ModuleInfo {
            id: "play".into(),
            name: "The play module".into(),
            on: true,
            batch: true,
            hashes: vec![wms_library::HashKind::Crc32, wms_library::HashKind::Md5, wms_library::HashKind::Sha1],
        });
        Box::pin(async move { Ok(module) })
    }
    fn identify<'a>(
        &'a self,
        _module: &'a str,
        _library: i64,
        folder: &'a str,
        files: Vec<ModuleFile>,
        done: bool,
        _heard: &'a dyn ScanNotes,
    ) -> Boxed<'a, Result<Vec<ModuleItem>, String>> {
        let mut held = self.0.lock().unwrap();
        if !done {
            let names = files
                .iter()
                .map(|f| (f.path.file_name().unwrap().to_string_lossy().into_owned(), f.hashes.clone()))
                .collect();
            held.push((folder.to_owned(), names));
        }
        let items: Vec<ModuleItem> = if done {
            held.iter()
                .flat_map(|(_, fs)| fs.iter().map(|f| f.0.clone()))
                .map(|name| ModuleItem {
                    kind: "rom".into(),
                    title: name.clone(),
                    files: Vec::new(),
                    ..ModuleItem::default()
                })
                .collect()
        } else {
            Vec::new()
        };
        drop(held);
        Box::pin(async move { Ok(items) })
    }
}

#[tokio::test]
async fn a_module_that_takes_folders_gets_each_folder_once_with_the_hashes_it_asked_for() {
    let w = world().await;
    let games = w.folder("games");
    std::fs::create_dir_all(games.join("sub")).unwrap();
    std::fs::write(games.join("a.rom"), b"abc").unwrap();
    std::fs::write(games.join("b.rom"), b"abc").unwrap();
    std::fs::write(games.join("sub").join("c.rom"), b"hello").unwrap();
    let id = w.add(LibraryKind::Games, &[&games]).await;
    let module = Arc::new(Takes(Mutex::default()));
    let s = w.scanner(ScanConfig { modules: Some(module.clone()), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    let sent = module.0.lock().unwrap().clone();
    // One call for each folder, the folder named from the library's own.
    let folders: Vec<&str> = sent.iter().map(|(f, _)| f.as_str()).collect();
    assert_eq!(folders, vec!["", "sub"], "{sent:?}");
    let abc = &sent[0].1[0].1;
    let abc = abc.as_ref().unwrap();
    assert_eq!(abc.crc32.as_deref(), Some("352441c2"));
    assert_eq!(abc.md5.as_deref(), Some("900150983cd24fb0d6963f7d28e17f72"));
    assert_eq!(abc.sha1.as_deref(), Some("a9993e364706816aba3e25717850c26c9cd0d89d"));
    // What has not changed is not read again: the kept hash answers for a file whose bytes were swapped under the
    // same size and time.
    let p = games.join("a.rom");
    let (size, mtime) = {
        let md = std::fs::metadata(&p).unwrap();
        (md.len(), md.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64)
    };
    let kinds = [wms_library::HashKind::Md5];
    let first = w.library.file_hashes(&p, size, mtime, &kinds).await.unwrap().unwrap();
    std::fs::write(&p, b"xyz").unwrap();
    let again = w.library.file_hashes(&p, size, mtime, &kinds).await.unwrap().unwrap();
    assert_eq!(first, again);
    // A different size is a different file.
    let changed = w.library.file_hashes(&p, size + 1, mtime, &kinds).await.unwrap().unwrap();
    assert_ne!(first, changed);
    // Nothing asked for, nothing read.
    assert_eq!(w.library.file_hashes(&p, size, mtime, &[]).await.unwrap(), None);
}

/// A module that says its one file is an item, with pictures named beside it.
struct Pictured(PathBuf, wms_library::ModuleArtwork);

impl ScanModules for Pictured {
    fn scan_module<'a>(&'a self, kind: &'a str) -> Boxed<'a, Result<Option<ModuleInfo>, String>> {
        let module = (kind == "games").then(|| ModuleInfo {
            id: "play".into(),
            name: "The play module".into(),
            on: true,
            ..ModuleInfo::default()
        });
        Box::pin(async move { Ok(module) })
    }
    fn identify<'a>(
        &'a self,
        _module: &'a str,
        _library: i64,
        _folder: &'a str,
        _files: Vec<ModuleFile>,
        done: bool,
        _heard: &'a dyn ScanNotes,
    ) -> Boxed<'a, Result<Vec<ModuleItem>, String>> {
        let items = if done {
            vec![ModuleItem {
                kind: "rom".into(),
                title: "Rom".into(),
                files: vec![self.0.clone()],
                artwork: self.1.clone(),
                ..ModuleItem::default()
            }]
        } else {
            Vec::new()
        };
        Box::pin(async move { Ok(items) })
    }
}

#[tokio::test]
async fn a_module_names_pictures_beside_its_file_and_the_server_takes_in_what_it_may() {
    let w = world().await;
    let games = w.folder("games");
    std::fs::write(games.join("a.rom"), b"abc").unwrap();
    let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0];
    std::fs::write(games.join("Cover.PNG"), png).unwrap();
    std::fs::write(games.join("back.jpg"), [0xff, 0xd8, 0xff, 0xe0, 0, 0]).unwrap();
    // Two that differ only in case, a text file named as a picture, one too big, one that isn't there.
    std::fs::write(games.join("Logo.png"), png).unwrap();
    std::fs::write(games.join("logo.PNG"), png).unwrap();
    std::fs::write(games.join("thumb.png"), b"not a picture").unwrap();
    let id = w.add(LibraryKind::Games, &[&games]).await;
    let art = wms_library::ModuleArtwork {
        poster: Some("cover.png".into()),
        backdrop: Some("back.jpg".into()),
        logo: Some("logo.png".into()),
        thumbnail: Some("thumb.png".into()),
    };
    let s =
        w.scanner(ScanConfig { modules: Some(Arc::new(Pictured(games.join("a.rom"), art))), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    let rows = w.rows("SELECT role, source, location FROM item_pictures ORDER BY role").await;
    let seen: Vec<(&str, &str, String)> = rows
        .iter()
        .map(|r| (r[0].as_str(), r[1].as_str(), Path::new(&r[2]).file_name().unwrap().to_string_lossy().into_owned()))
        .collect();
    // Where names differ only by case there are two logos, and neither is taken; where they are one file (the usual
    // disk of a Mac or of Windows), the second write went into the first and that one file is the logo.
    let logos = std::fs::read_dir(&games).unwrap().flatten();
    let logos = logos.filter(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case("logo.png")).count();
    let mut wanted = vec![("backdrop", "module", "back.jpg".to_owned())];
    if logos == 1 {
        wanted.push(("logo", "module", "Logo.png".to_owned()));
    }
    wanted.push(("poster", "module", "Cover.PNG".to_owned()));
    assert_eq!(seen, wanted, "{rows:?}");
    // A picture an administrator chose stays when the scan runs again.
    w.exec("UPDATE item_pictures SET source = 'you', location = '/cache/mine.png' WHERE role = 'poster'".into()).await;
    scan(&s, id, ScanMode::Full).await;
    let kept = w.rows("SELECT source FROM item_pictures WHERE role = 'poster'").await;
    assert_eq!(kept, vec![vec!["you"]]);
}

#[tokio::test]
async fn a_scan_says_how_far_it_is_and_the_events_carry_the_same_scan() {
    use wms_library::LibraryEvent;
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("A Film (2000).mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    assert!(!s.snapshot(id).running);
    let mut rx = w.library.events();
    scan(&s, id, ScanMode::Changes).await;
    assert!(!s.snapshot(id).running);
    let mut told = Vec::new();
    while let Ok(e) = rx.try_recv() {
        told.push((*e).clone());
    }
    let LibraryEvent::ScanStarted { scan: run, .. } = &told[0] else { panic!("{told:?}") };
    for e in &told {
        if let LibraryEvent::ScanProgress { scan, .. } = e {
            assert_eq!(scan, run);
        }
    }
    // Started once, first; finished once, last, with the counts of the titles told as added, changed and removed.
    let started = told.iter().filter(|e| matches!(e, LibraryEvent::ScanStarted { .. })).count();
    let finished: Vec<&LibraryEvent> = told.iter().filter(|e| matches!(e, LibraryEvent::ScanFinished { .. })).collect();
    assert_eq!((started, finished.len()), (1, 1), "{told:?}");
    assert!(matches!(told.last(), Some(LibraryEvent::ScanFinished { .. })), "{told:?}");
    let added: u64 = told
        .iter()
        .map(|e| match e {
            LibraryEvent::Items { change: wms_library::ItemChange::Added, items, .. } => items.len() as u64,
            _ => 0,
        })
        .sum();
    assert_eq!(
        finished[0],
        &LibraryEvent::ScanFinished { library: id, scan: run.clone(), added, changed: 0, removed: 0 }
    );
    assert_eq!(added, 1);
    // Progress is told at most once a second: a scan this short tells it at most once.
    let progress = told.iter().filter(|e| matches!(e, LibraryEvent::ScanProgress { .. })).count();
    assert!(progress <= 2, "{told:?}");
}

/// A scanner that waits for as long as `busy` says anyone is being served.
fn held(w: &World) -> (Scanner, Arc<std::sync::atomic::AtomicBool>) {
    let busy = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let b = Arc::clone(&busy);
    let s = w.scanner(ScanConfig {
        busy: Arc::new(move || b.load(std::sync::atomic::Ordering::SeqCst)),
        busy_wait: Duration::from_millis(10),
        busy_max: Duration::from_secs(60),
        ..ScanConfig::default()
    });
    (s, busy)
}

#[tokio::test]
async fn a_resumed_scan_finishes_and_a_cancelled_one_keeps_what_was_done() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("Film 1 (2000).mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let (s, busy) = held(&w);
    assert_eq!(s.start(id, ScanMode::Changes).await.unwrap(), Started::Started);
    assert!(s.pause(id));
    busy.store(false, std::sync::atomic::Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(s.resume(id));
    wait(&s, id).await;
    assert_eq!(w.rows("SELECT title FROM items").await, vec![vec!["Film 1"]]);

    big(&root.join("Film 2 (2000).mkv"), MB6);
    busy.store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(s.start(id, ScanMode::Changes).await.unwrap(), Started::Started);
    assert!(s.cancel(id));
    wait(&s, id).await;
    assert_eq!(w.rows("SELECT title, missing FROM items WHERE title = 'Film 1'").await, vec![vec!["Film 1", "0"]]);
}

// LIB-006: the server stopping keeps the run, and the next start carries it on with the mode it had.
#[tokio::test]
async fn a_scan_the_server_stopping_cut_short_is_carried_on_with_its_mode() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("A Film (2000).mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let (s, _busy) = held(&w);
    assert_eq!(s.start(id, ScanMode::Changes).await.unwrap(), Started::Started);
    s.stopping();
    wait(&s, id).await;
    assert_eq!(w.rows("SELECT mode FROM library_scans").await, vec![vec!["changes"]]);
    let next = w.scanner(ScanConfig::default());
    assert_eq!(next.resume_unfinished().await.unwrap(), 1);
    wait(&next, id).await;
    assert_eq!(w.rows("SELECT title FROM items").await, vec![vec!["A Film"]]);
    assert!(w.rows("SELECT * FROM library_scans").await.is_empty());
    assert!(w.rec.described.lock().unwrap().iter().all(|d| !d.1), "it stayed a scan for changes");
}

// LIB-004: a scan that waits its turn, or waits for people being served, is not stuck.
#[tokio::test]
async fn a_scan_that_waits_is_not_stuck() {
    let limits = ScanConfig::default();
    assert_eq!((limits.stuck_after, limits.stuck_check), (Duration::from_secs(600), Duration::from_secs(15)));
    let w = world().await;
    let (one, two) = (w.folder("one"), w.folder("two"));
    big(&one.join("First (2000).mkv"), MB6);
    big(&two.join("Second (2001).mkv"), MB6);
    let first = w.add(LibraryKind::Movies, &[&one]).await;
    let second = w.add(LibraryKind::Movies, &[&two]).await;
    let busy = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let b = Arc::clone(&busy);
    let s = w.scanner(ScanConfig {
        busy: Arc::new(move || b.load(std::sync::atomic::Ordering::SeqCst)),
        busy_wait: Duration::from_millis(10),
        busy_max: Duration::from_secs(60),
        stuck_after: Duration::from_millis(200),
        stuck_check: Duration::from_millis(20),
        ..ScanConfig::default()
    });
    assert_eq!(s.start(first, ScanMode::Changes).await.unwrap(), Started::Started);
    assert_eq!(s.start(second, ScanMode::Changes).await.unwrap(), Started::Started);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(s.running(first) && s.running(second));
    busy.store(false, std::sync::atomic::Ordering::SeqCst);
    wait(&s, first).await;
    wait(&s, second).await;
    assert_eq!(w.rows("SELECT count(*) FROM items").await, vec![vec!["2"]]);
}

// LIB-010: a part of a folder that can't be read keeps its items.
#[cfg(unix)]
#[tokio::test]
async fn a_part_that_cannot_be_read_keeps_its_items() {
    use std::os::unix::fs::PermissionsExt;
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("Open/A Film (2000).mkv"), MB6);
    big(&root.join("Shut/B Film (2001).mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let shut = root.join("Shut");
    let mode = |m| std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0);
    if std::fs::read_dir(&shut).is_ok() {
        mode(0o755);
        return; // run by a user nothing is closed to
    }
    scan(&s, id, ScanMode::Changes).await;
    mode(0o755);
    assert_eq!(w.rows("SELECT missing FROM items ORDER BY title").await, vec![vec!["0"], vec!["0"]]);
    assert!(!s.status(id).problems.is_empty());
}

// LIB-012: a show nothing happened to is not saved again, and a file that changed is read again.
#[tokio::test]
async fn an_unchanged_show_is_not_saved_again() {
    let w = world().await;
    let root = w.folder("shows");
    let file = root.join("Lantern Bay/Season 1/Lantern Bay S01E01.mkv");
    big(&file, MB6);
    let id = w.add(LibraryKind::Shows, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    w.exec("UPDATE items SET updated_at = 1".into()).await;
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT DISTINCT updated_at FROM items").await, vec![vec!["1"]]);
    big(&file, MB6 + 1);
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT size FROM media_files").await, vec![vec![(MB6 + 1).to_string()]]);
    assert_eq!(w.rows("SELECT updated_at > 1 FROM items WHERE kind = 'episode'").await, vec![vec!["1"]]);
}

// LIB-014: the languages and formats of the sound and subtitle tracks, and the title inside the file.
#[tokio::test]
async fn probing_gives_tracks_subtitles_and_the_files_own_title() {
    let Some(tools) = tools().await else { return };
    let w = world().await;
    let root = w.folder("clips");
    let srt = w.dir.path().join("words.srt");
    std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:01,000\nHello\n").unwrap();
    let out = root.join("Clip (2015).mkv");
    let ok = std::process::Command::new(&tools.ffmpeg)
        .stdin(std::process::Stdio::null())
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=black:s=64x48:d=2:r=10"])
        .args(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo", "-i"])
        .arg(&srt)
        .args(["-map", "0", "-map", "1", "-map", "2", "-t", "2", "-c:v", "mpeg4", "-c:a", "aac", "-c:s", "srt"])
        .args(["-metadata:s:a:0", "language=fre", "-metadata", "title=Inside Name"])
        .arg(&out)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        return;
    }
    let id = w.add(LibraryKind::Videos, &[&root]).await;
    let s = w.scanner(ScanConfig { tools: Some(tools), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    let rows = w
        .rows(
            "SELECT json_extract(extra, '$.videoCodec'), json_extract(extra, '$.height'),
                    json_extract(extra, '$.audioLangs'), json_extract(extra, '$.embeddedSubs'),
                    json_extract(extra, '$.audioFormat') IS NOT NULL, json_extract(extra, '$.fileTitle') FROM items",
        )
        .await;
    assert_eq!(rows, vec![vec!["mpeg4", "48", "[\"fre\"]", "1", "1", "Inside Name"]]);
}

// LIB-020: a name of an unknown kind is added when what is in the file is video.
#[tokio::test]
async fn an_unknown_extension_is_added_when_the_content_is_video() {
    let w = world().await;
    let root = w.folder("films");
    let odd = root.join("Odd Film (2000).xyz");
    big(&odd, MB6);
    std::io::Write::write_all(
        &mut std::fs::OpenOptions::new().write(true).open(&odd).unwrap(),
        &[0x1A, 0x45, 0xDF, 0xA3],
    )
    .unwrap();
    big(&root.join("Not A Film (2000).xyz"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT title FROM items").await, vec![vec!["Odd Film"]]);
}

// A Flash movie is a film like another, and FFmpeg is not asked about it, so nothing calls it unreadable.
#[tokio::test]
async fn a_flash_movie_is_added_without_being_probed() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("Paper Kite (2003).swf"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT title, kind FROM items").await, vec![vec!["Paper Kite", "movie"]]);
}

// LIB-030: a rule's tags and edition are kept with what it matches.
#[tokio::test]
async fn a_rule_gives_tags_and_an_edition() {
    let w = world().await;
    let root = w.folder("films");
    big(&root.join("raw/Lantern - Long Cut.mkv"), MB6);
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let rule = wms_scan::names::MatchRule {
        pattern: "raw/{title} - {edition}".into(),
        tags: vec!["kept".into()],
        enabled: true,
        ..Default::default()
    };
    w.library.set_match_rules(id, vec![rule]).await.unwrap();
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(
        w.rows("SELECT title, tags, json_extract(extra, '$.edition') FROM items").await,
        vec![vec!["Lantern", "[\"kept\"]", "Long Cut"]]
    );
}

// LIB-076: a song's own embedded picture is the album's cover when its folder has none.
#[tokio::test]
async fn an_album_takes_the_cover_inside_a_song() {
    let w = world().await;
    let root = w.folder("music");
    let mut frame = b"\0image/jpeg\0\x03\0".to_vec();
    frame.extend_from_slice(b"\xFF\xD8\xFF\xE0 not really a picture \xFF\xD9");
    let mut song = b"ID3\x03\0\0".to_vec();
    let size = frame.len() + 10;
    song.extend([0, 0, (size >> 7) as u8, (size & 0x7f) as u8]);
    song.extend_from_slice(b"APIC");
    song.extend((frame.len() as u32).to_be_bytes());
    song.extend([0, 0]);
    song.extend(frame);
    song.extend([0; 2048]);
    std::fs::create_dir_all(root.join("Ada Lowe/First Light")).unwrap();
    std::fs::write(root.join("Ada Lowe/First Light/01 Dawn.mp3"), song).unwrap();
    let id = w.add(LibraryKind::Music, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let rows = w
        .rows("SELECT p.role, p.source FROM items a JOIN item_pictures p ON p.item_id = a.id WHERE a.kind = 'album'")
        .await;
    assert_eq!(rows, vec![vec!["cover", "embedded"]]);
}

// LIB-081: in an audiobook library the folder is the book, the folder above its author and the files its chapters.
#[tokio::test]
async fn an_audiobook_is_a_book_of_chapters_by_its_author() {
    let w = world().await;
    let root = w.folder("spoken");
    for f in ["An Author/The Long Road/02 Chapter Two.mp3", "An Author/The Long Road/01 Chapter One.mp3"] {
        big(&root.join(f), 4096);
    }
    let id = w.add(LibraryKind::Audiobooks, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    scan(&s, id, ScanMode::Changes).await;
    let book = w
        .rows("SELECT b.title, a.title, json_extract(b.extra, '$.book') FROM items b JOIN items a ON a.id = b.parent_id WHERE b.kind = 'album'")
        .await;
    assert_eq!(book, vec![vec!["The Long Road", "An Author", "1"]]);
    let chapters = w.rows("SELECT title, number FROM items WHERE kind = 'track' ORDER BY number").await;
    assert_eq!(chapters, vec![vec!["Chapter One", "1"], vec!["Chapter Two", "2"]]);
}

/// The start of a DVD's image: enough for the server's own scan to know it for one.
fn dvd_image(path: &Path) {
    let mut image = vec![0u8; 0x8000];
    image.extend_from_slice(b"\x01CD001\x01");
    image.extend_from_slice(&[0; 3000]);
    image.extend_from_slice(b"VIDEO_TS");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, image).unwrap();
}

/// How a module that takes disc images behaves.
#[derive(Clone, Copy, PartialEq)]
enum Taking {
    /// Claims each image, as one item for those of one name before " Disc".
    Claims,
    /// Can't say what a "Torn" image is.
    FailsOnOne,
    /// Never answers.
    Hangs,
    /// Stops being there once it is asked.
    Dies,
}

/// A module that takes `.iso` files in film libraries, and writes down what it was offered.
struct Images(Taking, Mutex<Vec<ModuleFile>>, Mutex<Vec<String>>);

impl Images {
    fn new(how: Taking) -> Arc<Images> {
        Arc::new(Images(how, Mutex::default(), Mutex::default()))
    }
}

impl ScanModules for Images {
    fn scan_module<'a>(&'a self, _kind: &'a str) -> Boxed<'a, Result<Option<ModuleInfo>, String>> {
        Box::pin(async { Ok(None) })
    }
    fn claimers<'a>(&'a self, kind: &'a str) -> Boxed<'a, Result<Vec<wms_library::Claimer>, String>> {
        let module =
            ModuleInfo { id: "images".into(), name: "The image module".into(), on: true, ..ModuleInfo::default() };
        let found = (kind == "movies").then(|| wms_library::Claimer { module, endings: vec!["iso".into()] });
        Box::pin(async move { Ok(found.into_iter().collect()) })
    }
    fn identify<'a>(
        &'a self,
        _module: &'a str,
        _library: i64,
        _folder: &'a str,
        files: Vec<ModuleFile>,
        done: bool,
        heard: &'a dyn ScanNotes,
    ) -> Boxed<'a, Result<Vec<ModuleItem>, String>> {
        Box::pin(async move {
            match self.0 {
                Taking::Hangs => return std::future::pending().await,
                Taking::Dies => return Err("it is gone".into()),
                Taking::Claims | Taking::FailsOnOne => {}
            }
            let name = |f: &ModuleFile| f.path.file_stem().unwrap().to_string_lossy().into_owned();
            if !done {
                self.2.lock().unwrap().extend(files.iter().map(name));
                for f in files {
                    if self.0 == Taking::FailsOnOne && (name(&f).starts_with("Torn") || name(&f).ends_with("cd2")) {
                        heard.left(&f.path, "it is torn");
                    } else {
                        self.1.lock().unwrap().push(f);
                    }
                }
                return Ok(Vec::new());
            }
            let mut items: Vec<ModuleItem> = Vec::new();
            for f in std::mem::take(&mut *self.1.lock().unwrap()) {
                let group = name(&f).split_once(" Disc").map(|(g, _)| g.to_owned());
                if let Some(it) = items.iter_mut().find(|it| group.is_some() && it.group == group) {
                    it.files.push(f.path);
                    continue;
                }
                let title = group.clone().unwrap_or_default();
                items.push(ModuleItem {
                    kind: "dvd-iso".into(),
                    title,
                    group,
                    container: "iso".into(),
                    files: vec![f.path],
                    size: f.size,
                    mtime: f.mtime,
                    ..ModuleItem::default()
                });
            }
            Ok(items)
        })
    }
}

/// Each item there is: its title, year, kind, the module that has it, the module's word for it and its files' names.
async fn taken(w: &World) -> Vec<String> {
    let rows = w
        .rows(
            "SELECT i.title, coalesce(i.year, ''), i.kind, coalesce(i.identified_by, 'server'),
                    coalesce(json_extract(i.extra, '$.moduleKind'), ''),
                    (SELECT group_concat(p, '|') FROM (SELECT path AS p FROM media_files WHERE item_id = i.id AND missing = 0 ORDER BY part))
             FROM items i WHERE i.missing = 0 ORDER BY i.title",
        )
        .await;
    rows.into_iter()
        .map(|mut r| {
            let files: Vec<&str> = r[5].split('|').map(|p| p.rsplit(['/', '\\']).next().unwrap()).collect();
            r[5] = files.join("+");
            r.join(", ")
        })
        .collect()
}

#[tokio::test]
async fn a_module_takes_the_images_in_a_film_library_and_leaves_the_films_to_the_server() {
    let w = world().await;
    let films = w.folder("films");
    big(&films.join("Kite Flyers (2014).mkv"), MB6);
    big(&films.join("notes.txt"), 10);
    dvd_image(&films.join("Paper Lantern (2011).iso"));
    let id = w.add(LibraryKind::Movies, &[&films]).await;
    let alone = w.scanner(ScanConfig::default());
    scan(&alone, id, ScanMode::Changes).await;
    let by_the_server = [
        "Kite Flyers, 2014, movie, server, , Kite Flyers (2014).mkv",
        "Paper Lantern, 2011, movie, server, , Paper Lantern (2011).iso",
    ];
    assert_eq!(taken(&w).await, by_the_server);
    let ids = w.rows("SELECT id FROM items ORDER BY id").await;

    let module = Images::new(Taking::Claims);
    let with = w.scanner(ScanConfig { modules: Some(module.clone()), ..ScanConfig::default() });
    scan(&with, id, ScanMode::Changes).await;
    let by_the_module = [by_the_server[0], "Paper Lantern, 2011, movie, images, dvd-iso, Paper Lantern (2011).iso"];
    assert_eq!(taken(&w).await, by_the_module);
    assert_eq!(*module.2.lock().unwrap(), ["Paper Lantern (2011)"], "only what its manifest's endings name is offered");
    assert_eq!(w.rows("SELECT id FROM items ORDER BY id").await, ids, "the same titles, with what is known of them");
    // The module's word names the disc, kept as the server's own scan keeps one.
    assert_eq!(
        w.rows("SELECT json_extract(extra, '$.disc') FROM items WHERE title = 'Paper Lantern'").await[0][0],
        r#"{"format":"dvd","source":"image"}"#
    );
    let lantern = w.rows("SELECT id FROM items WHERE title = 'Paper Lantern'").await[0][0].parse().unwrap();
    let from = w.library.item_source(lantern).await.unwrap();
    assert_eq!((from.source, from.disc_kind.as_deref()), ("disc-image", Some("dvd")));
    assert!(with.status(id).problems.is_empty(), "{:?}", with.status(id).problems);

    // As it was, a claim isn't described again.
    let told = w.rec.described.lock().unwrap().len();
    scan(&with, id, ScanMode::Changes).await;
    assert_eq!(taken(&w).await, by_the_module);
    assert_eq!(w.rec.described.lock().unwrap().len(), told);

    // Without the module the server scans the image itself again, though the file hasn't changed.
    scan(&alone, id, ScanMode::Changes).await;
    assert_eq!(taken(&w).await, by_the_server);
    assert_eq!(w.rows("SELECT id FROM items ORDER BY id").await, ids);
    let left = "SELECT count(*) FROM items WHERE extra LIKE '%moduleGroup%' OR extra LIKE '%facets%'";
    assert_eq!(w.rows(left).await[0][0], "0");
    assert!(
        w.rows("SELECT json_extract(extra, '$.disc') FROM items WHERE title = 'Paper Lantern'").await[0][0]
            .contains("dvd")
    );

    // What has gone is gone, whoever had it.
    scan(&with, id, ScanMode::Changes).await;
    std::fs::remove_file(films.join("Paper Lantern (2011).iso")).unwrap();
    scan(&with, id, ScanMode::Changes).await;
    assert_eq!(taken(&w).await, by_the_server[..1]);
}

#[tokio::test]
async fn a_module_in_trouble_leaves_the_images_to_the_server_and_the_scan_finishes() {
    for how in [Taking::FailsOnOne, Taking::Hangs, Taking::Dies] {
        let w = world().await;
        let films = w.folder("films");
        big(&films.join("Kite Flyers (2014).mkv"), MB6);
        dvd_image(&films.join("Paper Lantern (2011).iso"));
        dvd_image(&films.join("Torn Map (2012).iso"));
        let id = w.add(LibraryKind::Movies, &[&films]).await;
        let s = w.scanner(ScanConfig {
            modules: Some(Images::new(how)),
            module_patience: Duration::from_millis(200),
            stuck_after: Duration::from_secs(5),
            stuck_check: Duration::from_millis(50),
            ..ScanConfig::default()
        });
        scan(&s, id, ScanMode::Changes).await;
        let (lantern, said) = match how {
            Taking::FailsOnOne => {
                ("images, dvd-iso", "couldn't say what this file is, so the server scanned it itself: it is torn")
            }
            Taking::Hangs => ("server, ", "it said nothing for"),
            _ => ("server, ", "it is gone"),
        };
        let expected = [
            "Kite Flyers, 2014, movie, server, , Kite Flyers (2014).mkv".to_owned(),
            format!("Paper Lantern, 2011, movie, {lantern}, Paper Lantern (2011).iso"),
            "Torn Map, 2012, movie, server, , Torn Map (2012).iso".to_owned(),
        ];
        assert_eq!(taken(&w).await, expected);
        let status = s.status(id);
        assert!(status.problems.iter().any(|p| p.message.contains(said)), "{:?}", status.problems);
        assert!(!status.result.unwrap().contains("stuck"));
    }
}

#[tokio::test]
async fn a_scan_of_one_folder_keeps_the_rest_of_a_modules_group() {
    let w = world().await;
    let films = w.folder("films");
    big(&films.join("Kite Flyers (2014).mkv"), MB6);
    // Two titles of their own, until a module says they are one.
    dvd_image(&films.join("one/Quiet Quay Disc 1.iso"));
    dvd_image(&films.join("two/Quiet Quay Disc 2.iso"));
    let id = w.add(LibraryKind::Movies, &[&films]).await;
    scan(&w.scanner(ScanConfig::default()), id, ScanMode::Changes).await;
    let s = w.scanner(ScanConfig { modules: Some(Images::new(Taking::Claims)), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    let film = "Kite Flyers, 2014, movie, server, , Kite Flyers (2014).mkv";
    let quay = |files: &str| format!("Quiet Quay, , movie, images, dvd-iso, {files}");
    assert_eq!(taken(&w).await, [film.to_owned(), quay("Quiet Quay Disc 1.iso+Quiet Quay Disc 2.iso")]);

    dvd_image(&films.join("three/Quiet Quay Disc 3.iso"));
    let part = |name: &str| vec![wms_library::Scope::Tree(films.join(name))];
    assert_eq!(s.start_in(id, part("three")).await.unwrap(), Started::Started);
    wait(&s, id).await;
    let all = quay("Quiet Quay Disc 1.iso+Quiet Quay Disc 2.iso+Quiet Quay Disc 3.iso");
    assert_eq!(taken(&w).await, [film.to_owned(), all]);
}

#[tokio::test]
async fn a_film_a_module_takes_only_part_of_stays_what_the_rest_is() {
    let w = world().await;
    let films = w.folder("films");
    dvd_image(&films.join("Two Rivers (2010) cd1.iso"));
    dvd_image(&films.join("Two Rivers (2010) cd2.iso"));
    let id = w.add(LibraryKind::Movies, &[&films]).await;
    scan(&w.scanner(ScanConfig::default()), id, ScanMode::Changes).await;
    let whole = ["Two Rivers, 2010, movie, server, , Two Rivers (2010) cd1.iso+Two Rivers (2010) cd2.iso"];
    assert_eq!(taken(&w).await, whole);
    let s = w.scanner(ScanConfig { modules: Some(Images::new(Taking::FailsOnOne)), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    let mut now = taken(&w).await;
    now.sort();
    assert_eq!(now.len(), 2, "{now:?}");
    assert!(now.iter().any(|i| i.contains("images, dvd-iso") && i.ends_with(", Two Rivers (2010) cd1.iso")), "{now:?}");
    assert!(now.iter().any(|i| i.contains("server, ") && i.ends_with(", Two Rivers (2010) cd2.iso")), "{now:?}");
    scan(&w.scanner(ScanConfig::default()), id, ScanMode::Changes).await;
    assert_eq!(taken(&w).await, whole);
}

/// A games module that gives each file the kind `game` and its own word `rom`.
struct Roms(Mutex<Vec<ModuleFile>>);

impl ScanModules for Roms {
    fn scan_module<'a>(&'a self, kind: &'a str) -> Boxed<'a, Result<Option<ModuleInfo>, String>> {
        let module = (kind == "games").then(|| ModuleInfo {
            id: "play".into(),
            name: "The play module".into(),
            on: true,
            ..ModuleInfo::default()
        });
        Box::pin(async move { Ok(module) })
    }
    fn identify<'a>(
        &'a self,
        _module: &'a str,
        _library: i64,
        _folder: &'a str,
        files: Vec<ModuleFile>,
        done: bool,
        _heard: &'a dyn ScanNotes,
    ) -> Boxed<'a, Result<Vec<ModuleItem>, String>> {
        let seen = {
            let mut held = self.0.lock().unwrap();
            held.extend(files);
            if done { std::mem::take(&mut *held) } else { Vec::new() }
        };
        let items = seen
            .into_iter()
            .map(|f| ModuleItem {
                kind: "game".into(),
                word: Some("rom".into()),
                title: f.path.file_stem().unwrap().to_string_lossy().into_owned(),
                files: vec![f.path],
                size: f.size,
                mtime: f.mtime,
                ..ModuleItem::default()
            })
            .collect();
        Box::pin(async move { Ok(items) })
    }
}

#[tokio::test]
async fn a_scanned_game_is_told_with_its_module_and_word_and_announced() {
    let w = world().await;
    let games = w.folder("games");
    big(&games.join("Harbour Run.rom"), 100);
    let id = w.add(LibraryKind::Games, &[&games]).await;
    let module = Arc::new(Roms(Mutex::default()));
    let s = w.scanner(ScanConfig { modules: Some(module), ..ScanConfig::default() });
    let mut events = w.library.events();
    scan(&s, id, ScanMode::Changes).await;
    let mut added = vec![];
    while let Ok(e) = events.try_recv() {
        if let wms_library::LibraryEvent::Items { library, change: wms_library::ItemChange::Added, items } = &*e {
            added.extend(items.iter().map(|i| (*library, i.kind.clone())));
        }
    }
    assert_eq!(added, [(id, "game".to_owned())]);
    let asked = wms_library::Asked {
        kind: Some("game".into()),
        module: Some(("play".into(), vec![])),
        module_kind: Some("rom".into()),
        limit: 10,
        ..wms_library::Asked::default()
    };
    let game = w.library.told(asked).await.unwrap().remove(0);
    assert_eq!(
        (game.kind.as_str(), game.identified_by.as_deref(), game.module_kind.as_deref()),
        ("game", Some("play"), Some("rom"))
    );
    // The same files again are no news.
    let mut events = w.library.events();
    scan(&s, id, ScanMode::Changes).await;
    while let Ok(e) = events.try_recv() {
        assert!(!matches!(&*e, wms_library::LibraryEvent::Items { .. }), "{e:?}");
    }
}

/// The rating a module gave a file it wrote is its item's from the first scan on, and no scan takes it away. The item
/// made again of the same file has it again.
#[tokio::test]
async fn a_files_rating_is_its_items_from_the_first_scan_on() {
    let w = world().await;
    let root = w.folder("films");
    let path = root.join("The Paper Lantern (2011)").join("The Paper Lantern (2011).mkv");
    let name = path.to_string_lossy().into_owned();
    w.library.rate_file(name.clone(), Some(("us-tv".into(), "TV-MA".into()))).await.unwrap();
    let odd = root.join("Quiet Pier (1987)").join("Quiet Pier (1987).mkv");
    w.library.rate_file(odd.to_string_lossy().into_owned(), Some(("moon".into(), "7".into()))).await.unwrap();
    // One that was written without a rating after all has none.
    let plain = root.join("Kite Club (1990)").join("Kite Club (1990).mkv");
    let plain_name = plain.to_string_lossy().into_owned();
    w.library.rate_file(plain_name.clone(), Some(("us-tv".into(), "TV-MA".into()))).await.unwrap();
    w.library.rate_file(plain_name, None).await.unwrap();
    for file in [&path, &odd, &plain] {
        big(file, MB6);
    }
    let id = w.add(LibraryKind::Movies, &[&root]).await;
    let s = w.scanner(ScanConfig::default());
    let rated = "SELECT title, content_rating, min_age FROM items ORDER BY title";
    let expected =
        vec![vec!["Kite Club", "-", "-"], vec!["Quiet Pier", "7", "1000"], vec!["The Paper Lantern", "TV-MA", "17"]];
    for mode in [ScanMode::Changes, ScanMode::Full] {
        scan(&s, id, mode).await;
        assert_eq!(w.rows(rated).await, expected);
    }
    w.exec("DELETE FROM items".into()).await;
    scan(&s, id, ScanMode::Full).await;
    assert_eq!(w.rows(rated).await, expected);
}

/// A second of moving picture, written as this format under this name.
fn film(tools: &Tools, format: &str, path: &Path) {
    let made = std::process::Command::new(&tools.ffmpeg)
        .args(["-v", "error", "-nostdin", "-y", "-f", "lavfi", "-i", "testsrc=duration=1:size=320x240:rate=25"])
        .args(["-c:v", "mpeg4", "-q:v", "2", "-f", format])
        .arg(path)
        .status()
        .unwrap();
    assert!(made.success(), "{format}");
}

/// What Library health lists as files that can't be read: title and reason.
async fn unread(w: &World) -> Vec<(String, String)> {
    let report = w.library.health(HealthQuery { limit: 25, ..HealthQuery::default() }).await.unwrap();
    let section = report.sections.into_iter().find(|s| s.id == "unreadable").unwrap();
    section.rows.into_iter().map(|r| (r.title, r.detail)).collect()
}

#[tokio::test]
async fn a_file_that_cant_be_read_is_listed_with_the_reason_until_it_can() {
    let Ok(tools) = Tools::locate(Locate::default()).await else { return };
    let w = world().await;
    let (films, songs) = (w.folder("films"), w.folder("songs"));
    film(&tools, "matroska", &films.join("Good Day.mkv"));
    std::fs::write(films.join("Bad Day.mkv"), vec![7u8; 200_000]).unwrap();
    std::fs::write(songs.join("Noise.m4a"), vec![7u8; 200_000]).unwrap();
    let id = w.add(LibraryKind::Videos, &[&films]).await;
    let music = w.add(LibraryKind::Music, &[&songs]).await;
    let s = w.scanner(ScanConfig { tools: Some(tools.clone()), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    scan(&s, music, ScanMode::Changes).await;
    let listed = unread(&w).await;
    assert_eq!(listed.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["Bad Day", "Noise"], "{listed:?}");
    assert!(listed[0].1.contains("may be damaged") && listed[1].1.contains("Its index is missing"), "{listed:?}");
    // It is tried again each time, stays listed while nothing changed, and goes once it can be read.
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(unread(&w).await.len(), 2);
    film(&tools, "matroska", &films.join("Bad Day.mkv"));
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(unread(&w).await.iter().map(|r| r.0.clone()).collect::<Vec<_>>(), ["Noise"]);
}

/// Describing that stays busy until it is let through.
struct Slow(Arc<tokio::sync::Semaphore>, Arc<Mutex<Vec<i64>>>);

impl ScanHooks for Slow {
    async fn describe(&self, _library: i64, items: Vec<i64>, _full: bool) {
        self.1.lock().unwrap().extend(items);
        drop(self.0.acquire().await);
    }
}

#[track_caller]
fn here() -> u32 {
    std::panic::Location::caller().line()
}

async fn until(at: u32, what: impl AsyncFn() -> bool) {
    for _ in 0..1500 {
        if what().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("line {at} never happened");
}

async fn films(w: &World, name: &str, count: usize) -> i64 {
    let dir = w.folder(name);
    for word in ["Kettle", "Lantern", "Meadow"].iter().take(count) {
        big(&dir.join(format!("{name} {word} (2001).mkv")), 6 * 1024 * 1024);
    }
    w.add(LibraryKind::Movies, &[&dir]).await
}

async fn count(w: &World, library: i64) -> usize {
    let q = Query { library: Some(library), ..Query::default() };
    w.library.items(&w.admin, q).await.unwrap().items.len()
}

#[tokio::test]
async fn every_library_shows_its_titles_before_any_is_described_and_a_waiting_one_can_be_steered() {
    let w = world().await;
    let (first, second) = (films(&w, "Amber", 2).await, films(&w, "Birch", 2).await);
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let cfg = ScanConfig { alone: Arc::new(|| true), ..ScanConfig::default() };
    let s = Scanner::new(w.library.clone(), Slow(Arc::clone(&gate), Arc::default()), cfg);
    s.start(first, ScanMode::Changes).await.unwrap();
    until(here(), async || matches!(s.stage(first), Some(Stage::Describing { .. }))).await;
    s.start(second, ScanMode::Changes).await.unwrap();
    until(here(), async || count(&w, second).await == 2).await;
    // A person whose limit hides unrated titles sees none of those still to be looked up.
    let limits = Limits { ages: Some(AgeLimit { age: 12, unrated: false }), ..Limits::default() };
    let child = profile(&w, "Child", limits).await;
    let q = Query { library: Some(second), ..Query::default() };
    assert!(w.library.items(&child, q).await.unwrap().items.is_empty());
    assert!(s.pause(second));
    until(here(), async || s.status(second).state == State::Paused).await;
    assert_eq!(s.stage(second), Some(Stage::Paused));
    assert!(s.cancel(second));
    until(here(), async || !s.running(second)).await;
    assert!(s.running(first), "the first is still being described");
    assert_eq!(count(&w, second).await, 2, "what was listed is kept");
    gate.add_permits(100);
    wait(&s, first).await;
}

#[tokio::test]
async fn a_restart_between_listing_and_reading_reads_and_describes_what_is_left() {
    let Some(tools) = tools().await else { return };
    let w = world().await;
    let busy = films(&w, "Amber", 1).await;
    let dir = w.folder("Birch");
    clip(&tools, &dir.join("Orchard (2002).mkv"), 2, None).unwrap();
    let second = w.add(LibraryKind::Videos, &[&dir]).await;
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let cfg = ScanConfig { tools: Some(tools), alone: Arc::new(|| true), ..ScanConfig::default() };
    let s = Scanner::new(w.library.clone(), Slow(Arc::clone(&gate), Arc::default()), cfg.clone());
    s.start(busy, ScanMode::Changes).await.unwrap();
    until(here(), async || matches!(s.stage(busy), Some(Stage::Describing { .. }))).await;
    s.start(second, ScanMode::Changes).await.unwrap();
    until(here(), async || count(&w, second).await == 1).await;
    const READ: &str = "SELECT count(*) FROM media_files WHERE read_at > 0 AND path LIKE '%Orchard%'";
    assert_eq!(w.rows(READ).await[0][0], "0", "nothing is read while another library has the only turn");
    s.stopping();
    gate.add_permits(100);
    until(here(), async || !s.running(busy) && !s.running(second)).await;

    let told = Arc::new(Mutex::new(Vec::new()));
    let s = Scanner::new(w.library.clone(), Slow(gate, Arc::clone(&told)), cfg);
    s.resume_unfinished().await.unwrap();
    wait(&s, second).await;
    assert_eq!(w.rows(READ).await[0][0], "1");
    assert!(!told.lock().unwrap().is_empty(), "it is described after the restart");
}
