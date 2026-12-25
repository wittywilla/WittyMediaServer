// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tidying music over the typed client: who may, what they see, and accepting, leaving and undoing.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::{Error, types::*};
use wms_metadata::FixtureFetch;

#[track_caller]
fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// One artist written in two ways, with a song each, and a second library that isn't music.
async fn shelf(server: &Server) {
    server
        .db
        .write(|tx| {
            tx.execute_batch(
                "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Music', 'music', 0), (2, 'Films', 'movies', 0);
                 INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at) VALUES
                   (1, 1, 'artist', 'tin & lantern', 'Tin & Lantern', 'tin', 0, 0),
                   (2, 1, 'artist', 'tin and lantern', 'Tin and Lantern', 'tin', 0, 0);
                 INSERT INTO items (id, library_id, parent_id, kind, key, title, sort_title, album_artist, added_at,
                   updated_at) VALUES
                   (3, 1, 1, 'album', 'tin & lantern' || char(10) || 'harbour', 'Harbour', 'harbour', 'Tin & Lantern', 0, 0),
                   (4, 1, 2, 'album', 'tin and lantern' || char(10) || 'storm', 'Storm', 'storm', 'Tin and Lantern', 0, 0);
                 INSERT INTO items (id, library_id, parent_id, kind, key, title, sort_title, artist, album_artist, album,
                   number, added_at, updated_at) VALUES
                   (5, 1, 3, 'track', '/m/h/1', 'Anchor', 'anchor', 'Tin & Lantern', 'Tin & Lantern', 'Harbour', 1, 0, 0),
                   (6, 1, 4, 'track', '/m/s/1', 'Gale', 'gale', 'Tin and Lantern', 'Tin and Lantern', 'Storm', 1, 0, 0);",
            )?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn only_administrators_tidy_music() {
    let server = Server::start_describing(FixtureFetch::new()).await;
    let owner = server.sign_in("owner").await;
    shelf(&server).await;
    let key = owner.get_music_tidy("1").await.unwrap().proposals[0].key.clone();
    let (accept, leave) = (TidyAccept { key: key.clone(), name: None }, TidyLeave { key });
    for (name, role) in [("Ada", Role::Adult), ("Kit", Role::Kids), ("Visitor", Role::Guest)] {
        let new = NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None };
        owner.create_account(&new).await.unwrap();
        let who = server.sign_in(name).await;
        assert_eq!(code(who.get_music_tidy("1").await), "forbidden", "{name}");
        assert_eq!(code(who.accept_music_tidy("1", &accept).await), "forbidden", "{name}");
        assert_eq!(code(who.leave_music_tidy("1", &leave).await), "forbidden", "{name}");
        assert_eq!(code(who.unleave_music_tidy("1", &leave).await), "forbidden", "{name}");
    }
    assert_eq!(code(server.client().accept_music_tidy("1", &accept).await), "signed_out");
    let now = owner.get_music_tidy("1").await.unwrap();
    assert_eq!((now.proposals.len(), now.left.len()), (1, 0), "nothing changed");
    for library in ["2", "9", "x"] {
        assert_eq!(code(owner.get_music_tidy(library).await), "not_found", "{library}");
    }
}

#[tokio::test]
async fn an_administrator_accepts_undoes_and_leaves() {
    let server = Server::start_describing(FixtureFetch::new()).await;
    let owner = server.sign_in("owner").await;
    shelf(&server).await;
    let p = owner.get_music_tidy("1").await.unwrap().proposals.remove(0);
    assert_eq!((p.kind.as_str(), p.name.as_str(), p.items.len()), ("artist", "Tin & Lantern", 2));
    assert_eq!(p.reasons, ["and"]);
    let accept = TidyAccept { key: p.key.clone(), name: None };
    let done = owner.accept_music_tidy("1", &accept).await.unwrap();
    assert_eq!(done.songs, 1);
    assert!(owner.get_music_tidy("1").await.unwrap().proposals.is_empty());
    assert_eq!(code(owner.accept_music_tidy("1", &accept).await), "conflict");
    owner.undo_meta_batch(&UndoInput { batch: done.batch }).await.unwrap();
    assert_eq!(owner.get_music_tidy("1").await.unwrap().proposals[0].key, p.key);

    let leave = TidyLeave { key: p.key.clone() };
    owner.leave_music_tidy("1", &leave).await.unwrap();
    let now = owner.get_music_tidy("1").await.unwrap();
    assert_eq!((now.proposals.len(), now.left[0].name.as_str()), (0, "Tin & Lantern"));
    owner.unleave_music_tidy("1", &leave).await.unwrap();
    assert_eq!(owner.get_music_tidy("1").await.unwrap().proposals.len(), 1);
}

#[tokio::test]
async fn what_is_out_of_sight_is_not_told_of() {
    let server = Server::start_describing(FixtureFetch::new()).await;
    let owner = server.sign_in("owner").await;
    shelf(&server).await;
    let p = owner.get_music_tidy("1").await.unwrap().proposals.remove(0);
    let leave = TidyLeave { key: p.key.clone() };
    let hide = async |sql: &'static str| {
        server.db.write(move |tx| Ok::<_, wms_db::Error>(tx.execute_batch(sql)?)).await.unwrap();
    };
    owner.leave_music_tidy("1", &leave).await.unwrap();
    hide("UPDATE items SET hidden = 1 WHERE id = 1").await;
    let now = owner.get_music_tidy("1").await.unwrap();
    assert!(now.proposals.is_empty() && now.left.is_empty(), "{now:?}");
    hide("DELETE FROM music_tidy_left; UPDATE items SET hidden = id = 6").await;
    let now = owner.get_music_tidy("1").await.unwrap();
    assert!(now.proposals.is_empty(), "{now:?}");
    let accept = TidyAccept { key: p.key, name: None };
    assert_eq!(code(owner.accept_music_tidy("1", &accept).await), "conflict");
}
