// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Notes about titles: nobody is shown a title their limits keep from them, and only the recipient reads or dismisses.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{AgeLimit, Core, Limits, Origin, Viewer};
use wms_db::Db;
use wms_library::{Error, Library, MOST_WAITING};

const HERE: Origin =
    Origin { address: IpAddr::V4(Ipv4Addr::LOCALHOST), here: true, home: true, secure: false, proxied: false };

struct World {
    _dir: tempfile::TempDir,
    core: Core,
    library: Library,
    owner: i64,
}

impl World {
    async fn viewer(&self, who: i64) -> Viewer {
        self.core.viewer_for(who).await.unwrap().unwrap()
    }

    async fn ages(&self, who: i64, age: u8) {
        let limits = Limits { ages: Some(AgeLimit { age, unrated: true }), ..Limits::default() };
        self.core.set_limits(&self.viewer(self.owner).await, who, limits).await.unwrap();
    }
}

/// A grown-up's title (1), sixty for everyone (2 to 61), and accounts 7 (kids, to age 7), 8 (adult) and 9 (guest).
async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let made = core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await;
    let owner = made.unwrap().account.id;
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let write = db.write(move |tx| {
        tx.execute_batch(
            "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0);
             INSERT INTO accounts (id, name, name_key, password_hash, role, created_at)
               VALUES (7, 'kid', 'kid', '', 'kids', 0), (8, 'friend', 'friend', '', 'adult', 0), (9, 'guest', 'guest', '', 'guest', 0);
             INSERT INTO items (id, library_id, kind, key, title, sort_title, min_age, genres, added_at, updated_at)
               VALUES (1, 1, 'movie', 'a', 'Night Harbour', 'a', 18, '[]', 0, 0);",
        )?;
        for id in 2..=61 {
            tx.execute(
                "INSERT INTO items (id, library_id, kind, key, title, sort_title, min_age, genres, added_at, updated_at)
                 VALUES (?1, 1, 'movie', ?2, 'Moon Garden', 'b', 0, '[]', 0, 0)",
                wms_db::rusqlite::params![id, format!("k{id}")],
            )?;
        }
        Ok::<_, wms_db::Error>(())
    });
    write.await.unwrap();
    let w = World { _dir: dir, core, library, owner };
    w.ages(7, 7).await;
    w
}

#[tokio::test]
async fn a_title_kept_from_someone_is_neither_sent_to_them_nor_listed() {
    let w = world().await;
    let (friend, kid) = (w.viewer(8).await, w.viewer(7).await);
    let people: Vec<i64> = w.library.note_people(&friend, 1).await.unwrap().iter().map(|p| p.id).collect();
    assert!(!people.contains(&7) && !people.contains(&8) && !people.contains(&9), "{people:?}");
    assert!(matches!(w.library.send_note(&friend, 7, 1, "").await, Err(Error::NotFound)));
    assert!(matches!(w.library.send_note(&friend, 9, 2, "").await, Err(Error::NotFound)));
    assert!(matches!(w.library.send_note(&friend, 8, 2, "").await, Err(Error::NotFound)));
    assert!(matches!(w.library.send_note(&w.viewer(9).await, 8, 2, "").await, Err(Error::NotFound)));
    assert!(matches!(w.library.send_note(&kid, 8, 1, "").await, Err(Error::NotFound)));

    w.library.send_note(&kid, 8, 2, "look").await.unwrap();
    w.library.send_note(&friend, w.owner, 1, "").await.unwrap();
    assert_eq!(w.library.my_notes(&friend).await.unwrap().len(), 1);
    // The limits are those of now, not of when it was sent.
    w.ages(8, 12).await;
    w.library.send_note(&w.viewer(w.owner).await, 8, 2, "").await.unwrap();
    w.ages(8, 18).await;
    w.library.send_note(&w.viewer(w.owner).await, 8, 1, "").await.unwrap();
    assert_eq!(w.library.my_notes(&w.viewer(8).await).await.unwrap().len(), 3);
    w.ages(8, 12).await;
    let left = w.library.my_notes(&w.viewer(8).await).await.unwrap();
    assert!(left.len() == 2 && left.iter().all(|n| n.item.id == 2), "{left:?}");
}

#[tokio::test]
async fn only_the_recipient_dismisses_and_the_limits_hold() {
    let w = world().await;
    let (owner, friend) = (w.viewer(w.owner).await, w.viewer(8).await);
    w.library.send_note(&owner, 8, 2, "one").await.unwrap();
    // Sent again, it waits once.
    w.library.send_note(&owner, 8, 2, "two").await.unwrap();
    let notes = w.library.my_notes(&friend).await.unwrap();
    assert!(notes.len() == 1 && notes[0].line == "two");
    assert!(w.library.my_notes(&owner).await.unwrap().is_empty());
    assert!(w.library.my_notes(&w.viewer(7).await).await.unwrap().is_empty());
    for other in [w.owner, 7, 9] {
        let other = w.viewer(other).await;
        assert!(matches!(w.library.dismiss_note(&other, notes[0].id).await, Err(Error::NotFound)));
    }
    let long = "x".repeat(201);
    assert!(matches!(w.library.send_note(&owner, 8, 3, &long).await, Err(Error::Invalid { .. })));
    w.library.send_note(&owner, 8, 3, &long[1..]).await.unwrap();
    for item in 4..=MOST_WAITING + 1 {
        w.library.send_note(&owner, 8, item, "").await.unwrap();
    }
    assert!(matches!(w.library.send_note(&owner, 8, 60, "").await, Err(Error::Conflict(_))));
    w.library.dismiss_note(&friend, notes[0].id).await.unwrap();
    w.library.send_note(&owner, 8, 60, "").await.unwrap();
}
