// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tidying music, over real scans of made-up files with tags that disagree.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use wms_core::{Core, LibraryDraft, LibraryKind};
use wms_db::Db;
use wms_library::{
    Error, Library, MusicTidy, ScanConfig, ScanHooks, ScanMode, Scanner, Started, TidyKind, TidyProposal, UndoneBatch,
};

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
    core: Core,
    db: Db,
    library: Library,
    admin: wms_core::Viewer,
    scanner: Scanner,
    id: i64,
}

/// A song with these tags; an empty one is left out.
fn song(path: &Path, title: &str, artist: &str, album: &str, owner: &str) {
    let number: String = title.chars().take_while(char::is_ascii_digit).collect();
    let mut frames = Vec::new();
    for (id, value) in [("TIT2", title), ("TPE1", artist), ("TALB", album), ("TPE2", owner), ("TRCK", &number)] {
        if !value.is_empty() {
            frames.extend_from_slice(id.as_bytes());
            frames.extend([0, 0, 0, u8::try_from(value.len() + 1).unwrap(), 0, 0, 3]);
            frames.extend_from_slice(value.as_bytes());
        }
    }
    let size = frames.len();
    let mut all = b"ID3\x04\0\0\0\0".to_vec();
    all.extend([(size >> 7) as u8, (size & 0x7f) as u8]);
    all.extend(frames);
    // Something of its own after the tags, so no two files are the same.
    all.extend(path.to_string_lossy().as_bytes());
    all.extend([0; 256]);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, all).unwrap();
}

/// Where, title with its number before it, artist, album, album artist.
const MESSY: [(&str, &str, &str, &str, &str); 36] = [
    // The third lost its album; the ninth has a number that doesn't follow, and stays.
    ("Ada Lowe/First Light", "1 Dawn", "Ada Lowe", "First Light", ""),
    ("Ada Lowe/First Light", "2 Noon", "Ada Lowe", "First Light", ""),
    ("Ada Lowe/First Light", "3 Dusk", "Ada Lowe", "Unknown Album", ""),
    ("Ada Lowe/First Light", "4 Night", "Ada Lowe", "First Light", ""),
    ("Ada Lowe/First Light", "9 Stray", "Ada Lowe", "Unknown Album", ""),
    // A song with no album at all is named after the folder.
    ("Tin Lantern/Harbour (1999)", "1 Anchor", "Tin Lantern", "Harbour", ""),
    ("Tin Lantern/Harbour (1999)", "2 Buoy", "Tin Lantern", "Harbour", ""),
    ("Tin Lantern/Harbour (1999)", "3 Cable", "Tin Lantern", "", ""),
    // One album in two folders, written in two ways.
    ("Bea Quill/a", "1 Slow", "Bea Quill", "Evening, Slowly", ""),
    ("Bea Quill/a", "2 Slower", "Bea Quill", "Evening, Slowly", ""),
    ("Bea Quill/a", "3 Slowest", "Bea Quill", "Evening, Slowly", ""),
    ("Bea Quill/b", "4 Still", "Bea Quill", "Evening Slowly", ""),
    // A disc each.
    ("Bea Quill/c", "1 Intro", "Bea Quill", "Storm (Disc 1)", ""),
    ("Bea Quill/c", "2 Wind", "Bea Quill", "Storm (Disc 1)", ""),
    ("Bea Quill/d", "1 Intro", "Bea Quill", "Storm (Disc 2)", ""),
    ("Bea Quill/d", "2 Rain", "Bea Quill", "Storm (Disc 2)", ""),
    // Two copies of one album are not two parts of it.
    ("Bea Quill/e", "1 Sun", "Bea Quill", "Daylight!", ""),
    ("Bea Quill/f", "1 Sun", "Bea Quill", "Daylight", ""),
    // A name of its own.
    ("Bea Quill/g", "1 Sun", "Bea Quill", "Daylight (Live)", ""),
    // One artist, twice; and two short names that may be two.
    ("The Paper Boats/Reeds", "1 Reed", "The Paper Boats", "Reeds", ""),
    ("The Paper Boats/Reeds", "2 Rush", "The Paper Boats", "Reeds", ""),
    ("Paper Boats/Willows", "1 Willow", "Paper Boats", "Willows", ""),
    ("The Kin/One", "1 First", "The Kin", "One", ""),
    ("Kin/Two", "1 Second", "Kin", "Two", ""),
    // With a guest.
    ("Singles/Duet", "1 Duet", "Ada Lowe feat. Tin Lantern", "Duet", ""),
    // One artist under many.
    ("Mixed/Rivers", "1 Source", "Cy Marsh", "Rivers", "Various Artists"),
    ("Mixed/Rivers", "2 Bend", "Cy Marsh", "Rivers", "Various Artists"),
    ("Mixed/Rivers", "3 Mouth", "Cy Marsh feat. Ada Lowe", "Rivers", "Various Artists"),
    ("Mixed/Lakes", "1 Shore", "Cy Marsh", "Lakes", "Various Artists"),
    ("Mixed/Lakes", "2 Reed", "Ada Lowe", "Lakes", "Various Artists"),
    ("Mixed/Lakes", "3 Swan", "Tin Lantern", "Lakes", "Various Artists"),
    // Songs of many albums in one folder say nothing.
    ("Downloads", "1 Odd", "Bea Quill", "Odds", ""),
    ("Downloads", "2 Even", "Bea Quill", "Odds", ""),
    ("Downloads", "1 More", "Cy Marsh", "Ends", ""),
    ("Downloads", "2 Most", "Cy Marsh", "Ends", ""),
    ("Downloads", "3 Lone", "Bea Quill", "Unknown Album", ""),
];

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
    for (at, title, artist, album, owner) in MESSY {
        song(&root.join(at).join(format!("{title}.mp3")), title, artist, album, owner);
    }
    let folders = vec![root.to_string_lossy().into_owned()];
    let draft = LibraryDraft { name: "Tunes".into(), kind: LibraryKind::Music, folders };
    let id = core.create_library(draft).await.unwrap().id;
    let scanner = Scanner::new(library.clone(), Quiet, ScanConfig::default());
    let w = World { dir, core, db, library, admin, scanner, id };
    w.scan(ScanMode::Changes).await;
    w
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

    async fn run(&self, sql: &'static str) {
        self.db.write(move |tx| Ok::<_, Error>(tx.execute_batch(sql)?)).await.unwrap();
    }

    /// Everything there, one line for each song: artist / album / disc / song.
    async fn tree(&self) -> Vec<String> {
        self.db
            .read(|c| {
                let mut q = c.prepare(
                    "SELECT ar.title || ' / ' || al.title || ' / ' || coalesce(i.disc_number, '-') || ' / ' || i.title
                     FROM items i JOIN items al ON al.id = i.parent_id JOIN items ar ON ar.id = al.parent_id
                     WHERE i.kind = 'track' AND i.missing = 0 ORDER BY 1",
                )?;
                Ok::<_, Error>(q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await
            .unwrap()
    }

    async fn tidy(&self) -> MusicTidy {
        self.library.music_tidy(&self.admin, self.id).await.unwrap()
    }

    async fn proposal(&self, name: &str) -> TidyProposal {
        let all = self.tidy().await.proposals;
        all.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("{name} isn't in {all:#?}")).clone()
    }

    async fn accept(&self, key: &str, name: Option<&str>) -> Result<(String, usize), Error> {
        self.library.accept_music_tidy(&self.admin, self.id, key, name).await
    }

    async fn undo(&self, batch: &str) {
        assert!(matches!(self.library.undo_batch(batch).await.unwrap(), UndoneBatch::Undone(_)));
    }

    fn files(&self) -> Vec<Vec<u8>> {
        MESSY.iter().map(|(at, t, ..)| std::fs::read(self.root().join(at).join(format!("{t}.mp3"))).unwrap()).collect()
    }
}

fn short(p: &TidyProposal) -> (TidyKind, &str, &str, Vec<&str>) {
    (p.kind, &p.name, &p.artist, p.items.iter().map(|i| i.title.as_str()).collect())
}

#[tokio::test]
async fn only_what_clearly_belongs_together_is_proposed_and_why() {
    let w = world().await;
    let t = w.tidy().await;
    let got: Vec<_> = t.proposals.iter().map(short).collect();
    assert_eq!(
        got,
        [
            (TidyKind::Songs, "First Light", "Ada Lowe", vec!["3 Dusk"]),
            (TidyKind::Songs, "Harbour", "Tin Lantern", vec!["3 Cable"]),
            (TidyKind::Album, "Evening, Slowly", "Bea Quill", vec!["Evening, Slowly", "Evening Slowly"]),
            (TidyKind::Album, "Storm", "Bea Quill", vec!["Storm (Disc 1)", "Storm (Disc 2)"]),
            (TidyKind::Artist, "The Paper Boats", "", vec!["The Paper Boats", "Paper Boats"]),
            (TidyKind::Guests, "Ada Lowe", "", vec!["Duet"]),
            (TidyKind::OneArtist, "Cy Marsh", "Various Artists", vec!["Rivers"]),
        ]
    );
    assert!(!t.more && t.left.is_empty());
    let why: Vec<_> = t.proposals.iter().map(|p| p.reasons.clone()).collect();
    assert_eq!(why[0], ["sameFolder", "numbersFit", "sameArtist"]);
    assert_eq!(why[1], ["sameFolder", "numbersFit", "folderName", "sameArtist"]);
    assert_eq!(why[2], ["punctuation", "numbersFit"]);
    assert_eq!(why[3], ["discs", "numbersFit"]);
    assert_eq!(why[4], ["the"]);
    assert_eq!(t.proposals[2].names, ["Evening, Slowly", "Evening Slowly"], "the one most songs have is first");
    assert!(t.proposals[0].folder.as_deref().is_some_and(|f| f.ends_with("First Light")));
}

#[tokio::test]
async fn everything_accepted_stays_through_scans_and_undo_takes_it_back() {
    let w = world().await;
    let (before, files) = (w.tree().await, w.files());
    let first: Vec<String> = w.tidy().await.proposals.into_iter().map(|p| p.key).collect();
    let mut batches = Vec::new();
    for key in &first {
        let (batch, songs) = w.accept(key, None).await.unwrap();
        assert!(songs > 0);
        batches.push(batch);
    }
    let tidied = w.tree().await;
    for line in [
        "Ada Lowe / First Light / - / 3 Dusk",
        "Ada Lowe / Unknown Album / - / 9 Stray",
        "Ada Lowe / Duet / - / 1 Duet",
        "Tin Lantern / Harbour / - / 3 Cable",
        "Bea Quill / Evening, Slowly / - / 4 Still",
        "Bea Quill / Storm / 1 / 2 Wind",
        "Bea Quill / Storm / 2 / 2 Rain",
        "The Paper Boats / Willows / - / 1 Willow",
        "Cy Marsh / Rivers / - / 3 Mouth",
    ] {
        assert!(tidied.iter().any(|t| t == line), "{line} isn't in {tidied:#?}");
    }
    assert!(w.tidy().await.proposals.is_empty());
    for mode in [ScanMode::Changes, ScanMode::Full] {
        w.scan(mode).await;
        assert_eq!(w.tree().await, tidied);
        assert!(w.tidy().await.proposals.is_empty());
    }
    // Who performs a song is still said in full.
    let performers = w.db.read(|c| {
        let mut q = c.prepare("SELECT artist FROM items WHERE kind = 'track' AND artist LIKE '%feat.%' ORDER BY 1")?;
        Ok::<_, Error>(q.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?)
    });
    assert_eq!(performers.await.unwrap(), ["Ada Lowe feat. Tin Lantern", "Cy Marsh feat. Ada Lowe"]);

    let history = w.library.meta_history(10).await.unwrap();
    assert!(history.iter().all(|h| h.action == "tidy") && history.len() == first.len());
    for batch in batches.iter().rev() {
        w.undo(batch).await;
    }
    assert_eq!(w.tree().await, before);
    w.scan(ScanMode::Full).await;
    assert_eq!(w.tree().await, before);
    let again: Vec<String> = w.tidy().await.proposals.into_iter().map(|p| p.key).collect();
    assert_eq!(again, first, "and it is proposed again");
    assert_eq!(w.files(), files, "no music file was written to");
}

#[tokio::test]
async fn what_is_left_is_not_proposed_again_until_it_is_asked_for() {
    let w = world().await;
    let boats = w.proposal("The Paper Boats").await;
    let light = w.proposal("First Light").await;
    for p in [&boats, &light] {
        w.library.leave_music_tidy(&w.admin, w.id, &p.key).await.unwrap();
    }
    for mode in [ScanMode::Changes, ScanMode::Full] {
        w.scan(mode).await;
        let t = w.tidy().await;
        assert!(t.proposals.iter().all(|p| p.key != boats.key && p.key != light.key));
        assert_eq!(t.left.len(), 2);
    }
    assert!(matches!(w.accept(&boats.key, None).await, Err(Error::Conflict(_))), "it isn't proposed");
    let names: Vec<_> = w.tidy().await.left.into_iter().map(|l| (l.kind, l.name, l.artist)).collect();
    assert!(names.contains(&("songs".into(), "First Light".into(), "Ada Lowe".into())), "{names:?}");
    w.library.unleave_music_tidy(&w.admin, w.id, &boats.key).await.unwrap();
    assert_eq!(w.proposal("The Paper Boats").await, boats);
    assert!(matches!(w.library.unleave_music_tidy(&w.admin, w.id, &boats.key).await, Err(Error::NotFound)));
}

#[tokio::test]
async fn another_of_the_names_can_be_chosen() {
    let w = world().await;
    let boats = w.proposal("The Paper Boats").await;
    assert!(matches!(w.accept(&boats.key, Some("Anything")).await, Err(Error::Invalid { .. })));
    let (batch, songs) = w.accept(&boats.key, Some("Paper Boats")).await.unwrap();
    assert_eq!(songs, 2, "only those that change");
    w.scan(ScanMode::Full).await;
    let tree = w.tree().await;
    assert!(tree.contains(&"Paper Boats / Reeds / - / 1 Reed".to_owned()));
    assert!(!tree.iter().any(|t| t.starts_with("The Paper Boats")));
    // A song that comes later with the old name goes along.
    song(&w.root().join("The Paper Boats/Reeds/3 Sedge.mp3"), "3 Sedge", "The Paper Boats", "Reeds", "");
    w.scan(ScanMode::Changes).await;
    assert!(w.tree().await.contains(&"Paper Boats / Reeds / - / 3 Sedge".to_owned()));
    w.undo(&batch).await;
    w.scan(ScanMode::Full).await;
    assert!(w.tree().await.contains(&"The Paper Boats / Reeds / - / 3 Sedge".to_owned()));
}

#[tokio::test]
async fn what_an_administrator_decided_or_cannot_see_is_not_proposed() {
    let w = world().await;
    // Taken out of the library, or out of sight: neither named nor counted.
    w.run("UPDATE items SET hidden = 1 WHERE title IN ('3 Dusk', '4 Still', 'Paper Boats')").await;
    let t = w.tidy().await;
    let said = format!("{t:?}");
    for name in ["3 Dusk", "Evening Slowly", "Paper Boats"] {
        assert!(!said.contains(name), "{name} in {said}");
    }
    // An album someone took off a song by hand stays off.
    w.run("UPDATE items SET hidden = 0; UPDATE items SET locks = '[\"album\"]' WHERE title = '3 Dusk'").await;
    let t = w.tidy().await;
    assert!(!t.proposals.iter().any(|p| p.name == "First Light"));
    assert!(t.proposals.iter().any(|p| p.name == "The Paper Boats"));
    // Only a library of music has any.
    let folder = w.dir.path().join("films");
    std::fs::create_dir_all(&folder).unwrap();
    let folders = vec![folder.to_string_lossy().into_owned()];
    let films = LibraryDraft { name: "Films".into(), kind: LibraryKind::Movies, folders };
    let films = w.core.create_library(films).await.unwrap().id;
    for id in [films, 999] {
        assert!(matches!(w.library.music_tidy(&w.admin, id).await, Err(Error::NotFound)));
    }
}

#[tokio::test]
async fn a_very_large_library_is_looked_through_quickly() {
    let w = world().await;
    w.run(
        "WITH RECURSIVE n (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 20000)
         INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
           SELECT 1000000 + n, (SELECT id FROM libraries), 'artist', 'player no' || n, 'Player No' || n, 'p' || n, 0, 0 FROM n;
         INSERT INTO items (id, library_id, parent_id, kind, key, title, sort_title, album_artist, added_at, updated_at)
           SELECT id + 1000000, library_id, id, 'album', key || char(10) || 'songs', 'Songs', 's', title, 0, 0
             FROM items WHERE id > 1000000 AND kind = 'artist'
           UNION ALL
           SELECT id + 2000000, library_id, id, 'album', key || char(10) || 'songs.', 'Songs.', 's', title, 0, 0
             FROM items WHERE id > 1000000 AND kind = 'artist';
         INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, artist, album_artist, album, number,
             added_at, updated_at)
           SELECT library_id, id, 'track', '/big/' || id || '/1.mp3', 'Tune ' || id, 't', album_artist, album_artist, title,
             id / 1000000, 0, 0 FROM items WHERE id > 1000000 AND kind = 'album';",
    )
    .await;
    let began = std::time::Instant::now();
    let t = w.tidy().await;
    println!("looked through in {:?}", began.elapsed());
    assert_eq!(t.proposals.iter().filter(|p| p.kind == TidyKind::Album).count(), 100, "a page of them at a time");
    assert!(t.more);
    assert!(began.elapsed() < Duration::from_secs(10), "{:?}", began.elapsed());
}
