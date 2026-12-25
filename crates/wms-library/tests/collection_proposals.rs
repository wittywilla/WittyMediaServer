// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Suggested collections: who is told what, what is made only after a yes, and what stays turned down.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{Core, Viewer};
use wms_db::Db;
use wms_library::{Error, Library, ProposalKind};

const HERE: wms_core::Origin = wms_core::Origin {
    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
    here: true,
    home: true,
    secure: false,
    proxied: false,
};

#[tokio::test]
async fn suggestions_respect_limits_and_wait_for_a_yes() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let signed =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let admin = core.viewer(&signed.token).await.unwrap().unwrap();
    let library = Library::start(db.clone(), core).await.unwrap();
    db.write(|tx| {
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Movies', 'movies', 0)", [])?;
        tx.execute("INSERT INTO people (id, name, key, sort_name) VALUES (1, 'Cy Ford', 'cy ford', 'ford')", [])?;
        // (title, series, tags, hidden)
        let rows = [
            ("Kite One", "Kite Collection", r#"["Christmas"]"#, 0),
            ("Kite Two", "Kite Collection", r#"["xmas"]"#, 0),
            ("Kite Three", "Kite Collection", "[]", 1),
            ("Lone", "Lone Collection", "[]", 0),
            ("Lone Again", "Lone Collection", "[]", 1),
        ];
        for (id, (title, series, tags, hidden)) in rows.into_iter().enumerate() {
            tx.execute(
                "INSERT INTO items (id, library_id, kind, key, title, sort_title, extra, tags, hidden, added_at,
                   updated_at) VALUES (?1, 1, 'movie', ?2, ?2, lower(?2), json_object('series', ?3), ?4, ?5, 0, 0)",
                wms_db::rusqlite::params![id as i64 + 1, title, series, tags, hidden],
            )?;
        }
        for item in [1, 2, 4] {
            tx.execute(
                "INSERT INTO credits (item_id, person_id, source, role, job) VALUES (?1, 1, 'nfo', 'crew', 'Director')",
                [item],
            )?;
        }
        Ok::<_, Error>(())
    })
    .await
    .unwrap();

    let mut other: Viewer = admin.clone();
    other.account.role = wms_core::Role::Adult;
    assert!(matches!(library.collection_proposals(&other).await, Err(Error::NotFound)));
    assert!(matches!(library.make_proposed_collection(&other, "season:christmas").await, Err(Error::NotFound)));
    assert!(matches!(library.dismiss_collection_proposal(&other, "season:christmas").await, Err(Error::NotFound)));

    // A hidden movie neither counts nor is named, so a series with one movie to see isn't suggested.
    let found = library.collection_proposals(&admin).await.unwrap();
    let keys: Vec<&str> = found.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(keys, ["series:kite collection", "director:cy ford", "season:christmas"]);
    assert_eq!((found[0].kind, found[0].count), (ProposalKind::Series, 2));
    assert!(library.collections(&admin).await.unwrap().is_empty(), "nothing is made by asking");

    library.dismiss_collection_proposal(&admin, "season:christmas").await.unwrap();
    for key in ["series:kite collection", "director:cy ford"] {
        let made = library.make_proposed_collection(&admin, key).await.unwrap();
        assert!(made.shared);
        let held = library.collection_items(&admin, made.id, 0, 0).await.unwrap();
        assert_eq!(held.len() as i64, made.count, "{key}");
    }
    assert!(matches!(library.make_proposed_collection(&admin, "season:christmas").await, Err(Error::NotFound)));
    assert!(library.collection_proposals(&admin).await.unwrap().is_empty());

    // Someone else, who may see none of it, isn't told of the collections at all.
    other.account.id += 1;
    other.limits.blocked.items.extend([1, 2, 3, 4, 5]);
    assert!(library.collections(&other).await.unwrap().is_empty());
}
