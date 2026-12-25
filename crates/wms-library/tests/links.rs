// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Versions of one film: attaching and splitting, the rules, and what lists and a child see.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{Core, Viewer};
use wms_db::Db;
use wms_library::{Library, Link, Query};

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
        let add = |library: i64, kind: &str, title: &str, extra: &str| {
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
    w.library.attach(copy, main, Link::Version, "", "  4K   cut ").await.unwrap();
    assert!(!titles(&w).await.contains(&"Lantern 4K".to_owned()));
    // A search does not show it beside the main one either, though the copy can still be opened by its own id.
    let found = w.library.items(&w.admin, Query { search: Some("Lantern".into()), ..Query::default() }).await.unwrap();
    assert!(found.items.iter().all(|i| i.id != copy));
    assert_eq!(w.library.item(&w.admin, copy).await.unwrap().title, "Lantern 4K");
    let versions = w.library.attached_to(&w.admin, main, Some(Link::Version)).await.unwrap();
    assert_eq!(versions.len(), 1);
    let v = &versions[0];
    assert_eq!((v.id, v.label.as_str(), v.width, v.height, v.size), (copy, "4K cut", Some(3840), Some(2160), 1000));
    let held = w.library.attached_as(&w.admin, copy).await.unwrap();
    assert_eq!(held, Some((main, Link::Version, String::new(), "4K cut".to_owned())));
    assert_eq!(w.library.attached_as(&w.admin, main).await.unwrap(), None);
    // Split, and it is a title of its own again.
    assert!(w.library.detach(copy).await.unwrap());
    assert!(!w.library.detach(copy).await.unwrap());
    assert_eq!(titles(&w).await.len(), 4);
    assert!(w.library.attached_to(&w.admin, main, None).await.unwrap().is_empty());
}

#[tokio::test]
async fn the_rules_of_attaching_copies() {
    let w = world().await;
    let [a, b, elsewhere, episode, kite] = add(&w.db).await;
    let invalid = |r: Result<(), wms_library::Error>| matches!(r, Err(wms_library::Error::Invalid { .. }));
    assert!(invalid(w.library.attach(a, a, Link::Version, "", "").await), "not of itself");
    assert!(invalid(w.library.attach(episode, a, Link::Version, "", "").await), "an episode is no copy");
    assert!(invalid(w.library.attach(a, episode, Link::Version, "", "").await), "nor has one");
    assert!(matches!(w.library.attach(a, 999, Link::Version, "", "").await, Err(wms_library::Error::Invalid { .. })));
    assert!(matches!(w.library.attach(999, a, Link::Version, "", "").await, Err(wms_library::Error::NotFound)));
    w.library.attach(b, a, Link::Version, "", "4K").await.unwrap();
    // One level: not a copy of a copy, and not while it has copies of its own.
    assert!(invalid(w.library.attach(kite, b, Link::Version, "", "").await), "b is a copy");
    assert!(invalid(w.library.attach(a, kite, Link::Version, "", "").await), "a has copies");
    // Attaching again changes the label.
    w.library.attach(b, a, Link::Version, "", "UHD").await.unwrap();
    assert_eq!(w.library.attached_to(&w.admin, a, None).await.unwrap()[0].label, "UHD");
    // Making copies at once: two to twenty, in one library.
    assert!(invalid(w.library.make_versions(&[kite]).await));
    assert!(invalid(w.library.make_versions(&[kite, elsewhere]).await), "different libraries");
}

#[tokio::test]
async fn health_fix_makes_the_rest_copies_of_the_first() {
    let w = world().await;
    let [a, b, _, _, kite] = add(&w.db).await;
    w.library.make_versions(&[kite, a, b]).await.unwrap();
    assert_eq!(w.library.attached_to(&w.admin, kite, Some(Link::Version)).await.unwrap().len(), 2);
    assert_eq!(titles(&w).await, ["Kite", "Pilot"]);
}

#[tokio::test]
async fn a_copy_goes_when_its_main_title_does() {
    let w = world().await;
    let [a, b, ..] = add(&w.db).await;
    w.library.attach(b, a, Link::Version, "", "").await.unwrap();
    w.db.write(move |tx| Ok::<_, wms_library::Error>(tx.execute("DELETE FROM items WHERE id = ?1", [a])?))
        .await
        .unwrap();
    // The copy stays, as a title of its own.
    assert!(w.library.attached_as(&w.admin, b).await.unwrap().is_none());
    assert!(titles(&w).await.contains(&"Lantern 4K".to_owned()));
}

#[tokio::test]
async fn extras_attach_to_films_and_shows_and_a_scan_found_one_keeps_its_parent() {
    let w = world().await;
    let [a, b, _, episode, kite] = add(&w.db).await;
    // A film is an extra of a film; an unknown kind of extra is other.
    w.library.attach(b, a, Link::Extra, "trailer", "").await.unwrap();
    let held = w.library.attached_to(&w.admin, a, Some(Link::Extra)).await.unwrap();
    assert_eq!((held.len(), held[0].extra_type.as_str()), (1, "trailer"));
    assert!(w.library.attached_to(&w.admin, a, Some(Link::Version)).await.unwrap().is_empty());
    w.library.attach(kite, a, Link::Extra, "nonsense", "").await.unwrap();
    assert_eq!(w.library.attached_to(&w.admin, a, None).await.unwrap()[1].extra_type, "other");
    // An episode may be an extra but never a version; what has extras of its own is never one.
    w.library.attach(episode, a, Link::Extra, "", "").await.unwrap();
    assert!(matches!(w.library.attach(a, episode, Link::Extra, "", "").await, Err(wms_library::Error::Invalid { .. })));
}

#[tokio::test]
async fn an_items_source_is_a_file_a_disc_image_or_a_disc_folder() {
    let w = world().await;
    let [plain, image, folder, loose, ripped] = add(&w.db).await;
    let set = |id: i64, extra: &'static str| {
        let db = w.db.clone();
        async move {
            db.write(move |tx| {
                Ok::<_, wms_library::Error>(
                    tx.execute("UPDATE items SET extra = ?2 WHERE id = ?1", wms_db::rusqlite::params![id, extra])?,
                )
            })
            .await
            .unwrap();
        }
    };
    set(image, r#"{"disc":{"format":"bluray","source":"image"}}"#).await;
    set(folder, r#"{"disc":{"format":"dvd-folder","source":"folder"}}"#).await;
    set(loose, r#"{"discSource":"bluray"}"#).await;
    set(ripped, r#"{"discSource":"dvd"}"#).await;
    let at = |id| w.library.item_source(id);
    let s = at(plain).await.unwrap();
    assert_eq!((s.source, s.disc_kind, s.disc_root), ("file", None, None));
    let s = at(image).await.unwrap();
    assert_eq!((s.source, s.disc_kind.as_deref(), s.disc_root), ("disc-image", Some("bluray"), None));
    // A disc folder's root is the folder the item is.
    let s = at(folder).await.unwrap();
    assert_eq!(
        (s.source, s.disc_kind.as_deref(), s.disc_root.as_deref()),
        ("disc-folder", Some("dvd"), Some("/media/Lantern Elsewhere.mkv"))
    );
    let s = at(loose).await.unwrap();
    assert_eq!((s.source, s.disc_kind.as_deref(), s.disc_root), ("file", Some("bluray"), None));
    let s = at(ripped).await.unwrap();
    assert_eq!((s.source, s.disc_kind.as_deref(), s.disc_root), ("file", Some("dvd"), None));
}

#[tokio::test]
async fn attached_lists_linked_titles_and_extras_the_scan_found_and_only_links_detach() {
    let w = world().await;
    let [film, linked, ..] = add(&w.db).await;
    let found = w
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, number, extra, added_at, updated_at)
                 VALUES (1, ?1, 'extra', 'Behind the lantern', 'Behind the lantern', 'behind the lantern', 1,
                   '{\"extraType\":\"featurette\"}', 0, 0)",
                [film],
            )?;
            Ok::<_, wms_library::Error>(tx.last_insert_rowid())
        })
        .await
        .unwrap();
    w.library.attach(linked, film, Link::Extra, "trailer", "").await.unwrap();
    let held = w.library.attached_to(&w.admin, film, None).await.unwrap();
    let words: Vec<_> = held.iter().map(|a| (a.id, a.link, a.extra_type.as_str())).collect();
    assert_eq!(words, [(linked, Link::Extra, "trailer"), (found, Link::Extra, "featurette")]);
    assert_eq!(w.library.attached_to(&w.admin, film, Some(Link::Extra)).await.unwrap().len(), 2);
    assert!(w.library.attached_to(&w.admin, film, Some(Link::Version)).await.unwrap().is_empty());
    // Only a link detaches; a scan-found extra stays where it was found.
    assert!(matches!(w.library.detach(found).await, Err(wms_library::Error::Conflict(_))));
    assert!(w.library.detach(linked).await.unwrap());
    assert_eq!(w.library.attached_to(&w.admin, film, None).await.unwrap().len(), 1);
}

#[tokio::test]
async fn extras_are_told_with_their_title_and_only_to_whom_may_see_both() {
    let w = world().await;
    let [film, trailer, ..] = add(&w.db).await;
    let found =
        w.db.write(move |tx| {
            tx.execute("UPDATE items SET min_age = 16 WHERE id = ?1", [film])?;
            tx.execute("UPDATE items SET min_age = 6 WHERE id = ?1", [trailer])?;
            tx.execute(
                "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, number, extra, added_at, updated_at)
                 VALUES (1, ?1, 'extra', 'Making it', 'Making it', 'making it', 1, '{\"extraType\":\"odd\"}', 0, 0)",
                [film],
            )?;
            Ok::<_, wms_library::Error>(tx.last_insert_rowid())
        })
        .await
        .unwrap();
    let aged =
        |age| wms_core::Limits { ages: Some(wms_core::AgeLimit { age, unrated: true }), ..wms_core::Limits::default() };
    let told = async |limits| w.library.extras_told(vec![film, trailer], limits).await.unwrap();
    assert!(told(None).await.get(&trailer).is_none());
    w.library.attach(trailer, film, Link::Extra, "trailer", "").await.unwrap();
    let words = |all: &std::collections::HashMap<i64, Vec<wms_library::ToldExtra>>| -> Vec<(i64, String, Option<i64>)> {
        all.get(&film).map(|all| all.iter().map(|e| (e.id, e.kind.clone(), e.min_age)).collect()).unwrap_or_default()
    };
    let both = vec![(trailer, "trailer".to_owned(), Some(16)), (found, "other".to_owned(), Some(16))];
    assert_eq!(words(&told(None).await), both);
    assert_eq!(words(&told(Some(aged(16))).await), both);
    assert!(told(Some(aged(12))).await.is_empty());

    // The trailer alone, asked for by its own number, isn't there for them either; on its own it was.
    let alone = async |limits| {
        let asked = wms_library::Asked { limits, ids: Some(vec![trailer, found]), limit: 9, ..Default::default() };
        w.library.told(asked).await.unwrap().len()
    };
    assert_eq!((alone(None).await, alone(Some(aged(16))).await, alone(Some(aged(12))).await), (2, 2, 0));
    w.library.detach(trailer).await.unwrap();
    assert_eq!(alone(Some(aged(12))).await, 1);
}

/// An account held to titles for this age.
fn aged(admin: &Viewer, age: u8) -> Viewer {
    let mut viewer = admin.clone();
    viewer.limits = wms_core::Limits { ages: Some(wms_core::AgeLimit { age, unrated: true }), ..Default::default() };
    viewer
}

async fn rate(db: &Db, id: i64, age: i64) {
    db.write(move |tx| {
        Ok::<_, wms_library::Error>(tx.execute("UPDATE items SET min_age = ?2 WHERE id = ?1", [id, age])?)
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn whoever_may_not_see_one_copy_gets_none_of_them() {
    // The blocked one is the main title, one copy, or the other copy.
    for blocked in 0..3 {
        let w = world().await;
        let [a, b, _, trailer, c] = add(&w.db).await;
        w.library.make_versions(&[a, b, c]).await.unwrap();
        w.library.attach(trailer, a, Link::Extra, "trailer", "").await.unwrap();
        let all = [a, b, c, trailer];
        let child = aged(&w.admin, 12);
        for id in all {
            assert!(w.library.item(&child, id).await.is_ok(), "before: {id}");
        }
        rate(&w.db, [a, b, c][blocked], 18).await;
        for id in all {
            assert!(matches!(w.library.item(&child, id).await, Err(wms_library::Error::NotFound)), "{blocked} {id}");
            assert!(w.library.media_files(&child, id).await.is_err(), "{blocked} {id}");
            assert!(w.library.progress(&child, id).await.is_err(), "{blocked} {id}");
            let save = wms_library::ProgressInput { position_ms: 1, watched: None, made_at: None };
            assert!(w.library.save_progress(&child, id, save).await.is_err(), "{blocked} {id}");
        }
        let found = w.library.items(&child, Query { search: Some("Lantern".into()), ..Query::default() }).await;
        assert!(found.unwrap().items.iter().all(|i| !all.contains(&i.id)), "{blocked}");
        let listed = w.library.items(&child, Query { library: Some(1), ..Query::default() }).await.unwrap();
        assert!(listed.items.iter().all(|i| !all.contains(&i.id)), "{blocked}");
        assert!(w.library.attached_to(&child, a, None).await.unwrap().is_empty(), "{blocked}");
        // Parted, only the blocked file is kept from them.
        for id in [b, c] {
            w.library.detach(id).await.unwrap();
        }
        for (n, id) in [a, b, c].into_iter().enumerate() {
            assert_eq!(w.library.item(&child, id).await.is_ok(), n != blocked, "{blocked} {id}");
        }
    }
}

#[tokio::test]
async fn the_copies_of_a_title_share_one_place_and_one_watched_mark() {
    let w = world().await;
    let [a, b, ..] = add(&w.db).await;
    let save = |id, position_ms, watched| {
        let library = w.library.clone();
        let viewer = w.admin.clone();
        async move {
            library.save_progress(&viewer, id, wms_library::ProgressInput { position_ms, watched, made_at: None }).await
        }
    };
    let at = |id| {
        let library = w.library.clone();
        let viewer = w.admin.clone();
        async move { library.progress(&viewer, id).await.unwrap().map(|p| (p.position_ms, p.watched)) }
    };
    let rows = || async {
        w.db.read(|c| {
            let mut q = c.prepare("SELECT item_id FROM progress ORDER BY item_id")?;
            let found = q.query_map([], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
            Ok::<_, wms_library::Error>(found)
        })
        .await
        .unwrap()
    };
    // What was kept on a copy before it was joined comes with it.
    save(b, 600_000, None).await.unwrap();
    w.library.attach(b, a, Link::Version, "", "").await.unwrap();
    assert_eq!(rows().await, [a]);
    assert_eq!((at(a).await, at(b).await), (Some((600_000, false)), Some((600_000, false))));
    // From either, on the one row.
    save(b, 900_000, None).await.unwrap();
    assert_eq!(at(a).await, Some((900_000, false)));
    save(a, 1_200_000, None).await.unwrap();
    assert_eq!(at(b).await, Some((1_200_000, false)));
    save(b, 0, Some(true)).await.unwrap();
    assert_eq!(at(a).await, Some((0, true)));
    assert_eq!(rows().await, [a]);
    // Something that writes under the copy itself, as an import or a module does.
    w.db.write(move |tx| {
        Ok::<_, wms_library::Error>(tx.execute(
            "INSERT INTO progress (account_id, item_id, position_ms, watched, play_count, updated_at)
             SELECT account_id, ?1, 300000, 0, 0, updated_at + 100 FROM progress WHERE item_id = ?2",
            [b, a],
        )?)
    })
    .await
    .unwrap();
    assert_eq!((rows().await, at(a).await), (vec![a], Some((300_000, false))));
    let account = w.admin.account.id;
    w.library.set_watched(account, b, None, Some(true)).await.unwrap();
    assert_eq!(rows().await, [a]);
    assert_eq!(w.library.watched(vec![b], vec![account]).await.unwrap()[0][0].position_ms, 300_000);
    // Parted, the place stays with the main title.
    w.library.detach(b).await.unwrap();
    assert!(at(a).await.is_some() && at(b).await.is_none());
}

#[tokio::test]
async fn likely_copies_are_proposed_and_never_joined_by_themselves() {
    let w = world().await;
    let [a, b, elsewhere, _, kite] = add(&w.db).await;
    w.db.write(move |tx| {
        for id in [a, b, elsewhere] {
            tx.execute("UPDATE items SET title = 'Lantern', year = 2020 WHERE id = ?1", [id])?;
        }
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    let ids = |groups: &[Vec<wms_library::VersionCopy>]| -> Vec<Vec<i64>> {
        groups.iter().map(|g| g.iter().map(|c| c.id).collect()).collect()
    };
    let found = w.library.versions_overview(&w.admin).await.unwrap();
    // The tallest first; the one in another library is another matter.
    assert_eq!((ids(&found.likely), ids(&found.joined)), (vec![vec![b, a]], vec![]));
    assert!(w.library.attached_as(&w.admin, a).await.unwrap().is_none());
    w.library.make_versions(&[b, a]).await.unwrap();
    let found = w.library.versions_overview(&w.admin).await.unwrap();
    assert_eq!((ids(&found.likely), ids(&found.joined)), (vec![], vec![vec![b, a]]));
    let _ = kite;
    let mut other = w.admin.clone();
    other.account.role = wms_core::Role::Adult;
    assert!(matches!(w.library.versions_overview(&other).await, Err(wms_library::Error::NotFound)));
}
