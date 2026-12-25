// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Watching together: whom a person may count in, and that nothing is offered that one of them may not see.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use serde_json::json;
use wms_core::{AgeLimit, Core, Limits, Origin, Viewer};
use wms_db::Db;
use wms_library::{Library, ProgressInput, SofaWish};

const HERE: Origin =
    Origin { address: IpAddr::V4(Ipv4Addr::LOCALHOST), here: true, home: true, secure: false, proxied: false };

async fn seen(core: &Core, who: i64) -> Viewer {
    core.viewer_for(who).await.unwrap().unwrap()
}

async fn with(core: &Core, who: &Viewer) -> Vec<i64> {
    core.watches_with(who).await.unwrap().iter().map(|v| v.account.id).collect()
}

#[tokio::test]
async fn only_the_willing_and_those_looked_after_are_counted_in_and_each_ones_limits_hold() {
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
               VALUES (7, 'kid', 'kid', '', 'kids', 0), (8, 'friend', 'friend', '', 'adult', 0), (9, 'other', 'other', '', 'adult', 0);
             INSERT INTO items (id, library_id, kind, key, title, sort_title, min_age, genres, runtime_ms, added_at, updated_at)
               VALUES (1, 1, 'movie', 'a', 'Night Harbour', 'a', 18, '[]', 6000000, 0, 0),
                      (2, 1, 'movie', 'b', 'Paper Boats', 'b', 0, '[]', 5000000, 0, 0),
                      (3, 1, 'movie', 'c', 'Tin Parade', 'c', 0, '[]', 9000000, 0, 0);",
        )?;
        Ok::<_, wms_db::Error>(())
    });
    write.await.unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: true }), ..Limits::default() };
    core.set_limits(&seen(&core, owner).await, 7, limits).await.unwrap();

    // An adult says yes for themself, even to whoever runs the server. Any adult looks after the children. A child doesn't
    // count anybody in.
    let (me, kid, friend) = (seen(&core, owner).await, seen(&core, 7).await, seen(&core, 8).await);
    assert_eq!(with(&core, &me).await, [7]);
    assert!(with(&core, &kid).await.is_empty());
    assert_eq!(with(&core, &friend).await, [7], "not the owner, who said nothing");
    let yes = json!({"together": true}).as_object().unwrap().clone();
    core.change_my_preferences(&friend, yes).await.unwrap();
    assert_eq!(with(&core, &me).await, [8, 7]);
    assert_eq!(with(&core, &seen(&core, 9).await).await, [8, 7]);

    let wish = |minutes| SofaWish { films: true, shows: true, minutes, seed: 3, count: 9 , ..SofaWish::default()};
    let picks = |people: Vec<Viewer>, minutes| {
        let library = library.clone();
        async move {
            let mut found = library.sofa_picks(people, wish(minutes)).await.unwrap();
            found.sort_unstable();
            found
        }
    };
    assert_eq!(picks(vec![me.clone(), friend.clone()], None).await, [1, 2, 3]);
    assert_eq!(picks(vec![me.clone(), kid.clone()], None).await, [2, 3], "the child's limit holds for all of them");
    assert_eq!(picks(vec![me.clone()], Some(120)).await, [1, 2]);
    assert!(picks(vec![], None).await.is_empty());
    // What one of them has started isn't new to all of them.
    let begun = ProgressInput { position_ms: 0, watched: Some(true), made_at: None };
    library.save_progress(&friend, 2, begun).await.unwrap();
    assert_eq!(picks(vec![me.clone(), friend], None).await, [1, 3]);
    // Marking for someone goes by their own limits.
    assert!(library.save_progress(&kid, 1, begun).await.is_err());
}
