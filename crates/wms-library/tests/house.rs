// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The house's list: each person sees only what their limits let them, guests change nothing, one vote each, and an
//! account that is deleted takes its votes and its name with it.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{AgeLimit, Core, Limits, Origin, Viewer};
use wms_db::Db;
use wms_library::{Error, HouseAdded, HouseState, Library};

const HERE: Origin =
    Origin { address: IpAddr::V4(Ipv4Addr::LOCALHOST), here: true, home: true, secure: false, proxied: false };

struct World {
    _dir: tempfile::TempDir,
    db: Db,
    core: Core,
    library: Library,
    owner: Viewer,
    kid: Viewer,
    adult: Viewer,
    guest: Viewer,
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
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (2, 'Grown up', 'movies', 0)", [])?;
        for (id, name, role) in [(7, "kid", "kids"), (8, "ada", "adult"), (9, "visitor", "guest")] {
            tx.execute(
                "INSERT INTO accounts (id, name, name_key, password_hash, role, created_at)
                 VALUES (?1, ?2, ?2, '', ?3, 0)",
                wms_db::rusqlite::params![id, name, role],
            )?;
        }
        Ok::<_, wms_db::Error>(())
    });
    write.await.unwrap();
    let limits = Limits {
        ages: Some(AgeLimit { age: 7, unrated: false }),
        libraries: Some([1].into()),
        blocked_genres: vec!["Horror".into()],
        ..Limits::default()
    };
    core.set_limits(&owner, 7, limits).await.unwrap();
    core.set_limits(&owner, 9, Limits { ages: Some(AgeLimit { age: 13, unrated: false }), ..Limits::default() })
        .await
        .unwrap();
    let kid = core.viewer_for(7).await.unwrap().unwrap();
    let adult = core.viewer_for(8).await.unwrap().unwrap();
    let guest = core.viewer_for(9).await.unwrap().unwrap();
    World { _dir: dir, db, core, library, owner, kid, adult, guest }
}

impl World {
    async fn title(
        &self,
        library: i64,
        kind: &'static str,
        title: &'static str,
        age: i64,
        genres: &'static str,
        parent: Option<i64>,
    ) -> i64 {
        let write = self.db.write(move |tx| {
            tx.execute(
                "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, min_age, genres, added_at,
                                    updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?4, ?4, ?5, ?6, 0, 0)",
                wms_db::rusqlite::params![library, parent, kind, title, age, genres],
            )?;
            Ok::<_, wms_db::Error>(tx.last_insert_rowid())
        });
        write.await.unwrap()
    }

    async fn film(&self, title: &'static str, age: i64) -> i64 {
        self.title(1, "movie", title, age, "[]", None).await
    }

    async fn watched(&self, account: i64, item: i64) {
        let write = self.db.write(move |tx| {
            tx.execute(
                "INSERT INTO progress (account_id, item_id, position_ms, watched, play_count, updated_at)
                 VALUES (?1, ?2, 0, 1, 1, 0)",
                [account, item],
            )?;
            Ok::<_, wms_db::Error>(())
        });
        write.await.unwrap();
    }

    /// The names on the list as `viewer` sees it, with their votes.
    async fn sees(&self, viewer: &Viewer) -> Vec<(String, i64)> {
        let list = self.library.house_list(viewer).await.unwrap();
        list.into_iter().map(|e| (e.item.title, e.votes)).collect()
    }
}

fn not_allowed<T: std::fmt::Debug>(result: Result<T, Error>) -> bool {
    matches!(result, Err(Error::Core(wms_core::Error::NotAllowed(_))))
}

#[tokio::test]
async fn nothing_is_said_of_a_title_kept_from_someone() {
    let w = world().await;
    let boats = w.film("Paper Boats", 0).await;
    let rated = w.film("Night Harbour", 18).await;
    let unrated = w.title(1, "movie", "No Rating", 1000, "[]", None).await;
    let scary = w.title(1, "movie", "Dark Cellar", 0, r#"["Horror"]"#, None).await;
    let elsewhere = w.title(2, "movie", "Other Shelf", 0, "[]", None).await;
    for id in [boats, rated, unrated, scary, elsewhere] {
        assert_eq!(w.library.house_add(&w.owner, id).await.unwrap(), HouseAdded::New);
    }
    assert_eq!(w.sees(&w.owner).await.len(), 5);
    assert_eq!(w.sees(&w.kid).await, [("Paper Boats".to_owned(), 1)]);
    for id in [rated, unrated, scary, elsewhere] {
        assert!(matches!(w.library.house_state(&w.kid, id).await, Err(Error::NotFound)));
        assert!(matches!(w.library.house_add(&w.kid, id).await, Err(Error::NotFound)));
        assert!(matches!(w.library.house_vote(&w.kid, id, true).await, Err(Error::NotFound)));
        assert!(matches!(w.library.house_remove(&w.kid, id).await, Err(Error::NotFound)));
    }
    // What a child watched before a limit came is not cleared, nor counted.
    w.watched(7, rated).await;
    assert_eq!(w.library.house_clear_watched(&w.kid).await.unwrap(), 0);
    assert_eq!(w.sees(&w.owner).await.len(), 5);
}

#[tokio::test]
async fn one_vote_each_ordered_by_votes_and_guests_change_nothing() {
    let w = world().await;
    let first = w.film("First", 0).await;
    let second = w.film("Second", 0).await;
    let third = w.film("Third", 0).await;
    let season = w.title(1, "season", "Season 1", 0, "[]", None).await;
    w.library.house_add(&w.kid, first).await.unwrap();
    w.library.house_add(&w.adult, second).await.unwrap();
    assert_eq!(w.library.house_add(&w.kid, second).await.unwrap(), HouseAdded::Voted);
    assert_eq!(w.library.house_add(&w.kid, second).await.unwrap(), HouseAdded::Already);
    w.library.house_vote(&w.kid, second, true).await.unwrap();
    assert_eq!(w.sees(&w.owner).await, [("Second".to_owned(), 2), ("First".to_owned(), 1)]);
    w.library.house_vote(&w.kid, second, false).await.unwrap();
    w.library.house_vote(&w.adult, second, false).await.unwrap();
    assert_eq!(w.sees(&w.owner).await, [("First".to_owned(), 1), ("Second".to_owned(), 0)]);
    assert!(matches!(w.library.house_vote(&w.kid, third, true).await, Err(Error::NotFound)), "not on the list");
    assert!(matches!(w.library.house_add(&w.owner, season).await, Err(Error::Invalid { .. })));

    assert_eq!(w.sees(&w.guest).await.len(), 2);
    let guest = w.library.house_list(&w.guest).await.unwrap();
    assert!(guest.iter().all(|e| !e.may_remove && !e.voted));
    assert!(not_allowed(w.library.house_add(&w.guest, third).await));
    assert!(not_allowed(w.library.house_vote(&w.guest, first, true).await));
    assert!(not_allowed(w.library.house_remove(&w.guest, first).await));
    assert!(not_allowed(w.library.house_clear_watched(&w.guest).await));
}

#[tokio::test]
async fn whoever_added_it_or_an_administrator_takes_it_off() {
    let w = world().await;
    let film = w.film("Film", 0).await;
    let other = w.film("Other", 0).await;
    w.library.house_add(&w.kid, film).await.unwrap();
    w.library.house_add(&w.adult, other).await.unwrap();
    assert!(not_allowed(w.library.house_remove(&w.adult, film).await));
    w.library.house_remove(&w.kid, film).await.unwrap();
    assert_eq!(w.library.house_state(&w.kid, film).await.unwrap(), HouseState::default());
    w.library.house_remove(&w.owner, other).await.unwrap();
    assert!(w.sees(&w.owner).await.is_empty());
}

#[tokio::test]
async fn watched_ones_are_cleared_and_a_show_only_once_all_of_it_was() {
    let w = world().await;
    let film = w.film("Film", 0).await;
    let theirs = w.film("Theirs", 0).await;
    let show = w.title(1, "show", "Show", 0, "[]", None).await;
    let season = w.title(1, "season", "Season 1", 0, "[]", Some(show)).await;
    let one = w.title(1, "episode", "One", 0, "[]", Some(season)).await;
    let two = w.title(1, "episode", "Two", 0, "[]", Some(season)).await;
    w.library.house_add(&w.adult, film).await.unwrap();
    w.library.house_add(&w.adult, show).await.unwrap();
    w.library.house_add(&w.owner, theirs).await.unwrap();
    for id in [film, theirs, one] {
        w.watched(8, id).await;
    }
    // Only what they may take off goes, and a show with an episode left stays.
    assert_eq!(w.library.house_clear_watched(&w.adult).await.unwrap(), 1);
    assert_eq!(w.sees(&w.adult).await.len(), 2);
    w.watched(8, two).await;
    assert_eq!(w.library.house_clear_watched(&w.adult).await.unwrap(), 1);
    assert_eq!(w.sees(&w.adult).await, [("Theirs".to_owned(), 1)]);
}

#[tokio::test]
async fn a_deleted_account_takes_its_votes_and_its_name_along() {
    let w = world().await;
    let film = w.film("Film", 0).await;
    w.library.house_add(&w.adult, film).await.unwrap();
    w.library.house_vote(&w.kid, film, true).await.unwrap();
    assert_eq!(w.library.house_list(&w.owner).await.unwrap()[0].added_by.as_deref(), Some("ada"));
    w.core.delete_account(&w.owner, 8).await.unwrap();
    let list = w.library.house_list(&w.owner).await.unwrap();
    assert_eq!((list[0].added_by.as_deref(), list[0].votes, list[0].may_remove), (None, 1, true));
    assert!(!w.library.house_state(&w.kid, film).await.unwrap().may_remove);
}

#[tokio::test]
async fn what_shall_we_watch_draws_from_the_list_within_everyones_limits() {
    let w = world().await;
    let plain = w.film("Plain", 0).await;
    let wanted = w.film("Wanted", 0).await;
    let grown = w.film("Grown", 18).await;
    w.library.house_add(&w.owner, grown).await.unwrap();
    w.library.house_add(&w.owner, wanted).await.unwrap();
    let wish = wms_library::SofaWish {
        films: true,
        shows: true,
        minutes: None,
        seed: 0,
        count: 3,
        ..wms_library::SofaWish::default()
    };
    let alone = w.library.sofa_picks(vec![w.owner.clone()], wish.clone()).await.unwrap();
    // One vote each and added in the same second, so in either order.
    assert!(alone[..2].contains(&grown) && alone[..2].contains(&wanted));
    assert!(alone.contains(&plain));
    let together = w.library.sofa_picks(vec![w.owner.clone(), w.kid.clone()], wish).await.unwrap();
    assert_eq!(together.first(), Some(&wanted));
    assert!(!together.contains(&grown));
}
