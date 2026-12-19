// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Items, paging, limits and progress over a real database.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{Core, Role, Viewer};
use wms_db::Db;
use wms_library::{ItemKind, ItemModules, Library, ProgressInput, Query, Sort};

const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

struct World {
    _dir: tempfile::TempDir,
    db: Db,
    core: Core,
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
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    World { _dir: dir, db, core, library, admin }
}

/// Adds titles straight into the database, as a scan would.
async fn add(db: &Db, rows: &[(&str, &str, Option<i64>, Option<i64>)]) -> Vec<i64> {
    let rows: Vec<(String, String, Option<i64>, Option<i64>)> =
        rows.iter().map(|(k, t, age, parent)| ((*k).into(), (*t).into(), *age, *parent)).collect();
    db.write(move |tx| {
        tx.execute(
            "INSERT OR IGNORE INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)",
            [],
        )?;
        let mut ids = vec![];
        for (n, (kind, title, age, parent)) in rows.into_iter().enumerate() {
            tx.execute(
                "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, min_age, runtime_ms, added_at,
                   updated_at) VALUES (1, ?1, ?2, ?3, ?4, lower(?4), ?5, 3600000, ?6, 0)",
                wms_db::rusqlite::params![parent, kind, format!("{title}{n}"), title, age, n as i64],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO items_search (rowid, title, original_title, people) VALUES (?1, ?2, '', '')",
                wms_db::rusqlite::params![id, title],
            )?;
            ids.push(id);
        }
        Ok::<_, wms_library::Error>(ids)
    })
    .await
    .unwrap()
}

async fn child(w: &World) -> Viewer {
    w.core.create_account(&w.admin, "Little", Role::Kids, None, None).await.unwrap();
    let signed = w
        .core
        .sign_in(
            "Little",
            None,
            None,
            "test".into(),
            wms_core::Origin { address: HERE, here: true, home: true, secure: false, proxied: false },
        )
        .await
        .unwrap();
    w.core.viewer(&signed.token).await.unwrap().unwrap()
}

#[tokio::test]
async fn pages_by_cursor_without_repeats() {
    let w = world().await;
    let titles: Vec<String> = (0..7).map(|n| format!("Title {n}")).collect();
    let rows: Vec<(&str, &str, Option<i64>, Option<i64>)> =
        titles.iter().map(|t| ("movie", t.as_str(), Some(0), None)).collect();
    add(&w.db, &rows).await;
    let mut seen = vec![];
    let mut cursor = None;
    loop {
        let page = w.library.items(&w.admin, Query { limit: Some(3), cursor, ..Query::default() }).await.unwrap();
        assert_eq!(page.total, 7);
        seen.extend(page.items.iter().map(|i| i.title.clone()));
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(seen, titles);
    let newest = w
        .library
        .items(&w.admin, Query { sort: Sort::Added, descending: true, limit: Some(1), ..Query::default() })
        .await
        .unwrap();
    assert_eq!(newest.items[0].title, "Title 6");
}

#[tokio::test]
async fn a_child_never_sees_what_its_limits_hide() {
    let w = world().await;
    let ids = add(
        &w.db,
        &[
            ("movie", "Gentle", Some(0), None),
            ("movie", "Scary", Some(15), None),
            ("movie", "Unrated", None, None),
            ("show", "Late Show", Some(15), None),
        ],
    )
    .await;
    let ep = add(&w.db, &[("season", "Season 1", None, Some(ids[3]))]).await;
    let ep = add(&w.db, &[("episode", "Pilot", Some(0), Some(ep[0]))]).await[0];
    let kid = child(&w).await;
    let page = w.library.items(&kid, Query::default()).await.unwrap();
    assert_eq!(page.items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["Gentle"]);
    assert_eq!(page.total, 1);
    assert!(matches!(w.library.item(&kid, ids[1]).await, Err(wms_library::Error::NotFound)));
    assert!(
        matches!(w.library.item(&kid, ep).await, Err(wms_library::Error::NotFound)),
        "an episode of a show rated 15"
    );
    assert!(w.library.item(&w.admin, ep).await.is_ok());
    let found = w.library.items(&kid, Query { search: Some("scar".into()), ..Query::default() }).await.unwrap();
    assert!(found.items.is_empty());
    let found = w.library.items(&w.admin, Query { search: Some("scar".into()), ..Query::default() }).await.unwrap();
    assert_eq!(found.items.len(), 1);
}

#[tokio::test]
async fn progress_and_watched() {
    let w = world().await;
    let ids = add(&w.db, &[("movie", "Long Film", Some(0), None), ("show", "A Show", None, None)]).await;
    let p =
        w.library.save_progress(&w.admin, ids[0], ProgressInput { position_ms: 600_000, watched: None }).await.unwrap();
    assert!(!p.watched);
    assert_eq!(w.library.progress(&w.admin, ids[0]).await.unwrap().unwrap().position_ms, 600_000);
    let p = w
        .library
        .save_progress(&w.admin, ids[0], ProgressInput { position_ms: 3_500_000, watched: None })
        .await
        .unwrap();
    assert!(p.watched && p.play_count == 1 && p.position_ms == 0);
    let p = w
        .library
        .save_progress(&w.admin, ids[0], ProgressInput { position_ms: 0, watched: Some(false) })
        .await
        .unwrap();
    assert!(!p.watched);
    // A whole show is marked through its episodes.
    let season = add(&w.db, &[("season", "S1", None, Some(ids[1]))]).await[0];
    let eps = add(&w.db, &[("episode", "One", None, Some(season)), ("episode", "Two", None, Some(season))]).await;
    w.library.save_progress(&w.admin, ids[1], ProgressInput { position_ms: 0, watched: Some(true) }).await.unwrap();
    for ep in eps {
        assert!(w.library.progress(&w.admin, ep).await.unwrap().unwrap().watched);
    }
    assert!(matches!(
        w.library.save_progress(&w.admin, ids[1], ProgressInput { position_ms: 5, watched: None }).await,
        Err(wms_library::Error::Invalid { .. })
    ));
    let _ = ItemKind::ALL;
}

#[tokio::test]
async fn the_module_that_identified_an_item_and_its_play_route() {
    let w = world().await;
    let ids = add(&w.db, &[("movie", "A Film", Some(0), None)]).await;
    let l = &w.library;
    assert_eq!(l.item_modules(ids[0]).await.unwrap(), ItemModules::default());

    l.set_identified_by(ids[0], Some("discs".into())).await.unwrap();
    l.set_play_route(ids[0], Some("disc".into())).await.unwrap();
    let m = l.item_modules(ids[0]).await.unwrap();
    assert_eq!((m.identified_by.as_deref(), m.play_route.as_deref()), (Some("discs"), Some("disc")));

    // The same module identifying it again keeps its route.
    l.set_identified_by(ids[0], Some("discs".into())).await.unwrap();
    assert_eq!(l.item_modules(ids[0]).await.unwrap().play_route.as_deref(), Some("disc"));

    // Identified again by something else: both are cleared.
    l.set_identified_by(ids[0], None).await.unwrap();
    assert_eq!(l.item_modules(ids[0]).await.unwrap(), ItemModules::default());

    assert!(matches!(l.item_modules(999_999).await, Err(wms_library::Error::NotFound)));
    assert!(matches!(l.set_play_route(999_999, None).await, Err(wms_library::Error::NotFound)));
}
