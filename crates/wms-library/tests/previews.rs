// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Jellyfin's seek previews are taken over beside a video. All the films are made here, and are silent.

#![allow(clippy::unwrap_used, missing_docs)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use wms_core::{Core, LibraryDraft, LibraryKind};
use wms_db::Db;
use wms_library::{
    ConvertOptions, ConvertReport, InfoTarget, Library, NoHooks, ScanConfig, ScanMode, Scanner, StopFlag,
};
use wms_media::{Locate, Tools};

struct World {
    dir: tempfile::TempDir,
    core: Core,
    library: Library,
    tools: Tools,
}

/// How long the film is, in seconds, and how far apart its previews are.
const LONG: u32 = 130;
const APART: u32 = 2;

fn ffmpeg(tools: &Tools, args: &[&str], out: &Path) {
    let mut c = std::process::Command::new(&tools.ffmpeg);
    let done = c.stdin(std::process::Stdio::null()).args(["-v", "error", "-y"]).args(args).arg(out).status().unwrap();
    assert!(done.success(), "{args:?}");
}

/// A film whose picture is another one each two seconds, without sound.
fn film(tools: &Tools, out: &Path) {
    let picture =
        "lum='128+100*sin(X/(4+mod(floor(T/2)*7\\,13))+floor(T/2)*2)*cos(Y/(3+mod(floor(T/2)*5\\,11)))':cb=128:cr=128";
    let source = format!("nullsrc=s=160x90:r=5:d={LONG},format=yuv420p,geq={picture}");
    ffmpeg(tools, &["-f", "lavfi", "-i", &source, "-an", "-c:v", "mpeg4", "-q:v", "4", "-g", "10"], out);
}

/// The sheets Jellyfin would make of it: 5 by 5 pictures, the last one filled up with black.
fn sheets(tools: &Tools, film: &Path, width: u32) -> PathBuf {
    let set = film.with_extension("trickplay").join(format!("{width} - 5x5"));
    std::fs::create_dir_all(&set).unwrap();
    let filter = format!("fps=1/{APART},scale={width}:-2,tile=5x5");
    ffmpeg(
        tools,
        &["-i", film.to_str().unwrap(), "-an", "-vf", &filter, "-start_number", "0", "-q:v", "4"],
        &set.join("%d.jpg"),
    );
    set
}

/// Every file under a folder, with what it holds.
fn all(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut open = vec![folder.to_owned()];
    while let Some(at) = open.pop() {
        for e in std::fs::read_dir(at).unwrap().flatten() {
            if e.path().is_dir() {
                open.push(e.path());
            } else {
                out.insert(e.path().strip_prefix(folder).unwrap().to_owned(), std::fs::read(e.path()).unwrap());
            }
        }
    }
    out
}

impl World {
    /// `None` where there is no FFmpeg.
    async fn new() -> Option<World> {
        let tools = Tools::locate(Locate::from_env()).await.ok()?;
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("data")).unwrap();
        let core = Core::new(db.clone()).await.unwrap();
        let library = Library::start(db, core.clone()).await.unwrap();
        Some(World { dir, core, library, tools })
    }

    fn films(&self) -> PathBuf {
        let at = self.dir.path().join("films");
        std::fs::create_dir_all(&at).unwrap();
        at
    }

    async fn scan(&self) -> i64 {
        let folders = vec![self.films().to_string_lossy().into_owned()];
        let draft = LibraryDraft { name: "Films".into(), kind: LibraryKind::Videos, folders };
        let id = self.core.create_library(draft).await.unwrap().id;
        let config = ScanConfig { tools: Some(self.tools.clone()), ..ScanConfig::default() };
        let scanner = Scanner::new(self.library.clone(), NoHooks, config);
        scanner.start(id, ScanMode::Changes).await.unwrap();
        for _ in 0..1500 {
            if !scanner.running(id) {
                return id;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the scan didn't end");
    }

    fn options(&self) -> ConvertOptions {
        ConvertOptions {
            previews: true,
            tools: Some(self.tools.clone()),
            retire: true,
            beside: true,
            tool_version: "1".into(),
            at: "2026-12-18T10:00:00Z".into(),
            ..ConvertOptions::default()
        }
    }

    async fn gather(&self, library: i64, o: &ConvertOptions) -> ConvertReport {
        self.library.gather_info(&[library], o, &StopFlag::default(), &|_, _, _| {}).await.unwrap()
    }
}

#[tokio::test]
async fn previews_are_copied_as_they_are_matched_with_the_film_and_only_then_is_jellyfins_folder_renamed() {
    let Some(w) = World::new().await else { return };
    let film_at = w.films().join("Lantern Hill (2031).mkv");
    film(&w.tools, &film_at);
    sheets(&w.tools, &film_at, 80);
    sheets(&w.tools, &film_at, 40);
    let theirs = film_at.with_extension("trickplay");
    let before = all(&theirs);
    assert_eq!(before.len(), 6, "65 pictures are 3 sheets, in two sizes");
    let id = w.scan().await;
    assert_eq!(w.library.convert_counts(&[id]).await.unwrap().with_previews, 1);

    // Not asked for: nothing is touched.
    let not = ConvertOptions { previews: false, ..w.options() };
    assert_eq!(w.gather(id, &not).await.previews, 0);
    assert_eq!(all(&theirs), before);

    // Asked for, and Jellyfin's to stay.
    let keep = ConvertOptions { retire: false, ..w.options() };
    let rep = w.gather(id, &keep).await;
    assert_eq!((rep.previews, rep.previews_left, rep.failed, rep.retired), (1, 0, 0, 0), "{rep:?}");
    assert_eq!(all(&theirs), before, "not one byte of Jellyfin's changed");
    let ours = all(&film_at.with_extension("wittyseek"));
    for width in [40, 80] {
        for n in 0..3 {
            let theirs = &before[&PathBuf::from(format!("{width} - 5x5/{n}.jpg"))];
            assert_eq!(&ours[&PathBuf::from(format!("{width}-{:04}.jpg", n + 1))], theirs);
        }
    }
    assert_eq!(ours.len(), 6);
    let item = InfoTarget::Item(1);
    let file = w.library.info_load(item).await.unwrap().archive.unwrap();
    let sets = file.doc.manifest["seekPreviews"].as_array().unwrap();
    assert_eq!(sets.len(), 2);
    let set = sets.iter().find(|s| s["width"] == 80).unwrap();
    for (key, value) in [("columns", 5), ("rows", 5), ("interval", 2), ("count", 65)] {
        assert_eq!(set[key], value, "{key}: {set}");
    }
    assert_eq!((set["intervalFrom"].as_str(), set["files"].as_str()), (Some("compared"), Some("80-{number}.jpg")));
    assert_eq!(set["origin"]["source"], "jellyfin");

    // Again, with the old one to be renamed: nothing is copied twice, and it can be put back by its name.
    let rep = w.gather(id, &w.options()).await;
    assert_eq!((rep.previews, rep.previews_left, rep.retired), (0, 0, 1), "{rep:?}");
    assert!(!theirs.exists());
    assert_eq!(all(&w.films().join("Lantern Hill (2031).trickplay.bak")), before);
    assert_eq!(all(&film_at.with_extension("wittyseek")), ours);
    let rep = w.gather(id, &w.options()).await;
    assert_eq!((rep.previews, rep.previews_left, rep.retired), (0, 0, 0), "there is nothing left to do: {rep:?}");
}

#[tokio::test]
async fn damaged_or_odd_previews_stay_and_it_says_why() {
    let Some(w) = World::new().await else { return };
    let whole = w.dir.path().join("whole.mkv");
    film(&w.tools, &whole);
    let from = sheets(&w.tools, &whole, 80);
    type Harm = fn(&Path);
    let cases: [(&str, Harm, &str); 8] = [
        ("Missing", |s| std::fs::remove_file(s.join("1.jpg")).unwrap(), "1.jpg is missing"),
        (
            "Cut Off",
            |s| std::fs::write(s.join("1.jpg"), &std::fs::read(s.join("1.jpg")).unwrap()[..40]).unwrap(),
            "1.jpg",
        ),
        ("Not One", |s| std::fs::write(s.join("0.jpg"), "<script>").unwrap(), "0.jpg"),
        ("Stranger", |s| std::fs::write(s.join("notes.txt"), "mine").unwrap(), "notes.txt"),
        ("Zeros", |s| std::fs::rename(s.join("2.jpg"), s.join("002.jpg")).unwrap(), "002.jpg"),
        ("Too Few", |s| std::fs::remove_file(s.join("2.jpg")).unwrap(), "doesn't fit the length"),
        ("Other Size", |s| std::fs::rename(s, s.with_file_name("80 - 4x5")).unwrap(), "doesn't fit 80 - 4x5"),
        (
            "Other Film",
            |s| {
                // The right number of pictures, in the wrong order.
                std::fs::rename(s.join("0.jpg"), s.join("x")).unwrap();
                std::fs::rename(s.join("1.jpg"), s.join("0.jpg")).unwrap();
                std::fs::rename(s.join("x"), s.join("1.jpg")).unwrap();
            },
            "couldn't be matched",
        ),
    ];
    for (name, harm, _) in &cases {
        let film = w.films().join(format!("{name}.mkv"));
        std::fs::copy(&whole, &film).unwrap();
        let set = film.with_extension("trickplay").join("80 - 5x5");
        std::fs::create_dir_all(&set).unwrap();
        for e in std::fs::read_dir(&from).unwrap().flatten() {
            std::fs::copy(e.path(), set.join(e.file_name())).unwrap();
        }
        harm(&set);
    }
    // A folder of that name that isn't Jellyfin's.
    std::fs::copy(&whole, w.films().join("Holiday.mkv")).unwrap();
    std::fs::create_dir_all(w.films().join("Holiday.trickplay/pictures")).unwrap();
    std::fs::write(w.films().join("Holiday.trickplay/pictures/0.jpg"), "mine").unwrap();

    let before = all(&w.films());
    let id = w.scan().await;
    let rep = w.gather(id, &w.options()).await;
    assert_eq!((rep.previews, rep.retired), (0, 0), "{rep:?}");
    assert_eq!(rep.previews_left, 8, "{rep:?}");
    for (name, _, why) in &cases {
        let left = rep.left.iter().find(|l| l.title == *name).unwrap_or_else(|| panic!("{name}: {rep:?}"));
        assert!(left.why.contains(why), "{name}: {left:?}");
    }
    assert_eq!(all(&w.films()), before, "nothing was written, renamed or taken away");

    // Someone says yes to what couldn't be matched. The damaged ones still stay, and so does every folder of Jellyfin's.
    let rep = w.gather(id, &ConvertOptions { unsure_previews: true, ..w.options() }).await;
    assert_eq!((rep.previews, rep.previews_left, rep.retired), (1, 8, 0), "{rep:?}");
    let after = all(&w.films());
    assert!(before.iter().all(|(at, bytes)| after.get(at) == Some(bytes)));
    let new: Vec<_> = after.keys().filter(|k| !before.contains_key(*k)).collect();
    assert_eq!(new.len(), 4, "three sheets and one .wittyinfo: {new:?}");
}

#[tokio::test]
async fn what_is_there_already_is_never_replaced_and_links_are_not_followed() {
    let Some(w) = World::new().await else { return };
    let film_at = w.films().join("Salt.mkv");
    film(&w.tools, &film_at);
    let set = sheets(&w.tools, &film_at, 80);
    let ours = film_at.with_extension("wittyseek");
    std::fs::create_dir(&ours).unwrap();
    std::fs::write(ours.join("80-0002.jpg"), "someone's own").unwrap();
    let making = w.films().join("Salt.wittyseek.making");
    std::fs::create_dir(&making).unwrap();
    std::fs::write(making.join("80-0001.jpg"), "left from a power cut").unwrap();
    let id = w.scan().await;
    let rep = w.gather(id, &w.options()).await;
    assert_eq!((rep.previews, rep.previews_left, rep.retired), (0, 1, 0), "{rep:?}");
    assert!(rep.left[0].why.contains("80-0002.jpg"), "{rep:?}");
    assert_eq!(std::fs::read(ours.join("80-0002.jpg")).unwrap(), b"someone's own");
    assert!(!making.exists() && set.join("0.jpg").is_file());

    std::fs::remove_dir_all(&ours).unwrap();
    #[cfg(unix)]
    {
        let away = tempfile::tempdir().unwrap();
        std::fs::rename(set.join("1.jpg"), away.path().join("1.jpg")).unwrap();
        std::os::unix::fs::symlink(away.path().join("1.jpg"), set.join("1.jpg")).unwrap();
        let rep = w.gather(id, &w.options()).await;
        assert_eq!((rep.previews, rep.previews_left), (0, 1), "a sheet that is a link: {rep:?}");
        std::fs::remove_file(set.join("1.jpg")).unwrap();
        std::fs::rename(away.path().join("1.jpg"), set.join("1.jpg")).unwrap();
        // Our folder is a link that leads elsewhere.
        std::os::unix::fs::symlink(away.path(), &ours).unwrap();
        let rep = w.gather(id, &w.options()).await;
        assert_eq!((rep.previews, rep.previews_left, rep.retired), (0, 1, 0), "{rep:?}");
        assert_eq!(std::fs::read_dir(away.path()).unwrap().count(), 0, "nothing is written through it");
        std::fs::remove_file(&ours).unwrap();
    }

    // An older one ending in .bak is someone's way back: it isn't written over.
    std::fs::create_dir(w.films().join("Salt.trickplay.bak")).unwrap();
    let rep = w.gather(id, &w.options()).await;
    assert_eq!((rep.previews, rep.previews_left, rep.retired), (1, 1, 0), "{rep:?}");
    assert!(set.join("0.jpg").is_file());

    // Saving beside the media is off, or nobody can match them: they stay.
    let off = w.gather(id, &ConvertOptions { beside: false, ..w.options() }).await;
    assert_eq!((off.previews, off.previews_left), (0, 1), "{off:?}");
}
