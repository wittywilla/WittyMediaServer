// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Deleting photos (every refusal), turning them, and the titles beside one.

#![allow(clippy::unwrap_used)]

mod support;

use std::{path::Path, time::Duration};

use bytes::Bytes;
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

async fn allow_deleting(owner: &Client<Wire>, on: bool) {
    let values = [("allowDeletingFiles".to_owned(), serde_json::Value::Bool(on))].into_iter().collect();
    owner.change_settings(&SettingsChange { values: Some(values), ..Default::default() }).await.unwrap();
}

async fn add(owner: &Client<Wire>, name: &str, role: Role) -> Account {
    let password = Some(PASSWORD.into_secret());
    owner.create_account(&NewAccount { name: name.into(), password, role, picture: None }).await.unwrap()
}

async fn library(owner: &Client<Wire>, name: &str, kind: LibraryKind, folder: &Path) -> String {
    std::fs::create_dir_all(folder).unwrap();
    let folders = vec![folder.to_string_lossy().into_owned()];
    owner.create_library(&LibraryInput { name: name.into(), kind, folders }).await.unwrap().id
}

fn picture(wide: u32) -> Bytes {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(wide, 4).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner().into()
}

async fn send(who: &Client<Wire>, library: &str, name: &str, file: Bytes) {
    let query = UploadToLibraryQuery { name: name.into() };
    who.upload_to_library(library, &query, "application/octet-stream", file).await.unwrap();
}

/// The id of the title of this name, once the scan after an upload has found it.
async fn found(who: &Client<Wire>, library: &str, title: &str) -> String {
    let query = ListItemsQuery { library: Some(library.into()), ..ListItemsQuery::default() };
    for _ in 0..200 {
        let items = who.list_items(&query).await.unwrap().items;
        if let Some(item) = items.into_iter().find(|i| i.title == title) {
            return item.id;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{title} never came");
}

fn files(folder: &Path) -> Vec<String> {
    let (mut all, mut left) = (vec![], vec![folder.to_owned()]);
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry.path().is_dir() {
                left.push(entry.path());
            } else {
                all.push(entry.path().strip_prefix(folder).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    all.sort();
    all
}

#[tokio::test]
async fn a_photo_is_deleted_only_when_allowed_and_only_by_who_may() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let disk = tempfile::tempdir().unwrap();
    let photos = library(&owner, "Photos", LibraryKind::Photos, &disk.path().join("photos")).await;
    let shorts = library(&owner, "Shorts", LibraryKind::Shorts, &disk.path().join("shorts")).await;
    let ada_id = add(&owner, "ada", Role::Adult).await.id;
    add(&owner, "bo", Role::Adult).await;
    add(&owner, "kid", Role::Kids).await;
    add(&owner, "visitor", Role::Guest).await;
    let (ada, bo) = (server.sign_in("ada").await, server.sign_in("bo").await);

    send(&ada, &photos, "beach.png", picture(4)).await;
    send(&owner, &photos, "house.png", picture(8)).await;
    let video = Bytes::from_static(b"\0\0\0\x18ftypisom\0\0\x02\0isommp42");
    send(&owner, &shorts, "clip.mp4", video).await;
    let beach = found(&owner, &photos, "beach").await;
    let house = found(&owner, &photos, "house").await;
    let clip = found(&owner, &shorts, "clip").await;
    let before = files(disk.path());

    // The setting is off to begin with, for administrators too.
    assert_eq!(code(owner.delete_photo_file(&beach).await), "delete_off");
    assert_eq!(code(ada.delete_photo_file(&beach).await), "delete_off");
    allow_deleting(&owner, true).await;

    assert_eq!(code(server.client().delete_photo_file(&beach).await), "signed_out");
    for name in ["kid", "visitor"] {
        assert_eq!(code(server.sign_in(name).await.delete_photo_file(&beach).await), "not_allowed", "{name}");
    }
    // Another adult's, and the owner's, are not an adult's to delete.
    assert_eq!(code(bo.delete_photo_file(&beach).await), "not_allowed");
    assert_eq!(code(ada.delete_photo_file(&house).await), "not_allowed");
    // Not in a photo library.
    assert_eq!(code(owner.delete_photo_file(&clip).await), "conflict");
    assert_eq!(code(owner.delete_photo_file("999999").await), "not_found");
    // Hidden by limits, it isn't there.
    owner.set_limits(&ada_id, &Limits { library_ids: Some(vec![]), ..Limits::default() }).await.unwrap();
    assert_eq!(code(ada.delete_photo_file(&beach).await), "not_found");
    owner.set_limits(&ada_id, &Limits::default()).await.unwrap();
    owner.set_library_read_only(&photos, &ReadOnlyChoice { read_only: true }).await.unwrap();
    assert_eq!(code(owner.delete_photo_file(&beach).await), "conflict");
    owner.set_library_read_only(&photos, &ReadOnlyChoice { read_only: false }).await.unwrap();
    assert_eq!(files(disk.path()), before, "a refusal touches nothing");

    ada.delete_photo_file(&beach).await.unwrap();
    assert_eq!(code(owner.get_item(&beach).await), "not_found");
    assert!(!files(disk.path()).iter().any(|f| f.ends_with("beach.png")));

    // Where the folder has a recycle folder, the file goes there.
    std::fs::create_dir_all(disk.path().join("photos/#recycle")).unwrap();
    owner.delete_photo_file(&house).await.unwrap();
    assert_eq!(code(owner.get_item(&house).await), "not_found");
    assert!(files(&disk.path().join("photos")).iter().any(|f| f.starts_with("#recycle/") && f.ends_with("house.png")));
}

#[cfg(unix)]
#[tokio::test]
async fn a_file_that_leads_out_of_the_library_is_left_alone() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let disk = tempfile::tempdir().unwrap();
    let photos = library(&owner, "Photos", LibraryKind::Photos, &disk.path().join("photos")).await;
    send(&owner, &photos, "beach.png", picture(4)).await;
    let beach = found(&owner, &photos, "beach").await;
    allow_deleting(&owner, true).await;
    // The record is made to name a link that leads elsewhere.
    let outside = disk.path().join("elsewhere.png");
    std::fs::write(&outside, picture(4)).unwrap();
    let link = disk.path().join("photos/link.png");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let (id, at) = (beach.parse::<i64>().unwrap(), link.to_string_lossy().into_owned());
    let write = server.db.write(move |tx| {
        tx.execute("UPDATE media_files SET path = ?2 WHERE item_id = ?1", wms_db::rusqlite::params![id, at])?;
        Ok::<_, wms_db::Error>(())
    });
    write.await.unwrap();
    assert_eq!(code(owner.delete_photo_file(&beach).await), "conflict");
    assert!(outside.exists() && link.exists());
}

/// Photos as a scan and the photo module would have left them: taken on these days, one for grown-ups only.
async fn stock(server: &Server) {
    let write = server.db.write(|tx| {
        let sql = "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Photos', 'photos', 0)";
        tx.execute(sql, [])?;
        for (id, title, age, taken) in [(1, "c", 0, 100), (2, "a", 0, 300), (3, "b", 18, 200), (4, "d", 0, 400)] {
            tx.execute(
                "INSERT INTO items (id, library_id, kind, key, title, sort_title, min_age, extra, added_at, updated_at)
                 VALUES (?1, 1, 'photo', ?2, ?2, ?2, ?3, json_object('fields', json_object('takenUnix', ?4)), 0, 0)",
                wms_db::rusqlite::params![id, title, age, taken],
            )?;
        }
        Ok::<_, wms_db::Error>(())
    });
    write.await.unwrap();
}

async fn beside(who: &Client<Wire>, id: &str, query: GetItemNeighboursQuery) -> (Option<String>, Option<String>) {
    let found = who.get_item_neighbours(id, &query).await.unwrap();
    (found.previous.map(|i| i.id), found.next.map(|i| i.id))
}

fn ids(previous: &str, next: &str) -> (Option<String>, Option<String>) {
    let one = |t: &str| (!t.is_empty()).then(|| t.to_owned());
    (one(previous), one(next))
}

#[tokio::test]
async fn neighbours_go_by_date_taken_and_keep_to_what_a_child_may_see() {
    let server = Server::start().await;
    let owner = server.owner().await;
    stock(&server).await;
    let kid = add(&owner, "kid", Role::Kids).await;
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: true }), ..Limits::default() };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    let kid = server.sign_in("kid").await;

    let by_default = GetItemNeighboursQuery::default;
    assert_eq!(beside(&owner, "3", by_default()).await, ids("1", "2"));
    assert_eq!(beside(&owner, "1", by_default()).await, ids("", "3"));
    let backwards = GetItemNeighboursQuery { descending: Some(true), ..by_default() };
    assert_eq!(beside(&owner, "3", backwards).await, ids("2", "1"));
    let titles = GetItemNeighboursQuery { sort: Some(NeighbourSort::Title), ..by_default() };
    assert_eq!(beside(&owner, "3", titles).await, ids("2", "1"));
    // The child's run of photos leaves out what it may not see, and that one is not there to stand on.
    assert_eq!(beside(&kid, "1", by_default()).await, ids("", "2"));
    assert_eq!(beside(&kid, "2", by_default()).await, ids("1", "4"));
    assert_eq!(code(kid.get_item_neighbours("3", &by_default()).await), "not_found");
    let nowhere = GetItemNeighboursQuery { r#in: Some("shelf".into()), ..by_default() };
    assert_eq!(code(owner.get_item_neighbours("1", &nowhere).await), "invalid");
}

#[tokio::test]
async fn a_photo_is_turned_by_an_administrator() {
    let server = Server::start().await;
    let owner = server.owner().await;
    stock(&server).await;
    add(&owner, "ada", Role::Adult).await;
    let by = |degrees| PhotoRotate { degrees };
    assert_eq!(owner.rotate_photo("1", &by(90)).await.unwrap().rotation, 90);
    assert_eq!(owner.rotate_photo("1", &by(-180)).await.unwrap().rotation, 270);
    assert_eq!(code(owner.rotate_photo("1", &by(45)).await), "invalid");
    assert_eq!(code(server.sign_in("ada").await.rotate_photo("1", &by(90)).await), "forbidden");
}
