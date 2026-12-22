// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! An album's year and cover from MusicBrainz and the Cover Art Archive, over a real database.

#![allow(clippy::unwrap_used, missing_docs)]

use std::sync::Arc;

use serde_json::json;
use wms_core::Core;
use wms_db::Db;
use wms_library::{Error, Library, Online};
use wms_metadata::FixtureFetch;
use wms_pictures::ImageCache;

#[tokio::test]
async fn an_album_is_given_its_year_and_cover_once() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let library = Library::start(db.clone(), core).await.unwrap();
    db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Music', 'music', 0);
             INSERT INTO items (id, library_id, kind, key, title, sort_title, album_artist, added_at, updated_at)
             VALUES (1, 1, 'album', 'a', 'Paper Boats', 'paper boats', 'The Invented', 0, 0);",
        )?;
        Ok::<_, Error>(())
    })
    .await
    .unwrap();
    let found = json!({"release-groups": [{
        "id": "0123abcd-0123-abcd-0123-0123456789ab", "score": 100, "title": "Paper Boats",
        "first-release-date": "1999-04-01", "artist-credit": [{"name": "The Invented"}]
    }]});
    let fetch = FixtureFetch::new()
        .json("musicbrainz.org", found)
        .bytes("coverartarchive.org", b"\x89PNG\r\n\x1a\nmade-up picture".to_vec());
    let online = Online::new(Arc::new(fetch), ImageCache::new(dir.path().join("images")));
    assert_eq!(library.look_up_albums(1, &online).await.unwrap(), 1);
    let (year, source): (i64, String) = db
        .read(|c| {
            let row = c.query_row(
                "SELECT i.year, p.source FROM items i JOIN item_pictures p ON p.item_id = i.id WHERE i.id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            Ok::<_, Error>(row)
        })
        .await
        .unwrap();
    assert_eq!((year, source.as_str()), (1999, "musicbrainz"));
    assert_eq!(library.look_up_albums(1, &online).await.unwrap(), 0, "nothing is left to fill");
}
