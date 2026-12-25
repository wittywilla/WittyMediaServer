// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Many titles at once, what was watched while away, and a title looked at without playing it.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, types::*};

/// Two films for everyone and one for adults.
async fn seed(server: &Server) -> Vec<String> {
    server
        .db
        .write(|tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            let mut ids = Vec::new();
            for (title, age) in [("Lantern A", 0), ("Lantern B", 0), ("Lantern C", 18)] {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, runtime_ms, added_at,
                       updated_at) VALUES (1, 'movie', ?1, ?1, lower(?1), ?2, 3600000, 100, 0)",
                    wms_db::rusqlite::params![title, age],
                )?;
                ids.push(tx.last_insert_rowid().to_string());
            }
            Ok::<_, wms_db::Error>(ids)
        })
        .await
        .unwrap()
}

/// A child's profile, signed in.
async fn child(server: &Server, owner: &Client<Wire>) -> Client<Wire> {
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: false }), ..Limits::default() };
    owner.set_limits(&made.id, &limits).await.unwrap();
    server.sign_in("Little").await
}

#[tokio::test]
async fn many_titles_are_marked_and_listed_within_what_a_profile_may_see() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let films = seed(&server).await;
    let kid = child(&server, &owner).await;
    // A hidden title and one that isn't there are answered the same.
    let mut asked = films.clone();
    asked.push("999999".into());
    let done = kid.mark_many_watched(&ManyWatched { items: asked.clone(), watched: true }).await.unwrap();
    assert_eq!(done.marked, 2);
    assert_eq!(done.not_found, [films[2].clone(), "999999".into()]);
    assert!(kid.get_progress(&films[0]).await.unwrap().watched);
    assert!(!owner.get_progress(&films[0]).await.unwrap().watched, "nobody else's");

    let made = owner
        .create_collection(&CollectionInput {
            name: "Evening".into(),
            description: None,
            kind: None,
            shared: Some(true),
            rule: None,
        })
        .await
        .unwrap();
    let put = CollectionTitles { items: Some(vec![films[0].clone(), films[2].clone()]), shows: None };
    owner.add_to_collection(&made.id, &put).await.unwrap();
    let held = owner.list_titles_held(&made.id, &TitlesAsked { items: asked.clone() }).await.unwrap();
    assert_eq!(held.items, [films[0].clone(), films[2].clone()]);
    let held = kid.list_titles_held(&made.id, &TitlesAsked { items: asked }).await.unwrap();
    assert_eq!(held.items, [films[0].clone()]);

    let all = BrowseTitlesQuery { fields: Some(BrowseFields::Ids), ..BrowseTitlesQuery::default() };
    let page = kid.browse_titles(&all).await.unwrap();
    assert!(page.items.is_empty());
    assert_eq!((page.ids.unwrap(), page.total), (films[..2].to_vec(), 2));
}

#[tokio::test]
async fn what_was_watched_away_counts_for_whoever_reports_it_and_once() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = child(&server, &owner).await;
    let now = jiff::Timestamp::now().as_second();
    let at = |s: i64| jiff::Timestamp::from_second(s).unwrap().to_string();
    let stretch = OfflineSession { id: "one".into(), started_at: at(now - 600), ended_at: at(now - 300), seconds: 900 };
    let report = OfflineTime { sessions: vec![stretch] };
    let got = kid.report_offline_time(&report).await.unwrap();
    assert_eq!((got.sessions[0].result, got.sessions[0].seconds), (OfflineTimeResult::Counted, 300));
    // The same day unless it is just after midnight.
    let used = got.screen_time.used_seconds;
    assert!(used <= 300, "{used}");
    let again = kid.report_offline_time(&report).await.unwrap();
    assert_eq!((again.sessions[0].result, again.screen_time.used_seconds), (OfflineTimeResult::Already, used));
    assert_eq!(owner.get_my_limits().await.unwrap().screen_time.used_seconds, 0, "nobody else's");
}
