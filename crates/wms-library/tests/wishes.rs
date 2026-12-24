// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Wishes: who sees whose, who answers, and that a title kept from someone isn't given away by asking for it.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{AgeLimit, Core, Limits, Origin, Role, Viewer};
use wms_db::Db;
use wms_library::{Error, Library, NewWish, Wished};

const HERE: Origin =
    Origin { address: IpAddr::V4(Ipv4Addr::LOCALHOST), here: true, home: true, secure: false, proxied: false };

struct World {
    _dir: tempfile::TempDir,
    db: Db,
    core: Core,
    library: Library,
    owner: Viewer,
    kid: Viewer,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let made =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let owner = core.viewer_for(made.account.id).await.unwrap().unwrap();
    let write = db.write(|tx| {
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
        tx.execute("INSERT INTO accounts (id, name, name_key, password_hash, role, created_at) VALUES (7, 'kid', 'kid', '', 'kids', 0)", [])?;
        Ok::<_, wms_db::Error>(())
    });
    write.await.unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: true }), ..Limits::default() };
    core.set_limits(&owner, 7, limits).await.unwrap();
    let kid = core.viewer_for(7).await.unwrap().unwrap();
    assert_eq!(kid.account.role, Role::Kids);
    World { _dir: dir, db, core, library, owner, kid }
}

impl World {
    async fn film(&self, title: &'static str, age: i64) -> i64 {
        let write = self.db.write(move |tx| {
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, genres, added_at, updated_at)
                 VALUES (1, 'movie', ?1, ?1, ?1, ?2, '[]', 0, 0)",
                wms_db::rusqlite::params![title, age],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO items_search (rowid, title, original_title, people) VALUES (?1, ?2, '', '')",
                wms_db::rusqlite::params![id, title],
            )?;
            Ok::<_, wms_db::Error>(id)
        });
        write.await.unwrap()
    }

    async fn scanned(&self) -> Vec<(i64, i64)> {
        let mut viewers = Vec::new();
        for id in [self.owner.account.id, 7] {
            viewers.push(self.core.viewer_for(id).await.unwrap().unwrap());
        }
        let done = self.library.grant_wishes(viewers).await.unwrap();
        done.into_iter().map(|w| (w.account, w.item.unwrap())).collect()
    }
}

fn film(title: &str) -> NewWish {
    NewWish { kind: "film".into(), title: title.into(), ..NewWish::default() }
}

#[tokio::test]
async fn a_title_kept_from_someone_is_taken_as_any_other_wish_and_never_told() {
    let w = world().await;
    let harbour = w.film("Night Harbour", 18).await;
    let boats = w.film("Paper Boats", 0).await;
    assert_eq!(w.library.wish(&w.owner, film("the night harbour")).await.unwrap(), Wished::Here(harbour));
    assert_eq!(w.library.wish(&w.kid, film("Paper boats!")).await.unwrap(), Wished::Here(boats));

    assert!(matches!(w.library.wish(&w.kid, film("Night Harbour")).await.unwrap(), Wished::Listed(_)));
    assert_eq!(w.scanned().await, [], "it is here, but not for them");
    let mine = w.library.my_wishes(&w.kid).await.unwrap();
    assert_eq!((mine[0].state.as_str(), mine[0].item), ("asked", None));
    // Whoever runs the server is told why.
    assert_eq!(w.library.all_wishes(&w.owner).await.unwrap()[0].item, Some(harbour));
}

#[tokio::test]
async fn a_wish_ends_when_its_title_comes_and_only_its_maker_and_administrators_reach_it() {
    let w = world().await;
    let Wished::Listed(id) = w.library.wish(&w.kid, film("Moon Garden")).await.unwrap() else { panic!("not listed") };
    assert!(matches!(w.library.wish(&w.kid, film("moon garden")).await, Err(Error::Invalid { .. })), "asked already");
    assert!(w.library.my_wishes(&w.owner).await.unwrap().is_empty());
    assert!(matches!(w.library.all_wishes(&w.kid).await, Err(Error::NotFound)));
    assert!(matches!(w.library.answer_wish(&w.kid, id, true, "").await, Err(Error::NotFound)));
    assert_eq!(w.library.answer_wish(&w.owner, id, true, " next  week ").await.unwrap().reply, "next week");

    let came = w.film("Moon Garden", 0).await;
    assert_eq!(w.scanned().await, [(7, came)]);
    assert_eq!(w.scanned().await, [], "told once");
    let mine = w.library.my_wishes(&w.kid).await.unwrap();
    assert_eq!((mine[0].state.as_str(), mine[0].item), ("here", Some(came)));

    let Wished::Listed(own) = w.library.wish(&w.owner, film("Tin Orchard")).await.unwrap() else {
        panic!("not listed")
    };
    assert!(matches!(w.library.drop_wish(&w.kid, own).await, Err(Error::NotFound)));
    w.library.drop_wish(&w.owner, id).await.unwrap();
}
