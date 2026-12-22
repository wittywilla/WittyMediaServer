// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Bookmarks over the wire: a profile's own, deleted for good, and kept from those the book is kept from. And the
//! signed address of a book's file.

#![allow(clippy::unwrap_used)]

mod support;

use http::StatusCode;
use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::*;

/// Puts a book with this file in a library.
async fn add_book(server: &Server, file: &std::path::Path) -> i64 {
    let path = file.to_string_lossy().into_owned();
    let size = std::fs::metadata(file).map_or(0, |m| m.len() as i64);
    server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Shelf', 'books', 0)", [])?;
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, added_at, updated_at)
                 VALUES (1, 'book', 'Story', 'Story', 'story', 0, 0, 0)",
                [],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, ?3, 0)",
                wms_db::rusqlite::params![id, path, size],
            )?;
            Ok::<_, wms_db::Error>(id)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn bookmarks_are_each_profiles_own_and_go_when_deleted() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("Story.pdf");
    std::fs::write(&file, b"%PDF-1.4 a story").unwrap();
    let id = add_book(&server, &file).await.to_string();

    let new = |name: &str, at| BookmarkInput { name: name.into(), position_ms: at };
    let second = owner.add_bookmark(&id, &new("Later", 2000)).await.unwrap();
    let first = owner.add_bookmark(&id, &new("Start", 1000)).await.unwrap();
    let all = owner.list_bookmarks(&id).await.unwrap().bookmarks;
    assert_eq!(all.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["Start", "Later"]);

    let other =
        NewAccount { name: "Sam".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&other).await.unwrap();
    let sam = server.sign_in("Sam").await;
    assert!(sam.list_bookmarks(&id).await.unwrap().bookmarks.is_empty());
    assert!(sam.delete_bookmark(&id, &first.id).await.is_err(), "another's bookmark is as good as none");
    assert!(sam.rename_bookmark(&id, &first.id, &BookmarkName { name: "Mine".into() }).await.is_err());

    owner.rename_bookmark(&id, &second.id, &BookmarkName { name: "End".into() }).await.unwrap();
    owner.delete_bookmark(&id, &first.id).await.unwrap();
    let left = owner.list_bookmarks(&id).await.unwrap().bookmarks;
    assert_eq!(left.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["End"]);
}

#[tokio::test]
async fn a_books_file_has_a_signed_address_and_nothing_else_does() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("Story.pdf");
    std::fs::write(&file, b"%PDF-1.4 a story").unwrap();
    let id = add_book(&server, &file).await.to_string();

    let signed = owner.sign_book_file(&id).await.unwrap();
    let token = server.token("owner").await;
    let (status, headers, body) = server.fetch_bytes("GET", signed.url.expose(), token.expose()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "application/pdf");
    assert_eq!(&body[..], b"%PDF-1.4 a story");

    for made_up in ["/api/v2/book-files/0000", "/api/v2/streams/outside/0000"] {
        let (status, _, _) = server.fetch_bytes("GET", made_up, token.expose()).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{made_up}");
    }
}
