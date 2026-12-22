// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The genres titles have, for limits by genre: who sees which, and that a limit made from one holds.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, types::*};

/// Titles as a scan would have left them.
async fn stock(server: &Server) {
    let write = server.db.write(|tx| {
        for (id, name, kind) in [(1, "Films", "movies"), (2, "Songs", "music"), (3, "Games", "games")] {
            let sql = "INSERT INTO libraries (id, name, kind, created_at) VALUES (?1, ?2, ?3, 0)";
            tx.execute(sql, wms_db::rusqlite::params![id, name, kind])?;
        }
        for (library, kind, title, age, genres, missing) in [
            (1, "movie", "Paper Boats", 0, r#"["Family","Sci-Fi"]"#, 0),
            (1, "movie", "Paper Moons", 0, r#"["family"]"#, 0),
            (1, "movie", "Paper Suns", 0, r#"["Family",""]"#, 0),
            (1, "movie", "Night Harbour", 18, r#"["Horror"]"#, 0),
            (1, "movie", "Gone Harbour", 0, r#"["Forgotten"]"#, 1),
            (1, "show", "Moon Garden", 0, r#"["Family"]"#, 0),
            (2, "track", "Slow Kites", 0, r#"["Folk"]"#, 0),
            (3, "movie", "Tiny Racers", 0, r#"["Racing"]"#, 0),
        ] {
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, genres, missing, added_at, updated_at)
                 VALUES (?1, ?2, ?3, ?3, ?3, ?4, ?5, ?6, 0, 0)",
                wms_db::rusqlite::params![library, kind, title, age, genres, missing],
            )?;
        }
        Ok::<_, wms_db::Error>(())
    });
    write.await.unwrap();
}

async fn add(owner: &Client<Wire>, name: &str, role: Role) -> Account {
    let password = Some(PASSWORD.into_secret());
    owner.create_account(&NewAccount { name: name.into(), password, role, picture: None }).await.unwrap()
}

async fn names(client: &Client<Wire>, kind: Option<GenreMediaKind>) -> Vec<String> {
    let list = client.list_genres(&ListGenresQuery { kind, library: None }).await.unwrap();
    list.genres.into_iter().map(|g| g.name).collect()
}

#[tokio::test]
async fn whoever_sets_limits_sees_every_genre_and_a_child_only_its_own() {
    let server = Server::start().await;
    let owner = server.owner().await;
    stock(&server).await;
    add(&owner, "mum", Role::Adult).await;
    let kid = add(&owner, "kid", Role::Kids).await;
    let every = ["Family", "Folk", "Horror", "Racing", "Sci-Fi"];
    assert_eq!(names(&owner, None).await, every, "each once, as titles write it, and none of what is gone");
    assert_eq!(names(&server.sign_in("mum").await, None).await, every);

    let all = owner.list_genres(&ListGenresQuery::default()).await.unwrap().genres;
    assert_eq!(all[0].kinds, [GenreMediaKind::Film, GenreMediaKind::Tv]);
    assert_eq!(names(&owner, Some(GenreMediaKind::Tv)).await, ["Family"]);
    assert_eq!(names(&owner, Some(GenreMediaKind::Music)).await, ["Folk"]);
    assert_eq!(names(&owner, Some(GenreMediaKind::Game)).await, ["Racing"], "all of a games library is games");
    assert!(names(&owner, Some(GenreMediaKind::Book)).await.is_empty());

    let of = async |library: &str| {
        let query = ListGenresQuery { kind: None, library: Some(library.into()) };
        owner.list_genres(&query).await.unwrap().genres.into_iter().map(|g| g.name).collect::<Vec<_>>()
    };
    assert_eq!(of("2").await, ["Folk"]);
    assert!(of("99").await.is_empty());

    // Nothing says that there is anything a child may not see.
    let limits = Limits {
        ages: Some(AgeLimit { age: 7, unrated: true }),
        off: Some(vec![LimitFeature::Games]),
        ..Limits::default()
    };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    let child = server.sign_in("kid").await;
    assert_eq!(names(&child, None).await, ["Family", "Folk", "Sci-Fi"]);

    // A genre named here is one a limit matches.
    let limits = Limits { blocked_genres: Some(vec!["Sci-Fi".into()]), ..limits };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    assert_eq!(names(&child, None).await, ["Family", "Folk"]);

    let nobody = server.client().list_genres(&ListGenresQuery::default()).await;
    assert!(matches!(nobody, Err(witty_client_api::Error::Problem(p)) if p.code == "signed_out"));
}
