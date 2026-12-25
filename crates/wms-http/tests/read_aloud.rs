// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Books read aloud: whose they are, who hears them, and that they go with the book.

#![allow(clippy::unwrap_used, missing_docs)]

mod support;

use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::*;

async fn book(server: &Server) -> String {
    let add = "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Shelf', 'books', 0);
        INSERT INTO items (id, library_id, kind, key, title, sort_title, min_age, added_at, updated_at)
        VALUES (7, 1, 'book', 'Story', 'Story', 'story', 0, 0, 0),
               (8, 1, 'book', 'Grim', 'Grim', 'grim', 18, 0, 0);";
    server.db.write(move |tx| tx.execute_batch(add).map_err(wms_db::Error::from)).await.unwrap();
    "7".into()
}

fn edit(name: &str, all: bool) -> ReadAloudEdit {
    let turns = vec![PageTurn { at_ms: 0, position_ms: 0 }, PageTurn { at_ms: 9000, position_ms: 1000 }];
    ReadAloudEdit { name: Some(name.into()), for_everyone: Some(all), turns: Some(turns) }
}

#[tokio::test]
async fn one_is_its_makers_until_it_is_for_everyone_and_has_its_sound() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let id = book(&server).await;
    for (name, role) in [("Sam", Role::Adult), ("Robin", Role::Child)] {
        let new = NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None };
        owner.create_account(&new).await.unwrap();
    }
    let (sam, robin) = (server.sign_in("Sam").await, server.sign_in("Robin").await);

    let made = owner.begin_read_aloud(&id, &edit("Gran reads", true)).await.unwrap();
    assert!(made.mine && made.duration_ms.is_none() && made.turns.len() == 2);
    // Without its sound it is nobody else's to see.
    assert!(sam.list_read_alouds(&id).await.unwrap().read_alouds.is_empty());
    let one = made.id.parse::<i64>().unwrap();
    let sound = "UPDATE read_alouds SET file = 'a.m4a', duration_ms = 12000 WHERE id = ?1";
    server.db.write(move |tx| tx.execute(sound, [one]).map_err(wms_db::Error::from)).await.unwrap();
    let heard = robin.list_read_alouds(&id).await.unwrap();
    assert_eq!((heard.read_alouds.len(), heard.may_share), (1, false));
    assert!(!heard.read_alouds[0].mine);

    // Only its maker changes it, and another doesn't delete it.
    assert!(sam.change_read_aloud(&id, &made.id, &edit("Mine", true)).await.is_err());
    assert!(sam.delete_read_aloud(&id, &made.id).await.is_err());
    owner.change_read_aloud(&id, &made.id, &edit("Gran reads", false)).await.unwrap();
    assert!(robin.list_read_alouds(&id).await.unwrap().read_alouds.is_empty());
    assert!(robin.get_read_aloud_sound(&id, &made.id).await.is_err());

    // A child keeps its own, and leaves none for everyone.
    assert!(robin.begin_read_aloud(&id, &edit("Robin reads", true)).await.is_err());
    let own = robin.begin_read_aloud(&id, &edit("Robin reads", false)).await.unwrap();
    assert!(robin.change_read_aloud(&id, &own.id, &edit("Robin reads", true)).await.is_err());
    assert!(owner.list_read_alouds(&id).await.unwrap().read_alouds.iter().all(|a| a.name != "Robin reads"));

    // What the book is kept from is kept from what was read of it.
    server
        .db
        .write(|tx| {
            tx.execute_batch(
                "INSERT INTO read_alouds (item_id, account_id, name, for_everyone, file, duration_ms, created_at)
                 VALUES (8, 1, 'Grim', 1, 'b.m4a', 1, 0)",
            )
            .map_err(wms_db::Error::from)
        })
        .await
        .unwrap();
    assert_eq!(sam.list_read_alouds("8").await.unwrap().read_alouds.len(), 1);
    assert!(robin.list_read_alouds("8").await.is_err(), "a child's profile doesn't open the book");
    let turned = ReadAloudEdit {
        name: None,
        for_everyone: None,
        turns: Some(vec![PageTurn { at_ms: 5, position_ms: 1 }, PageTurn { at_ms: 1, position_ms: 2 }]),
    };
    assert!(owner.change_read_aloud(&id, &made.id, &turned).await.is_err(), "turns go in order");
}
