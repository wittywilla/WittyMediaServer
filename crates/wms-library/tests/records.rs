// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Items, paging, limits and progress over a real database.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{Core, Role, Viewer};
use wms_db::Db;
use wms_library::{Asked, Edit, Entry, ItemKind, ItemModules, Library, ProgressInput, Query, Sort};

const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const ORIGIN: wms_core::Origin =
    wms_core::Origin { address: HERE, here: true, home: true, secure: false, proxied: false };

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
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, ORIGIN).await.unwrap();
    let admin = core.viewer(&signed.token).await.unwrap().unwrap();
    core.finish_first_run("0.10.0").await.unwrap();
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
    let signed = w.core.sign_in("Little", None, None, "test".into(), ORIGIN).await.unwrap();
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
    let p = w
        .library
        .save_progress(&w.admin, ids[0], ProgressInput { position_ms: 600_000, watched: None, made_at: None })
        .await
        .unwrap();
    assert!(!p.watched);
    assert_eq!(w.library.progress(&w.admin, ids[0]).await.unwrap().unwrap().position_ms, 600_000);
    let p = w
        .library
        .save_progress(&w.admin, ids[0], ProgressInput { position_ms: 3_500_000, watched: None, made_at: None })
        .await
        .unwrap();
    assert!(p.watched && p.play_count == 1 && p.position_ms == 0);
    let p = w
        .library
        .save_progress(&w.admin, ids[0], ProgressInput { position_ms: 0, watched: Some(false), made_at: None })
        .await
        .unwrap();
    assert!(!p.watched);
    // A whole show is marked through its episodes.
    let season = add(&w.db, &[("season", "S1", None, Some(ids[1]))]).await[0];
    let eps = add(&w.db, &[("episode", "One", None, Some(season)), ("episode", "Two", None, Some(season))]).await;
    w.library
        .save_progress(&w.admin, ids[1], ProgressInput { position_ms: 0, watched: Some(true), made_at: None })
        .await
        .unwrap();
    for ep in eps {
        assert!(w.library.progress(&w.admin, ep).await.unwrap().unwrap().watched);
    }
    assert!(matches!(
        w.library.save_progress(&w.admin, ids[1], ProgressInput { position_ms: 5, watched: None, made_at: None }).await,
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

#[tokio::test]
async fn what_a_child_watches_and_is_refused_is_kept_for_whoever_looks_after_them() {
    let w = world().await;
    let ids = add(&w.db, &[("show", "Garden Friends", Some(0), None), ("movie", "Night Shift", Some(18), None)]).await;
    let (show, hidden) = (ids[0], ids[1]);
    let season = add(&w.db, &[("season", "Season 1", Some(0), Some(show))]).await[0];
    let episode = add(&w.db, &[("episode", "The Pond", Some(0), Some(season))]).await[0];
    let kid = child(&w).await;
    let at = |position_ms| ProgressInput { position_ms, watched: None, made_at: None };
    for position in [10_000, 20_000, 30_000] {
        w.library.save_progress(&kid, episode, at(position)).await.unwrap();
        w.library.save_progress(&w.admin, episode, at(position)).await.unwrap();
    }
    // A jump ahead isn't time watched, and neither is a mark made by hand.
    w.library.save_progress(&kid, episode, at(1_800_000)).await.unwrap();
    w.library
        .save_progress(&kid, episode, ProgressInput { position_ms: 0, watched: Some(true), made_at: None })
        .await
        .unwrap();
    for _ in 0..2 {
        assert!(matches!(w.library.item(&kid, hidden).await, Err(wms_library::Error::NotFound)));
        assert!(matches!(w.library.item(&kid, 999).await, Err(wms_library::Error::NotFound)));
    }

    let mut report = w.core.activity(&w.admin, kid.account.id, 14).await.unwrap();
    for _ in 0..200 {
        if report.refused.first().is_some_and(|r| r.times == 2) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        report = w.core.activity(&w.admin, kid.account.id, 14).await.unwrap();
    }
    let watched: Vec<_> =
        report.watched.iter().map(|t| (t.item, t.title.as_str(), t.show.as_deref(), t.seconds)).collect();
    assert_eq!(watched, [(episode, "The Pond", Some("Garden Friends"), 30)]);
    let refused: Vec<_> = report.refused.iter().map(|r| (r.what.clone(), r.times)).collect();
    assert_eq!(refused, [(wms_core::Refused::Title { item: hidden, title: "Night Shift".into() }, 2)]);

    // Nothing is kept about someone without limits.
    let kept: i64 =
        w.db.read(|c| {
            let sql =
                "SELECT count(*) FROM profile_watched w JOIN accounts a ON a.id = w.account_id WHERE a.role = 'admin'";
            c.query_row(sql, [], |r| r.get(0)).map_err(wms_library::Error::from)
        })
        .await
        .unwrap();
    assert_eq!(kept, 0);
}

#[tokio::test]
async fn what_a_module_sets_is_kept_and_what_is_the_same_is_not_written() {
    let w = world().await;
    let film = add(&w.db, &[("movie", "Paper Lanterns", None, None)]).await[0];
    let set = |name: &str, v| [(name.to_owned(), v)].into();
    let first = Edit {
        title: Some("The Lanterns".into()),
        year: Some(1999),
        fields: set("tv.seen", true.into()),
        ..Edit::default()
    };
    w.library.edit_for_module(film, first).await.unwrap();
    let second = Edit { fields: set("tv.seen", serde_json::Value::Null), ..Edit::default() };
    let one = Asked { ids: Some(vec![film]), limit: 1, ..Asked::default() };
    assert_eq!(w.library.told(one.clone()).await.unwrap()[0].fields["tv.seen"], true);
    w.library.edit_for_module(film, second).await.unwrap();
    let told = w.library.told(one).await.unwrap().remove(0);
    assert_eq!((told.title.as_str(), told.sort_title.as_str(), told.year), ("The Lanterns", "lanterns", Some(1999)));
    assert!(told.fields.is_empty(), "a null takes a field away");
    let locks: String =
        w.db.read(move |c| Ok::<_, wms_library::Error>(c.query_row("SELECT locks FROM items", [], |r| r.get(0))?))
            .await
            .unwrap();
    assert_eq!(locks, r#"["title","year"]"#, "so no scan writes over them");

    let entry = |path: &str, title: &str| Entry {
        path: path.into(),
        kind: "commercial".into(),
        title: title.into(),
        ..Entry::default()
    };
    let ids = w.library.put_entries(1, "shelf", vec![entry("a://1", "One"), entry("a://2", "Two")]).await.unwrap();
    // As if they had been put long ago.
    let old = |tx: &wms_db::rusqlite::Transaction<'_>| {
        tx.execute("UPDATE items SET updated_at = 5", [])?;
        Ok::<_, wms_library::Error>(())
    };
    w.db.write(old).await.unwrap();
    let again = w.library.put_entries(1, "shelf", vec![entry("a://1", "One"), entry("a://2", "Second")]).await.unwrap();
    assert_eq!(again, ids);
    let all = w.library.told(Asked { library: Some(1), limit: 10, ..Asked::default() }).await.unwrap();
    // The film is not an entry the module put, so putting entries leaves it.
    assert_eq!(all.iter().map(|t| t.id).collect::<Vec<_>>(), [film, ids[0], ids[1]]);
    let (same, changed) = (&all[1], &all[2]);
    assert_eq!(same.updated_at, 5, "what was the same wasn't written");
    assert!(changed.updated_at > 5 && changed.title == "Second");
    let search = Query { search: Some("sec".into()), ..Query::default() };
    assert_eq!(w.library.items(&w.admin, search).await.unwrap().items[0].id, changed.id);
    // An entry the module leaves out goes, and what it never put still stays.
    w.library.put_entries(1, "shelf", vec![entry("a://2", "Second")]).await.unwrap();
    let left = w.library.told(Asked { library: Some(1), limit: 10, ..Asked::default() }).await.unwrap();
    assert_eq!(left.iter().map(|t| t.id).collect::<Vec<_>>(), [film, ids[1]]);
}

#[tokio::test]
async fn a_modules_items_and_its_own_words_for_them_are_found() {
    let w = world().await;
    let theirs = add(&w.db, &[("movie", "Paper Lanterns", None, None), ("movie", "Night Shift", None, None)]).await;
    w.library.set_identified_by(theirs[0], Some("tv".into())).await.unwrap();
    let find = async |module: Option<(String, Vec<i64>)>, word: Option<&str>| -> Vec<i64> {
        let asked = Asked { module, module_kind: word.map(Into::into), limit: 10, ..Asked::default() };
        w.library.told(asked).await.unwrap().iter().map(|t| t.id).collect()
    };
    assert_eq!(find(Some(("tv".into(), vec![])), None).await, [theirs[0]]);
    assert_eq!(find(Some(("tv".into(), vec![1])), None).await, theirs, "what is in a library it holds too");
    assert!(find(Some(("other".into(), vec![])), None).await.is_empty());
    assert!(find(None, Some("reel")).await.is_empty());
    let entry = |path: &str, title: &str| Entry {
        path: path.into(),
        kind: "clip".into(),
        title: title.into(),
        ..Entry::default()
    };
    let mut one = entry("a://1", "One");
    one.module_kind = Some("reel".into());
    let ids = w.library.put_entries(1, "shelf", vec![one, entry("a://2", "Two")]).await.unwrap();
    assert_eq!(find(None, Some("reel")).await, [ids[0]]);
    // The word goes when the module leaves it out.
    w.library.put_entries(1, "shelf", vec![entry("a://1", "One"), entry("a://2", "Two")]).await.unwrap();
    assert!(find(None, Some("reel")).await.is_empty());
}

#[tokio::test]
async fn a_module_changes_a_kind_unless_it_is_fixed_or_holds_others() {
    let w = world().await;
    let ids = add(&w.db, &[("movie", "Paper Lanterns", None, None), ("movie", "Night Shift", None, None)]).await;
    let as_show = || Edit { kind: Some("show".into()), ..Edit::default() };
    let kind = async |id: i64| {
        w.db.read(move |c| {
            Ok::<_, wms_library::Error>(
                c.query_row("SELECT kind FROM items WHERE id = ?1", [id], |r| r.get::<_, String>(0))?,
            )
        })
        .await
        .unwrap()
    };
    assert!(w.library.edit_for_module(ids[0], as_show()).await.unwrap().is_some());
    assert_eq!(kind(ids[0]).await, "show");
    assert!(w.library.edit_for_module(ids[0], as_show()).await.unwrap().is_none(), "it is one already");
    let fixed = ids[1];
    w.db.write(move |tx| {
        tx.execute("UPDATE items SET locks = '[\"kind\"]' WHERE id = ?1", [fixed])?;
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    let both = Edit { title: Some("Another".into()), ..as_show() };
    assert!(matches!(w.library.edit_for_module(fixed, both).await, Err(wms_library::Error::Conflict(_))));
    let told = w.library.told(Asked { ids: Some(vec![fixed]), limit: 1, ..Asked::default() }).await.unwrap();
    assert_eq!(told[0].title, "Night Shift", "nothing of a refused change is kept");
    assert_eq!(kind(fixed).await, "movie", "what was fixed by hand wins");
    // A module may say any kind of a title that holds nothing; a kind there is no such thing as is refused.
    let loose = Edit { kind: Some("episode".into()), ..Edit::default() };
    assert!(w.library.edit_for_module(ids[0], loose).await.is_ok());
    assert_eq!(kind(ids[0]).await, "episode");
    let odd = Edit { kind: Some("sculpture".into()), ..Edit::default() };
    assert!(w.library.edit_for_module(ids[0], odd).await.is_err());

    // By hand it changes even what is fixed, and is fixed then against a module.
    assert!(w.library.set_kind(fixed, "show".into()).await.unwrap().is_some());
    assert!(w.library.set_kind(fixed, "show".into()).await.unwrap().is_none(), "it is one already");
    let as_film = Edit { kind: Some("movie".into()), ..Edit::default() };
    assert!(matches!(w.library.edit_for_module(fixed, as_film).await, Err(wms_library::Error::Conflict(_))));
    assert_eq!(kind(fixed).await, "show");
    assert!(w.library.set_kind(fixed, "album".into()).await.is_err());
    assert!(w.library.set_kind(999_999, "movie".into()).await.is_err());
}

#[tokio::test]
async fn a_place_noted_while_away_never_overwrites_a_newer_one() {
    let w = world().await;
    let film = add(&w.db, &[("movie", "Night Shift", Some(0), None)]).await[0];
    let note = |position_ms, made_at| ProgressInput { position_ms, watched: None, made_at };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    w.library.save_progress(&w.admin, film, note(600_000, None)).await.unwrap();
    let kept = w.library.save_progress(&w.admin, film, note(100_000, Some(now - 3600))).await.unwrap();
    assert_eq!(kept.position_ms, 600_000, "an older note changes nothing");
    let newer = w.library.save_progress(&w.admin, film, note(700_000, Some(now + 86_400))).await.unwrap();
    assert_eq!(newer.position_ms, 700_000);
    assert!(newer.updated_at <= now + 60, "a time still to come is taken as now");
}
