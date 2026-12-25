// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The ratings modules give games and films, held to a child's age limit in every way there is to a title: lists,
//! search, browsing and what it is filtered by, its page, its picture and its file, playing it and queueing it.

#![allow(clippy::unwrap_used)]

mod support;

use serde_json::json;
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, types::*};
use wms_library::{Edit, Entry};

const GAMES: i64 = 1;
const FILMS: i64 = 2;

/// In each library one title rated under twelve, one over, one whose rating nobody knows, and one without any. The
/// first two were rated after they were put there.
async fn seed(server: &Server) -> Vec<(i64, &'static str, i64)> {
    server
        .db
        .write(|tx| {
            tx.execute_batch(
                "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Games', 'games', 0), (2, 'Films', 'movies', 0)",
            )?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let mut all = Vec::new();
    for library in [GAMES, FILMS] {
        let entry = |name: &str, rating: Option<(&str, &str)>| Entry {
            path: format!("shelf://{name}"),
            kind: if library == GAMES { "game".into() } else { "movie".into() },
            title: format!("Harbour {name}"),
            rating: rating.map(|(s, v)| (s.to_owned(), v.to_owned())),
            ..Entry::default()
        };
        let entries =
            vec![entry("under", None), entry("over", None), entry("odd", Some(("moon", "7"))), entry("unrated", None)];
        let ids = server.library.put_entries(library, "shelf", entries).await.unwrap();
        for (id, age) in [(ids[0], "7"), (ids[1], "16")] {
            let rating = Some(("age".to_owned(), age.to_owned()));
            server.library.edit_for_module(id, Edit { rating, ..Edit::default() }).await.unwrap();
        }
        all.extend(["under", "over", "odd", "unrated"].into_iter().zip(ids).map(|(name, id)| (library, name, id)));
    }
    // A picture and a file for each, to be refused or not.
    server
        .db
        .write(|tx| {
            tx.execute_batch(
                "INSERT INTO media_files (item_id, path, size, modified) SELECT id, '/nowhere/' || id, 1, 0 FROM items;
                 INSERT INTO item_pictures (item_id, role, source, location) SELECT id, 'poster', 'made', 'x' FROM items;",
            )?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    all
}

async fn child(server: &Server, owner: &Client<Wire>, name: &str, limits: Limits) -> Client<Wire> {
    let made = owner
        .create_account(&NewAccount {
            name: name.into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    owner.set_limits(&made.id, &limits).await.unwrap();
    server.sign_in(name).await
}

/// Every way to this title that finds it for this person, by name. One that is only asked by its id finds it when the
/// answer isn't that it isn't there.
async fn ways(server: &Server, who: &str, client: &Client<Wire>, library: i64, id: i64) -> Vec<&'static str> {
    let token = server.token(who).await;
    let token = Some(token.expose());
    let id = id.to_string();
    let listed = |all: Vec<Item>| all.iter().any(|i| i.id == id);
    let mut found = Vec::new();
    let mut note = |way: &'static str, there: bool| {
        if there {
            found.push(way);
        }
    };
    let in_library = ListItemsQuery { library: Some(library.to_string()), ..Default::default() };
    note("the list", listed(client.list_items(&in_library).await.unwrap().items));
    let search = SearchItemsQuery {
        q: "harbour".into(),
        library: None,
        kind: None,
        module: None,
        module_kind: None,
        limit: None,
        cursor: None,
    };
    note("search", listed(client.search_items(&search).await.unwrap().items));
    let browse = BrowseTitlesQuery { library: Some(library.to_string()), ..Default::default() };
    note("browsing", listed(client.browse_titles(&browse).await.unwrap().items));
    note("its page", client.get_item(&id).await.is_ok());
    let at = async |method: &str, path: String, body: Option<&str>| {
        server.raw(method, &path, token, body.map(|b| ("application/json", b))).await
    };
    // What isn't there is told apart from a file that is only named here, by asking for one that never was.
    let file = at("GET", format!("/api/v2/items/{id}/disc-titles"), None).await.0.as_u16();
    note("its disc titles", file != 404);
    let device = json!({"containers": [], "video": [], "audio": [], "subtitles": [], "hls": true});
    let body = json!({ "device": device }).to_string();
    let (_, _, played) = at("POST", format!("/api/v2/items/{id}/playback"), Some(&body)).await;
    note("playing it", !played.contains("not_found"));
    let version = client.get_queue().await.unwrap().version;
    let start = QueueStart { items: Some(vec![id.clone()]), start: None, shuffle: None, from: None };
    let queued = client.start_queue(&StartQueueQuery { version: Some(version) }, &start).await;
    note("queueing it", queued.is_ok_and(|q| q.items.iter().any(|e| e.item_id == id)));
    found
}

#[tokio::test]
async fn a_game_and_a_film_are_held_to_their_rating_in_every_way_to_them() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let all = seed(&server).await;
    let ages = |unrated| Limits { ages: Some(AgeLimit { age: 12, unrated }), ..Limits::default() };
    let lax = child(&server, &owner, "Lax", ages(true)).await;
    let strict = child(&server, &owner, "Strict", ages(false)).await;

    // Browsing and the queue are for what the server plays itself, so a game is in neither.
    let every = ways(&server, "owner", &owner, FILMS, all[4].2).await;
    for way in ["the list", "search", "browsing", "its page", "playing it", "queueing it"] {
        assert!(every.contains(&way), "{way}: {every:?}");
    }
    for (library, name, id) in &all {
        let open = ways(&server, "owner", &owner, *library, *id).await;
        for way in ["the list", "search", "its page", "its disc titles", "playing it"] {
            assert!(open.contains(&way), "a grown-up reaches all: {library} {name}: {way}: {open:?}");
        }
        if *library == FILMS {
            assert_eq!(open, every, "a grown-up reaches all: {name}");
        }
        for (who, client, unrated) in [("Lax", &lax, true), ("Strict", &strict, false)] {
            let there = *name == "under" || (*name == "unrated" && unrated);
            let expected = if there { open.clone() } else { vec![] };
            assert_eq!(ways(&server, who, client, *library, *id).await, expected, "{who}: {library} {name}");
        }
    }
    // What a list is filtered by names no rating of a title that isn't there for them.
    let of = GetBrowseFiltersQuery { library: Some(GAMES.to_string()) };
    let told = async |client: &Client<Wire>| -> Vec<String> {
        client.get_browse_filters(&of).await.unwrap().content.into_iter().map(|v| v.value).collect()
    };
    let grown = told(&owner).await;
    assert!(grown.contains(&"16".to_owned()), "{grown:?}");
    assert_eq!(told(&lax).await, ["7"]);
}

/// A rating that changes counts at once, also for a title that is in the child's queue already.
#[tokio::test]
async fn a_title_rated_over_the_limit_leaves_the_queue_at_once() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let all = seed(&server).await;
    let limits = Limits { ages: Some(AgeLimit { age: 12, unrated: true }), ..Limits::default() };
    let kid = child(&server, &owner, "Kid", limits).await;
    let film = all.iter().find(|(l, n, _)| *l == FILMS && *n == "unrated").unwrap().2;
    let start = QueueStart { items: Some(vec![film.to_string()]), start: None, shuffle: None, from: None };
    assert_eq!(kid.start_queue(&StartQueueQuery { version: Some(0) }, &start).await.unwrap().items.len(), 1);
    let rating = Some(("moon".to_owned(), "1".to_owned()));
    server.library.edit_for_module(film, Edit { rating, ..Edit::default() }).await.unwrap();
    assert!(kid.get_queue().await.unwrap().items.is_empty());
}
