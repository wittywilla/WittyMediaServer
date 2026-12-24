// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Making room, with real files: what moves, what stays, what comes back and what is deleted, and by whom.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};

use wms_core::{Core, Origin, Viewer};
use wms_db::Db;
use wms_library::{Error, Library, RoomView};

const HERE: Origin =
    Origin { address: IpAddr::V4(Ipv4Addr::LOCALHOST), here: true, home: true, secure: false, proxied: false };

struct World {
    _dir: tempfile::TempDir,
    films: PathBuf,
    db: Db,
    core: Core,
    library: Library,
    owner: Viewer,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let made =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let owner = core.viewer_for(made.account.id).await.unwrap().unwrap();
    let films = std::fs::canonicalize(dir.path()).unwrap().join("films");
    std::fs::create_dir_all(&films).unwrap();
    let root = films.to_string_lossy().into_owned();
    let write = db.write(move |tx| {
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
        tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [&root])?;
        tx.execute("INSERT INTO accounts (id, name, name_key, password_hash, role, created_at) VALUES (7, 'ann', 'ann', '', 'adult', 0)", [])?;
        Ok::<_, wms_db::Error>(())
    });
    write.await.unwrap();
    World { _dir: dir, films, db, core, library, owner }
}

impl World {
    fn file(&self, name: &str) -> PathBuf {
        let path = self.films.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, name).unwrap();
        path
    }

    async fn film(&self, title: &'static str, path: &Path) -> i64 {
        let path = path.to_string_lossy().into_owned();
        let write = self.db.write(move |tx| {
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, genres, added_at, updated_at)
                 VALUES (1, 'movie', ?2, ?1, ?1, '[]', 0, 0)",
                wms_db::rusqlite::params![title, path],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO media_files (item_id, path, size, modified) VALUES (?1, ?2, 1000, 0)",
                wms_db::rusqlite::params![id, path],
            )?;
            Ok::<_, wms_db::Error>(id)
        });
        write.await.unwrap()
    }

    async fn due(&self) {
        let write = self.db.write(|tx| Ok::<_, wms_db::Error>(tx.execute("UPDATE held_titles SET goes_at = 1", [])?));
        write.await.unwrap();
    }
}

#[tokio::test]
async fn a_held_title_takes_its_own_files_along_comes_back_whole_and_goes_when_due() {
    let w = world().await;
    let film = w.file("Paper Boats/Paper Boats.mkv");
    let notes = w.file("Paper Boats/Paper Boats.nfo");
    let strange = w.file("Paper Boats/letters.zip");
    let other = w.file("Moon Garden/Moon Garden.mkv");
    let id = w.film("Paper Boats", &film).await;
    let kept = w.film("Moon Garden", &other).await;

    w.library.room_pick(&w.owner, id, true).await.unwrap();
    let moved = w.library.hold_picked(&w.owner).await.unwrap();
    assert_eq!((moved.titles, moved.size, moved.stayed.len()), (1, 1000, 0));
    assert!(!film.exists() && !notes.exists());
    assert!(strange.exists() && other.exists(), "what isn't the film's stays");
    let left = w.library.room(&w.owner, RoomView::Biggest).await.unwrap();
    assert_eq!(left.iter().map(|t| t.id).collect::<Vec<_>>(), [kept]);

    let held = w.library.held_titles(&w.owner).await.unwrap();
    w.library.put_back(&w.owner, held[0].id).await.unwrap();
    assert_eq!(std::fs::read_to_string(&film).unwrap(), "Paper Boats/Paper Boats.mkv");
    assert!(notes.exists() && !w.films.join(".witty-holding").exists());
    assert_eq!(w.library.room(&w.owner, RoomView::Biggest).await.unwrap().len(), 2);

    w.library.room_pick(&w.owner, id, true).await.unwrap();
    w.library.hold_picked(&w.owner).await.unwrap();
    assert_eq!(w.library.let_go_due().await.unwrap(), 0, "not before its day");
    w.due().await;
    assert_eq!(w.library.let_go_due().await.unwrap(), 1);
    assert!(!film.exists() && !w.films.join(".witty-holding").exists() && strange.exists() && other.exists());
    assert!(w.library.held_titles(&w.owner).await.unwrap().is_empty());
}

#[tokio::test]
async fn only_administrators_make_room_and_what_cannot_move_stays() {
    let w = world().await;
    let film = w.file("Night Harbour.mkv");
    let id = w.film("Night Harbour", &film).await;
    let ann = w.core.viewer_for(7).await.unwrap().unwrap();
    assert!(matches!(w.library.room(&ann, RoomView::Biggest).await, Err(Error::NotFound)));
    assert!(matches!(w.library.room_pick(&ann, id, true).await, Err(Error::NotFound)));
    assert!(matches!(w.library.hold_picked(&ann).await, Err(Error::NotFound)));
    assert!(matches!(w.library.held_titles(&ann).await, Err(Error::NotFound)));

    // A file outside the library's folders is never touched.
    let outside = w.films.parent().unwrap().join("elsewhere.mkv");
    std::fs::write(&outside, "x").unwrap();
    let away = w.film("Elsewhere", &outside).await;
    w.library.room_pick(&w.owner, away, true).await.unwrap();
    let moved = w.library.hold_picked(&w.owner).await.unwrap();
    assert_eq!((moved.titles, moved.stayed.len()), (0, 1));
    assert!(outside.exists());

    w.library.room_pick(&w.owner, away, false).await.unwrap();
    w.library.room_pick(&w.owner, id, true).await.unwrap();
    w.library.hold_picked(&w.owner).await.unwrap();
    let held = w.library.held_titles(&w.owner).await.unwrap()[0].id;
    assert!(matches!(w.library.put_back(&ann, held).await, Err(Error::NotFound)));
    assert!(matches!(w.library.delete_held(&ann, held).await, Err(Error::NotFound)));
    // Something took its place meanwhile: it isn't written over.
    std::fs::write(&film, "new").unwrap();
    assert!(matches!(w.library.put_back(&w.owner, held).await, Err(Error::Conflict(_))));
    assert_eq!(std::fs::read_to_string(&film).unwrap(), "new");
    assert_eq!(w.library.held_titles(&w.owner).await.unwrap().len(), 1);
}
