// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files a name doesn't settle: endings only FFmpeg knows, odd endings, none at all, and things that only look like
//! media. Needs an FFmpeg on this machine; without one the tests pass without doing anything.
#![allow(clippy::unwrap_used)]

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use wms_core::{Core, LibraryDraft, LibraryKind};
use wms_db::Db;
use wms_library::{HealthQuery, Library, ScanConfig, ScanHooks, ScanMode, Scanner, Started};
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
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    core.finish_first_run("0.10.0").await.unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    World { dir, db, core, library, rec: Arc::new(Rec::default()) }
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

#[tokio::test]
async fn a_file_is_taken_for_what_is_in_it_and_the_answer_is_kept() {
    let Ok(tools) = Tools::locate(Locate::default()).await else { return };
    let w = world().await;
    let root = w.folder("clips");
    film(&tools, "nut", &root.join("Rare.nut"));
    film(&tools, "matroska", &root.join("Odd Ending.qqq"));
    film(&tools, "matroska", &root.join("No Ending"));
    film(&tools, "mp4", &root.join("Handheld.psp"));
    // Words, a list that points at another file, and noise, none of them named for what they are.
    let elsewhere = w.dir.path().join("elsewhere.mkv");
    film(&tools, "matroska", &elsewhere);
    let pad = "# padding\n".repeat(5000);
    std::fs::write(root.join("Words.qqq"), &pad).unwrap();
    std::fs::write(root.join("List.zzz"), format!("ffconcat version 1.0\nfile '{}'\n{pad}", elsewhere.display()))
        .unwrap();
    std::fs::write(root.join("Playlist"), format!("#EXTM3U\n{}\n{pad}", elsewhere.display())).unwrap();
    std::fs::write(root.join("Archive.zip"), vec![7u8; 100_000]).unwrap();
    // Long enough ago that nobody is still writing them.
    for name in ["Words.qqq", "List.zzz", "Playlist"] {
        let f = std::fs::File::options().write(true).open(root.join(name)).unwrap();
        f.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600)).unwrap();
    }
    let id = w.add(LibraryKind::Videos, &[&root]).await;
    let s = w.scanner(ScanConfig { tools: Some(tools.clone()), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    let mut found: Vec<String> = w
        .rows("SELECT path FROM media_files")
        .await
        .into_iter()
        .flatten()
        .map(|p| Path::new(&p).file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    found.sort();
    assert_eq!(found, ["Handheld.psp", "No Ending", "Odd Ending.qqq", "Rare.nut"]);
    let kept = w.rows("SELECT path, video FROM odd_files ORDER BY path").await;
    assert_eq!(kept.len(), 3, "{kept:?}");
    assert!(kept.iter().all(|row| row[1] == "0"), "{kept:?}");
    assert!(!w.rows("SELECT build FROM ffmpeg_endings").await.is_empty());
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(w.rows("SELECT path, video FROM odd_files ORDER BY path").await, kept);
    assert_eq!(w.rows("SELECT count(*) FROM media_files").await, vec![vec!["4"]]);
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
    film(&tools, "matroska", &films.join("Good Day (2001).mkv"));
    std::fs::write(films.join("Bad Day (2002).mkv"), vec![7u8; 200_000]).unwrap();
    std::fs::write(songs.join("Noise.mp3"), vec![7u8; 200_000]).unwrap();
    let id = w.add(LibraryKind::Movies, &[&films]).await;
    let music = w.add(LibraryKind::Music, &[&songs]).await;
    let s = w.scanner(ScanConfig { tools: Some(tools.clone()), ..ScanConfig::default() });
    scan(&s, id, ScanMode::Changes).await;
    scan(&s, music, ScanMode::Changes).await;
    let listed = unread(&w).await;
    assert_eq!(listed.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["Bad Day", "Noise"], "{listed:?}");
    assert!(listed.iter().all(|r| r.1.contains("may be damaged") && r.1.contains("replace it")), "{listed:?}");
    // It is tried again each time, stays listed while nothing changed, and goes once it can be read.
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(unread(&w).await.len(), 2);
    film(&tools, "matroska", &films.join("Bad Day (2002).mkv"));
    scan(&s, id, ScanMode::Changes).await;
    assert_eq!(unread(&w).await.iter().map(|r| r.0.clone()).collect::<Vec<_>>(), ["Noise"]);
}
