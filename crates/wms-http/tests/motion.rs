// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The clip of a live photo, fetched with an address that works for one account for a while.

#![allow(clippy::unwrap_used)]

mod support;

use http::StatusCode;
use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::*;

struct Seeded {
    server: Server,
    open: i64,
    adult: i64,
    lone: i64,
    clip: Vec<u8>,
    _folder: tempfile::TempDir,
    _away: tempfile::TempDir,
}

async fn seed() -> Seeded {
    let server = Server::start_scanning().await;
    let folder = tempfile::tempdir().unwrap();
    let away = tempfile::tempdir().unwrap();
    let clip: Vec<u8> = (0..5000u32).map(|n| (n % 251) as u8).collect();
    for name in ["open", "adult"] {
        std::fs::write(folder.path().join(format!("{name}.jpg")), b"jpeg").unwrap();
        std::fs::write(folder.path().join(format!("{name}.mov")), &clip).unwrap();
    }
    std::fs::write(folder.path().join("lone.jpg"), b"jpeg").unwrap();
    // A clip that is a link out of the library's folder.
    std::fs::write(away.path().join("secret.mov"), b"secret").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(away.path().join("secret.mov"), folder.path().join("linked.mov")).unwrap();
    std::fs::write(folder.path().join("linked.jpg"), b"jpeg").unwrap();
    let root = folder.path().to_string_lossy().into_owned();
    let dir = folder.path().to_path_buf();
    let ids = server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Photos', 'photos', 0)", [])?;
            tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [root])?;
            let mut ids = Vec::new();
            for (n, (name, age, paired)) in
                [("open", 0, true), ("adult", 18, true), ("lone", 0, false), ("linked", 0, true)]
                    .into_iter()
                    .enumerate()
            {
                let extra = if paired { r#"{"pair":"motion","parts":["picture","clip"]}"# } else { "{}" };
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, added_at, updated_at, extra)
                     VALUES (1, 'photo', ?1, ?1, ?1, ?2, ?3, 0, ?4)",
                    wms_db::rusqlite::params![name, age, n as i64, extra],
                )?;
                let id = tx.last_insert_rowid();
                let mut files = vec![(0, format!("{name}.jpg"))];
                if paired {
                    files.push((1, format!("{name}.mov")));
                }
                for (part, file) in files {
                    tx.execute(
                        "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, ?2, ?3, 1, 0)",
                        wms_db::rusqlite::params![id, part, dir.join(file).to_string_lossy()],
                    )?;
                }
                ids.push(id);
            }
            Ok::<_, wms_db::Error>(ids)
        })
        .await
        .unwrap();
    Seeded { server, open: ids[0], adult: ids[1], lone: ids[2], clip, _folder: folder, _away: away }
}

#[tokio::test]
async fn the_clip_comes_with_the_address_the_title_gives_and_answers_ranges() {
    let s = seed().await;
    let owner = s.server.sign_in("owner").await;
    let item = owner.get_item(&s.open.to_string()).await.unwrap();
    let address = item.motion.expect("a live photo has an address for its clip");
    assert!(address.starts_with(&format!("/api/v2/items/{}/motion?a=", s.open)), "{address}");
    // Nobody signs in to fetch it: the address says who is asking.
    let whole = s.server.send_bytes("GET", &address, &[]).await;
    assert_eq!(whole.0, StatusCode::OK);
    assert_eq!(whole.1["content-type"], "video/quicktime");
    assert!(whole.1["content-security-policy"].to_str().unwrap().contains("sandbox"));
    assert_eq!(whole.2.as_ref(), s.clip.as_slice());
    let part = s.server.send_bytes("GET", &address, &[("range", "bytes=100-199")]).await;
    assert_eq!(part.0, StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.2.as_ref(), &s.clip[100..200]);
    // A title with no clip has no address, and a made-up one gets nothing.
    assert!(owner.get_item(&s.lone.to_string()).await.unwrap().motion.is_none());
    let (path, query) = address.split_once('?').unwrap();
    let other = path.replace(&s.open.to_string(), &s.lone.to_string());
    assert_eq!(s.server.send_bytes("GET", &format!("{other}?{query}"), &[]).await.0, StatusCode::FORBIDDEN);
    let bad = query.replace("sig=", "sig=A");
    assert_eq!(s.server.send_bytes("GET", &format!("{path}?{bad}"), &[]).await.0, StatusCode::FORBIDDEN);
    let none = format!("/api/v2/items/{}/motion?a=1&exp=99999999999&sig=AAAA", s.open);
    assert_eq!(s.server.send_bytes("GET", &none, &[]).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn limits_are_looked_at_again_and_a_link_out_of_the_library_is_not_followed() {
    let s = seed().await;
    let owner = s.server.sign_in("owner").await;
    // A title the account's limits hide has no address for it, and an address made before they did stays hidden.
    let made = owner
        .create_account(&NewAccount {
            name: "Teen".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let teen = s.server.sign_in("Teen").await;
    let address = teen.get_item(&s.adult.to_string()).await.unwrap().motion.unwrap();
    assert_eq!(s.server.send_bytes("GET", &address, &[]).await.0, StatusCode::OK);
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: false }), ..Limits::default() };
    owner.set_limits(&made.id, &limits).await.unwrap();
    assert_eq!(s.server.send_bytes("GET", &address, &[]).await.0, StatusCode::NOT_FOUND);
    assert!(teen.get_item(&s.adult.to_string()).await.is_err());
    // A clip that is a link leading out of the library's folder is not given.
    #[cfg(unix)]
    {
        let linked = owner.list_items(&ListItemsQuery::default()).await.unwrap();
        let linked = linked.items.iter().find(|i| i.title == "linked").unwrap();
        assert!(owner.get_item(&linked.id).await.unwrap().motion.is_none());
    }
}
