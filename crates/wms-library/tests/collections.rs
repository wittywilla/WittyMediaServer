// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Smart rules, limits on collections, the caps, and the time a person watched, over generated titles.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{Core, Viewer};
use wms_db::Db;
use wms_library::{
    CollectionChange, CollectionKind, CollectionRule, CreatorChange, Error, ImportedComment, Library, NewCollection,
    ProgressInput, WatchBy, WatchQuery,
};

const HERE: wms_core::Origin = wms_core::Origin {
    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
    here: true,
    home: true,
    secure: false,
    proxied: false,
};

struct World {
    _dir: tempfile::TempDir,
    db: Db,
    library: Library,
    me: Viewer,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let signed =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let me = core.viewer(&signed.token).await.unwrap().unwrap();
    let library = Library::start(db.clone(), core).await.unwrap();
    World { _dir: dir, db, library, me }
}

/// Five titles: (title, year, rating, minutes, genre, added days ago).
async fn seed(w: &World) -> Vec<i64> {
    w.db.write(|tx| {
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (2, 'Songs', 'music', 0)", [])?;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let rows = [
            ("Alpha", 1999, 7.5, 90, r#"["Drama"]"#, 1, 1, "movie"),
            ("Bravo", 2005, 5.0, 120, r#"["Comedy"]"#, 40, 1, "movie"),
            ("Charlie", 2012, 8.5, 150, r#"["Comedy","Drama"]"#, 2, 1, "movie"),
            ("Delta", 2020, 6.0, 30, r#"[]"#, 3, 2, "track"),
            ("Echo", 2021, 9.0, 60, r#"[]"#, 4, 1, "episode"),
        ];
        let mut ids = Vec::new();
        for (title, year, rating, minutes, genres, days, library, kind) in rows {
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, year, rating, runtime_ms, genres,
                       added_at, updated_at) VALUES (?1, ?2, ?3, ?3, lower(?3), ?4, ?5, ?6, ?7, ?8, 0)",
                wms_db::rusqlite::params![
                    library,
                    kind,
                    title,
                    year,
                    rating,
                    minutes * 60_000,
                    genres,
                    now - days * 86_400
                ],
            )?;
            ids.push(tx.last_insert_rowid());
        }
        Ok::<_, Error>(ids)
    })
    .await
    .unwrap()
}

fn smart(rule: CollectionRule) -> NewCollection {
    NewCollection {
        name: "Rule".into(),
        description: String::new(),
        kind: CollectionKind::Smart,
        shared: false,
        rule: Some(rule),
    }
}

async fn found(w: &World, rule: CollectionRule) -> Vec<String> {
    let rule = CollectionRule { sort: "title".into(), ..rule };
    let made = w.library.create_collection(&w.me, smart(rule)).await.unwrap();
    let items = w.library.collection_items(&w.me, made.id, 100, 0).await.unwrap();
    assert_eq!(made.count, i64::try_from(items.len()).unwrap(), "the count is what opens");
    items.into_iter().map(|i| i.title).collect()
}

#[tokio::test]
async fn a_rule_is_each_of_its_conditions() {
    let w = world().await;
    let ids = seed(&w).await;
    let none = CollectionRule::default();
    assert_eq!(found(&w, none.clone()).await, ["Alpha", "Bravo", "Charlie", "Delta"], "not episodes");
    assert_eq!(found(&w, CollectionRule { episodes: true, ..none.clone() }).await.len(), 5);
    assert_eq!(found(&w, CollectionRule { genres: vec!["comedy".into()], ..none.clone() }).await, ["Bravo", "Charlie"]);
    assert_eq!(found(&w, CollectionRule { library_types: vec!["music".into()], ..none.clone() }).await, ["Delta"]);
    assert_eq!(found(&w, CollectionRule { libraries: vec![1], ..none.clone() }).await, ["Alpha", "Bravo", "Charlie"]);
    assert_eq!(
        found(&w, CollectionRule { year_from: 2000, year_to: 2015, ..none.clone() }).await,
        ["Bravo", "Charlie"]
    );
    assert_eq!(found(&w, CollectionRule { rating_min: 7.0, ..none.clone() }).await, ["Alpha", "Charlie"]);
    assert_eq!(found(&w, CollectionRule { runtime_min_sec: 6000.0, ..none.clone() }).await, ["Bravo", "Charlie"]);
    assert_eq!(found(&w, CollectionRule { runtime_max_sec: 3600.0, ..none.clone() }).await, ["Delta"]);
    assert_eq!(found(&w, CollectionRule { added_within_days: 7, ..none.clone() }).await, ["Alpha", "Charlie", "Delta"]);
    assert_eq!(found(&w, CollectionRule { search: "ha".into(), ..none.clone() }).await, ["Alpha", "Charlie"]);
    assert_eq!(
        found(&w, CollectionRule { search: "100%".into(), ..none.clone() }).await,
        Vec::<String>::new(),
        "no wildcards"
    );
    // What was watched and liked is the account's own.
    w.library
        .save_progress(&w.me, ids[0], ProgressInput { position_ms: 0, watched: Some(true), made_at: None })
        .await
        .unwrap();
    w.library
        .save_progress(&w.me, ids[1], ProgressInput { position_ms: 600_000, watched: None, made_at: None })
        .await
        .unwrap();
    w.library.set_reaction(&w.me, ids[2], 1).await.unwrap();
    assert_eq!(found(&w, CollectionRule { watched: "yes".into(), ..none.clone() }).await, ["Alpha"]);
    assert_eq!(found(&w, CollectionRule { watched: "started".into(), ..none.clone() }).await, ["Bravo"]);
    assert_eq!(found(&w, CollectionRule { watched: "no".into(), ..none.clone() }).await, ["Bravo", "Charlie", "Delta"]);
    assert_eq!(found(&w, CollectionRule { liked: true, ..none.clone() }).await, ["Charlie"]);
    // A limit cuts the list, and the order can be turned round.
    let made = w
        .library
        .create_collection(&w.me, smart(CollectionRule { sort: "year".into(), desc: true, limit: 2, ..none }))
        .await
        .unwrap();
    assert_eq!(made.count, 2);
    let top: Vec<String> =
        w.library.collection_items(&w.me, made.id, 100, 0).await.unwrap().into_iter().map(|i| i.title).collect();
    assert_eq!(top, ["Delta", "Charlie"]);
    assert!(w.library.collection_items(&w.me, made.id, 100, 2).await.unwrap().is_empty());
}

#[tokio::test]
async fn caps_and_edges() {
    let w = world().await;
    let ids = seed(&w).await;
    let plain = |name: &str| NewCollection {
        name: name.into(),
        description: String::new(),
        kind: CollectionKind::Manual,
        shared: false,
        rule: None,
    };
    for n in 0..200 {
        w.library.create_collection(&w.me, plain(&format!("List {n}"))).await.unwrap();
    }
    assert!(matches!(w.library.create_collection(&w.me, plain("One too many")).await, Err(Error::Conflict(_))));
    let list = w.library.collections(&w.me).await.unwrap()[0].id;
    // Batches are one to 2000 titles; nothing the viewer can't see goes in.
    assert!(matches!(w.library.add_to_collection(&w.me, list, &[]).await, Err(Error::Invalid { .. })));
    let many: Vec<i64> = (1..=2001).collect();
    assert!(matches!(w.library.add_to_collection(&w.me, list, &many).await, Err(Error::Invalid { .. })));
    assert_eq!(w.library.add_to_collection(&w.me, list, &[ids[0], 424_242]).await.unwrap(), 1);
    // A title that goes away takes its place in the list with it.
    w.db.write(|tx| Ok::<_, Error>(tx.execute("DELETE FROM items", [])?)).await.unwrap();
    assert_eq!(w.library.collection(&w.me, list).await.unwrap().count, 0);
    // A smart rule that is too long is refused.
    let long = CollectionRule { genres: vec!["x".into(); 51], ..CollectionRule::default() };
    assert!(matches!(w.library.create_collection(&w.me, smart(long)).await, Err(Error::Invalid { .. })));
    let change = CollectionChange { name: Some(" ".into()), ..CollectionChange::default() };
    assert!(matches!(w.library.update_collection(&w.me, list, change).await, Err(Error::Invalid { .. })));
}

#[tokio::test]
async fn playing_on_counts_as_time_watched() {
    let w = world().await;
    let ids = seed(&w).await;
    let at = |ms| ProgressInput { position_ms: ms, watched: None, made_at: None };
    // The first save sets a place; ticks of ten seconds add up; a jump of an hour is a seek, not watching.
    w.library.save_progress(&w.me, ids[0], at(100_000)).await.unwrap();
    w.library.save_progress(&w.me, ids[0], at(110_000)).await.unwrap();
    w.library.save_progress(&w.me, ids[0], at(120_000)).await.unwrap();
    w.library.save_progress(&w.me, ids[0], at(3_000_000)).await.unwrap();
    w.library.save_progress(&w.me, ids[0], at(10_000)).await.unwrap();
    let totals = w
        .library
        .most_watched(&w.me, WatchQuery { account: Some(w.me.account.id), by: WatchBy::Title, ..WatchQuery::default() })
        .await
        .unwrap();
    assert_eq!(totals.len(), 1);
    assert_eq!((totals[0].id, totals[0].seconds), (ids[0], 20.0));
    // Everyone's time is for an administrator alone, and a day in the future counts nothing.
    let future = WatchQuery { account: Some(w.me.account.id), from_day: 99_990_101, ..WatchQuery::default() };
    assert!(w.library.most_watched(&w.me, future).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_renamed_creator_renames_the_studio_of_its_videos() {
    let w = world().await;
    let ids = seed(&w).await;
    let (a, b) = (ids[0], ids[1]);
    w.db.write(move |tx| {
        tx.execute(
            "INSERT INTO creators (id, library_id, key, name, added_at, updated_at) VALUES (1, 1, 'k', 'Old', 0, 0)",
            [],
        )?;
        tx.execute("INSERT INTO creator_items (item_id, creator_id) VALUES (?1, 1)", [a])?;
        tx.execute("UPDATE items SET kind = 'video', studios = '[\"Old\"]' WHERE id = ?1", [a])?;
        Ok::<_, Error>(())
    })
    .await
    .unwrap();
    let change = CreatorChange { name: Some("New".into()), ..CreatorChange::default() };
    w.library.update_creator(&w.me, 1, change).await.unwrap();
    let studios: (String, String) =
        w.db.read(move |c| {
            let one = |id: i64| c.query_row("SELECT studios FROM items WHERE id = ?1", [id], |r| r.get::<_, String>(0));
            Ok::<_, Error>((one(a)?, one(b)?))
        })
        .await
        .unwrap();
    assert_eq!(studios, (r#"["New"]"#.to_owned(), "[]".to_owned()));
}

#[tokio::test]
async fn archive_comments_replace_the_last_ones_and_keep_the_most_liked() {
    let w = world().await;
    let ids = seed(&w).await;
    let said = |who: &str, text: &str, likes: i64| ImportedComment {
        author: who.into(),
        text: text.into(),
        written_at: Some(1_000),
        likes: Some(likes),
    };
    // What people wrote here stays beside what came with the archive.
    let own = w.library.add_comment(&w.me, ids[0], None, "Mine").await.unwrap();
    let first = vec![said("Ann", "old", 1), said("Bo", "   ", 9), said("Cy", "good", 7)];
    assert_eq!(w.library.import_comments(ids[0], first).await.unwrap(), 2, "the empty one is dropped");
    let many: Vec<ImportedComment> = (0..600).map(|n| said("Dee", &format!("c{n}"), n)).collect();
    assert_eq!(w.library.import_comments(ids[0], many).await.unwrap(), 500);
    let (all, total) = w.library.comments(&w.me, ids[0], 200, 0).await.unwrap();
    assert_eq!(total, 501);
    assert!(all.iter().any(|c| c.id == own.id && !c.imported));
    let imported: Vec<_> = all.iter().filter(|c| c.imported).collect();
    assert_eq!(imported[0].body, "c599", "the most liked first");
    assert!(imported.iter().all(|c| c.author == "Dee"), "the first archive's comments are gone");
}
