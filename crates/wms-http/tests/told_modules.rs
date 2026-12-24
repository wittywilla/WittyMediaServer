// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What names the module an item is by, for someone who is kept from it and for a grown-up: lists, search, one item,
//! the queue, what plays next, and the player. The module isn't on, and one that isn't is one nobody can tell about.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

/// Two videos by the module `fetch`, the second with its player.
async fn seed(server: &Server) -> [i64; 2] {
    server
        .db
        .write(|tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Clips', 'videos', 0)", [])?;
            let add = |title: &str, route: Option<&str>| {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, runtime_ms, added_at,
                       updated_at, identified_by, play_route, extra)
                     VALUES (1, 'video', ?1, ?1, lower(?1), 0, 600000, 100, 0, 'fetch', ?2,
                       '{\"moduleKind\":\"clip\"}')",
                    wms_db::rusqlite::params![title, route],
                )
                .unwrap();
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO items_search (rowid, title, original_title, people) VALUES (?1, ?2, '', '')",
                    wms_db::rusqlite::params![id, title],
                )
                .unwrap();
                id
            };
            Ok::<_, wms_library::Error>([add("Kite A", None), add("Kite B", Some("/play/clips/fetch/2"))])
        })
        .await
        .unwrap()
}

/// A child with these features off.
async fn child(server: &Server, owner: &Client<Wire>, off: Option<Vec<LimitFeature>>) -> Client<Wire> {
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    owner.set_limits(&made.id, &Limits { off, ..Limits::default() }).await.unwrap();
    server.sign_in("Little").await
}

fn by_module(module: Option<&str>, kind: Option<&str>) -> ListItemsQuery {
    ListItemsQuery { module: module.map(Into::into), module_kind: kind.map(Into::into), ..Default::default() }
}

fn search(module: Option<&str>) -> SearchItemsQuery {
    SearchItemsQuery {
        q: "kite".into(),
        library: None,
        kind: None,
        module: module.map(Into::into),
        module_kind: None,
        limit: None,
        cursor: None,
    }
}

fn ask() -> PlaybackRequest {
    let device = serde_json::json!({"containers": [], "video": [], "audio": [], "subtitles": [], "hls": true});
    serde_json::from_value(serde_json::json!({ "device": device })).unwrap()
}

#[tokio::test]
async fn someone_kept_from_a_module_is_never_told_an_item_is_by_it_and_a_grown_up_is() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let [plain, played] = seed(&server).await;
    let little = child(&server, &owner, Some(vec![LimitFeature::Downloads])).await;

    for (who, client, told) in [("a grown-up", &owner, true), ("a child", &little, false)] {
        let said = told.then(|| ("fetch".to_owned(), "clip".to_owned()));
        let named = |module: Option<String>, kind: Option<String>| module.zip(kind);
        let all = client.list_items(&ListItemsQuery::default()).await.unwrap().items;
        assert_eq!(all.len(), 2, "{who}: the items themselves are there");
        assert!(all.into_iter().all(|i| named(i.module, i.module_kind) == said), "{who}");
        let found = client.search_items(&search(None)).await.unwrap().items;
        assert_eq!(found.len(), 2, "{who}");
        assert!(found.into_iter().all(|i| named(i.module, i.module_kind) == said), "{who}");
        let one = client.get_item(&plain.to_string()).await.unwrap();
        assert_eq!(named(one.module, one.module_kind), said, "{who}");

        // Asking by the module answers a child as for one that isn't there at all.
        let there = if told { 2 } else { 0 };
        for query in [by_module(Some("fetch"), None), by_module(None, Some("clip"))] {
            let page = client.list_items(&query).await.unwrap();
            assert_eq!((page.items.len(), page.total), (there as usize, there), "{who}");
        }
        assert_eq!(client.search_items(&search(Some("fetch"))).await.unwrap().total, there, "{who}");

        let start = QueueStart {
            items: Some(vec![plain.to_string(), played.to_string()]),
            start: None,
            shuffle: None,
            from: None,
        };
        let version = client.get_queue().await.unwrap().version;
        let queue = client.start_queue(&StartQueueQuery { version: Some(version) }, &start).await.unwrap();
        assert!(queue.items.into_iter().all(|e| named(e.module, e.module_kind) == said), "{who}");
        let Err(Error::Problem(stale)) = client.start_queue(&StartQueueQuery { version: Some(version) }, &start).await
        else {
            panic!("the queue was changed since");
        };
        let now = stale.current.unwrap().items;
        assert!(!now.is_empty() && now.into_iter().all(|e| named(e.module, e.module_kind) == said), "{who}");

        // Its player: given to a grown-up, and not to be played at all for a child, nor is it named.
        let titles = client.get_disc_titles(&played.to_string()).await.unwrap();
        assert_eq!(titles.route.is_some(), told, "{who}");
        match (told, client.start_playback(&played.to_string(), &ask()).await) {
            (true, Ok(p)) => assert_eq!(p.route.as_deref(), Some("/play/clips/fetch/2")),
            (false, Err(Error::Problem(p))) => {
                assert_eq!(p.code, "forbidden");
                assert!(!format!("{p:?}").contains("fetch"), "{p:?}");
            }
            (_, other) => panic!("{who}: {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_child_with_nothing_off_is_told_as_a_grown_up_is() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let [plain, played] = seed(&server).await;
    let little = child(&server, &owner, None).await;
    assert_eq!(little.get_item(&plain.to_string()).await.unwrap().module.as_deref(), Some("fetch"));
    assert_eq!(little.list_items(&by_module(Some("fetch"), None)).await.unwrap().items.len(), 2);
    assert!(little.get_disc_titles(&played.to_string()).await.unwrap().route.is_some());
}
