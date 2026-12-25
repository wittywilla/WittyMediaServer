// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who may change music, over the typed client and a real database.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};
use wms_metadata::FixtureFetch;

#[track_caller]
fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// An open album (2) of two songs (3, 4) by artist 1, and one (5) for adults only with a song (6), by the same.
async fn shelf(server: &Server) {
    server
        .db
        .write(|tx| {
            tx.execute_batch(
                "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Music', 'music', 0);
                 INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
                   VALUES (1, 1, 'artist', 'tin lantern', 'Tin Lantern', 'tin lantern', 0, 0);
                 INSERT INTO items (id, library_id, parent_id, kind, key, title, sort_title, album_artist, added_at,
                   updated_at) VALUES
                   (2, 1, 1, 'album', 'tin lantern' || char(10) || 'harbour', 'Harbour', 'harbour', 'Tin Lantern', 0, 0),
                   (5, 1, 1, 'album', 'tin lantern' || char(10) || 'storm', 'Storm', 'storm', 'Tin Lantern', 0, 0);
                 INSERT INTO items (id, library_id, parent_id, kind, key, title, sort_title, artist, album_artist, album,
                   number, min_age, added_at, updated_at) VALUES
                   (3, 1, 2, 'track', 'c', 'Anchor', 'anchor', 'Tin Lantern', 'Tin Lantern', 'Harbour', 1, 0, 0, 0),
                   (4, 1, 2, 'track', 'd', 'Buoy', 'buoy', 'Tin Lantern', 'Tin Lantern', 'Harbour', 2, 0, 0, 0),
                   (6, 1, 5, 'track', 'e', 'Gale', 'gale', 'Tin Lantern', 'Tin Lantern', 'Storm', 1, 18, 0, 0);",
            )?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
}

async fn account(server: &Server, owner: &Client<Wire>, name: &str, role: Role) -> Client<Wire> {
    let new = NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None };
    owner.create_account(&new).await.unwrap();
    server.sign_in(name).await
}

fn ask(ids: &str) -> GetMusicDetailsQuery {
    GetMusicDetailsQuery { ids: ids.into() }
}

fn change(ids: &[&str], name: &str, value: &str) -> MusicEdit {
    MusicEdit {
        ids: ids.iter().map(|i| (*i).to_owned()).collect(),
        set: Some(vec![FieldValue { name: name.into(), value: value.into() }]),
        revert: None,
    }
}

#[tokio::test]
async fn only_administrators_change_music() {
    let server = Server::start_describing(FixtureFetch::new()).await;
    let owner = server.sign_in("owner").await;
    shelf(&server).await;
    for (name, role) in [("Ada", Role::Adult), ("Kit", Role::Kids), ("Visitor", Role::Guest)] {
        let who = account(&server, &owner, name, role).await;
        for (kind, id) in [("song", "3"), ("album", "2"), ("artist", "1")] {
            assert_eq!(code(who.get_music_details(kind, &ask(id)).await), "forbidden", "{name}");
            assert_eq!(code(who.edit_music_details(kind, &change(&[id], "title", "Mine")).await), "forbidden");
        }
    }
    let nobody = server.client();
    assert_eq!(code(nobody.edit_music_details("song", &change(&["3"], "title", "Mine")).await), "signed_out");
    let d = owner.get_music_details("album", &ask("2")).await.unwrap();
    assert_eq!((d.name.as_str(), d.songs), ("Harbour", 2), "nothing changed");
}

#[tokio::test]
async fn an_administrator_changes_and_undoes() {
    let server = Server::start_describing(FixtureFetch::new()).await;
    let owner = server.sign_in("owner").await;
    shelf(&server).await;
    let d = owner.get_music_details("song", &ask("3,4")).await.unwrap();
    assert!(d.fields.iter().any(|f| f.name == "track" && f.mixed));
    assert!(d.picture.is_none());
    let done = owner.edit_music_details("album", &change(&["2"], "title", "Haven")).await.unwrap();
    assert_eq!((done.id.as_str(), done.artist.as_str(), done.album.as_str()), ("2", "Tin Lantern", "Haven"));
    assert_eq!(owner.get_music_details("song", &ask("4")).await.unwrap().fields[4].value, "Haven");
    owner.undo_meta_batch(&UndoInput { batch: done.batch.clone() }).await.unwrap();
    assert_eq!(owner.get_music_details("album", &ask("2")).await.unwrap().name, "Harbour");
    assert_eq!(code(owner.undo_meta_batch(&UndoInput { batch: done.batch }).await), "already_undone");
    for (kind, ids) in [("film", "3"), ("album", "3"), ("song", "2"), ("song", "99")] {
        assert_eq!(code(owner.get_music_details(kind, &ask(ids)).await), "not_found", "{kind} {ids}");
    }
}

#[tokio::test]
async fn what_is_out_of_sight_cannot_be_changed() {
    let server = Server::start_describing(FixtureFetch::new()).await;
    let owner = server.sign_in("owner").await;
    shelf(&server).await;
    owner.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    let second = account(&server, &owner, "Bea", Role::Admin).await;
    server
        .db
        .write(|tx| {
            tx.execute("UPDATE items SET hidden = 1 WHERE id = 5", [])?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    // A title that isn't theirs to see isn't there, for its song and its album alike.
    for who in [&owner, &second] {
        assert_eq!(code(who.get_music_details("album", &ask("5")).await), "not_found");
        assert_eq!(code(who.edit_music_details("song", &change(&["3", "6"], "year", "1999")).await), "not_found");
    }
    let d = owner.get_music_details("song", &ask("3")).await.unwrap();
    assert!(d.fields.iter().all(|f| !f.yours), "all of it or nothing");
}
