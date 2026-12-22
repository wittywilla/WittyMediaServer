// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who may take a title's original file.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::{Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// The refusal's code for taking a title's original. It is a file, so the typed client only gives its path.
async fn original(server: &Server, token: Option<&str>, item: &str) -> String {
    let path = format!("/api/v2/items/{item}/original");
    let (_, _, body) = server.raw("GET", &path, token, None).await;
    let problem: serde_json::Value = serde_json::from_str(&body).unwrap();
    problem["code"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn the_original_takes_a_sign_in_the_downloads_feature_and_a_title_one_may_see() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert_eq!(original(&server, None, "1").await, "signed_out");
    assert_eq!(original(&server, Some(server.token("owner").await.expose()), "999").await, "not_found");
    assert_eq!(code(owner.get_item_credits("999").await), "not_found");
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let limits = Limits { off: Some(vec![LimitFeature::Downloads]), ..Limits::default() };
    owner.set_limits(&made.id, &limits).await.unwrap();
    let child = server.token("Little").await;
    assert_eq!(original(&server, Some(child.expose()), "999").await, "feature_off");
}

#[tokio::test]
async fn the_original_is_only_for_who_may_see_and_download_it() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let mut paths = Vec::new();
    for (dir, name) in [(&folder, "open.png"), (&folder, "adult.png"), (&outside, "elsewhere.png")] {
        let path = dir.path().join(name);
        std::fs::write(&path, b"\x89PNG\r\n\x1a\nmade-up picture").unwrap();
        paths.push(path.to_string_lossy().into_owned());
    }
    let root = folder.path().to_string_lossy().into_owned();
    let ids = server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Photos', 'photos', 0)", [])?;
            tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [root])?;
            let mut ids = Vec::new();
            for (n, (age, path)) in [0, 18, 0].into_iter().zip(paths).enumerate() {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, added_at, updated_at)
                     VALUES (1, 'photo', ?1, ?1, ?1, ?2, 0, 0)",
                    wms_db::rusqlite::params![format!("p{n}"), age],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 23, 0)",
                    wms_db::rusqlite::params![id, path],
                )?;
                ids.push(id);
            }
            Ok::<_, wms_db::Error>(ids)
        })
        .await
        .unwrap();
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let ages = Some(AgeLimit { age: 7, unrated: false });
    owner.set_limits(&made.id, &Limits { ages: ages.clone(), ..Limits::default() }).await.unwrap();

    let get = async |who: &str, item: i64| {
        let auth = format!("Bearer {}", server.token(who).await.expose());
        let url = format!("/api/v2/items/{item}/original");
        server.send_bytes("GET", &url, &[("authorization", &auth)]).await.0
    };
    assert_eq!(get("owner", ids[0]).await, http::StatusCode::OK);
    assert_eq!(get("Little", ids[0]).await, http::StatusCode::OK);
    assert_eq!(get("Little", ids[1]).await, http::StatusCode::NOT_FOUND, "over their age");
    assert_eq!(get("owner", ids[2]).await, http::StatusCode::NOT_FOUND, "outside the library's folders");

    let off = Some(vec![LimitFeature::Downloads]);
    owner.set_limits(&made.id, &Limits { ages, off, ..Limits::default() }).await.unwrap();
    assert_eq!(get("Little", ids[0]).await, http::StatusCode::FORBIDDEN, "downloads are off");
}
