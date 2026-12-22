// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where the anime of a TV library appears: the "animeIn" setting, over the lists a library is shown with.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{Core, Viewer};
use wms_db::Db;
use wms_library::{Browse, Library, Query};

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

/// A TV library (1) with one anime and one other show, and an anime library (2) with one show, when asked for.
async fn world(with_anime_library: bool) -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let signed =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let me = core.viewer(&signed.token).await.unwrap().unwrap();
    let library = Library::start(db.clone(), core).await.unwrap();
    db.write(move |tx| {
        let add_library = |id: i64, name: &str, kind: &str| {
            let sql = "INSERT INTO libraries (id, name, kind, created_at) VALUES (?1, ?2, ?3, 0)";
            tx.execute(sql, wms_db::rusqlite::params![id, name, kind]).map(drop)
        };
        let add_show = |library: i64, title: &str, genres: &str, year: i64| {
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, genres, year, added_at, updated_at)
                 VALUES (?1, 'show', ?2, ?2, lower(?2), ?3, ?4, 0, 0)",
                wms_db::rusqlite::params![library, title, genres, year],
            )
            .map(drop)
        };
        add_library(1, "TV", "shows")?;
        add_show(1, "Drawn Days", r#"["Anime","Comedy"]"#, 1991)?;
        add_show(1, "Harbour Nights", r#"["Drama"]"#, 2019)?;
        if with_anime_library {
            add_library(2, "Anime", "anime")?;
            add_show(2, "Star Tower", r#"["Anime"]"#, 2020)?;
        }
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    World { _dir: dir, db, library, me }
}

async fn anime_in(w: &World, value: &'static str) {
    let sql = "INSERT OR REPLACE INTO settings (key, value) VALUES ('animeIn', ?1)";
    w.db.write(move |tx| tx.execute(sql, [value]).map(drop).map_err(wms_library::Error::from)).await.unwrap();
}

/// The titles a library lists, browsed and plainly, which agree.
async fn listed(w: &World, library: i64) -> Vec<String> {
    let query = Query { library: Some(library), ..Query::default() };
    let page = w.library.items(&w.me, query).await.unwrap();
    let mut names: Vec<String> = page.items.iter().map(|i| i.title.clone()).collect();
    names.sort();
    let found =
        w.library.browse(&w.me, Browse { library: Some(library), limit: 50, ..Browse::default() }).await.unwrap();
    let mut browsed: Vec<String> = found.items.iter().map(|i| i.title.clone()).collect();
    browsed.sort();
    assert_eq!(browsed, names);
    names
}

/// The genres a library offers as filters.
async fn genres(w: &World, library: i64) -> Vec<String> {
    let facets = w.library.facets(&w.me, Some(library)).await.unwrap();
    let mut names: Vec<String> = facets.genres.iter().map(|g| g.label.clone()).collect();
    names.sort();
    names
}

#[tokio::test]
async fn browsing_and_filters_list_anime_where_the_setting_says() {
    let w = world(true).await;
    // Both, as it comes: the anime library has the TV library's anime too.
    assert_eq!(listed(&w, 1).await, ["Drawn Days", "Harbour Nights"]);
    assert_eq!(listed(&w, 2).await, ["Drawn Days", "Star Tower"]);
    assert_eq!(genres(&w, 2).await, ["Anime", "Comedy"]);
    anime_in(&w, "anime").await;
    assert_eq!(listed(&w, 1).await, ["Harbour Nights"]);
    assert_eq!(listed(&w, 2).await, ["Drawn Days", "Star Tower"]);
    assert_eq!(genres(&w, 1).await, ["Drama"]);
}

#[tokio::test]
async fn anime_stays_in_its_tv_library_while_there_is_no_anime_library() {
    let w = world(false).await;
    anime_in(&w, "anime").await;
    assert_eq!(listed(&w, 1).await, ["Drawn Days", "Harbour Nights"]);
}
