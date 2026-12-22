// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a title's own page tells beside the title: its ids, who described it, what the account said of it, and, for an
//! administrator only, where its file is.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::*;

/// A film and a show with one episode, each with a file, matched to a service. The film also came off a disc.
async fn seed(server: &Server) {
    server
        .db
        .write(|tx| {
            tx.execute_batch(
                r#"INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0);
                   INSERT INTO items (id, library_id, parent_id, kind, key, title, sort_title, min_age, ids, extra,
                     added_at, updated_at) VALUES
                     (1, 1, NULL, 'movie', 'a', 'Lantern', 'lantern', 0, '{"imdb":"tt01","tmdb":"603"}',
                       '{"disc":{"format":"dvd","source":"folder"}}', 0, 0),
                     (2, 1, NULL, 'show', 'b', 'Paper Show', 'paper show', 0, '{"tmdb":"77"}',
                       '{"network":"Harbour One"}', 0, 0),
                     (3, 1, 2, 'episode', 'c', 'Pilot', 'pilot', 0, '{}', '{}', 0, 0);
                   INSERT INTO media_files (item_id, path, size, modified) VALUES
                     (1, '/secret/films/Lantern', 5, 0), (3, '/secret/shows/Pilot.mkv', 5, 0);
                   INSERT INTO item_meta (item_id, provider, provider_id) VALUES (1, 'tmdb', '603'), (2, 'tvmaze', '9');"#,
            )?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_title_tells_its_ids_and_who_described_it() {
    let server = Server::start().await;
    let owner = server.owner().await;
    seed(&server).await;
    let film = owner.get_item("1").await.unwrap();
    assert_eq!(film.tmdb_id.as_deref(), Some("603"));
    let ids: Vec<(String, String)> = film.service_ids.unwrap().into_iter().map(|i| (i.service, i.id)).collect();
    assert_eq!(ids, [("imdb".to_owned(), "tt01".to_owned()), ("tmdb".to_owned(), "603".to_owned())]);
    let by = film.described_by.unwrap();
    assert_eq!((by.provider.as_str(), by.name.as_str()), ("tmdb", "TMDB"));
    assert_eq!(owner.get_item("2").await.unwrap().network.as_deref(), Some("Harbour One"));
    // An episode is described by its show's service.
    assert_eq!(owner.get_item("3").await.unwrap().described_by.unwrap().provider, "tvmaze");
}

#[tokio::test]
async fn where_a_file_is_is_told_to_administrators_only() {
    let server = Server::start().await;
    let owner = server.owner().await;
    seed(&server).await;
    let film = owner.get_item("1").await.unwrap();
    assert_eq!(film.path.as_deref(), Some("/secret/films/Lantern"));
    assert_eq!(film.disc.unwrap().root.as_deref(), Some("/secret/films/Lantern"));
    for (name, role) in [("Sam", Role::Adult), ("Little", Role::Kids), ("Visitor", Role::Guest)] {
        owner
            .create_account(&NewAccount {
                name: name.into(),
                password: Some(PASSWORD.into_secret()),
                role,
                picture: None,
            })
            .await
            .unwrap();
        let other = server.sign_in(name).await;
        for id in ["1", "2", "3"] {
            let Ok(shown) = other.get_item(id).await else { continue };
            // Nothing in the whole answer names the folder, whichever field it might be in.
            let said = serde_json::to_string(&shown).unwrap();
            assert!(!said.contains("/secret"), "{name} was told where {id} is: {said}");
            assert!(shown.path.is_none());
        }
        let listed = other.list_items(&ListItemsQuery::default()).await.unwrap();
        assert!(!serde_json::to_string(&listed).unwrap().contains("/secret"), "{name}");
    }
    // An adult does get the title itself.
    assert_eq!(server.sign_in("Sam").await.get_item("1").await.unwrap().title, "Lantern");
}

#[tokio::test]
async fn a_reaction_is_told_to_the_account_that_made_it() {
    let server = Server::start().await;
    let owner = server.owner().await;
    seed(&server).await;
    assert_eq!(owner.get_item("1").await.unwrap().reaction, Some(0));
    owner.set_reaction("1", &Reaction { value: 1 }).await.unwrap();
    assert_eq!(owner.get_item("1").await.unwrap().reaction, Some(1));
    owner
        .create_account(&NewAccount {
            name: "Sam".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let sam = server.sign_in("Sam").await;
    assert_eq!(sam.get_item("1").await.unwrap().reaction, Some(0), "someone else's");
    sam.set_reaction("1", &Reaction { value: -1 }).await.unwrap();
    assert_eq!(sam.get_item("1").await.unwrap().reaction, Some(-1));
    assert_eq!(owner.get_item("1").await.unwrap().reaction, Some(1));
}
