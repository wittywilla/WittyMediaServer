// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Versions of one film: attaching and splitting, the rules, and what lists and a child see.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{Core, Viewer};
use wms_db::Db;
use wms_library::{Library, Query};

const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

struct World {
    _dir: tempfile::TempDir,
    db: Db,
    library: Library,
    admin: Viewer,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let signed =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let admin = core.viewer(&signed.token).await.unwrap().unwrap();
    let library = Library::start(db.clone(), core).await.unwrap();
    World { _dir: dir, db, library, admin }
}

/// Films A and B in library 1, a film C in library 2, and an episode, as a scan would have left them.
async fn add(db: &Db) -> [i64; 5] {
    db.write(|tx| {
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (2, 'More', 'movies', 0)", [])?;
        let mut add = |library: i64, kind: &str, title: &str, extra: &str| {
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, runtime_ms, extra, added_at, updated_at)
                 VALUES (?1, ?2, ?3, ?3, lower(?3), 6000000, ?4, 0, 0)",
                wms_db::rusqlite::params![library, kind, title, extra],
            )
            .unwrap();
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO items_search (rowid, title, original_title, people) VALUES (?1, ?2, '', '')",
                wms_db::rusqlite::params![id, title],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1000, 0)",
                wms_db::rusqlite::params![id, format!("/media/{title}.mkv")],
            )
            .unwrap();
            id
        };
        Ok::<_, wms_library::Error>([
            add(1, "movie", "Lantern 1080p", r#"{"width":1920,"height":1080}"#),
            add(1, "movie", "Lantern 4K", r#"{"width":3840,"height":2160}"#),
            add(2, "movie", "Lantern Elsewhere", "{}"),
            add(1, "episode", "Pilot", "{}"),
            add(1, "movie", "Kite", "{}"),
        ])
    })
    .await
    .unwrap()
}

async fn titles(w: &World) -> Vec<String> {
    let page = w.library.items(&w.admin, Query { library: Some(1), ..Query::default() }).await.unwrap();
    page.items.into_iter().map(|i| i.title).collect()
}

#[tokio::test]
async fn a_copy_leaves_the_lists_and_is_told_under_the_main_title() {
    let w = world().await;
    let [main, copy, ..] = add(&w.db).await;
    assert_eq!(titles(&w).await.len(), 4);
    w.library.attach_version(copy, main, "  4K   cut ").await.unwrap();
    assert!(!titles(&w).await.contains(&"Lantern 4K".to_owned()));
    // A search does not show it beside the main one either, though the copy can still be opened by its own id.
    let found = w.library.items(&w.admin, Query { search: Some("Lantern".into()), ..Query::default() }).await.unwrap();
    assert!(found.items.iter().all(|i| i.id != copy));
    assert_eq!(w.library.item(&w.admin, copy).await.unwrap().title, "Lantern 4K");
    let versions = w.library.versions_of(&w.admin, main).await.unwrap();
    assert_eq!(versions.len(), 1);
    let v = &versions[0];
    assert_eq!((v.id, v.label.as_str(), v.width, v.height, v.size), (copy, "4K cut", Some(3840), Some(2160), 1000));
    assert_eq!(w.library.version_of(&w.admin, copy).await.unwrap(), Some((main, "4K cut".to_owned())));
    assert_eq!(w.library.version_of(&w.admin, main).await.unwrap(), None);
    // Split, and it is a title of its own again.
    w.library.detach_version(copy).await.unwrap();
    assert_eq!(titles(&w).await.len(), 4);
    assert!(w.library.versions_of(&w.admin, main).await.unwrap().is_empty());
}

#[tokio::test]
async fn the_rules_of_attaching_copies() {
    let w = world().await;
    let [a, b, elsewhere, episode, kite] = add(&w.db).await;
    let invalid = |r: Result<(), wms_library::Error>| matches!(r, Err(wms_library::Error::Invalid { .. }));
    assert!(invalid(w.library.attach_version(a, a, "").await), "not of itself");
    assert!(invalid(w.library.attach_version(episode, a, "").await), "an episode is no copy");
    assert!(invalid(w.library.attach_version(a, episode, "").await), "nor has one");
    assert!(matches!(w.library.attach_version(a, 999, "").await, Err(wms_library::Error::Invalid { .. })));
    assert!(matches!(w.library.attach_version(999, a, "").await, Err(wms_library::Error::NotFound)));
    w.library.attach_version(b, a, "4K").await.unwrap();
    // One level: not a copy of a copy, and not while it has copies of its own.
    assert!(invalid(w.library.attach_version(kite, b, "").await), "b is a copy");
    assert!(invalid(w.library.attach_version(a, kite, "").await), "a has copies");
    // Attaching again changes the label.
    w.library.attach_version(b, a, "UHD").await.unwrap();
    assert_eq!(w.library.versions_of(&w.admin, a).await.unwrap()[0].label, "UHD");
    // Making copies at once: two to twenty, in one library.
    assert!(invalid(w.library.make_versions(&[kite]).await));
    assert!(invalid(w.library.make_versions(&[kite, elsewhere]).await), "different libraries");
}

#[tokio::test]
async fn health_fix_makes_the_rest_copies_of_the_first() {
    let w = world().await;
    let [a, b, _, _, kite] = add(&w.db).await;
    w.library.make_versions(&[kite, a, b]).await.unwrap();
    assert_eq!(w.library.versions_of(&w.admin, kite).await.unwrap().len(), 2);
    assert_eq!(titles(&w).await, ["Kite"]);
}

#[tokio::test]
async fn a_copy_goes_when_its_main_title_does() {
    let w = world().await;
    let [a, b, ..] = add(&w.db).await;
    w.library.attach_version(b, a, "").await.unwrap();
    w.db.write(move |tx| Ok::<_, wms_library::Error>(tx.execute("DELETE FROM items WHERE id = ?1", [a])?))
        .await
        .unwrap();
    // The copy stays, as a title of its own.
    assert!(w.library.version_of(&w.admin, b).await.unwrap().is_none());
    assert!(titles(&w).await.contains(&"Lantern 4K".to_owned()));
}
