// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pictures and videos sent into a photo or short library, over a real database and real folders.

#![allow(clippy::unwrap_used)]

mod support;

use std::{path::Path, time::Duration};

use bytes::Bytes;
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

const BYTES: &str = "application/octet-stream";

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

fn set(values: &[(&str, serde_json::Value)]) -> SettingsChange {
    let values = values.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect();
    SettingsChange { values: Some(values), ..Default::default() }
}

/// A picture this wide, so two can be told apart.
fn picture(wide: u32) -> Bytes {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(wide, 4).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner().into()
}

async fn person(server: &Server, owner: &Client<Wire>, name: &str, role: Role) -> Client<Wire> {
    let new = NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None };
    owner.create_account(&new).await.unwrap();
    server.sign_in(name).await
}

async fn library(owner: &Client<Wire>, name: &str, kind: LibraryKind, folder: &Path) -> String {
    std::fs::create_dir_all(folder).unwrap();
    let folders = vec![folder.to_string_lossy().into_owned()];
    owner.create_library(&LibraryInput { name: name.into(), kind, folders }).await.unwrap().id
}

async fn send(who: &Client<Wire>, library: &str, name: &str, file: Bytes) -> Result<UploadedFile, Error> {
    who.upload_to_library(library, &UploadToLibraryQuery { name: name.into() }, BYTES, file).await
}

/// Every file below a folder, by its path in it.
fn files(folder: &Path) -> Vec<String> {
    let (mut found, mut left) = (vec![], vec![folder.to_owned()]);
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry.path().is_dir() {
                left.push(entry.path());
            } else {
                let path = entry.path();
                found.push(path.strip_prefix(folder).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    found.sort();
    found
}

#[tokio::test]
async fn a_picture_that_is_sent_is_kept_in_its_own_folder_and_found() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let disk = tempfile::tempdir().unwrap();
    let photos = library(&owner, "Photos", LibraryKind::Photos, disk.path()).await;
    let ada = person(&server, &owner, "Ada", Role::Adult).await;

    let first = send(&ada, &photos, "../../../beach.png", picture(4)).await.unwrap();
    assert_eq!((first.name.as_str(), first.size), ("beach.png", picture(4).len() as i64));
    // Another of that name is kept beside it.
    let second = send(&ada, &photos, "beach.png", picture(8)).await.unwrap();
    assert_eq!(second.name, "beach (2).png");
    let there = files(disk.path());
    assert_eq!(there.len(), 2, "{there:?}");
    assert!(there.iter().all(|f| f.starts_with("Uploads/Ada (")), "{there:?}");
    let at = |name: &str| disk.path().join(there.iter().find(|f| f.ends_with(name)).unwrap());
    assert_eq!(std::fs::read(at("/beach.png")).unwrap(), picture(4), "the first one is as it was");
    assert_eq!(std::fs::read(at("/beach (2).png")).unwrap(), picture(8));

    // Both are in the library a moment later, with nobody asking for a scan.
    let query = ListItemsQuery { library: Some(photos.clone()), ..ListItemsQuery::default() };
    let mut found = 0;
    for _ in 0..200 {
        found = ada.list_items(&query).await.unwrap().items.len();
        if found == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(found, 2);
}

#[tokio::test]
async fn what_isnt_a_picture_or_video_is_refused_and_leaves_nothing() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let disk = tempfile::tempdir().unwrap();
    let photos = library(&owner, "Photos", LibraryKind::Photos, &disk.path().join("photos")).await;
    let shorts = library(&owner, "Shorts", LibraryKind::Shorts, &disk.path().join("shorts")).await;
    let films = library(&owner, "Films", LibraryKind::Movies, &disk.path().join("films")).await;
    let page = Bytes::from_static(b"<html><script>alert(1)</script></html>");
    let drawing = Bytes::from_static(b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>");
    let program = Bytes::from(b"MZ\x90\0".repeat(3000));
    for (name, file) in [
        ("page.html", page.clone()),
        ("fake.jpg", page),
        ("image.svg", drawing.clone()),
        ("image.SVGZ", drawing),
        ("run.exe", program.clone()),
        ("run.png", program),
        ("empty.png", Bytes::new()),
        ("noending", picture(4)),
    ] {
        assert_eq!(code(send(&owner, &photos, name, file).await), "wrong_file", "{name}");
    }
    assert_eq!(code(send(&owner, &shorts, "beach.png", picture(4)).await), "wrong_file");
    assert_eq!(code(send(&owner, &shorts, "beach.mp4", picture(4)).await), "wrong_file");
    assert_eq!(code(send(&owner, &films, "beach.png", picture(4)).await), "conflict");
    assert!(files(disk.path()).is_empty(), "{:?}", files(disk.path()));

    let video = Bytes::from_static(b"\0\0\0\x18ftypisom\0\0\x02\0isommp42");
    assert_eq!(send(&owner, &shorts, "clip.mp4", video).await.unwrap().name, "clip.mp4");
}

#[tokio::test]
async fn only_adults_who_see_the_library_may_send_and_only_while_it_takes_files() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let disk = tempfile::tempdir().unwrap();
    let photos = library(&owner, "Photos", LibraryKind::Photos, disk.path()).await;
    for (name, role) in [("Little", Role::Kids), ("Visitor", Role::Guest)] {
        let who = person(&server, &owner, name, role).await;
        assert_eq!(code(send(&who, &photos, "a.png", picture(4)).await), "forbidden", "{name}");
    }
    assert_eq!(code(send(&server.client(), &photos, "a.png", picture(4)).await), "signed_out");
    let ada = person(&server, &owner, "Ada", Role::Adult).await;
    let id = owner.list_accounts().await.unwrap().accounts.into_iter().find(|a| a.name == "Ada").unwrap().id;
    owner.set_limits(&id, &Limits { library_ids: Some(vec![]), ..Limits::default() }).await.unwrap();
    assert_eq!(code(send(&ada, &photos, "a.png", picture(4)).await), "not_found");
    owner.set_limits(&id, &Limits::default()).await.unwrap();

    owner.change_settings(&set(&[("uploads", false.into())])).await.unwrap();
    assert_eq!(code(send(&ada, &photos, "a.png", picture(4)).await), "uploads_off");
    owner.change_settings(&set(&[("uploads", true.into())])).await.unwrap();
    owner.set_library_read_only(&photos, &ReadOnlyChoice { read_only: true }).await.unwrap();
    assert_eq!(code(send(&ada, &photos, "a.png", picture(4)).await), "conflict");
    owner.set_library_read_only(&photos, &ReadOnlyChoice { read_only: false }).await.unwrap();
    assert!(files(disk.path()).is_empty());
    send(&ada, &photos, "a.png", picture(4)).await.unwrap();
}

#[tokio::test]
async fn a_file_and_an_account_have_only_so_much_room() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    let disk = tempfile::tempdir().unwrap();
    let photos = library(&owner, "Photos", LibraryKind::Photos, disk.path()).await;
    let ada = person(&server, &owner, "Ada", Role::Adult).await;
    let now = owner.get_settings().await.unwrap().values;
    assert_eq!(
        (&now["uploads"], &now["uploadMaxMb"], &now["uploadAccountMb"]),
        (&true.into(), &4096.into(), &102_400.into())
    );
    for bad in [("uploadMaxMb", 0), ("uploadMaxMb", 65_537), ("uploadAccountMb", -1)] {
        assert_eq!(code(owner.change_settings(&set(&[(bad.0, bad.1.into())])).await), "invalid", "{bad:?}");
    }
    let small = set(&[("uploadMaxMb", 1.into()), ("uploadAccountMb", 1.into())]);
    owner.change_settings(&small).await.unwrap();
    let sized = |bytes: usize| {
        let mut file = picture(4).to_vec();
        file.resize(bytes, 0);
        Bytes::from(file)
    };
    assert_eq!(code(send(&ada, &photos, "big.png", sized((1 << 20) + 1)).await), "too_large");
    assert!(files(disk.path()).is_empty(), "nothing of it stays");
    send(&ada, &photos, "a.png", sized(700 << 10)).await.unwrap();
    assert_eq!(code(send(&ada, &photos, "b.png", sized(700 << 10)).await), "account_full");
    assert_eq!(files(disk.path()).len(), 1);
    // An administrator has no such limit.
    for name in ["c.png", "d.png"] {
        send(&owner, &photos, name, sized(700 << 10)).await.unwrap();
    }
}
