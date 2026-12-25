// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where the discs are: administrators write it down, adults read it, and nobody reads of a title kept from them.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{AgeLimit, Core, Limits, Origin};
use wms_db::Db;
use wms_library::{Error, Library};

const HERE: Origin =
    Origin { address: IpAddr::V4(Ipv4Addr::LOCALHOST), here: true, home: true, secure: false, proxied: false };

#[tokio::test]
async fn administrators_write_it_down_and_adults_read_it() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let made = core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await;
    let owner = made.unwrap().account.id;
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let write = db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0);
             INSERT INTO accounts (id, name, name_key, password_hash, role, created_at)
               VALUES (7, 'kid', 'kid', '', 'kids', 0), (8, 'friend', 'friend', '', 'adult', 0);
             INSERT INTO items (id, library_id, kind, key, title, sort_title, min_age, genres, added_at, updated_at)
               VALUES (1, 1, 'movie', 'a', 'Night Harbour', 'a', 18, '[]', 0, 0),
                      (2, 1, 'movie', 'b', 'Moon Garden', 'b', 0, '[]', 0, 0);",
        )?;
        Ok::<_, wms_db::Error>(())
    });
    write.await.unwrap();
    let viewer = async |id: i64| core.viewer_for(id).await.unwrap().unwrap();
    let (admin, friend, kid) = (viewer(owner).await, viewer(8).await, viewer(7).await);

    assert!(matches!(library.keep_disc_place(&friend, 1, "attic", "").await, Err(Error::NotFound)));
    assert!(matches!(library.keep_disc_place(&admin, 1, &"x".repeat(121), "").await, Err(Error::Invalid { .. })));
    library.keep_disc_place(&admin, 1, "  second   shelf ", "").await.unwrap();
    library.keep_disc_place(&admin, 2, "attic", "Robin").await.unwrap();

    let all = library.disc_places(&admin, "").await.unwrap();
    assert_eq!(all.iter().map(|(i, _)| i.id).collect::<Vec<_>>(), [2, 1], "what is lent comes first");
    assert_eq!((all[0].1.lent_to.as_str(), all[1].1.place.as_str()), ("Robin", "second shelf"));
    assert_eq!(library.disc_places(&admin, "robin").await.unwrap().len(), 1);

    // Another adult learns that it is lent, not to whom, and can't find it out by searching for a name.
    let seen = library.disc_place(&friend, 2).await.unwrap().unwrap();
    assert!(seen.lent_to.is_empty() && seen.lent_at > 0);
    assert!(library.disc_places(&friend, "robin").await.unwrap().is_empty());
    assert!(library.disc_places(&kid, "").await.unwrap().is_empty());
    assert!(library.disc_place(&kid, 2).await.unwrap().is_none());
    let limits = Limits { ages: Some(AgeLimit { age: 12, unrated: true }), ..Limits::default() };
    core.set_limits(&admin, 8, limits).await.unwrap();
    let friend = viewer(8).await;
    assert!(matches!(library.disc_place(&friend, 1).await, Err(Error::NotFound)));
    assert_eq!(library.disc_places(&friend, "").await.unwrap().len(), 1);

    library.keep_disc_place(&admin, 2, "", "").await.unwrap();
    assert!(library.disc_place(&admin, 2).await.unwrap().is_none());
}
