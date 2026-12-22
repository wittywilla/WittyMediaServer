// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files a module writes beside an item (files.writeBeside).

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

use wms_core::{Core, LibraryDraft, LibraryKind};
use wms_db::Db;
use wms_library::{BesidePatterns, Error, Library};

const HERE: wms_core::Origin = wms_core::Origin {
    address: std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
    here: true,
    home: true,
    secure: false,
    proxied: false,
};

struct World {
    _dir: tempfile::TempDir,
    library: Library,
    item: i64,
    folder: std::path::PathBuf,
    other_item: i64,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let games = dir.path().join("games");
    std::fs::create_dir_all(games.join("two")).unwrap();
    std::fs::write(games.join("a.rom"), b"abc").unwrap();
    std::fs::write(games.join("two").join("b.rom"), b"abc").unwrap();
    let lib = core
        .create_library(LibraryDraft {
            name: "Games".into(),
            kind: LibraryKind::Games,
            folders: vec![games.to_string_lossy().into_owned()],
        })
        .await
        .unwrap()
        .id;
    let (a, b) = (games.join("a.rom"), games.join("two").join("b.rom"));
    let ids = db
        .write(move |tx| {
            let mut ids = Vec::new();
            for (n, p) in [a, b].iter().enumerate() {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, added_at, updated_at)
                     VALUES (?1, 'video', ?2, 'Rom', 'rom', 0, 0, 0)",
                    wms_db::rusqlite::params![lib, format!("k{n}")],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 3, 0)",
                    wms_db::rusqlite::params![id, p.to_string_lossy()],
                )?;
                ids.push(id);
            }
            Ok::<_, wms_db::Error>(ids)
        })
        .await
        .unwrap();
    World { _dir: dir, library, item: ids[0], other_item: ids[1], folder: games }
}

fn patterns() -> BesidePatterns {
    BesidePatterns::new(&["*.sav".to_owned(), "state.json".to_owned()]).unwrap()
}

#[tokio::test]
async fn a_module_writes_reads_and_deletes_only_what_it_wrote_in_the_items_own_folder() {
    let w = world().await;
    let p = patterns();
    // A new file is made in the item's folder, and read back.
    w.library.beside_put("play", &p, w.item, "game.sav", b"one".to_vec()).await.unwrap();
    assert_eq!(std::fs::read(w.folder.join("game.sav")).unwrap(), b"one");
    assert_eq!(w.library.beside_get("play", &p, w.item, "game.sav").await.unwrap(), b"one");
    assert!(matches!(w.library.beside_get("other", &p, w.item, "game.sav").await, Err(Error::NotFound)));
    // The file it wrote it may replace; nothing half written is left behind.
    w.library.beside_put("play", &p, w.item, "game.sav", b"two".to_vec()).await.unwrap();
    assert_eq!(std::fs::read(w.folder.join("game.sav")).unwrap(), b"two");
    let names: Vec<String> =
        std::fs::read_dir(&w.folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    assert!(names.iter().all(|n| !n.ends_with(".wms-part")), "{names:?}");
    // Another module may not touch it; nor may a module touch a file that was already there.
    assert!(matches!(
        w.library.beside_put("other", &p, w.item, "game.sav", b"x".to_vec()).await,
        Err(Error::Conflict(_))
    ));
    assert!(matches!(w.library.beside_delete("other", &p, w.item, "game.sav").await, Err(Error::Conflict(_))));
    std::fs::write(w.folder.join("mine.sav"), b"theirs").unwrap();
    assert!(matches!(
        w.library.beside_put("play", &p, w.item, "mine.sav", b"x".to_vec()).await,
        Err(Error::Conflict(_))
    ));
    assert!(matches!(w.library.beside_delete("play", &p, w.item, "mine.sav").await, Err(Error::Conflict(_))));
    assert_eq!(std::fs::read(w.folder.join("mine.sav")).unwrap(), b"theirs");
    // The other item's folder is its own.
    w.library.beside_put("play", &p, w.other_item, "game.sav", b"b".to_vec()).await.unwrap();
    assert_eq!(std::fs::read(w.folder.join("two").join("game.sav")).unwrap(), b"b");
    // Delete what it wrote; a second time there is nothing.
    w.library.beside_delete("play", &p, w.item, "game.sav").await.unwrap();
    assert!(!w.folder.join("game.sav").exists());
    assert!(matches!(w.library.beside_delete("play", &p, w.item, "game.sav").await, Err(Error::NotFound)));
    assert!(matches!(w.library.beside_get("play", &p, w.item, "game.sav").await, Err(Error::NotFound)));
}

#[tokio::test]
async fn names_outside_the_patterns_folders_links_and_big_bodies_are_refused() {
    let w = world().await;
    let p = patterns();
    for name in ["game.exe", "../escape.sav", "a/b.sav", "..", "", "state.JSON"] {
        let r = w.library.beside_put("play", &p, w.item, name, b"x".to_vec()).await;
        assert!(matches!(r, Err(Error::Invalid { .. })), "{name}: {r:?}");
    }
    let big = vec![0u8; wms_library::MAX_BESIDE_BYTES + 1];
    assert!(matches!(w.library.beside_put("play", &p, w.item, "big.sav", big).await, Err(Error::Invalid { .. })));
    let just = vec![0u8; wms_library::MAX_BESIDE_BYTES];
    w.library.beside_put("play", &p, w.item, "just.sav", just).await.unwrap();
    assert!(matches!(w.library.beside_put("play", &p, 9999, "game.sav", b"x".to_vec()).await, Err(Error::NotFound)));
    #[cfg(unix)]
    {
        // A link in the name's place is not followed, and is not the module's.
        std::os::unix::fs::symlink("/etc/hostname", w.folder.join("link.sav")).unwrap();
        assert!(matches!(
            w.library.beside_put("play", &p, w.item, "link.sav", b"x".to_vec()).await,
            Err(Error::Conflict(_))
        ));
        assert!(matches!(w.library.beside_get("play", &p, w.item, "link.sav").await, Err(Error::NotFound)));
    }
}
