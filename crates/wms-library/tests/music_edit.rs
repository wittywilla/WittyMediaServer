// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Changing music by hand, over real scans of made-up files: names and folders say what the songs are, as they have no
//! tags.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use wms_core::{Core, LibraryDraft, LibraryKind};
use wms_db::Db;
use wms_library::{
    Error, Library, MusicDetails, MusicEdited, MusicKind, ScanConfig, ScanHooks, ScanMode, Scanner, Sources, Started,
    UndoneBatch,
};
use wms_metadata::{Config, FixtureFetch};
use wms_pictures::ImageCache;

const HERE: wms_core::Origin = wms_core::Origin {
    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
    here: true,
    home: true,
    secure: false,
    proxied: false,
};

struct Quiet;

impl ScanHooks for Quiet {
    async fn describe(&self, _library: i64, _items: Vec<i64>, _full: bool) {}
    async fn finished(&self, _library: i64) {}
}

struct World {
    dir: tempfile::TempDir,
    db: Db,
    library: Library,
    admin: wms_core::Viewer,
    scanner: Scanner,
    id: i64,
    s: Sources,
}

/// A library of two artists: Ada Lowe with First Light (two songs) and Second (one), and Tin Lantern with Harbour.
async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let signed =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let admin = core.viewer(&signed.token).await.unwrap().unwrap();
    core.finish_first_run("0.10.0").await.unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let root = dir.path().join("music");
    for f in [
        "Ada Lowe/First Light/01 Dawn.mp3",
        "Ada Lowe/First Light/02 Noon.mp3",
        "Ada Lowe/Second/01 Dusk.mp3",
        "Tin Lantern/Harbour/01 Anchor.mp3",
    ] {
        song(&root.join(f));
    }
    let draft = LibraryDraft {
        name: "Tunes".into(),
        kind: LibraryKind::Music,
        folders: vec![root.to_string_lossy().into_owned()],
    };
    let id = core.create_library(draft).await.unwrap().id;
    let scanner = Scanner::new(library.clone(), Quiet, ScanConfig::default());
    let fetch = Arc::new(FixtureFetch::new());
    let meta = Arc::new(wms_metadata::Sources::new(Config::default(), fetch.clone()));
    let s = Sources::new(meta, fetch, ImageCache::new(dir.path().join("images")));
    let w = World { dir, db, library, admin, scanner, id, s };
    w.scan(ScanMode::Changes).await;
    w
}

/// A file with nothing to hear in it.
fn song(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, path.to_string_lossy().as_bytes()).unwrap();
}

impl World {
    fn root(&self) -> PathBuf {
        self.dir.path().join("music")
    }

    async fn scan(&self, mode: ScanMode) {
        assert_eq!(self.scanner.start(self.id, mode).await.unwrap(), Started::Started);
        for _ in 0..1500 {
            if !self.scanner.running(self.id) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the scan never ended");
    }

    async fn rows(&self, sql: &str) -> Vec<String> {
        let sql = sql.to_owned();
        self.db
            .read(move |c| {
                let mut q = c.prepare(&sql)?;
                let rows = q.query_map([], |r| r.get::<_, Option<String>>(0))?;
                Ok::<_, Error>(rows.map(|r| r.map(Option::unwrap_or_default)).collect::<Result<Vec<_>, _>>()?)
            })
            .await
            .unwrap()
    }

    /// Everything there, one line for each song: artist / album / song.
    async fn tree(&self) -> Vec<String> {
        self.rows(
            "SELECT ar.title || ' / ' || al.title || ' / ' || i.title FROM items i JOIN items al ON al.id = i.parent_id
             JOIN items ar ON ar.id = al.parent_id WHERE i.kind = 'track' AND i.missing = 0 ORDER BY 1",
        )
        .await
    }

    /// The albums, or artists, that people see.
    async fn shown(&self, kind: &str) -> Vec<String> {
        self.rows(&format!("SELECT title FROM items WHERE kind = '{kind}' AND missing = 0 ORDER BY title")).await
    }

    async fn id_of(&self, kind: &str, title: &str) -> i64 {
        let sql =
            format!("SELECT CAST(id AS TEXT) FROM items WHERE kind = '{kind}' AND title = '{title}' AND missing = 0");
        let found = self.rows(&sql).await;
        assert_eq!(found.len(), 1, "one {kind} called {title}: {found:?}");
        found[0].parse().unwrap()
    }

    async fn edit(&self, kind: MusicKind, ids: &[i64], set: &[(&str, &str)]) -> Result<MusicEdited, Error> {
        let set = set.iter().map(|(f, v)| ((*f).to_owned(), (*v).to_owned())).collect();
        self.library.edit_music(&self.admin, kind, ids, set, Vec::new(), &self.s).await
    }

    async fn put_back(&self, kind: MusicKind, ids: &[i64], fields: &[&str]) -> MusicEdited {
        let fields = fields.iter().map(|f| (*f).to_owned()).collect();
        self.library.edit_music(&self.admin, kind, ids, Vec::new(), fields, &self.s).await.unwrap()
    }

    async fn undo(&self, batch: &str) {
        assert!(matches!(self.library.undo_batch(batch).await.unwrap(), UndoneBatch::Undone(_)));
    }

    async fn details(&self, kind: MusicKind, ids: &[i64]) -> MusicDetails {
        self.library.music_details(&self.admin, kind, ids).await.unwrap()
    }
}

fn field<'a>(d: &'a MusicDetails, name: &str) -> &'a wms_library::MusicField {
    d.fields.iter().find(|f| f.name == name).unwrap()
}

fn problem(r: Result<MusicEdited, Error>) -> String {
    match r {
        Err(Error::Invalid { field, .. }) => field,
        other => panic!("expected what is wrong, not {other:?}"),
    }
}

const AT_FIRST: [&str; 4] = [
    "Ada Lowe / First Light / Dawn",
    "Ada Lowe / First Light / Noon",
    "Ada Lowe / Second / Dusk",
    "Tin Lantern / Harbour / Anchor",
];

/// A PNG of one color.
fn png(shade: u8) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([shade, 20, 90])).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[tokio::test]
async fn a_songs_details_stay_whatever_a_scan_reads_and_can_be_put_back() {
    let w = world().await;
    let dawn = w.id_of("track", "Dawn").await;
    let d = w.details(MusicKind::Song, &[dawn]).await;
    assert_eq!((d.songs, d.name.as_str(), d.artist.as_str(), d.library), (1, "Dawn", "Ada Lowe", w.id));
    assert_eq!(field(&d, "album").value, "First Light");
    assert_eq!(field(&d, "track").value, "1");
    assert!(d.fields.iter().all(|f| !f.yours && !f.mixed));

    let set = [
        ("title", " The  Dawn "),
        ("artist", "Ada Lowe; Tin Lantern"),
        ("track", "07"),
        ("disc", "2"),
        ("year", "1987"),
        ("genres", "Folk|folk|Quiet"),
        ("composer", "Bea Quill"),
    ];
    let done = w.edit(MusicKind::Song, &[dawn], &set).await.unwrap();
    assert_eq!(done.place.id, dawn);
    let check = async || {
        let d = w.details(MusicKind::Song, &[dawn]).await;
        for (name, value) in [
            ("title", "The Dawn"),
            ("sortTitle", "Dawn"),
            ("artist", "Ada Lowe; Tin Lantern"),
            ("album", "First Light"),
            ("track", "7"),
            ("disc", "2"),
            ("year", "1987"),
            ("genres", "Folk|Quiet"),
            ("composer", "Bea Quill"),
        ] {
            assert!(field(&d, name).value.eq_ignore_ascii_case(value), "{name}: {:?}", field(&d, name));
        }
        assert_eq!(field(&d, "title").original.as_deref(), Some("Dawn"));
        assert!(field(&d, "year").yours && !field(&d, "album").yours);
    };
    check().await;
    // Neither a scan for changes, a full one, nor a file that changed takes it away.
    w.scan(ScanMode::Changes).await;
    check().await;
    w.scan(ScanMode::Full).await;
    check().await;
    std::fs::write(
        w.root().join("Ada Lowe/First Light/01 Dawn.mp3"),
        b"longer than it was before, by a good deal more than that",
    )
    .unwrap();
    w.scan(ScanMode::Changes).await;
    check().await;
    // The album doesn't take one song's year.
    assert_eq!(
        w.rows("SELECT coalesce(year, 'none') FROM items WHERE kind = 'album' AND title = 'First Light'").await,
        ["none"]
    );

    w.put_back(MusicKind::Song, &[dawn], &["title", "year"]).await;
    let d = w.details(MusicKind::Song, &[dawn]).await;
    assert_eq!((field(&d, "title").value.as_str(), field(&d, "year").value.as_str()), ("Dawn", ""));
    assert_eq!(field(&d, "track").value, "7", "the rest stays");
    // An empty field is a choice too.
    w.edit(MusicKind::Song, &[dawn], &[("track", "")]).await.unwrap();
    w.scan(ScanMode::Full).await;
    assert_eq!(field(&w.details(MusicKind::Song, &[dawn]).await, "track").value, "");
}

#[tokio::test]
async fn many_songs_change_only_in_what_was_typed() {
    let w = world().await;
    let (dawn, noon, dusk) =
        (w.id_of("track", "Dawn").await, w.id_of("track", "Noon").await, w.id_of("track", "Dusk").await);
    let ids = [dawn, noon, dusk];
    let d = w.details(MusicKind::Song, &ids).await;
    assert_eq!(d.songs, 3);
    assert!(field(&d, "album").mixed && field(&d, "album").value.is_empty());
    assert!(!field(&d, "albumArtist").mixed);
    assert!(d.fields.iter().all(|f| f.name != "title"), "each has a title of its own");
    let done = w.edit(MusicKind::Song, &ids, &[("year", "2001"), ("genres", "Folk")]).await.unwrap();
    assert_eq!(done.songs, 3);
    assert_eq!(w.tree().await, AT_FIRST, "their albums stay");
    let history = w.library.meta_history(10).await.unwrap();
    assert_eq!((history[0].action.as_str(), history[0].count), ("bulk", 3));
    w.undo(&done.batch).await;
    let d = w.details(MusicKind::Song, &ids).await;
    assert!(d.fields.iter().all(|f| !f.yours));
    assert_eq!(field(&d, "year").value, "");
    assert_eq!(w.library.undo_batch(&done.batch).await.unwrap(), UndoneBatch::AlreadyUndone);
}

#[tokio::test]
async fn a_renamed_album_is_the_same_album_and_new_songs_join_it() {
    let w = world().await;
    let album = w.id_of("album", "First Light").await;
    let set = [("title", "Morning"), ("sortTitle", "aaa"), ("year", "1999")];
    let done = w.edit(MusicKind::Album, &[album], &set).await.unwrap();
    assert_eq!((done.songs, done.place.id, done.place.album.as_str()), (2, album, "Morning"));
    assert_eq!(done.place.artist, "Ada Lowe");
    let after = ["Ada Lowe / Morning / Dawn", "Ada Lowe / Morning / Noon", AT_FIRST[2], AT_FIRST[3]];
    assert_eq!(w.tree().await, after);
    // A song added to the folder later still says the old name.
    song(&w.root().join("Ada Lowe/First Light/03 Late.mp3"));
    for mode in [ScanMode::Changes, ScanMode::Full] {
        w.scan(mode).await;
        assert_eq!(w.shown("album").await, ["Harbour", "Morning", "Second"], "no second album");
        assert_eq!(w.id_of("album", "Morning").await, album);
        assert_eq!(w.tree().await.iter().filter(|t| t.starts_with("Ada Lowe / Morning")).count(), 3);
        assert_eq!(w.rows("SELECT sort_title FROM items WHERE title = 'Morning'").await, ["aaa"]);
        assert_eq!(w.rows("SELECT CAST(year AS TEXT) FROM items WHERE title = 'Morning'").await, ["1999"]);
    }
    // Renamed again, the old name still leads to it.
    w.edit(MusicKind::Album, &[album], &[("title", "Daybreak")]).await.unwrap();
    song(&w.root().join("Ada Lowe/First Light/04 Later.mp3"));
    w.scan(ScanMode::Changes).await;
    assert_eq!(w.shown("album").await, ["Daybreak", "Harbour", "Second"]);
    // Put back, everything is as the files say.
    let back = w.put_back(MusicKind::Album, &[album], &["title", "sortTitle", "year"]).await;
    assert_eq!((back.place.id, back.place.album.as_str()), (album, "First Light"));
    for mode in [ScanMode::Changes, ScanMode::Full] {
        w.scan(mode).await;
        assert_eq!(w.shown("album").await, ["First Light", "Harbour", "Second"]);
    }
    assert!(w.rows("SELECT key FROM music_names").await.is_empty());
}

#[tokio::test]
async fn an_album_renamed_to_another_joins_it_and_undo_parts_them() {
    let w = world().await;
    let (first, second) = (w.id_of("album", "First Light").await, w.id_of("album", "Second").await);
    let done = w.edit(MusicKind::Album, &[second], &[("title", "first light")]).await.unwrap();
    assert_eq!(done.place.id, first, "it is the one that had the name");
    assert_eq!(w.shown("album").await, ["First Light", "Harbour"]);
    w.scan(ScanMode::Full).await;
    assert_eq!(w.shown("album").await, ["First Light", "Harbour"]);
    assert_eq!(w.tree().await[2], "Ada Lowe / First Light / Noon");
    w.undo(&done.batch).await;
    assert_eq!(w.tree().await, AT_FIRST);
    assert_eq!(w.id_of("album", "Second").await, second);
    w.scan(ScanMode::Full).await;
    assert_eq!(w.tree().await, AT_FIRST);
    assert_eq!(w.id_of("album", "Second").await, second, "the same album as ever");
}

#[tokio::test]
async fn a_renamed_artist_takes_every_album_along() {
    let w = world().await;
    let ada = w.id_of("artist", "Ada Lowe").await;
    let second = w.id_of("album", "Second").await;
    let done = w.edit(MusicKind::Artist, &[ada], &[("title", "Ada Lowell")]).await.unwrap();
    assert_eq!((done.songs, done.place.id, done.place.artist.as_str()), (3, ada, "Ada Lowell"));
    song(&w.root().join("Ada Lowe/Third/01 Rain.mp3"));
    for mode in [ScanMode::Changes, ScanMode::Full] {
        w.scan(mode).await;
        assert_eq!(w.shown("artist").await, ["Ada Lowell", "Tin Lantern"]);
        assert_eq!(w.shown("album").await, ["First Light", "Harbour", "Second", "Third"]);
        assert_eq!(w.id_of("album", "Second").await, second);
    }
    let by = "SELECT DISTINCT artist || '/' || album_artist FROM items WHERE kind IN ('track', 'album') AND album != 'Harbour'";
    assert_eq!(w.rows(by).await, ["Ada Lowell/Ada Lowell"], "also under each song");
    // Into an artist that is there: their albums come together, and undo parts them.
    let ada = w.id_of("artist", "Ada Lowell").await;
    let tin = w.id_of("artist", "Tin Lantern").await;
    let joined = w.edit(MusicKind::Artist, &[ada], &[("title", "Tin Lantern")]).await.unwrap();
    assert_eq!(joined.place.id, tin);
    assert_eq!(w.shown("artist").await, ["Tin Lantern"]);
    w.scan(ScanMode::Full).await;
    assert_eq!(w.shown("artist").await, ["Tin Lantern"]);
    w.undo(&joined.batch).await;
    w.scan(ScanMode::Full).await;
    assert_eq!(w.shown("artist").await, ["Ada Lowell", "Tin Lantern"]);
    assert_eq!(w.id_of("artist", "Ada Lowell").await, ada);
    w.put_back(MusicKind::Artist, &[ada], &["title"]).await;
    w.scan(ScanMode::Full).await;
    assert_eq!(w.shown("artist").await, ["Ada Lowe", "Tin Lantern"]);
    assert_eq!(w.tree().await[..3], AT_FIRST[..3]);
}

#[tokio::test]
async fn undo_takes_along_what_joined_since() {
    let w = world().await;
    let album = w.id_of("album", "Second").await;
    let done = w.edit(MusicKind::Album, &[album], &[("title", "Evening")]).await.unwrap();
    song(&w.root().join("Ada Lowe/Second/02 Moth.mp3"));
    w.scan(ScanMode::Changes).await;
    assert!(w.tree().await.contains(&"Ada Lowe / Evening / Moth".to_owned()));
    w.undo(&done.batch).await;
    let there = w.tree().await;
    assert!(there.contains(&"Ada Lowe / Second / Moth".to_owned()), "{there:?}");
    assert_eq!(w.shown("album").await, ["First Light", "Harbour", "Second"]);
    assert_eq!(w.rows("SELECT DISTINCT album FROM items WHERE title IN ('Moth', 'Dusk')").await, ["Second"]);
    w.scan(ScanMode::Full).await;
    assert_eq!(w.tree().await, there);
}

#[tokio::test]
async fn songs_move_between_albums_and_leave_no_empty_one() {
    let w = world().await;
    let (noon, dusk) = (w.id_of("track", "Noon").await, w.id_of("track", "Dusk").await);
    // One of two: a new album is made for it.
    let one = w.edit(MusicKind::Song, &[noon], &[("album", "Singles")]).await.unwrap();
    assert_eq!(w.shown("album").await, ["First Light", "Harbour", "Second", "Singles"]);
    // And the only one of an album into that: the empty album goes.
    let two = w.edit(MusicKind::Song, &[dusk], &[("album", "singles")]).await.unwrap();
    assert_eq!(w.shown("album").await, ["First Light", "Harbour", "Singles"], "written as it was");
    assert_eq!(w.rows("SELECT album FROM items WHERE title = 'Dusk'").await, ["Singles"]);
    for mode in [ScanMode::Changes, ScanMode::Full] {
        w.scan(mode).await;
        assert_eq!(w.shown("album").await, ["First Light", "Harbour", "Singles"]);
    }
    w.undo(&two.batch).await;
    w.undo(&one.batch).await;
    assert_eq!(w.tree().await, AT_FIRST);
    w.scan(ScanMode::Full).await;
    assert_eq!(w.tree().await, AT_FIRST);
    // To another artist's album.
    w.edit(MusicKind::Song, &[noon], &[("albumArtist", "Tin Lantern"), ("album", "Harbour")]).await.unwrap();
    w.scan(ScanMode::Full).await;
    assert!(w.tree().await.contains(&"Tin Lantern / Harbour / Noon".to_owned()));
    assert_eq!(w.shown("album").await, ["First Light", "Harbour", "Second"]);
}

#[tokio::test]
async fn a_chosen_picture_stays_and_comes_off_again() {
    let w = world().await;
    std::fs::write(w.root().join("Ada Lowe/First Light/cover.png"), png(10)).unwrap();
    w.scan(ScanMode::Full).await;
    let album = w.id_of("album", "First Light").await;
    let cover = "SELECT p.source FROM item_pictures p JOIN items i ON i.id = p.item_id WHERE i.title = 'First Light'";
    assert_eq!(w.rows(cover).await, ["beside"]);
    let staged = w.library.stage_picture(png(200), &w.s).await.unwrap();
    let done = w.edit(MusicKind::Album, &[album], &[("picture", &staged)]).await.unwrap();
    w.scan(ScanMode::Full).await;
    assert_eq!(w.rows(cover).await, ["you"]);
    let d = w.details(MusicKind::Album, &[album]).await;
    assert!(d.picture_yours && d.picture == Some(album));
    w.undo(&done.batch).await;
    assert_eq!(w.rows(cover).await, ["beside"]);
    w.edit(MusicKind::Album, &[album], &[("picture", &staged), ("title", "Morning")]).await.unwrap();
    w.put_back(MusicKind::Album, &[album], &["picture", "title"]).await;
    assert_eq!(w.rows(cover).await, ["beside"]);
    // An artist, and a song with a picture of its own; a later change to its words keeps what was there before.
    let ada = w.id_of("artist", "Ada Lowe").await;
    let dawn = w.id_of("track", "Dawn").await;
    w.edit(MusicKind::Artist, &[ada], &[("picture", &staged)]).await.unwrap();
    w.edit(MusicKind::Song, &[dawn], &[("picture", &staged)]).await.unwrap();
    w.edit(MusicKind::Song, &[dawn], &[("year", "2000")]).await.unwrap();
    assert!(w.details(MusicKind::Song, &[dawn]).await.picture_yours);
    w.put_back(MusicKind::Song, &[dawn], &["picture"]).await;
    let d = w.details(MusicKind::Song, &[dawn]).await;
    assert!(!d.picture_yours && d.picture == Some(album), "the album's shows again");
    assert_eq!(field(&d, "year").value, "2000");
    // Not just any file.
    assert_eq!(problem(w.edit(MusicKind::Album, &[album], &[("picture", "/etc/hosts")]).await), "fields");
}

#[tokio::test]
async fn what_is_wrong_is_said_and_nothing_changes() {
    let w = world().await;
    let (dawn, album) = (w.id_of("track", "Dawn").await, w.id_of("album", "Second").await);
    for (name, value) in [("title", "  "), ("year", "87"), ("year", "soon"), ("track", "-1"), ("rating", "5")] {
        assert_eq!(problem(w.edit(MusicKind::Song, &[dawn], &[("disc", "1"), (name, value)]).await), name);
    }
    assert_eq!(problem(w.edit(MusicKind::Album, &[album], &[("title", "")]).await), "title");
    assert_eq!(problem(w.edit(MusicKind::Album, &[album], &[("track", "1")]).await), "track");
    assert_eq!(problem(w.edit(MusicKind::Song, &[], &[("year", "1999")]).await), "ids");
    assert_eq!(problem(w.edit(MusicKind::Song, &[dawn], &[]).await), "set");
    assert!(matches!(w.edit(MusicKind::Song, &[album], &[("year", "1999")]).await, Err(Error::NotFound)));
    assert!(w.details(MusicKind::Song, &[dawn]).await.fields.iter().all(|f| !f.yours));
}

#[tokio::test]
async fn the_wittyaudio_beside_a_song_says_it_too() {
    let w = world().await;
    let file = w.root().join("Ada Lowe/First Light/01 Dawn.wittyaudio");
    let of = |p: &Path| witty_format::Package::load(&std::fs::read(p).unwrap()).unwrap();
    let dawn = w.id_of("track", "Dawn").await;
    let before = std::fs::read(w.root().join("Ada Lowe/First Light/01 Dawn.mp3")).unwrap();
    let keep = async |batch: &str| {
        let touched = w.library.music_touched(batch).await.unwrap();
        w.library.save_music_info(&touched, "Owner", "1", "2026-12-25T00:00:00Z", &w.s).await.unwrap()
    };
    let set = [("title", "The Dawn"), ("artist", "Ada Lowe; Bea Quill"), ("composer", "Bea Quill"), ("year", "1987")];
    let done = w.edit(MusicKind::Song, &[dawn], &set).await.unwrap();
    assert!(!file.exists(), "only when asked to");
    assert_eq!(keep(&done.batch).await, 1);
    let details = witty_format::audio::details(&of(&file).doc);
    assert_eq!(details.title.as_deref(), Some("The Dawn"));
    assert_eq!(details.artists, ["Ada Lowe", "Bea Quill"]);
    assert_eq!(details.year, Some(1987));
    assert_eq!(details.album, None, "only what was set");
    let manifest = of(&file).doc.manifest;
    assert_eq!(manifest["credits"][0]["role"], "composer");
    assert_eq!(manifest["people"][0]["name"], "Bea Quill");
    // Undone, it is out of the file again.
    w.undo(&done.batch).await;
    assert_eq!(keep(&done.batch).await, 1);
    let manifest = of(&file).doc.manifest;
    assert!(!manifest.contains_key("details") && !manifest.contains_key("credits"), "{manifest:?}");
    // An album has a file of its own, with its cover.
    let album = w.id_of("album", "Second").await;
    let staged = w.library.stage_picture(png(77), &w.s).await.unwrap();
    let done = w.edit(MusicKind::Album, &[album], &[("title", "Evening"), ("picture", &staged)]).await.unwrap();
    assert!(keep(&done.batch).await >= 1);
    let info = of(&w.root().join("Ada Lowe/Second/album.wittyaudio"));
    assert_eq!(witty_format::audio::details(&info.doc).title.as_deref(), Some("Evening"));
    assert_eq!(info.pictures_of("poster").len(), 1);
    // The music itself is never written to.
    assert_eq!(std::fs::read(w.root().join("Ada Lowe/First Light/01 Dawn.mp3")).unwrap(), before);
}
