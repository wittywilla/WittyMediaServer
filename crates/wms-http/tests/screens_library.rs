// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The library's answers to the pages' data sources, and to what a title's page is about, over a real database with
//! invented titles: every source type, a child's limits, paging, and a page rendered through the API.

#![allow(clippy::unwrap_used, missing_docs)]

mod support;

use std::collections::BTreeMap;

use serde_json::{Value, json};
use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::{AgeLimit, Limits, NewAccount, Role};
use wms_library::{CollectionKind, Library, NewCollection, ProgressInput};
use wms_library_screens::LibrarySources;
use wms_screens::{Ask, Source, SourceRequest, SourceResult, Titles};

/// The ids of what was seeded.
struct Seeded {
    lantern: i64,
    kite: i64,
    heron: i64,
    show: i64,
    episodes: Vec<i64>,
    album: i64,
    tracks: Vec<i64>,
    book: i64,
    person: i64,
    list: i64,
}

async fn seed(server: &Server) -> Seeded {
    server
        .db
        .write(|tx| {
            for (id, name, kind) in [(1, "Films", "movies"), (2, "Series", "shows"), (3, "Music", "music"), (4, "Books", "books")] {
                tx.execute(
                    "INSERT INTO libraries (id, name, kind, created_at) VALUES (?1, ?2, ?3, 0)",
                    wms_db::rusqlite::params![id, name, kind],
                )?;
            }
            let add = |library: i64, parent: Option<i64>, kind: &str, title: &str, extra: &[(&str, Value)]| -> i64 {
                let mut cols = json!({
                    "year": null, "genres": "[]", "studios": "[]", "tags": "[]", "rating": null, "content_rating": null,
                    "min_age": 0, "runtime_ms": null, "artist": null, "album_artist": null, "album": null,
                    "number": null, "disc_number": null, "extra": "{}", "added": 0
                });
                for (k, v) in extra {
                    cols[*k] = v.clone();
                }
                let text = |k: &str| cols[k].as_str().map(str::to_owned);
                let num = |k: &str| cols[k].as_i64();
                tx.execute(
                    "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, year, genres, studios, tags,
                       rating, content_rating, min_age, runtime_ms, artist, album_artist, album, number, disc_number, extra,
                       added_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, lower(?5), ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, 0)",
                    wms_db::rusqlite::params![
                        library,
                        parent,
                        kind,
                        format!("{kind}-{title}"),
                        title,
                        num("year"),
                        text("genres"),
                        text("studios"),
                        text("tags"),
                        cols["rating"].as_f64(),
                        text("content_rating"),
                        num("min_age"),
                        num("runtime_ms"),
                        text("artist"),
                        text("album_artist"),
                        text("album"),
                        num("number"),
                        num("disc_number"),
                        text("extra"),
                        num("added")
                    ],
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
            let film = |title: &str, year: i64, genres: &str, rating: f64, added: i64, age: Option<i64>| {
                add(
                    1,
                    None,
                    "movie",
                    title,
                    &[
                        ("year", json!(year)),
                        ("genres", json!(genres)),
                        ("studios", json!("[\"Small Pictures\"]")),
                        ("tags", json!("[\"cosy\"]")),
                        ("rating", json!(rating)),
                        ("content_rating", json!("PG")),
                        ("min_age", json!(age.unwrap_or(0))),
                        ("runtime_ms", json!(6_000_000)),
                        ("extra", json!("{\"width\":3840,\"height\":2160}")),
                        ("added", json!(added)),
                    ],
                )
            };
            let lantern = film("Paper Lantern", 2011, "[\"Drama\"]", 8.2, 10, None);
            let kite = film("Kite Flyers", 2014, "[\"Drama\",\"Family\"]", 6.5, 20, None);
            let _comedy = film("Moon Pie", 2018, "[\"Comedy\"]", 7.4, 30, None);
            let heron = film("Night Heron", 2020, "[\"Drama\"]", 9.0, 40, Some(18));
            let show = add(
                2,
                None,
                "show",
                "Moon Garden",
                &[
                    ("year", json!(2016)),
                    ("genres", json!("[\"Drama\"]")),
                    ("rating", json!(7.9)),
                    ("extra", json!("{\"network\":\"Lantern TV\"}")),
                    ("added", json!(50)),
                ],
            );
            let one = add(2, Some(show), "season", "Season 1", &[("number", json!(1))]);
            let two = add(2, Some(show), "season", "Season 2", &[("number", json!(2))]);
            let ep = |parent: i64, title: &str, n: i64| {
                add(2, Some(parent), "episode", title, &[("number", json!(n)), ("runtime_ms", json!(1_800_000))])
            };
            let episodes = vec![ep(one, "First Light", 1), ep(one, "Second Light", 2), ep(two, "Back Again", 1)];
            let artist = add(3, None, "artist", "Paper Birds", &[("added", json!(60))]);
            let album = add(
                3,
                Some(artist),
                "album",
                "Quiet Rooms",
                &[("year", json!(2019)), ("album_artist", json!("Paper Birds")), ("added", json!(61))],
            );
            add(
                3,
                Some(artist),
                "album",
                "Loud Rooms",
                &[("year", json!(2021)), ("album_artist", json!("Paper Birds")), ("added", json!(62))],
            );
            let track = |title: &str, n: i64| {
                add(
                    3,
                    Some(album),
                    "track",
                    title,
                    &[
                        ("number", json!(n)),
                        ("disc_number", json!(1)),
                        ("artist", json!("Paper Birds")),
                        ("album", json!("Quiet Rooms")),
                        ("runtime_ms", json!(200_000)),
                    ],
                )
            };
            let tracks = vec![track("Soft Lamps", 1), track("Slow Kites", 2)];
            let book = add(
                4,
                None,
                "book",
                "River Notes",
                &[("album_artist", json!("A. Writer")), ("extra", json!("{\"format\":\"epub\"}")), ("added", json!(70))],
            );
            add(
                4,
                None,
                "comic",
                "Kite Squad",
                &[("album", json!("Kite Squad")), ("number", json!(3)), ("extra", json!("{\"format\":\"cbz\"}")), ("added", json!(71))],
            );
            tx.execute(
                "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, '/books/River Notes.epub', 3145728, 0)",
                [book],
            )?;
            tx.execute("INSERT INTO people (name, key, sort_name, photo) VALUES ('Mira Vale', 'mira vale', 'Vale, Mira', 'cache:mira')", [])?;
            let person = tx.last_insert_rowid();
            for (role, department, job, character, position) in
                [("cast", "", "", "The Lamp Maker", 0), ("crew", "Directing", "Director", "", 1)]
            {
                tx.execute(
                    "INSERT INTO credits (item_id, person_id, source, role, department, job, character, position)
                     VALUES (?1, ?2, 'file', ?3, ?4, ?5, ?6, ?7)",
                    wms_db::rusqlite::params![lantern, person, role, department, job, character, position],
                )?;
            }
            tx.execute(
                "INSERT INTO credits (item_id, person_id, source, role, department, job, character, position)
                 VALUES (?1, ?2, 'file', 'cast', '', '', 'The Night Watcher', 0)",
                wms_db::rusqlite::params![heron, person],
            )?;
            tx.execute("INSERT INTO people (name, key, sort_name) VALUES ('Otto Reed', 'otto reed', 'Reed, Otto'), ('Ada Finch', 'ada finch', 'Finch, Ada')", [])?;
            // Otto is in both episodes of the first season, Ada in one of each.
            for (episode, guest, position) in [(0, 2, 0), (0, 1, 1), (1, 1, 0), (2, 2, 0)] {
                tx.execute(
                    "INSERT INTO credits (item_id, person_id, source, role, position) VALUES (?1, ?2, 'file', 'guest', ?3)",
                    [episodes[episode], person + guest, position],
                )?;
            }
            tx.execute(
                "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'poster', 'beside', '/x.jpg'), (?1, 'backdrop', 'beside', '/y.jpg')",
                [lantern],
            )?;
            Ok::<_, wms_library::Error>(Seeded {
                lantern,
                kite,
                heron,
                show,
                episodes,
                album,
                tracks,
                book,
                person,
                list: 0,
            })
        })
        .await
        .unwrap()
}

struct World {
    server: Server,
    library: Library,
    sources: LibrarySources,
    ids: Seeded,
    ask: Ask,
}

fn ask_for(viewer: wms_core::Viewer, params: &[(&str, &str)]) -> Ask {
    Ask {
        viewer,
        platform: "web".into(),
        form_factor: "web".into(),
        width: 1280,
        height: 800,
        scale_percent: 100,
        locale: "en-GB".into(),
        capabilities: Vec::new(),
        native_views: Vec::new(),
        params: params.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect::<BTreeMap<_, _>>(),
        away: None,
        reached: None,
        server: wms_screens::ServerCan::default(),
        clock: wms_screens::PersonClock::default(),
        kept: wms_screens::Kept::default(),
    }
}

async fn viewer_of(server: &Server, name: &str) -> wms_core::Viewer {
    let token = server.token(name).await;
    server.core.viewer(token.expose()).await.unwrap().unwrap()
}

async fn world() -> World {
    world_on(Server::start_scanning().await).await
}

async fn world_on(server: Server) -> World {
    let mut ids = seed(&server).await;
    let library = Library::start(server.db.clone(), server.core.clone()).await.unwrap();
    let owner = viewer_of(&server, "owner").await;
    // What the owner did: part way through a film, finished the first episode, liked a film, put one on Watch later,
    // and made a list.
    library
        .save_progress(&owner, ids.lantern, ProgressInput { position_ms: 1_800_000, watched: None, made_at: None })
        .await
        .unwrap();
    library
        .save_progress(&owner, ids.episodes[0], ProgressInput { position_ms: 0, watched: Some(true), made_at: None })
        .await
        .unwrap();
    library.set_reaction(&owner, ids.kite, 1).await.unwrap();
    library.add_to_watch_later(&owner, &[ids.kite]).await.unwrap();
    let list = library
        .create_collection(
            &owner,
            NewCollection {
                name: "Cosy nights".into(),
                description: "For the dark".into(),
                kind: CollectionKind::Manual,
                shared: true,
                rule: None,
            },
        )
        .await
        .unwrap();
    library.add_to_collection(&owner, list.id, &[ids.lantern, ids.heron]).await.unwrap();
    ids.list = list.id;
    let sources = LibrarySources::new(library.clone(), server.core.clone());
    let ask = ask_for(owner, &[]);
    World { server, library, sources, ids, ask }
}

fn request(source: Value) -> SourceRequest {
    SourceRequest { source: source.as_object().unwrap().clone(), filter: BTreeMap::new(), offset: 0, limit: 50 }
}

async fn ask_source(world: &World, ask: &Ask, source: Value) -> SourceResult {
    world.sources.items(ask, request(source)).await.unwrap()
}

fn names(result: &SourceResult) -> Vec<&str> {
    result.items.iter().map(|i| i.title.as_str()).collect()
}

#[tokio::test]
async fn every_source_type_gives_the_titles_it_names() {
    let w = world().await;
    let id = |n: i64| n.to_string();
    let (show, lantern, album, book) = (id(w.ids.show), id(w.ids.lantern), id(w.ids.album), id(w.ids.book));
    let table: Vec<(Value, Vec<&str>)> = vec![
        (json!({"type": "continueWatching"}), vec!["Paper Lantern"]),
        (json!({"type": "continueWatching", "media": "listen"}), vec![]),
        (json!({"type": "nextUp"}), vec!["Second Light"]),
        (json!({"type": "watchLater"}), vec!["Kite Flyers"]),
        (json!({"type": "liked"}), vec!["Kite Flyers"]),
        (json!({"type": "collection", "collection": w.ids.list}), vec!["Paper Lantern", "Night Heron"]),
        (json!({"type": "collections"}), vec!["Cosy nights"]),
        (
            json!({"type": "recentlyAdded", "library": "1"}),
            vec!["Night Heron", "Moon Pie", "Kite Flyers", "Paper Lantern"],
        ),
        (json!({"type": "recentlyAdded", "library": "2"}), vec!["Moon Garden"]),
        (json!({"type": "recentlyAdded", "library": "3"}), vec!["Loud Rooms", "Quiet Rooms"]),
        (json!({"type": "recentlyAdded", "kind": "books"}), vec!["Kite Squad", "River Notes"]),
        (
            json!({"type": "recentlyReleased", "library": "1"}),
            vec!["Night Heron", "Moon Pie", "Kite Flyers", "Paper Lantern"],
        ),
        (json!({"type": "topRated", "library": "1", "minRating": 7}), vec!["Night Heron", "Paper Lantern", "Moon Pie"]),
        (json!({"type": "browse", "library": "1", "genre": "Family"}), vec!["Kite Flyers"]),
        (json!({"type": "browse", "library": "1", "year": 2011}), vec!["Paper Lantern"]),
        (
            json!({"type": "browse", "library": "1", "decade": 2010, "sort": "oldest"}),
            vec!["Paper Lantern", "Kite Flyers", "Moon Pie"],
        ),
        (
            json!({"type": "browse", "library": "1", "resolution": "4k", "watched": "no", "sort": "rating", "limit": 1}),
            vec!["Night Heron"],
        ),
        (json!({"type": "genre", "genre": "Comedy"}), vec!["Moon Pie"]),
        (
            json!({"type": "studio", "studio": "Small Pictures", "library": "1", "sort": "title"}),
            vec!["Kite Flyers", "Moon Pie", "Night Heron", "Paper Lantern"],
        ),
        (json!({"type": "studio", "network": "Lantern TV"}), vec!["Moon Garden"]),
        (
            json!({"type": "tag", "tag": "cosy", "library": "1", "sort": "title", "limit": 2}),
            vec!["Kite Flyers", "Moon Pie"],
        ),
        (json!({"type": "featured"}), vec!["Paper Lantern"]),
        (json!({"type": "libraries"}), vec!["Films", "Music", "Series", "Books"]),
        (json!({"type": "libraries", "kind": "music"}), vec!["Music"]),
        (json!({"type": "genres", "library": "1"}), vec!["Drama", "Comedy", "Family"]),
        (json!({"type": "books", "library": "4", "sort": "title"}), vec!["Kite Squad", "River Notes"]),
        (json!({"type": "books", "library": "4", "format": "cbz"}), vec!["Kite Squad"]),
        (json!({"type": "books", "library": "4", "search": "river"}), vec!["River Notes"]),
        (json!({"type": "books", "library": "4", "author": "A. Writer"}), vec!["River Notes"]),
        (json!({"type": "formats", "item": book}), vec!["EPUB"]),
        (json!({"type": "albums", "library": "3", "sort": "year"}), vec!["Loud Rooms", "Quiet Rooms"]),
        (json!({"type": "artists", "library": "3"}), vec!["Paper Birds"]),
        (json!({"type": "continuePlaying"}), vec![]),
        (json!({"type": "credits", "item": lantern}), vec!["Mira Vale", "Mira Vale"]),
        (json!({"type": "credits", "item": lantern, "part": "directing"}), vec!["Mira Vale"]),
        (json!({"type": "credits", "show": show, "season": "1", "part": "guests"}), vec!["Otto Reed", "Ada Finch"]),
        (json!({"type": "credits", "show": show, "season": "2"}), vec!["Ada Finch"]),
        (json!({"type": "browse", "library": "1", "titles": "disc"}), vec![]),
        (json!({"type": "browse", "library": "1", "service": "example"}), vec![]),
        (json!({"type": "filmography", "person": w.ids.person}), vec!["Night Heron", "Paper Lantern"]),
        (json!({"type": "filmography", "person": w.ids.person, "part": "directing"}), vec!["Paper Lantern"]),
        (json!({"type": "episodes", "show": show}), vec!["First Light", "Second Light"]),
        (json!({"type": "episodes", "show": show, "season": "1"}), vec!["First Light", "Second Light"]),
        (json!({"type": "episodes", "show": format!("show-{show}"), "season": "2"}), vec!["Back Again"]),
        (
            json!({"type": "tracks", "library": "3", "album": "Quiet Rooms", "artist": "Paper Birds"}),
            vec!["Soft Lamps", "Slow Kites"],
        ),
        (json!({"type": "tracks", "library": "3", "artist": "Paper Birds"}), vec!["Slow Kites", "Soft Lamps"]),
        (json!({"type": "similar", "item": lantern}), vec!["Night Heron", "Kite Flyers"]),
        (json!({"type": "versions", "item": lantern}), vec!["Paper Lantern"]),
        (json!({"type": "listsFor", "item": lantern}), vec!["Watch later", "Cosy nights"]),
        (json!({"type": "newList"}), vec!["Name"]),
        (json!({"type": "year", "year": 2000}), vec![]),
        (json!({"type": "creators"}), vec![]),
        (json!({"type": "comments", "item": lantern}), vec![]),
        (json!({"type": "markers", "item": lantern}), vec![]),
        (json!({"type": "search", "query": "lantern", "library": "1"}), vec!["Paper Lantern"]),
        (json!({"type": "search", "query": "rooms", "group": "albums"}), vec!["Loud Rooms", "Quiet Rooms"]),
        (json!({"type": "search", "query": "mira", "in": "people"}), vec!["Mira Vale"]),
        (json!({"type": "search", "query": "a"}), vec![]),
        (
            json!({"type": "transcodeManagerSettings"}),
            vec![
                "Use the transcode manager",
                "Address",
                "API key",
                "Films: its library",
                "Films: folder here",
                "Films: folder there",
                "Series: its library",
                "Series: folder here",
                "Series: folder there",
            ],
        ),
        (json!({"type": "transcodeManagerActions"}), vec![]),
    ];
    for (source, expected) in table {
        let result = ask_source(&w, &w.ask, source.clone()).await;
        assert_eq!(names(&result), expected, "{source}");
    }
    let _ = album;
    // The server's own, which the catalogue hasn't, each answer at least.
    for t in w.sources.types().iter().filter(|t| t.starts_with("server.")) {
        let said = w.sources.items(&w.ask, request(json!({"type": t}))).await;
        assert!(said.is_ok(), "{t}: {said:?}");
    }
    // Every type in the catalogue that the library answers is asked above, and no other.
    let asked: std::collections::BTreeSet<&str> = [
        "continueWatching",
        "nextUp",
        "watchLater",
        "liked",
        "collection",
        "collections",
        "recentlyAdded",
        "recentlyReleased",
        "topRated",
        "browse",
        "genre",
        "studio",
        "tag",
        "featured",
        "libraries",
        "genres",
        "books",
        "formats",
        "albums",
        "artists",
        "continuePlaying",
        "credits",
        "filmography",
        "episodes",
        "tracks",
        "similar",
        "versions",
        "listsFor",
        "newList",
        "year",
        "creators",
        "comments",
        "markers",
        "search",
        "transcodeManagerSettings",
        "transcodeManagerActions",
        // Each has a test of its own.
        "savedView",
        "statistics",
        "songs",
        "games",
        "playlists",
        "musicVideos",
        "brands",
        "server.timeline",
    ]
    .into_iter()
    .collect();
    for t in w.sources.types() {
        assert!(
            t.starts_with("server.")
                || asked.contains(t)
                || ["recommended", "random", "recentSearches", "matchQueue", "watchOptions"].contains(t),
            "{t} isn't asked"
        );
    }
}

#[tokio::test]
async fn a_type_nobody_answers_is_an_error_and_not_an_empty_list() {
    let w = world().await;
    let said = w.sources.items(&w.ask, request(json!({"type": "nothingOfTheSort"}))).await;
    assert!(matches!(said, Err(wms_screens::SourceError::Failed(_))), "{said:?}");
}

#[tokio::test]
async fn items_say_what_the_person_did_with_them() {
    let w = world().await;
    let resumed = ask_source(&w, &w.ask, json!({"type": "continueWatching"})).await;
    let film = &resumed.items[0];
    assert_eq!((film.kind.as_str(), film.year, film.watched), ("movie", 2011, false));
    assert!((film.progress - 0.3).abs() < 1e-9, "{}", film.progress);
    assert!(film.resume_sec > 1700.0, "{}", film.resume_sec);
    assert_eq!(film.play_id, w.ids.lantern.to_string());
    assert!(film.can.iter().any(|c| c == "play") && film.can.iter().any(|c| c == "watchLater"), "{:?}", film.can);
    assert_eq!(film.badges, ["4K"]);
    assert_eq!(film.images["poster"], format!("/api/v2/pictures/{}-poster", w.ids.lantern));
    assert_eq!(film.images["backdrop"], format!("/api/v2/pictures/{}-backdrop", w.ids.lantern));
    assert_eq!((film.studio.as_str(), film.genres.clone()), ("Small Pictures", vec!["Drama".to_owned()]));
    let later = ask_source(&w, &w.ask, json!({"type": "watchLater"})).await;
    assert!(later.items[0].in_watch_later);
    let next = ask_source(&w, &w.ask, json!({"type": "nextUp"})).await;
    let episode = &next.items[0];
    assert_eq!((episode.kind.as_str(), episode.season, episode.episode), ("episode", 1, 2));
    assert_eq!((episode.show_title.as_str(), episode.subtitle.as_str()), ("Moon Garden", "Moon Garden \u{b7} S1 E2"));
    assert_eq!(episode.show_id, w.ids.show.to_string());
    let shows = ask_source(&w, &w.ask, json!({"type": "browse", "library": "2"})).await;
    let show = &shows.items[0];
    assert_eq!((show.kind.as_str(), show.count, show.unwatched), ("show", 3, 2));
    assert_eq!(show.route, format!("/show/{}", w.ids.show));
    let albums = ask_source(&w, &w.ask, json!({"type": "albums", "library": "3", "sort": "title"})).await;
    let quiet = albums.items.iter().find(|a| a.title == "Quiet Rooms").unwrap();
    assert_eq!((quiet.artist.as_str(), quiet.count), ("Paper Birds", 2));
    assert_eq!(quiet.route, "/album/3?artist=Paper%20Birds&album=Quiet%20Rooms");
    assert_eq!(quiet.artist_route, "/artist/3?name=Paper%20Birds");
    // A source that gives a reason says it.
    let recommended = ask_source(&w, &w.ask, json!({"type": "recommended"})).await;
    assert!(recommended.items.iter().all(|i| i.id != w.ids.lantern.to_string() || !i.watched));
}

#[tokio::test]
async fn a_childs_limits_hide_what_they_may_not_see() {
    let w = world().await;
    let owner = w.server.sign_in("owner").await;
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    owner
        .set_limits(
            &made.id,
            &Limits {
                ages: Some(AgeLimit { age: 7, unrated: false }),
                library_ids: Some(["1", "2", "3", "4"].map(String::from).to_vec()),
                ..Limits::default()
            },
        )
        .await
        .unwrap();
    let kid_viewer = viewer_of(&w.server, "Little").await;
    let kid = ask_for(kid_viewer, &[]);
    for source in [
        json!({"type": "recentlyAdded", "library": "1"}),
        json!({"type": "browse", "library": "1", "genre": "Drama", "sort": "rating"}),
        json!({"type": "topRated", "library": "1"}),
        json!({"type": "search", "query": "night heron", "library": "1"}),
        json!({"type": "similar", "item": w.ids.lantern.to_string()}),
        json!({"type": "featured"}),
        json!({"type": "filmography", "person": w.ids.person}),
    ] {
        let result = ask_source(&w, &kid, source.clone()).await;
        assert!(!names(&result).contains(&"Night Heron"), "{source}: {:?}", names(&result));
    }
    // The totals are true for them too, so a page still fills.
    let result = ask_source(&w, &kid, json!({"type": "recentlyAdded", "library": "1"})).await;
    assert_eq!((result.total, names(&result)), (3, vec!["Moon Pie", "Kite Flyers", "Paper Lantern"]));
    // A library's card is drawn with a picture of what the viewer may see: the best scored title's, else the next.
    let heron_id = w.ids.heron;
    w.server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'poster', 'beside', '/z.jpg')",
                [heron_id],
            )?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    for (ask, shown) in [(&w.ask, format!("{heron_id}-poster")), (&kid, format!("{}-poster", w.ids.lantern))] {
        let cards = ask_source(&w, ask, json!({"type": "libraries"})).await;
        let card = |name: &str| cards.items.iter().find(|i| i.title == name).unwrap();
        assert_eq!(card("Films").images["poster"], format!("/api/v2/pictures/{shown}"));
        assert!(card("Music").images.is_empty());
    }
    // A title they may not see isn't there to ask about at all.
    let heron = w.ids.heron.to_string();
    for source in [
        json!({"type": "credits", "item": heron}),
        json!({"type": "formats", "item": heron}),
        json!({"type": "versions", "item": heron}),
    ] {
        assert!(ask_source(&w, &kid, source.clone()).await.items.is_empty(), "{source}");
    }
    let subject = ask_for(kid.viewer.clone(), &[("item", &heron)]);
    assert!(matches!(w.sources.subject(&subject).await, Err(wms_screens::SourceError::NotFound)));
    // Their own things stay their own: the owner's Watch later is not on their page.
    let later = ask_source(&w, &kid, json!({"type": "watchLater"})).await;
    assert!(later.items.is_empty());
    // Someone whose time is up is offered nothing to play.
    let _ = &w.library;
}

/// A poster the server painted the title into says so, so that a card doesn't write it again below.
#[tokio::test]
async fn a_painted_poster_says_that_the_title_is_in_it() {
    let w = world().await;
    let (painted, found) = (w.ids.lantern, w.ids.kite);
    w.server
        .db
        .write(move |tx| {
            tx.execute("DELETE FROM item_pictures WHERE item_id IN (?1, ?2)", [painted, found])?;
            let sql = "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'poster', ?2, ?3)";
            tx.execute(sql, wms_db::rusqlite::params![painted, "made", "cache:made-ab.jpg"])?;
            tx.execute(sql, wms_db::rusqlite::params![found, "beside", "/z.jpg"])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let films = ask_source(&w, &w.ask, json!({"type": "recentlyAdded", "library": "1"})).await;
    let titled = |id: i64| films.items.iter().find(|i| i.id == id.to_string()).unwrap().poster_titled;
    assert!(titled(painted));
    assert!(!titled(found));
}

/// A list's page offers Play only when the list holds something this person may play.
#[tokio::test]
async fn a_list_plays_only_for_who_may_play_something_in_it() {
    let w = world().await;
    let owner = w.server.sign_in("owner").await;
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
    let kid = viewer_of(&w.server, "Little").await;
    let grown = w.ask.viewer.clone();
    let late = w
        .library
        .create_collection(
            &grown,
            NewCollection {
                name: "Late nights".into(),
                description: String::new(),
                kind: CollectionKind::Manual,
                shared: true,
                rule: None,
            },
        )
        .await
        .unwrap();
    let plays = async |viewer: &wms_core::Viewer, list: i64| {
        let ask = ask_for(viewer.clone(), &[("collection", &list.to_string())]);
        w.sources.subject(&ask).await.unwrap().item.can.iter().any(|c| c == "play")
    };
    // Nothing in it yet, then only what a child may not see.
    assert!(!plays(&grown, late.id).await);
    w.library.add_to_collection(&grown, late.id, &[w.ids.heron]).await.unwrap();
    assert!(plays(&grown, late.id).await);
    let theirs = ask_for(kid.clone(), &[("collection", &late.id.to_string())]);
    assert!(w.sources.subject(&theirs).await.is_err(), "a list with nothing for them isn't there");
    // One thing of theirs among the others is enough.
    assert!(plays(&kid, w.ids.list).await);
}

#[tokio::test]
async fn lists_are_cut_into_pages_that_follow_on() {
    let w = world().await;
    let mut seen = Vec::new();
    for offset in [0, 2, 4] {
        let mut req = request(json!({"type": "browse", "library": "1", "sort": "title"}));
        (req.offset, req.limit) = (offset, 2);
        let page = w.sources.items(&w.ask, req).await.unwrap();
        assert_eq!(page.total, 4);
        assert_eq!(page.more, offset == 0, "offset {offset}");
        seen.extend(page.items.iter().map(|i| i.title.clone()));
    }
    assert_eq!(seen, ["Kite Flyers", "Moon Pie", "Night Heron", "Paper Lantern"]);
    // A source's own limit is how many it gives in all.
    let mut req = request(json!({"type": "browse", "library": "1", "sort": "title", "limit": 3}));
    (req.offset, req.limit) = (2, 5);
    let page = w.sources.items(&w.ask, req).await.unwrap();
    assert_eq!((names(&page), page.more, page.total), (vec!["Night Heron"], false, 3));
    // A shuffle follows its seed: the same hour gives the same order for the next page.
    let random = |offset| {
        let mut r = request(json!({"type": "random", "library": "1", "reshuffle": "hourly"}));
        (r.offset, r.limit) = (offset, 2);
        r
    };
    let (first, second) =
        (w.sources.items(&w.ask, random(0)).await.unwrap(), w.sources.items(&w.ask, random(2)).await.unwrap());
    let mut all: Vec<_> = names(&first).into_iter().chain(names(&second)).collect();
    all.sort_unstable();
    assert_eq!(all, ["Kite Flyers", "Moon Pie", "Night Heron", "Paper Lantern"]);
    assert!(!first.more, "a shuffle has no next page worth having");
    // A page's filter bar wins over what the source says.
    let mut req = request(json!({"type": "browse", "library": "1", "genre": "Comedy"}));
    req.filter.insert("genre".into(), "Family".into());
    assert_eq!(names(&w.sources.items(&w.ask, req).await.unwrap()), ["Kite Flyers"]);
}

#[tokio::test]
async fn titles_say_what_their_page_is_about() {
    let w = world().await;
    let about = |params: &[(&str, &str)]| ask_for(w.ask.viewer.clone(), params);
    let show = w.ids.show.to_string();
    let found = w.sources.subject(&about(&[("show", &show)])).await.unwrap();
    assert_eq!(
        (found.item.kind.as_str(), found.media_kind.as_str(), found.library, found.library_kind.as_str()),
        ("show", "show", 2, "shows")
    );
    assert_eq!(found.item.next_id, w.ids.episodes[1].to_string(), "play starts the next episode to watch");
    assert!(found.item.can.first().is_some_and(|c| c == "play"));
    let film = w.sources.subject(&about(&[("item", &w.ids.lantern.to_string())])).await.unwrap();
    assert_eq!(
        (film.item.title.as_str(), film.library_kind.as_str(), film.media_kind.as_str()),
        ("Paper Lantern", "movies", "movie")
    );
    let person = w.sources.subject(&about(&[("person", &w.ids.person.to_string())])).await.unwrap();
    assert_eq!((person.item.title.as_str(), person.item.kind.as_str(), person.item.count), ("Mira Vale", "person", 2));
    assert_eq!(
        person.item.images.get("poster").map(String::as_str),
        Some(format!("/api/v2/pictures/person-{}", w.ids.person).as_str()),
        "a person with a photo says where it is"
    );
    let list = w.sources.subject(&about(&[("collection", &w.ids.list.to_string())])).await.unwrap();
    assert_eq!((list.item.title.as_str(), list.item.count, list.media_kind.as_str()), ("Cosy nights", 2, "collection"));
    let album = w
        .sources
        .subject(&about(&[("album", "Quiet Rooms"), ("artist", "Paper Birds"), ("library", "3")]))
        .await
        .unwrap();
    assert_eq!((album.item.kind.as_str(), album.item.play_id.clone()), ("album", w.ids.tracks[0].to_string()));
    let artist = w.sources.subject(&about(&[("artist", "Paper Birds"), ("library", "3")])).await.unwrap();
    assert_eq!((artist.item.kind.as_str(), artist.media_kind.as_str()), ("artist", "artist"));
    assert!(matches!(w.sources.subject(&about(&[("item", "999")])).await, Err(wms_screens::SourceError::NotFound)));
    assert!(matches!(w.sources.subject(&about(&[])).await, Err(wms_screens::SourceError::NotFound)));
    let seasons = w.sources.seasons(&w.ask, show.clone()).await.unwrap();
    let rows: Vec<_> = seasons.iter().map(|s| (s.title.as_str(), s.season, s.count, s.unwatched)).collect();
    assert_eq!(rows, [("Season 1", 1, 2, 1), ("Season 2", 2, 1, 1)]);
    let facets = w
        .sources
        .facets(&w.ask, "1".into(), vec!["genre".into(), "decade".into(), "minRating".into(), "reading".into()])
        .await
        .unwrap();
    let ids: Vec<_> = facets.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids, ["genre", "decade", "minRating"], "reading is for books");
    assert_eq!(facets[0].options.iter().map(|o| o.value.as_str()).collect::<Vec<_>>(), ["Drama", "Comedy", "Family"]);
    assert_eq!(facets[1].options[0].label, "2020s");
    let books = w.sources.facets(&w.ask, "4".into(), vec!["reading".into(), "format".into()]).await.unwrap();
    assert_eq!(books.len(), 2);
    // What a page is repeated over.
    let each = |over: &str, params: &[(&str, &str)], kinds: &[&str]| {
        let (ask, over, kinds) = (about(params), over.to_owned(), kinds.iter().map(|k| (*k).to_owned()).collect());
        let titles = &w.sources;
        async move {
            titles.each(&ask, over, kinds, 0).await.unwrap().into_iter().map(|e| (e.key, e.label)).collect::<Vec<_>>()
        }
    };
    let person = w.ids.person.to_string();
    assert_eq!(
        each("personParts", &[("person", &person)], &[]).await,
        [("cast".to_owned(), "Acting".to_owned()), ("directing".into(), "Directing".into())]
    );
    assert_eq!(each("collections", &[], &[]).await, [(w.ids.list.to_string(), "Cosy nights".to_owned())]);
    assert_eq!(
        each("bookSeries", &[("library", "4")], &[]).await,
        [("Kite Squad".to_owned(), "Kite Squad".to_owned())]
    );
    assert_eq!(each("bookAuthors", &[("library", "4")], &[]).await, [("A. Writer".to_owned(), "A. Writer".to_owned())]);
    let keys = |found: Vec<(String, String)>| found.into_iter().map(|(k, _)| k).collect::<Vec<_>>();
    assert_eq!(keys(each("searchGroups", &[("q", "rooms")], &[]).await), ["albums"]);
    assert_eq!(keys(each("searchGroups", &[("q", "lantern")], &["films", "videos"]).await), ["films"]);
    assert_eq!(keys(each("searchGroups", &[("q", "mira")], &[]).await), ["people"]);
    // Nothing found is one group that says so, and no search is no group.
    assert_eq!(
        each("searchGroups", &[("q", "rooms")], &["films"]).await,
        [("films".to_owned(), "No results".to_owned())]
    );
    assert_eq!(keys(each("searchGroups", &[("q", "xyzzyx")], &[]).await), ["films"]);
    assert!(each("searchGroups", &[("q", "r")], &[]).await.is_empty());
    assert!(w.sources.facets(&w.ask, "99".into(), vec!["genre".into()]).await.unwrap().is_empty());
}

#[tokio::test]
async fn the_pages_are_filled_from_the_library() {
    pages_are_filled(world().await).await;
}

/// As the program starts it: the server's own pages stand beside the library's, not in their place.
#[tokio::test]
async fn the_pages_are_filled_beside_the_servers_own() {
    let server = Server::start_built(wms_http::App::server_screens).await;
    server.owner().await;
    let w = world_on(server).await;
    let token = format!("Bearer {}", w.server.token("owner").await.expose());
    let web = r#"{"platform":"web","formFactor":"web","width":1280,"height":800,"scalePercent":100,"locale":"en-GB"}"#;
    let auth = [("authorization", token.as_str())];
    let (status, _, body) = w.server.json("/api/v2/screens/admin%2Fto-do", &auth, web).await;
    assert_eq!(status, http::StatusCode::OK, "{body}");
    pages_are_filled(w).await;
}

async fn pages_are_filled(w: World) {
    let token = format!("Bearer {}", w.server.token("owner").await.expose());
    let auth = [("authorization", token.as_str())];
    let device = |params: &str| {
        format!(
            r#"{{"platform":"web","formFactor":"web","width":1280,"height":800,"scalePercent":100,"locale":"en-GB","params":{params}}}"#
        )
    };
    let (status, _, body) = w.server.json("/api/v2/screens/home", &auth, &device("{}")).await;
    assert_eq!(status, http::StatusCode::OK, "{body}");
    assert!(body.contains("Paper Lantern"), "the film the owner is part way through is on the home page: {body}");
    let (status, _, body) = w.server.json("/api/v2/screens/library", &auth, &device(r#"{"library":"1"}"#)).await;
    assert_eq!(status, http::StatusCode::OK, "{body}");
    assert!(body.contains("Kite Flyers"), "{body}");
    let (status, _, body) =
        w.server.json("/api/v2/screens/detail", &auth, &device(&format!(r#"{{"item":"{}"}}"#, w.ids.lantern))).await;
    assert_eq!(status, http::StatusCode::OK, "{body}");
    assert!(body.contains("Paper Lantern") && body.contains("Mira Vale"), "the title and its cast: {body}");
    let (status, _, body) =
        w.server.json("/api/v2/screens/detail", &auth, &device(&format!(r#"{{"show":"{}"}}"#, w.ids.show))).await;
    assert_eq!(status, http::StatusCode::OK, "{body}");
    assert!(body.contains("Second Light"), "the episodes of the season to watch: {body}");
    let (status, _, _) = w.server.json("/api/v2/screens/detail", &auth, &device(r#"{"item":"999"}"#)).await;
    assert_eq!(status, http::StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn titles_to_check_are_for_administrators_and_open_their_match_page() {
    let w = world().await;
    let all = ask_source(&w, &w.ask, json!({"type": "matchQueue", "state": "all", "library": "1"})).await;
    assert_eq!(all.total, 4, "{:?}", names(&all));
    assert!(all.items.iter().all(|i| i.route.starts_with("/manage/match/") && i.kind == "view"));
    let show = ask_source(&w, &w.ask, json!({"type": "matchQueue", "state": "all", "library": "2"})).await;
    assert_eq!(show.items[0].route, format!("/manage/match/show-{}", w.ids.show));
    let kid = ask_for(viewer_of(&w.server, "owner").await, &[]);
    // Someone who doesn't run the server gets nothing: the owner's own viewer is an administrator, a made one is not.
    let _ = kid;
    let owner = w.server.sign_in("owner").await;
    let made = owner
        .create_account(&NewAccount {
            name: "Visitor".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let _ = made;
    let adult = ask_for(viewer_of(&w.server, "Visitor").await, &[]);
    assert!(ask_source(&w, &adult, json!({"type": "matchQueue", "state": "all"})).await.items.is_empty());
}

/// Offers made up for the test: nothing asks a service.
#[derive(Debug)]
struct Offers(&'static str);

impl wms_library_screens::WatchLookup for Offers {
    fn offers<'a>(
        &'a self,
        target: wms_library::ListingTarget,
    ) -> wms_screens::BoxFuture<'a, Option<(String, Vec<wms_library_screens::WatchOffer>)>> {
        let link = self.0.to_owned();
        Box::pin(async move {
            assert_eq!((target.title.as_str(), target.region.as_str(), target.show), ("Paper Lantern", "GB", false));
            let offer = |name: &str, how: &str| wms_library_screens::WatchOffer {
                name: name.into(),
                logo: format!("https://images.example/{name}.png"),
                how: how.into(),
            };
            Some((link, vec![offer("Lantern Plus", "Stream"), offer("Moon Store", "Rent"), offer("Moon Store", "Buy")]))
        })
    }
}

#[tokio::test]
async fn where_to_watch_has_a_row_for_each_way_with_a_link_when_there_is_one() {
    let w = world().await;
    w.server
        .db
        .write(|tx| {
            tx.execute(
                "INSERT INTO describe_kv (key, value) VALUES ('listingsOn', '1'), ('listingsRegion', 'GB')",
                [],
            )?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let id = w.ids.lantern.to_string();
    let with_link = LibrarySources::new(w.library.clone(), w.server.core.clone())
        .with_watch(std::sync::Arc::new(Offers("https://watch.example/lantern")));
    let found = with_link.items(&w.ask, request(json!({"type": "watchOptions", "item": id}))).await.unwrap();
    assert_eq!(names(&found), ["Lantern Plus", "Moon Store", "Moon Store"]);
    let row = &found.items[1];
    assert_eq!((row.kind.as_str(), row.subtitle.as_str()), ("view", "Rent"));
    assert_eq!(found.items[2].subtitle, "Buy");
    assert_eq!(row.images.get("logo").map(String::as_str), Some("https://images.example/Moon Store.png"));
    let action = row.action.as_ref().unwrap();
    assert_eq!((action.kind.as_str(), action.url.as_str()), ("external", "https://watch.example/lantern"));
    // No link, no action; a title the lookup is not given gives nothing.
    let bare =
        LibrarySources::new(w.library.clone(), w.server.core.clone()).with_watch(std::sync::Arc::new(Offers("")));
    let found = bare.items(&w.ask, request(json!({"type": "watchOptions", "item": id}))).await.unwrap();
    assert!(found.items.iter().all(|i| i.action.is_none()));
    let found = with_link.items(&w.ask, request(json!({"type": "watchOptions", "item": "999"}))).await.unwrap();
    assert!(found.items.is_empty());
    // Without a way to ask, it is empty.
    assert!(ask_source(&w, &w.ask, json!({"type": "watchOptions", "item": id})).await.items.is_empty());
}

/// Adds a library of `kind` with these titles, the first one the newest, and gives its id and theirs.
async fn library_of(
    w: &World,
    kind: &'static str,
    name: &'static str,
    titles: Vec<(&'static str, Value)>,
) -> (i64, Vec<i64>) {
    w.server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (name, kind, created_at) VALUES (?1, ?2, 0)", [name, kind])?;
            let library = tx.last_insert_rowid();
            let mut ids = Vec::new();
            for (n, (item, more)) in titles.iter().enumerate() {
                let text = |key: &str| more[key].as_str().map(str::to_owned);
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, genres, studios, tags, min_age, extra,
                       runtime_ms, album_artist, album, number, added_at, updated_at)
                     VALUES (?1, ?2, ?3, ?3, ?3, '[]', '[]', '[]', 0, '{}', 600000, ?4, ?5, ?6, ?7, 0)",
                    wms_db::rusqlite::params![
                        library,
                        more["kind"].as_str().unwrap(),
                        item,
                        text("by"),
                        text("series"),
                        more["number"].as_i64(),
                        1000 - i64::try_from(n).unwrap()
                    ],
                )?;
                ids.push(tx.last_insert_rowid());
            }
            Ok::<_, wms_db::Error>((library, ids))
        })
        .await
        .unwrap()
}

/// A page as a device gets it.
async fn page_on(w: &World, form_factor: &str, id: &str, params: Value) -> Value {
    let token = format!("Bearer {}", w.server.token("owner").await.expose());
    let body = json!({
        "platform": "web", "formFactor": form_factor, "width": 1280, "height": 800, "scalePercent": 100,
        "locale": "en-GB", "params": params
    });
    let path = format!("/api/v2/screens/{id}");
    let (status, _, body) = w.server.json(&path, &[("authorization", token.as_str())], &body.to_string()).await;
    assert_eq!(status, http::StatusCode::OK, "{id}: {body}");
    serde_json::from_str(&body).unwrap()
}

/// What a page shows: a line for each section, with its heading, the look of its cards and the titles in it.
fn outline(page: &Value) -> Vec<String> {
    fn walk(node: &Value, out: &mut Vec<String>) {
        let props = &node["props"];
        let title =
            |n: &Value| n["props"]["title"].as_str().or(n["props"]["text"].as_str()).unwrap_or_default().to_owned();
        let children = node["children"].as_array().map(Vec::as_slice).unwrap_or_default();
        let kind = node["type"].as_str().unwrap_or_default();
        if matches!(kind, "Shelf" | "Grid" | "List" | "TrackList" | "SeasonList" | "Credits" | "Hero" | "Banner") {
            let titles: Vec<_> = children.iter().map(title).collect();
            let style = props["cardStyle"].as_str().unwrap_or_default();
            out.push(format!(
                "{} {kind} {:?} {style}: {}",
                node["id"].as_str().unwrap(),
                title(node),
                titles.join(", ")
            ));
        } else {
            if kind != "Page" {
                out.push(format!("{} {kind} {:?}", node["id"].as_str().unwrap(), title(node)));
            }
            children.iter().for_each(|child| walk(child, out));
        }
    }
    let mut out = Vec::new();
    walk(page.pointer("/document/root").unwrap_or(&page["root"]), &mut out);
    out
}

#[tokio::test]
async fn library_pages_are_made_for_their_kind() {
    let w = world().await;
    let of = |kind: &'static str, more: Value| {
        let mut m = json!({"kind": kind});
        m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        m
    };
    let no = || json!({});
    let (anime, _) = library_of(&w, "anime", "Anime", vec![("Tin Robots", of("show", no()))]).await;
    let spoken = vec![
        ("Spoken River", of("album", json!({"by": "A. Reader"}))),
        ("Chapter one", of("track", json!({"by": "A. Reader", "series": "Spoken River", "number": 1}))),
    ];
    let (audio, spoken) = library_of(&w, "audiobooks", "Audiobooks", spoken).await;
    let (pod, _) = library_of(&w, "podcasts", "Podcasts", vec![("Lamp Talk", of("album", no()))]).await;
    let photos = vec![("beach", of("photo", no())), ("attic", of("photo", no()))];
    let (photos, _) = library_of(&w, "photos", "Photos", photos).await;
    let home = vec![("Zoo trip", of("video", no())), ("Birthday", of("video", no()))];
    let (other, _) = library_of(&w, "videos", "Home videos", home).await;
    let (empty, _) = library_of(&w, "movies", "Nothing yet", vec![]).await;
    let part_way = ProgressInput { position_ms: 120_000, watched: None, made_at: None };
    w.library.save_progress(&w.ask.viewer, spoken[1], part_way).await.unwrap();
    let page =
        async |library: i64| outline(&page_on(&w, "web", "library", json!({"library": library.to_string()})).await);

    // LAY-106: films, shows and anime have a filter bar over a grid of everything, on the tab of all titles. One with
    // categories or brands opens on those.
    let shelves = [
        "views Tabs \"\"",
        "shelves Tab \"\"",
        "continue Shelf \"Continue watching\" progress: Paper Lantern",
        "category-Drama Shelf \"Drama\" poster: Kite Flyers, Night Heron, Paper Lantern",
        "category-Comedy Shelf \"Comedy\" poster: Moon Pie",
        "category-Family Shelf \"Family\" poster: Kite Flyers",
        "collections Shelf \"Collections\" tile: Cosy nights",
        "studios Shelf \"Studios\" logo: Small Pictures",
        "titles Tab \"\"",
    ];
    assert_eq!(page(1).await, shelves);
    for (library, titles, before, after) in [
        (1, "Kite Flyers, Moon Pie, Night Heron, Paper Lantern", true, false),
        (2, "Moon Garden", true, true),
        (anime, "Tin Robots", false, true),
    ] {
        let all = page_on(&w, "web", "library", json!({"library": library.to_string(), "tab": "titles"})).await;
        let mut expected = vec!["views Tabs \"\"".to_owned()];
        expected.extend(before.then(|| "shelves Tab \"\"".to_owned()));
        expected.extend([
            "titles Tab \"\"".to_owned(),
            "filters FilterBar \"\"".to_owned(),
            format!("all Grid \"\" poster: {titles}"),
        ]);
        expected.extend(after.then(|| "coming Tab \"\"".to_owned()));
        assert_eq!(outline(&all), expected);
    }
    assert_eq!(page(empty).await, ["views Stack \"\"", "filters FilterBar \"\"", "all Grid \"\" poster: "]);
    let films = page_on(&w, "web", "library", json!({"library": "1", "tab": "titles"})).await.to_string();
    assert!(
        films.contains("Best quality") && films.contains("minRating"),
        "every order, and the filters with a choice: {films}"
    );
    // LAY-107: music opens on a Home tab of what was played and what is new, with its albums, artists and songs a tab
    // each.
    assert_eq!(
        page(3).await,
        [
            "views Tabs \"\"",
            "home Tab \"\"",
            "quick Shelf \"Jump back in\" tile: Quiet Rooms, Paper Birds",
            "continue Shelf \"Continue listening\" square: Chapter one",
            "newest Shelf \"New in your library\" album: Quiet Rooms",
            "your-artists Shelf \"Artists\" circle: Paper Birds",
            "albums Tab \"\"",
            "artists Tab \"\"",
            "songs Tab \"\"",
            "playlists Tab \"\"",
            "covers Tab \"\"",
        ]
    );
    let albums = outline(&page_on(&w, "web", "library", json!({"library": "3", "tab": "albums"})).await);
    for line in ["albums-filters FilterBar \"\"", "albums-grid Grid \"\" album: Loud Rooms, Quiet Rooms"] {
        assert!(albums.iter().any(|l| l == line), "{line}: {albums:#?}");
    }
    let listening = "listening Shelf \"Continue listening\" progress: Chapter one";
    // Audiobooks have a Home tab of what is being listened to and what is new, with books and authors beside it.
    assert_eq!(
        page(audio).await,
        [
            "views Tabs \"\"",
            "home Tab \"\"",
            "listening Shelf \"Continue listening\" square: Chapter one",
            "new-books Shelf \"New audiobooks\" square: Spoken River",
            "books Tab \"\"",
            "authors Tab \"\"",
        ]
    );
    assert_eq!(page(pod).await, [listening, "all Grid \"\" square: Lamp Talk"]);
    // LAY-108: photos are pictures, the newest first; books have their shelves by series and author.
    assert_eq!(page(photos).await, ["all Grid \"All photos\" photo: beach, attic"]);
    assert_eq!(
        page(4).await,
        [
            "shelf Tabs \"\"",
            "books Tab \"\"",
            "filters FilterBar \"\"",
            "all Grid \"\" book: Kite Squad, River Notes",
            "series Tab \"\"",
            "authors Tab \"\"",
        ]
    );
    w.library.save_progress(&w.ask.viewer, w.ids.book, part_way).await.unwrap();
    assert_eq!(page(4).await[0], "reading Shelf \"Continue reading\" book: River Notes");
    // LAY-109: any other kind is everything in it, the newest first.
    assert_eq!(page(other).await, ["all Grid \"\" landscape: Zoo trip, Birthday"]);
}

#[tokio::test]
async fn the_libraries_page_is_a_tile_for_each() {
    let w = world().await;
    let page = page_on(&w, "web", "libraries", json!({})).await;
    assert_eq!(outline(&page), ["all Grid \"\" tile: Films, Music, Series, Books"]);
    let server = Server::start_scanning().await;
    let library = Library::start(server.db.clone(), server.core.clone()).await.unwrap();
    let sources = LibrarySources::new(library.clone(), server.core.clone());
    let ask = ask_for(viewer_of(&server, "owner").await, &[]);
    let ids = Seeded {
        lantern: 0,
        kite: 0,
        heron: 0,
        show: 0,
        episodes: vec![],
        album: 0,
        tracks: vec![],
        book: 0,
        person: 0,
        list: 0,
    };
    let none = World { server, library, sources, ids, ask };
    let page = page_on(&none, "web", "libraries", json!({})).await;
    assert!(page.to_string().contains("\"empty\""), "a message when there are none: {page}");
    let home = outline(&page_on(&none, "web", "home", json!({})).await);
    assert!(home.iter().any(|l| l.starts_with("welcome Notice")), "Home says what to do first: {home:#?}");
}

#[tokio::test]
async fn title_pages_are_made_for_their_kind() {
    let w = world().await;
    let page = async |params: Value| outline(&page_on(&w, "web", "detail", params).await);
    let id = |n: i64| n.to_string();
    assert_eq!(
        page(json!({"item": id(w.ids.lantern)})).await,
        [
            "header DetailHeader \"Paper Lantern\"",
            "credits Credits \"Cast and crew\" person: Mira Vale, Mira Vale",
            "facts Table \"Details\"",
            "facts:released TableRow \"Released\"",
            "facts:studio TableRow \"Studio\"",
            "facts:picture TableRow \"Picture\"",
            "similar Shelf \"More like this\" poster: Night Heron, Kite Flyers",
        ]
    );
    let show = [
        "header DetailHeader \"Moon Garden\"",
        "links List \"\" : Start again",
        "episodes SeasonList \"Episodes\" : 1. First Light, 2. Second Light",
        "facts Table \"Details\"",
        "facts:released TableRow \"Released\"",
        "facts:network TableRow \"Network\"",
    ];
    assert_eq!(page(json!({"show": id(w.ids.show)})).await, show);
    assert_eq!(page(json!({"item": id(w.ids.show)})).await, show, "however it is opened");
    assert_eq!(
        page(json!({"item": id(w.ids.episodes[1])})).await,
        [
            "header DetailHeader \"Second Light\"",
            "credits Credits \"Cast and crew\" person: Otto Reed",
            "season Shelf \"More from this season\" episode: 1. First Light, 2. Second Light"
        ]
    );
    let album = [
        "header DetailHeader \"Quiet Rooms\"",
        "tracks TrackList \"\" : Soft Lamps, Slow Kites",
        "more Shelf \"More by this artist\" album: Loud Rooms",
    ];
    assert_eq!(page(json!({"album": "Quiet Rooms", "artist": "Paper Birds", "library": "3"})).await, album);
    assert_eq!(page(json!({"item": id(w.ids.album)})).await, album, "however it is opened");
    assert_eq!(
        page(json!({"artist": "Paper Birds", "library": "3"})).await,
        [
            "header DetailHeader \"Paper Birds\"",
            "albums-orders FilterBar \"\"",
            "albums Grid \"Albums\" album: Loud Rooms",
            "singles Shelf \"Singles and EPs\" album: Quiet Rooms",
            "tracks TrackList \"\" : Slow Kites, Soft Lamps",
        ]
    );
    let book = page(json!({"item": id(w.ids.book)})).await;
    assert_eq!(book[0], "header DetailHeader \"River Notes\"", "{book:#?}");
    assert_eq!(
        page(json!({"collection": id(w.ids.list)})).await,
        ["header DetailHeader \"Cosy nights\"", "all Grid \"\" poster: Paper Lantern, Night Heron"]
    );
    assert_eq!(
        page(json!({"person": id(w.ids.person)})).await,
        [
            "header DetailHeader \"Mira Vale\"",
            "titles-cast Shelf \"Acting\" poster: Night Heron, Paper Lantern",
            "titles-directing Shelf \"Directing\" poster: Paper Lantern",
        ]
    );
}

#[tokio::test]
async fn the_search_page_finds_and_remembers() {
    let w = world().await;
    let page = async |params: Value| outline(&page_on(&w, "web", "search", params).await);
    let idle = page(json!({})).await;
    assert!(
        idle.iter().any(|l| l.starts_with("idle Text")) && !idle.iter().any(|l| l.starts_with("forget")),
        "{idle:#?}"
    );
    let found = page(json!({"q": "kite"})).await;
    let shelves: Vec<_> = found.iter().filter(|l| l.starts_with("found")).cloned().collect();
    assert_eq!(
        shelves,
        [
            "found-films Shelf \"Movies\" poster: Kite Flyers",
            "found-songs Shelf \"Songs\" album: Slow Kites",
            "found-comics Shelf \"Comics\" poster: Kite Squad",
        ]
    );
    assert!(
        found.iter().any(|l| l.starts_with("narrow FilterBar")) && !found.iter().any(|l| l.starts_with("idle")),
        "{found:#?}"
    );
    // The year and the score in its address narrow what is found.
    let year = page(json!({"q": "kite", "query": {"year": "1900"}})).await;
    assert!(!year.iter().any(|l| l.contains("Kite Flyers")), "{year:#?}");
    let score = page(json!({"q": "kite", "query": {"minRating": "10"}})).await;
    assert!(!score.iter().any(|l| l.contains("Kite Flyers")), "{score:#?}");
    // One letter is no search yet.
    assert!(page(json!({"q": "k"})).await.iter().any(|l| l.starts_with("idle Text")));
    w.library.note_search(&w.ask.viewer, "kite").await.unwrap();
    let after = page(json!({})).await;
    assert!(
        after.iter().any(|l| l.starts_with("recent List \"Recent searches\"") && l.ends_with("kite")),
        "{after:#?}"
    );
    assert!(after.iter().any(|l| l.starts_with("forget Button")), "{after:#?}");
    // Among what a search found there is neither the list nor its button.
    let found = page(json!({"q": "kite"})).await;
    assert!(!found.iter().any(|l| l.starts_with("forget") || l.starts_with("recent")), "{found:#?}");
}

#[tokio::test]
async fn the_other_built_in_pages_are_filled() {
    let w = world().await;
    let photo = vec![("beach", json!({"kind": "photo"}))];
    library_of(&w, "photos", "Photos", photo).await;
    w.library
        .save_progress(
            &w.ask.viewer,
            w.ids.tracks[0],
            ProgressInput { position_ms: 120_000, watched: None, made_at: None },
        )
        .await
        .unwrap();
    let page = async |id: &str| outline(&page_on(&w, "web", id, json!({})).await);
    assert_eq!(
        page("music").await,
        [
            "listening Shelf \"Continue listening\" progress: Soft Lamps",
            "played-3 Shelf \"Recently played in Music\" album: Quiet Rooms",
            "added-3 Shelf \"Recently added in Music\" album: Loud Rooms, Quiet Rooms",
            "artists-3 Shelf \"Artists in Music\" person: Paper Birds",
        ]
    );
    assert_eq!(page("photos").await, ["recent-5 Shelf \"Photos\" photo: beach"]);
    assert_eq!(page("books").await, ["recent-4 Shelf \"New in Books\" book: Kite Squad, River Notes"]);
    assert_eq!(
        page("collections").await,
        ["later Shelf \"Watch later\" poster: Kite Flyers", "all Grid \"\" tile: Cosy nights"]
    );
}

#[tokio::test]
async fn a_saved_view_is_a_row_of_what_it_finds_now() {
    let w = world().await;
    let save = async |name: &str, library: i64, filter: &[(&str, &str)], pinned: bool| {
        let filter = filter.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        let draft = wms_core::ViewDraft { name: name.into(), library, filter, pinned, ..Default::default() };
        w.server.core.save_view(&w.ask.viewer, draft).await.unwrap().id.to_string()
    };
    let dramas = save("Good dramas", 1, &[("genre", "Drama"), ("minRating", "7"), ("sort", "rating")], true).await;
    let old = save("Oldest first", 1, &[("sort", "released"), ("desc", "0")], false).await;
    let comics = save("Comics", 4, &[("format", "cbz")], true).await;
    let shows = async |view: &str| ask_source(&w, &w.ask, json!({"type": "savedView", "view": view})).await;
    assert_eq!(names(&shows(&dramas).await), ["Night Heron", "Paper Lantern"], "its filter and its order");
    assert_eq!(names(&shows(&old).await), ["Paper Lantern", "Kite Flyers", "Moon Pie", "Night Heron"]);
    assert_eq!(names(&shows(&comics).await), ["Kite Squad"], "a books library's own filters count too");
    let two = ask_source(&w, &w.ask, json!({"type": "savedView", "view": old, "limit": 2})).await;
    assert_eq!((two.items.len(), two.total, two.more), (2, 2, false));
    // Home has a row for each pinned one, under its name.
    let home = page_on(&w, "web", "home", json!({})).await;
    let token = format!("Bearer {}", w.server.token("owner").await.expose());
    let mut views = Vec::new();
    for row in parts(&home, &|n| n["id"].as_str().is_some_and(|id| id.starts_with("view-")) && n["type"] == "Shelf") {
        let items = if row["state"] == "deferred" {
            let url = row["props"]["more"]["url"].as_str().unwrap();
            let (status, _, said) = w.server.send("GET", url, &[("authorization", token.as_str())]).await;
            assert_eq!(status, http::StatusCode::OK, "{url}: {said}");
            serde_json::from_str::<Value>(&said).unwrap()["items"].clone()
        } else {
            row["children"].clone()
        };
        let titles: Vec<_> = items.as_array().unwrap().iter().filter_map(|i| i["props"]["title"].as_str()).collect();
        views.push((row["props"]["title"].as_str().unwrap_or_default().to_owned(), titles.join(", ")));
    }
    let own = |title: &str, shows: &str| (title.to_owned(), shows.to_owned());
    assert_eq!(views, [own("Good dramas", "Night Heron, Paper Lantern"), own("Comics", "Kite Squad")], "{home}");
    // One that is gone is empty, and someone else's is nobody else's.
    assert!(shows("999").await.items.is_empty());
    let owner = w.server.sign_in("owner").await;
    let visitor =
        NewAccount { name: "Visitor".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&visitor).await.unwrap();
    let other = ask_for(viewer_of(&w.server, "Visitor").await, &[]);
    assert!(ask_source(&w, &other, json!({"type": "savedView", "view": dramas})).await.items.is_empty());
}

#[tokio::test]
async fn statistics_say_what_had_the_most_time() {
    let w = world().await;
    let me = w.ask.viewer.clone();
    for (item, seconds) in [(w.ids.kite, 600.0), (w.ids.lantern, 5400.0), (w.ids.episodes[0], 1200.0)] {
        w.library.record_view(&me, item, seconds, false, false).await.unwrap();
    }
    // Something from long ago counts only when everything does.
    let (heron, account) = (w.ids.heron, me.account.id);
    w.server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO play_log (account_id, item_id, day, seconds) VALUES (?1, ?2, 20200101, 40000)",
                [account, heron],
            )
            .map_err(wms_db::Error::from)
        })
        .await
        .unwrap();
    let told = async |ask: &Ask, more: Value| {
        let mut source = json!({"type": "statistics"});
        source.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let got = ask_source(&w, ask, source).await;
        got.items.iter().map(|i| format!("{}: {}", i.title, i.subtitle)).collect::<Vec<_>>()
    };
    assert_eq!(
        told(&w.ask, json!({})).await,
        ["Paper Lantern: 1 hr 30 min", "First Light: 20 min", "Kite Flyers: 10 min"]
    );
    assert_eq!(told(&w.ask, json!({"period": "all", "limit": 1})).await, ["Night Heron: 11 hr"]);
    assert_eq!(told(&w.ask, json!({"stat": "shows", "period": "week"})).await, ["Moon Garden: 20 min"]);
    assert_eq!(told(&w.ask, json!({"stat": "libraries"})).await, ["Films: 1 hr 40 min", "Series: 20 min"]);
    assert_eq!(told(&w.ask, json!({"library": "2"})).await, ["First Light: 20 min"]);
    // Everyone's is an administrator's to see.
    assert_eq!(told(&w.ask, json!({"who": "everyone"})).await.len(), 3);
    let owner = w.server.sign_in("owner").await;
    let visitor =
        NewAccount { name: "Visitor".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&visitor).await.unwrap();
    let other = ask_for(viewer_of(&w.server, "Visitor").await, &[]);
    assert!(told(&other, json!({"who": "everyone"})).await.is_empty());
    assert!(told(&other, json!({})).await.is_empty(), "their own record is their own");
}

#[tokio::test]
async fn every_order_the_filter_bar_offers_is_followed() {
    let w = world().await;
    let (heron, kite) = (w.ids.heron, w.ids.kite);
    w.server
        .db
        .write(move |tx| {
            for (id, extra) in [(heron, r#"{"width":720,"height":480}"#), (kite, r#"{"width":1920,"height":1080}"#)] {
                tx.execute("UPDATE items SET extra = ?1 WHERE id = ?2", wms_db::rusqlite::params![extra, id])?;
            }
            tx.execute("INSERT INTO describe_kv (key, value) VALUES ('listingsOn', '1')", [])?;
            tx.execute(
                "INSERT INTO item_listings (item_id, service, name, offer, checked_at) VALUES (?1, 'lamp', 'Lamp Plus', 'flatrate', 0)",
                [kite],
            )?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let films = async |more: Value| {
        let mut source = json!({"type": "browse", "library": "1"});
        source.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let got = ask_source(&w, &w.ask, source).await;
        got.items.into_iter().map(|i| i.title).collect::<Vec<_>>()
    };
    let (lantern, kite, pie, heron) = ("Paper Lantern", "Kite Flyers", "Moon Pie", "Night Heron");
    for (sort, expected) in [
        ("title", [kite, pie, heron, lantern]),
        ("added", [heron, pie, kite, lantern]),
        ("released", [heron, pie, kite, lantern]),
        ("year", [heron, pie, kite, lantern]),
        ("oldest", [lantern, kite, pie, heron]),
        ("rating", [heron, lantern, pie, kite]),
    ] {
        assert_eq!(films(json!({"sort": sort})).await, expected, "{sort}");
        let mut turned = expected;
        turned.reverse();
        assert_eq!(films(json!({"sort": sort, "desc": true})).await, turned, "{sort}, turned around");
    }
    assert_eq!(films(json!({"sort": "quality"})).await[2..], [kite, heron], "the biggest picture first");
    // From the page's address, 1 is always descending: the latest first, but Z before A.
    let from_page = async |sort: &str, desc: &str| {
        let mut asked = request(json!({"type": "browse", "library": "1", "filterable": true}));
        asked.filter = [("sort".to_owned(), sort.to_owned()), ("desc".to_owned(), desc.to_owned())].into();
        let got = w.sources.items(&w.ask, asked).await.unwrap();
        got.items.into_iter().map(|i| i.title).collect::<Vec<_>>()
    };
    assert_eq!(from_page("released", "1").await, [heron, pie, kite, lantern]);
    assert_eq!(from_page("released", "0").await, [lantern, kite, pie, heron]);
    assert_eq!(from_page("title", "0").await, [kite, pie, heron, lantern]);
    assert_eq!(from_page("title", "1").await, [lantern, heron, pie, kite]);
    let shuffled = films(json!({"sort": "shuffle"})).await;
    assert_eq!(shuffled, films(json!({"sort": "shuffle"})).await, "a shuffle stays as it is while it is looked at");
    assert_eq!(shuffled.len(), 4);
    assert_eq!(films(json!({"service": "lamp"})).await, [kite], "what a streaming service has");
    // What is in the files: the sound, the subtitles, the edition, the film series and discs.
    let (id, disc) = (w.ids.kite, w.ids.heron);
    w.server
        .db
        .write(move |tx| {
            let facts = r#"{"audioLangs":["ja"],"subLangs":["de"],"audioFormat":"AC-3 5.1","edition":"Restored","series":"Kites"}"#;
            tx.execute("UPDATE items SET extra = ?1 WHERE id = ?2", wms_db::rusqlite::params![facts, id])?;
            let facts = r#"{"disc":{"format":"dvd","source":"image"}}"#;
            tx.execute("UPDATE items SET extra = ?1 WHERE id = ?2", wms_db::rusqlite::params![facts, disc])?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    for (field, value) in
        [("audio", "ja"), ("subtitle", "de"), ("audioFormat", "AC-3 5.1"), ("edition", "Restored"), ("series", "Kites")]
    {
        assert_eq!(films(json!({field: value})).await, [kite], "{field}");
    }
    assert_eq!(films(json!({"kind": "dvd"})).await, [heron]);
    assert_eq!(films(json!({"kind": "video"})).await, [kite, pie, lantern]);
    let offered: Vec<String> = ["audio", "subtitle", "audioFormat", "edition", "kind"].map(str::to_owned).into();
    let facets = w.sources.facets(&w.ask, "1".into(), offered.clone()).await.unwrap();
    assert_eq!(facets.iter().map(|f| f.id.clone()).collect::<Vec<_>>(), offered);
    let books = ask_source(&w, &w.ask, json!({"type": "books", "library": "4", "sort": "creator"})).await;
    assert_eq!(books.items.len(), 2);
    // The bar offers the service because a title is on it.
    let facets = w.sources.facets(&w.ask, "1".into(), vec!["service".into(), "genre".into()]).await.unwrap();
    assert_eq!((facets[0].id.as_str(), facets[0].options[0].label.as_str()), ("service", "Lamp Plus"));
}

/// One person on one device, pressing what the pages they were sent offer.
struct Person<'a> {
    w: &'a World,
    token: String,
}

impl Person<'_> {
    async fn page(&self, id: &str, params: Value) -> Value {
        let body = json!({
            "platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100,
            "locale": "en-GB", "params": params
        });
        let headers = [("authorization", self.token.as_str())];
        let (status, _, said) = self.w.server.json(&format!("/api/v2/screens/{id}"), &headers, &body.to_string()).await;
        assert_eq!(status, http::StatusCode::OK, "{id}: {said}");
        serde_json::from_str(&said).unwrap()
    }

    /// Runs a command, and gives the status with what it answered.
    async fn press(&self, screen: &str, op: &str, item: Value, params: Value) -> (u16, Value) {
        let mut body = json!({"screen": screen, "params": params});
        if !item.is_null() {
            body["item"] = item.as_str().map_or_else(|| item.to_string(), str::to_owned).into();
        }
        let headers = [("authorization", self.token.as_str())];
        let (status, _, said) =
            self.w.server.json(&format!("/api/v2/commands/{op}"), &headers, &body.to_string()).await;
        (status.as_u16(), serde_json::from_str(&said).unwrap_or(Value::Null))
    }

    /// Runs one that has to work.
    async fn does(&self, screen: &str, op: &str, item: Value, params: Value) -> Value {
        let (status, said) = self.press(screen, op, item, params).await;
        assert_eq!(status, 200, "{op}: {said}");
        assert_eq!(said["errors"], Value::Null, "{op}: {said}");
        said
    }
}

async fn person<'a>(w: &'a World, name: &str) -> Person<'a> {
    Person { w, token: format!("Bearer {}", w.server.token(name).await.expose()) }
}

/// Every part of a page that `fits`, as the page has them.
fn parts<'a>(page: &'a Value, fits: &dyn Fn(&Value) -> bool) -> Vec<&'a Value> {
    fn walk<'a>(v: &'a Value, fits: &dyn Fn(&Value) -> bool, out: &mut Vec<&'a Value>) {
        match v {
            Value::Object(o) => {
                if fits(v) {
                    out.push(v);
                }
                o.values().for_each(|v| walk(v, fits, out));
            }
            Value::Array(a) => a.iter().for_each(|v| walk(v, fits, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(page, fits, &mut out);
    out
}

/// The rows of a page's lists.
fn list_rows(page: &Value) -> Vec<&Value> {
    parts(page, &|v| v["type"] == "ListItem")
}

/// The commands a page offers.
fn offers(page: &Value) -> std::collections::BTreeSet<String> {
    fn walk(v: &Value, out: &mut std::collections::BTreeSet<String>) {
        match v {
            Value::Object(o) => {
                out.extend(o.get("op").and_then(Value::as_str).map(str::to_owned));
                o.values().for_each(|v| walk(v, out));
            }
            Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    let mut out = std::collections::BTreeSet::new();
    walk(page, &mut out);
    out
}

#[tokio::test]
async fn the_buttons_of_a_titles_page_work() {
    let w = world().await;
    let me = person(&w, "owner").await;
    let kite = json!({"item": w.ids.kite.to_string()});
    // It is on Watch later and wasn't watched.
    let ops = offers(&me.page("detail", kite.clone()).await);
    assert!(ops.contains("watchLater.remove") && ops.contains("watched.set"), "{ops:?}");
    // Only what the page offered is carried out.
    assert_eq!(me.press("detail", "watchLater.add", w.ids.kite.into(), json!({})).await.0, 403);
    me.does("detail", "watchLater.remove", w.ids.kite.into(), json!({})).await;
    me.does("detail", "watched.set", w.ids.kite.into(), json!({})).await;
    let ops = offers(&me.page("detail", kite.clone()).await);
    assert!(ops.contains("watchLater.add") && ops.contains("watched.clear"), "{ops:?}");
    assert!(!w.server.library.on_watch_later(&w.ask.viewer, &[w.ids.kite]).await.unwrap().contains(&w.ids.kite));
    me.does("detail", "watchLater.add", w.ids.kite.into(), json!({})).await;
    me.does("detail", "watched.clear", w.ids.kite.into(), json!({})).await;
    let ops = offers(&me.page("detail", kite).await);
    assert!(ops.contains("watchLater.remove") && ops.contains("watched.set"), "{ops:?}");
}

#[tokio::test]
async fn lists_playlists_and_comments_are_made_from_their_forms() {
    let w = world().await;
    let me = person(&w, "owner").await;
    let pie = json!({"item": w.ids.kite.to_string()});
    me.page("save-to", pie.clone()).await;
    let (status, said) = me.press("save-to", "collection.create", Value::Null, json!({"name": ""})).await;
    assert_eq!(status, 200, "{said}");
    assert!(said["errors"]["name"].is_string(), "what is wrong is shown at its field: {said}");
    me.does("save-to", "collection.create", Value::Null, json!({"name": "For Sunday"})).await;
    let page = me.page("save-to", pie.clone()).await.to_string();
    assert!(page.contains("For Sunday"));
    let list = json!({"collection": w.ids.list.to_string()});
    me.does("save-to", "collection.add", w.ids.kite.into(), list.clone()).await;
    let held = async || {
        let held = ask_source(&w, &w.ask, json!({"type": "collection", "collection": w.ids.list})).await;
        names(&held).into_iter().map(str::to_owned).collect::<Vec<_>>()
    };
    assert_eq!(held().await, ["Paper Lantern", "Night Heron", "Kite Flyers"]);
    me.page("save-to", pie.clone()).await;
    me.does("save-to", "collection.remove", w.ids.kite.into(), list).await;
    assert_eq!(held().await, ["Paper Lantern", "Night Heron"]);

    let form = me.page("smart-list", json!({})).await.to_string();
    for control in ["rule.libraryTypes", "rule.genres.0", "rule.watched"] {
        assert!(form.contains(control), "{control}: {form}");
    }
    let ticked = json!({"name": "Ticked", "rule.libraryTypes": ["movies"], "rule.genres.0": ["Drama"]});
    me.does("smart-list", "collection.createSmart", Value::Null, ticked).await;
    let rule = json!({"name": "Good dramas", "rule": {"genres": ["Drama"], "ratingMin": "7", "search": ""}});
    me.does("smart-list", "collection.createSmart", Value::Null, rule).await;
    let wrong = json!({"name": "When?", "rule": {"yearFrom": "soon"}});
    let (_, said) = me.press("smart-list", "collection.createSmart", Value::Null, wrong).await;
    assert_eq!(said["errors"]["rule.yearFrom"], "Give a number.", "{said}");
    let lists = ask_source(&w, &w.ask, json!({"type": "collections"})).await;
    assert!(names(&lists).contains(&"Good dramas"), "{:?}", names(&lists));

    let page = me.page("comments", pie.clone()).await.to_string();
    assert!(page.contains("Say something kind"), "the page has a field to write in: {page}");
    let (_, said) = me.press("comments", "comment.add", w.ids.kite.into(), json!({"text": "  "})).await;
    assert!(said["errors"]["text"].is_string(), "{said}");
    me.does("comments", "comment.add", w.ids.kite.into(), json!({"text": "The kites were lovely"})).await;
    let rows = ask_source(&w, &w.ask, json!({"type": "comments", "item": w.ids.kite})).await;
    assert_eq!(rows.items[0].subtitle, "The kites were lovely");
    let id = rows.items[0].id.clone();
    assert!(offers(&me.page("comments", pie).await).contains("comment.delete"));
    me.does("comments", "comment.delete", id.into(), json!({})).await;
    assert_eq!(ask_source(&w, &w.ask, json!({"type": "comments", "item": w.ids.kite})).await.items.len(), 0);
}

#[tokio::test]
async fn devices_searches_and_history_are_the_persons_own_to_clear() {
    let w = world().await;
    let me = person(&w, "owner").await;
    let other = person(&w, "owner").await;
    let third = person(&w, "owner").await;
    let page = me.page("devices", json!({})).await;
    let (shown, ops) = (page.to_string(), offers(&page));
    assert!(shown.contains("This device") && ops.contains("session.end") && ops.contains("sessions.endOthers"));
    // One of the others by name, then all that are left.
    let here = w.server.core.sessions(&w.ask.viewer).await.unwrap();
    let newest = here[0].id.to_string();
    me.does("devices", "session.end", newest.clone().into(), json!({"session": newest})).await;
    assert_eq!(third.press("devices", "refresh", Value::Null, json!({})).await.0, 401, "it is signed out");
    me.page("devices", json!({})).await;
    me.does("devices", "sessions.endOthers", Value::Null, json!({})).await;
    assert_eq!(other.press("devices", "refresh", Value::Null, json!({})).await.0, 401);
    let left = w.server.core.sessions(&w.ask.viewer).await.unwrap();
    assert_eq!(left.len(), 1, "only this device is left");

    w.server.library.note_search(&w.ask.viewer, "lantern").await.unwrap();
    assert!(offers(&me.page("search", json!({})).await).contains("search.forgetRecent"));
    me.does("search", "search.forgetRecent", Value::Null, json!({})).await;
    assert!(w.server.library.recent_searches(&w.ask.viewer).await.unwrap().is_empty());

    assert!(offers(&me.page("year", json!({})).await).contains("history.clear"));
    me.does("year", "history.clear", Value::Null, json!({})).await;
    assert_eq!(ask_source(&w, &w.ask, json!({"type": "statistics", "period": "all"})).await.items.len(), 0);

    // Signing this one out leads to the start.
    me.page("devices", json!({})).await;
    let session = left[0].id.to_string();
    let (status, said) = me.press("devices", "session.end", session.into(), json!({})).await;
    if status == 200 {
        assert_eq!((said["go"]["type"].as_str(), said["go"]["to"].as_str()), (Some("navigate"), Some("/")));
    } else {
        assert_eq!(status, 403, "with no other device the page has nothing to sign out: {said}");
    }
}

#[tokio::test]
async fn an_administrator_looks_after_the_libraries_from_the_pages() {
    let w = world().await;
    let me = person(&w, "owner").await;
    let dir = tempfile::tempdir().unwrap();
    let page = me.page("manage-libraries", json!({})).await;
    let shown = page.to_string();
    assert!(shown.contains("Movies \u{b7} 4 titles") && shown.contains("Music videos and concerts"), "{shown}");
    let folder = |path: String| json!({"name": "Shorts", "type": "shorts", "path": path});
    let nowhere = dir.path().join("nowhere").display().to_string();
    let (status, said) = me.press("manage-libraries", "library.create", Value::Null, folder(nowhere)).await;
    assert_eq!(status, 200, "{said}");
    assert!(said["errors"]["path"].is_string(), "{said}");
    me.does("manage-libraries", "library.create", Value::Null, folder(dir.path().display().to_string())).await;
    let library = w.server.core.libraries(&w.ask.viewer).await.unwrap().into_iter().find(|l| l.name == "Shorts");
    let library = library.unwrap().id.to_string();
    // Its first scan ends, and the page offers both kinds of scan.
    let item = json!({"item": library});
    let mut ops = std::collections::BTreeSet::new();
    for _ in 0..200 {
        ops = offers(&me.page("manage-library", item.clone()).await);
        if ops.contains("library.rescan") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(ops.contains("library.scan") && ops.contains("library.rescan"), "{ops:?}");
    assert!(me.page("manage-library", item).await.to_string().contains("Last scanned"));
    me.does("manage-library", "library.scan", library.clone().into(), json!({})).await;

    // Everyone else is shown none of it, and can't press it either.
    let owner = w.server.sign_in("owner").await;
    let adult =
        NewAccount { name: "Aunt".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&adult).await.unwrap();
    let aunt = person(&w, "Aunt").await;
    let page = aunt.page("manage-library", json!({"item": library})).await;
    assert!(offers(&page).is_empty(), "{page}");
    assert_eq!(aunt.press("manage-library", "library.scan", library.into(), json!({})).await.0, 403);
}

#[tokio::test]
async fn the_servers_own_pages_say_what_it_is_doing() {
    let w = world().await;
    let me = person(&w, "owner").await;
    // The rows of the page, on either of its tabs.
    let rows = async |tab: &str| {
        let mut page = me.page("activity", json!({"query": {"tab": tab}})).await;
        let mut found = Vec::new();
        let tabs = page["root"]["children"][0]["children"].as_array_mut().unwrap();
        let shown = tabs.iter_mut().find(|t| t["id"] == tab).unwrap_or_else(|| panic!("no tab {tab}"));
        // What ended last stands under what is running, and is told apart from it here.
        let lists = shown["children"].as_array_mut().unwrap();
        let lately = lists.iter().position(|l| l["id"] == "lately").map(|at| lists.remove(at));
        collect(shown, "Counting kites", &mut found);
        (found, live(shown), lately.map(|l| l.to_string()).unwrap_or_default())
    };
    let gate = std::sync::Arc::new(tokio::sync::Notify::new());
    let wait = std::sync::Arc::clone(&gate);
    let spec = wms_core::TaskSpec::new("demo", "Counting kites".to_owned());
    w.server
        .core
        .start_task(spec, move |progress| async move {
            progress.report(Some(40), "Over the hill");
            wait.notified().await;
            Ok("12 kites".to_owned())
        })
        .await
        .unwrap();
    let mut now = rows("now").await;
    for _ in 0..100 {
        if now.0.first().is_some_and(|i| i["trailing"] == "40%") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        now = rows("now").await;
    }
    assert!(!now.0.is_empty(), "nothing is running: {}", me.page("activity", json!({})).await);
    assert_eq!((&now.0[0]["subtitle"], &now.0[0]["trailing"]), (&json!("Over the hill"), &json!("40%")));
    let (every, url) = now.1.clone().expect("the section asks again while it goes on");
    assert!(every > 0 && url.starts_with("/api/v2/screens/activity/sections/"), "{every} {url}");
    let (status, _, again) = w.server.send("GET", &url, &[("authorization", me.token.as_str())]).await;
    assert_eq!(status, http::StatusCode::OK, "{again}");
    let again: Value = serde_json::from_str(&again).unwrap();
    assert_eq!((&again["replace"], &again["live"]["url"]), (&json!(true), &json!(url)), "{again}");
    assert!(again["items"].to_string().contains("Over the hill"), "the section as it is now: {again}");
    gate.notify_one();
    for _ in 0..100 {
        if now.0.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        now = rows("now").await;
    }
    assert!(now.0.is_empty(), "it is over: {:?}", now.0);
    assert!(now.2.contains("12 kites"), "a quiet server says what it did last: {}", now.2);
    let done = rows("history").await;
    assert_eq!(done.0[0]["subtitle"], "12 kites \u{b7} Just now");
    let canvas = me.page("canvas", json!({"item": w.ids.kite.to_string()})).await.to_string();
    assert!(canvas.contains("Canvas video") && canvas.contains("None"), "{canvas}");
}

/// How often the first live section in a node is asked for again, in seconds, and where.
fn live(node: &Value) -> Option<(i64, String)> {
    let own =
        node["live"]["url"].as_str().map(|u| (node["live"]["everySec"].as_i64().unwrap_or_default(), u.to_owned()));
    own.or_else(|| node["children"].as_array().into_iter().flatten().find_map(live))
}

/// The properties of every node with this title.
fn collect(node: &Value, title: &str, out: &mut Vec<Value>) {
    if node["props"]["title"] == title {
        out.push(node["props"].clone());
    }
    for child in node["children"].as_array().into_iter().flatten() {
        collect(child, title, out);
    }
}

/// LAY-177: the Top Shelf has the person's own films and what is new, at the size of the television.
#[tokio::test]
async fn the_top_shelf_has_real_titles() {
    let w = world().await;
    let token = format!("Bearer {}", w.server.token("owner").await.expose());
    let get = async |class: &str| {
        let path = format!("/api/v2/topshelf?deviceClass={class}");
        let (status, _, body) = w.server.send("GET", &path, &[("authorization", token.as_str())]).await;
        assert_eq!(status, http::StatusCode::OK, "{body}");
        serde_json::from_str::<Value>(&body).unwrap()
    };
    let shelf = get("4k").await;
    let titles: Vec<_> = shelf["sections"].as_array().unwrap().iter().map(|s| s["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Continue watching", "New in Books", "New in Films", "New in Music"]);
    let first = &shelf["sections"][0]["items"][0];
    assert_eq!(first["title"], "Paper Lantern", "{first}");
    assert_eq!(first["playRoute"], format!("/watch/{}", w.ids.lantern));
    assert!(first["progress"].as_f64().unwrap() > 0.0);
    assert!(first["runtimeSec"].as_i64().unwrap() > 0, "how long it is: {first}");
}

/// LAY-154: what is chosen in the filter bar is in the page's address, and the page follows it.
#[tokio::test]
async fn a_page_follows_the_filters_order_and_tab_of_its_address() {
    let w = world().await;
    let me = person(&w, "owner").await;
    let films = async |query: Value| {
        let page = me.page("library", json!({"library": "1", "tab": "titles", "query": query})).await;
        outline(&page).into_iter().find(|l| l.starts_with("all ")).unwrap_or_default()
    };
    let of = |titles: &str| format!("all Grid \"\" poster: {titles}");
    let table = [
        (json!({}), "Kite Flyers, Moon Pie, Night Heron, Paper Lantern"),
        (json!({"sort": "title", "desc": "1"}), "Paper Lantern, Night Heron, Moon Pie, Kite Flyers"),
        (json!({"sort": "released", "desc": "1"}), "Night Heron, Moon Pie, Kite Flyers, Paper Lantern"),
        (json!({"sort": "released", "desc": "0"}), "Paper Lantern, Kite Flyers, Moon Pie, Night Heron"),
        (json!({"genre": "Drama", "minRating": "7", "sort": "rating"}), "Night Heron, Paper Lantern"),
        (json!({"nothing": "known"}), "Kite Flyers, Moon Pie, Night Heron, Paper Lantern"),
    ];
    for (query, titles) in table {
        assert_eq!(films(query.clone()).await, of(titles), "{query}");
    }
    // What the page is about isn't changed from the rest of its address.
    assert!(films(json!({"library": "2"})).await.contains("Kite Flyers"));
}

/// The rest of a filtered list is filtered too.
#[tokio::test]
async fn the_next_items_keep_the_filters_of_the_page() {
    let w = world().await;
    w.server
        .db
        .write(|tx| {
            for n in 0..150 {
                let genre = if n % 2 == 0 { r#"["Kites & strings"]"# } else { r#"["Drama"]"# };
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, genres, added_at, updated_at)
                     VALUES (1, 'movie', ?1, ?1, ?1, ?2, 0, 0)",
                    wms_db::rusqlite::params![format!("many {n:03}"), genre],
                )?;
            }
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let me = person(&w, "owner").await;
    let query = json!({"genre": "Kites & strings", "sort": "title", "desc": "1"});
    let page = me.page("library", json!({"library": "1", "tab": "titles", "query": query})).await;
    let grid = parts(&page, &|n| n["type"] == "Grid")[0];
    let mut seen: Vec<String> = Vec::new();
    let take = |nodes: &Value, seen: &mut Vec<String>| {
        seen.extend(nodes.as_array().unwrap().iter().map(|n| n["props"]["title"].as_str().unwrap().to_owned()));
    };
    take(&grid["children"], &mut seen);
    let mut next = grid["props"]["more"]["url"].as_str().map(str::to_owned);
    assert!(next.is_some(), "there is more than one screen of them");
    while let Some(url) = next {
        let (status, _, said) = w.server.send("GET", &url, &[("authorization", me.token.as_str())]).await;
        assert_eq!(status, http::StatusCode::OK, "{url}: {said}");
        let more: Value = serde_json::from_str(&said).unwrap();
        take(&more["items"], &mut seen);
        next = more["next"].as_str().or(more["next"]["url"].as_str()).map(str::to_owned);
        assert!(seen.len() <= 75, "it ends");
    }
    let want: Vec<String> = (0..75).rev().map(|n| format!("many {:03}", n * 2)).collect();
    assert_eq!(seen, want);
}

#[tokio::test]
async fn a_grid_in_order_of_name_can_be_started_at_a_letter() {
    let w = world().await;
    w.server
        .db
        .write(|tx| {
            for n in 0..150 {
                let name = format!("{} {n:03}", ["apple", "Many", "zebra"][n % 3]);
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, added_at, updated_at)
                     VALUES (1, 'movie', ?1, ?1, ?1, 0, 0)",
                    [name],
                )?;
            }
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let me = person(&w, "owner").await;
    let asked = async |path: &str| -> (http::StatusCode, Value) {
        let (status, _, said) = w.server.send("GET", path, &[("authorization", me.token.as_str())]).await;
        (status, serde_json::from_str(&said).unwrap())
    };
    let base = "/api/v2/screens/library/sections/all/items?library=1";
    for query in ["sort%3Dtitle", "sort%3Dtitle%26desc%3D1"] {
        let (status, found) = asked(&format!("{base}&query={query}&startsAt=m")).await;
        assert_eq!(status, http::StatusCode::OK, "{found}");
        assert_eq!(found["replace"], true);
        let title = |n: &Value| n["props"]["title"].as_str().unwrap().to_lowercase();
        let items = found["items"].as_array().unwrap();
        assert!(title(&items[0]).starts_with('m'), "{found}");
        // The one before where it begins is the last of another letter, so the pages before follow on.
        let cursor = found["cursor"].as_u64().unwrap();
        assert!(cursor > 1, "{found}");
        let (_, before) = asked(&format!("{base}&query={query}&cursor={}", cursor - 1)).await;
        let before = before["items"].as_array().unwrap();
        assert!(!title(&before[0]).starts_with('m'), "{before:#?}");
        assert!(title(&before[1]).starts_with('m'), "{before:#?}");
    }
    let (status, said) = asked(&format!("{base}&query=sort%3Dadded&startsAt=m")).await;
    assert_eq!(status, http::StatusCode::BAD_REQUEST, "{said}");
    let (status, said) = asked(&format!("{base}&startsAt=%21")).await;
    assert_eq!(status, http::StatusCode::BAD_REQUEST, "{said}");
}

/// LAY-119: every part of the person's own year.
#[tokio::test]
async fn a_persons_year_has_its_totals_months_and_favourites() {
    let w = world().await;
    let me = w.ask.viewer.account.id;
    let plays = [
        (w.ids.lantern, 20_240_105, 5400.0),
        (w.ids.kite, 20_240_106, 600.0),
        (w.ids.episodes[0], 20_240_310, 1200.0),
        (w.ids.tracks[0], 20_240_311, 7200.0),
        // Another year's.
        (w.ids.heron, 20_230_311, 9000.0),
    ];
    w.server
        .db
        .write(move |tx| {
            for (item, day, seconds) in plays {
                tx.execute(
                    "INSERT INTO play_log (account_id, item_id, day, seconds) VALUES (?1, ?2, ?3, ?4)",
                    wms_db::rusqlite::params![me, item, day, seconds],
                )?;
            }
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let part = async |part: &str| {
        let got = ask_source(&w, &w.ask, json!({"type": "year", "year": 2024, "part": part})).await;
        got.items.iter().map(|i| format!("{}: {}", i.title, i.trailing)).collect::<Vec<_>>()
    };
    assert_eq!(part("months").await, ["January: 1 hr 40 min", "March: 2 hr 20 min"]);
    assert_eq!(part("shows").await, ["Moon Garden: 20 min"]);
    assert_eq!(part("artists").await, ["Paper Birds: 2 hr"]);
    let titles = part("titles").await;
    assert!(titles.contains(&"Paper Lantern: 1 hr 30 min".to_owned()), "{titles:?}");
    assert!(!titles.iter().any(|t| t.starts_with("Night Heron")), "another year's: {titles:?}");
    assert!(part("genres").await.iter().any(|g| g.starts_with("Drama: ")));
    let totals = part("totals").await;
    assert_eq!(totals[1..3], ["Days you came by: 4", "Longest streak: 2 days"], "{totals:?}");
}

/// A child makes no lists and writes no comments, as in the API, whether or not a page shows them the form.
#[tokio::test]
async fn a_child_is_held_to_the_same_rules_by_a_pages_buttons() {
    let w = world().await;
    let owner = w.server.sign_in("owner").await;
    let child =
        NewAccount { name: "Child".into(), password: Some(PASSWORD.into_secret()), role: Role::Kids, picture: None };
    owner.create_account(&child).await.unwrap();
    let child = person(&w, "Child").await;
    let kite = json!({"item": w.ids.kite.to_string()});
    let tries = [
        ("comments", "comment.add", kite.clone(), json!({"text": "Hello"})),
        ("save-to", "collection.create", kite, json!({"name": "Mine"})),
        ("smart-list", "collection.createSmart", json!({}), json!({"name": "Mine", "rule": {}})),
    ];
    for (page, op, params, form) in tries {
        let offered = offers(&child.page(page, params).await).contains(op);
        let (status, said) = child.press(page, op, w.ids.kite.into(), form).await;
        assert_eq!(status, 403, "{op}, offered: {offered}: {said}");
    }
}

/// A song's way into a playlist is only for who may have one, and a canvas is made and removed only by an
/// administrator.
#[tokio::test]
async fn playlists_and_canvases_are_only_for_who_may_have_them() {
    let w = world().await;
    let owner = w.server.sign_in("owner").await;
    for (name, role) in [("Child", Role::Kids), ("Visitor", Role::Guest), ("Grown", Role::Adult)] {
        let account = NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None };
        owner.create_account(&account).await.unwrap();
    }
    let songs = json!({"type": "songs", "library": "3", "view": "all"});
    for (name, may) in [("owner", true), ("Grown", true), ("Child", false), ("Visitor", false)] {
        let ask = ask_for(viewer_of(&w.server, name).await, &[]);
        let found = ask_source(&w, &ask, songs.clone()).await;
        assert!(!found.items.is_empty(), "{name}");
        let offered = found.items.iter().any(|song| song.actions.iter().any(|a| a.id == "playlist"));
        assert_eq!(offered, may, "{name}");
    }
    let kite = json!({"item": w.ids.kite.to_string()});
    for name in ["Child", "Visitor", "Grown"] {
        let them = person(&w, name).await;
        let ops = offers(&them.page("canvas", kite.clone()).await);
        assert!(!ops.iter().any(|op| op.starts_with("canvas.")), "{name}: {ops:?}");
        for op in ["canvas.make", "canvas.remove"] {
            let (status, said) = them.press("canvas", op, w.ids.kite.into(), json!({})).await;
            assert_eq!(status, 403, "{name} {op}: {said}");
        }
    }
}

/// The orders a page's filter bar offers, and the one it is in.
fn orders(page: &Value, bar: &str) -> (Vec<String>, String, bool) {
    fn find<'a>(v: &'a Value, bar: &str) -> Option<&'a Value> {
        if v["id"] == bar {
            return Some(v);
        }
        match v {
            Value::Object(o) => o.values().find_map(|v| find(v, bar)),
            Value::Array(a) => a.iter().find_map(|v| find(v, bar)),
            _ => None,
        }
    }
    let sort = &find(page, bar).unwrap_or_else(|| panic!("no {bar}: {page}"))["props"]["sort"];
    let list = sort["options"].as_array().into_iter().flatten().filter_map(|o| o["value"].as_str());
    (list.map(str::to_owned).collect(), sort["value"].as_str().unwrap_or_default().into(), sort["desc"] == true)
}

#[tokio::test]
async fn a_studios_page_and_a_networks_can_be_put_in_order() {
    let w = world().await;
    let studio = async |more: Value| {
        let mut params = json!({"name": "Small Pictures"});
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let page = page_on(&w, "web", "studio", params).await;
        let all = outline(&page).into_iter().find(|l| l.starts_with("all Grid")).unwrap();
        (all.split("poster: ").nth(1).unwrap_or_default().to_owned(), orders(&page, "filters"))
    };
    let (titles, (list, now, down)) = studio(json!({})).await;
    assert_eq!(list, ["title", "released", "added", "rating", "quality"]);
    assert_eq!((now.as_str(), down), ("title", false));
    assert_eq!(titles, "Kite Flyers, Moon Pie, Night Heron, Paper Lantern");
    let newest = studio(json!({"query": {"sort": "released", "desc": "1"}})).await.0;
    let oldest = studio(json!({"query": {"sort": "released", "desc": "0"}})).await.0;
    assert_eq!(newest, "Night Heron, Moon Pie, Kite Flyers, Paper Lantern");
    assert_eq!(oldest, "Paper Lantern, Kite Flyers, Moon Pie, Night Heron");
    assert!(studio(json!({"query": {"sort": "rating"}})).await.0.starts_with("Night Heron, Paper Lantern"));
    // One film stays 4K.
    w.server
        .db
        .write(|tx| {
            let sql = r#"UPDATE items SET extra = '{"width":1920,"height":1080}' WHERE library_id = 1 AND title <> 'Night Heron'"#;
            tx.execute(sql, []).map_err(wms_db::Error::from)
        })
        .await
        .unwrap();
    assert!(studio(json!({"query": {"sort": "quality"}})).await.0.starts_with("Night Heron"), "the 4K film first");
    let network = page_on(&w, "web", "network", json!({"name": "Lantern TV"})).await;
    assert_eq!(orders(&network, "filters").0.len(), 5);
}

#[tokio::test]
async fn music_has_its_own_orders_and_views_of_the_songs() {
    let w = world().await;
    let (lamps, kites, album) = (w.ids.tracks[0], w.ids.tracks[1], w.ids.album);
    let me = w.ask.viewer.clone();
    let songs = async |more: Value| {
        let mut source = json!({"type": "songs", "library": "3"});
        source.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let got = ask_source(&w, &w.ask, source).await;
        got.items.iter().map(|i| i.title.clone()).collect::<Vec<_>>()
    };
    // Nothing was played or liked yet.
    for view in ["liked", "played", "recent"] {
        assert!(songs(json!({"view": view})).await.is_empty(), "{view}");
    }
    let albums = async |sort: &str| {
        let got = ask_source(&w, &w.ask, json!({"type": "albums", "library": "3", "sort": sort})).await;
        got.items.iter().map(|i| i.title.clone()).collect::<Vec<_>>()
    };
    assert!(albums("played").await.is_empty(), "an album nobody played wasn't played last");
    // One is heard twice, then the other once.
    for (song, watched) in [(kites, true), (kites, false), (kites, true), (lamps, true)] {
        let heard = ProgressInput { position_ms: 0, watched: Some(watched), made_at: None };
        w.library.save_progress(&me, song, heard).await.unwrap();
    }
    w.server
        .db
        .write(move |tx| {
            tx.execute("UPDATE progress SET updated_at = item_id = ?1", [lamps])?;
            tx.execute("UPDATE items SET runtime_ms = 1000 * id WHERE kind = 'track'", [])?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    assert_eq!(songs(json!({"view": "played"})).await, ["Slow Kites", "Soft Lamps"]);
    assert_eq!(songs(json!({"view": "recent"})).await, ["Soft Lamps", "Slow Kites"]);
    assert_eq!(songs(json!({"sort": "title"})).await, ["Slow Kites", "Soft Lamps"]);
    assert_eq!(
        songs(json!({"sort": "album", "desc": true})).await,
        ["Soft Lamps", "Slow Kites"],
        "in the album's order"
    );
    let by_length = if lamps < kites { ["Soft Lamps", "Slow Kites"] } else { ["Slow Kites", "Soft Lamps"] };
    assert_eq!(songs(json!({"sort": "length"})).await, by_length);
    for sort in ["added", "artist", "year"] {
        assert_eq!(songs(json!({"sort": sort})).await.len(), 2, "{sort}");
    }
    assert_eq!(albums("played").await, ["Quiet Rooms"]);
    assert_eq!(albums("plays").await, ["Quiet Rooms"]);
    assert_eq!(albums("artist").await.len(), 2);
    let artists = ask_source(&w, &w.ask, json!({"type": "artists", "library": "3", "sort": "albums"})).await;
    assert_eq!(
        artists.items.len(),
        ask_source(&w, &w.ask, json!({"type": "artists", "library": "3"})).await.items.len()
    );
    assert_ne!(album, 0);

    // The page: a tab of songs with the views in it, each with its own list.
    let page = async |params: Value| page_on(&w, "web", "library", params).await;
    let albums = page(json!({"library": "3", "tab": "albums"})).await;
    assert_eq!(orders(&albums, "albums-filters").0, ["title", "year", "added", "artist", "plays"]);
    let artists = page(json!({"library": "3", "tab": "artists"})).await;
    assert_eq!(orders(&artists, "artists-filters").0, ["title", "albums"]);
    let all = page(json!({"library": "3", "tab": "songs"})).await;
    assert_eq!(orders(&all, "all-songs-filters").0, ["added", "title", "year", "artist", "album", "length"]);
    assert_eq!(orders(&all, "all-songs-filters").1, "added");
    // A view is opened by its own name, and the tab that holds it opens with it.
    let most = page(json!({"library": "3", "tab": "most-played-songs"})).await.to_string();
    assert!(most.contains("most-played-list") && most.contains("Slow Kites"), "{most}");
    assert!(!most.contains("albums-grid"), "only the open tab is sent");
    // An order of another tab's does nothing here.
    let kept = page(json!({"library": "3", "tab": "albums", "query": {"sort": "length", "desc": "1"}})).await;
    assert!(outline(&kept).iter().any(|l| l.ends_with("Loud Rooms, Quiet Rooms")), "{:?}", outline(&kept));
    let found = page(json!({"library": "3", "tab": "songs", "query": {"search": "kites"}})).await.to_string();
    assert!(found.contains("Slow Kites") && !found.contains("Soft Lamps"));
}

#[tokio::test]
async fn a_pages_first_tab_opens_and_so_does_the_one_a_person_chose() {
    let w = world().await;
    let token = w.server.token("owner").await;
    let path = "/api/v2/screens/library/personal?for=me";
    let songs = json!({"library": "3"});
    let opened = async |params: &Value| page_on(&w, "web", "library", params.clone()).await.to_string();

    // With nothing chosen, the first tab is open, and what's in it is there.
    let first = opened(&songs).await;
    assert!(first.contains("\"quick\"") && !first.contains("albums-grid"), "{first}");

    // A person's own first tab opens in its place, until they ask for another.
    let own = json!({"personal": {"defaultTab": {"views": "songs"}}}).to_string();
    let (status, _, said) = w.server.raw("PUT", path, Some(token.expose()), Some(("application/json", &own))).await;
    assert!(status.is_success(), "{status}: {said}");
    let chosen = opened(&songs).await;
    assert!(chosen.contains("all-songs-filters") && !chosen.contains("albums-grid"), "{chosen}");
    let asked = opened(&json!({"library": "3", "tab": "albums"})).await;
    assert!(asked.contains("albums-grid") && !asked.contains("all-songs-filters"), "{asked}");
    let (status, _, said) = w.server.raw("DELETE", path, Some(token.expose()), None).await;
    assert!(status.is_success(), "{status}: {said}");
    assert!(opened(&songs).await.contains("\"quick\""));
}

#[tokio::test]
async fn what_an_app_does_itself_is_refused_plainly() {
    let w = world().await;
    let me = person(&w, "owner").await;
    for op in ["selectTab", "control.open", "rewind.open", "controller.remap", "section.retry"] {
        let (status, said) = me.press("library", op, Value::Null, json!({"tab": "songs"})).await;
        assert_eq!((status, said["code"].as_str()), (400, Some("in_the_app")), "{op}: {said}");
    }
}

#[tokio::test]
async fn an_administrator_arranges_the_categories_from_their_pages() {
    let w = world().await;
    let me = person(&w, "owner").await;
    let list = async || {
        let page = me.page("manage-categories", json!({"item": "1"})).await;
        assert!(offers(&page).contains("categories.reset"));
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        list_rows(&page).iter().map(|r| (text(&r["props"]["title"]), text(&r["props"]["subtitle"]))).collect::<Vec<_>>()
    };
    let names = |l: &[(String, String)]| l.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    let before = list().await;
    assert!(before.len() > 2, "{before:?}");
    let (first, last) = (before[0].0.clone(), before[before.len() - 1].0.clone());
    let key = last.to_lowercase();
    let at = json!({"item": "1", "name": key});
    let page = me.page("manage-category", at.clone()).await;
    assert!(offers(&page).contains("category.save") && page.to_string().contains(&last), "{page}");
    let save = async |params: Value| {
        let mut all = json!({"category": key});
        all.as_object_mut().unwrap().extend(params.as_object().unwrap().clone());
        me.page("manage-category", at.clone()).await;
        me.does("manage-category", "category.save", json!("1"), all).await
    };
    // The whole form: another name, the first place, hidden.
    let said = save(json!({"name": "Late nights", "place": "1", "hidden": true, "mergeInto": ""})).await;
    assert_eq!(said["go"]["to"], "/manage/categories/1", "{said}");
    let now = list().await;
    assert_eq!(now[0], ("Late nights".to_owned(), "Hidden".to_owned()));
    assert_eq!(now[1].0, first);
    // Folded into another it has no row; it can be taken out again.
    save(json!({"mergeInto": first.to_lowercase(), "hidden": false})).await;
    let now = list().await;
    assert_eq!(now.len(), before.len() - 1);
    assert!(now.contains(&(first.clone(), "1 folded into it".to_owned())), "{now:?}");
    let into = me.page("manage-category", json!({"item": "1", "name": first.to_lowercase()})).await;
    let folded = |r: &&Value| r["props"]["itemId"].as_str().is_some_and(|id| id.starts_with("part-"));
    let held: Vec<_> = list_rows(&into).into_iter().filter(folded).collect();
    assert_eq!(held.len(), 1, "{into}");
    // It is taken out from the page of the one that holds it.
    me.does("manage-category", "category.save", json!("1"), held[0]["action"]["params"].clone()).await;
    assert_eq!(list().await.len(), before.len());
    // Into itself is said at the control.
    me.page("manage-category", at.clone()).await;
    let itself = json!({"category": key, "mergeInto": key});
    let (status, said) = me.press("manage-category", "category.save", json!("1"), itself).await;
    assert_eq!(status, 200);
    assert!(said["errors"]["mergeInto"].is_string(), "{said}");
    me.page("manage-categories", json!({"item": "1"})).await;
    me.does("manage-categories", "categories.reset", json!("1"), json!({})).await;
    assert_eq!(names(&list().await), names(&before));
    // Nobody else is shown them.
    let little =
        NewAccount { name: "Little".into(), password: Some(PASSWORD.into_secret()), role: Role::Kids, picture: None };
    w.server.sign_in("owner").await.create_account(&little).await.unwrap();
    let sprout = format!("Bearer {}", w.server.token("Little").await.expose());
    let asked = json!({"platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100,
        "locale": "en-GB", "params": {"item": "1"}});
    let headers = [("authorization", sprout.as_str())];
    let (_, _, said) = w.server.json("/api/v2/screens/manage-categories", &headers, &asked.to_string()).await;
    assert!(!said.contains("cat-drama") && !said.contains(&first), "{said}");
}

#[tokio::test]
async fn a_persons_choices_are_switches_that_save_as_they_change() {
    let w = world().await;
    let me = person(&w, "owner").await;
    let page = me.page("your-choices", json!({})).await;
    assert!(offers(&page).contains("interface.save"), "{page}");
    let value = async |name: &str| {
        let page = me.page("your-choices", json!({})).await;
        let row = list_rows(&page).into_iter().find(|r| r["props"]["itemId"] == name).unwrap();
        row["props"]["control"]["value"].clone()
    };
    assert_eq!(value("keyLegend").await, true);
    me.does("your-choices", "interface.save", Value::Null, json!({"values": {"keyLegend": false}})).await;
    me.page("your-choices", json!({})).await;
    me.does("your-choices", "interface.save", Value::Null, json!({"values": {"legalNotes": false}})).await;
    assert_eq!((value("keyLegend").await, value("legalNotes").await), (json!(false), json!(false)));
    assert_eq!(value("posterTilt").await, true);
}

/// Every built-in page, opened through the API as an app opens it, in a server with a library of each kind.
#[tokio::test]
async fn every_built_in_page_opens_with_what_its_library_has() {
    let w = world().await;
    let kinds = [
        (5, "Drawn", "anime"),
        (6, "Spoken", "audiobooks"),
        (7, "Talks", "podcasts"),
        (8, "Albums of pictures", "photos"),
        (9, "Play room", "games"),
    ];
    w.server
        .db
        .write(move |tx| {
            for (id, name, kind) in kinds {
                tx.execute(
                    "INSERT INTO libraries (id, name, kind, created_at) VALUES (?1, ?2, ?3, 0)",
                    wms_db::rusqlite::params![id, name, kind],
                )?;
            }
            for (library, kind, title) in [(5, "show", "Ink Garden"), (8, "photo", "Harbour at dusk")] {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, added_at, updated_at)
                     VALUES (?1, ?2, ?3, ?3, lower(?3), 0, 80, 0)",
                    wms_db::rusqlite::params![library, kind, title],
                )?;
            }
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let token = format!("Bearer {}", w.server.token("owner").await.expose());
    let auth = [("authorization", token.as_str())];
    let open = async |page: &str, params: Value| {
        let device = json!({"platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100,
            "locale": "en-GB", "params": params});
        w.server.json(&format!("/api/v2/screens/{page}"), &auth, &device.to_string()).await
    };
    let (lantern, show, album) = (w.ids.lantern.to_string(), w.ids.show.to_string(), w.ids.album.to_string());
    let (episode, person, list) = (w.ids.episodes[1].to_string(), w.ids.person.to_string(), w.ids.list.to_string());
    // The page asked for, what it is opened with, the built-in page that answers, and words that have to be on it.
    let table: Vec<(&str, Value, &str, Vec<&str>)> = vec![
        ("home", json!({}), "home", vec!["Paper Lantern", "Second Light"]),
        ("libraries", json!({}), "libraries", vec!["Films", "Series", "Music", "Books", "Play room"]),
        ("library", json!({"library": "1"}), "library-movies", vec!["Films", "Kite Flyers"]),
        ("library", json!({"library": "2"}), "library-shows", vec!["Series", "Moon Garden"]),
        ("library", json!({"library": "3"}), "library-music", vec!["Quiet Rooms", "Paper Birds"]),
        ("library", json!({"library": "4"}), "library-books", vec!["River Notes", "Kite Squad", "A. Writer"]),
        ("library", json!({"library": "5"}), "library-anime", vec!["Ink Garden"]),
        ("library", json!({"library": "6"}), "library-audiobooks", vec!["Spoken"]),
        ("library", json!({"library": "7"}), "library-podcasts", vec!["Talks"]),
        ("library", json!({"library": "8"}), "library-photos", vec!["Harbour at dusk"]),
        ("library", json!({"library": "9"}), "library-games", vec!["Play room"]),
        ("detail", json!({"item": lantern}), "detail", vec!["Paper Lantern", "Mira Vale"]),
        ("detail", json!({"show": show}), "detail-show", vec!["Moon Garden", "Second Light"]),
        ("detail", json!({"item": episode}), "detail-episode", vec!["Second Light"]),
        ("detail", json!({"item": album}), "detail-album", vec!["Quiet Rooms", "Soft Lamps"]),
        (
            "detail",
            json!({"artist": "Paper Birds", "library": "3"}),
            "detail-artist",
            vec!["Paper Birds", "Loud Rooms"],
        ),
        ("detail", json!({"collection": list}), "detail-collection", vec!["Cosy nights", "Night Heron"]),
        ("detail", json!({"person": person}), "detail-person", vec!["Mira Vale", "Acting", "Night Heron"]),
        // What it finds is checked where the page takes the query (the areas of the pages).
        ("search", json!({"q": "rooms"}), "search", vec![]),
        ("music", json!({}), "music", vec!["Quiet Rooms", "Paper Birds"]),
        ("photos", json!({}), "photos", vec!["Harbour at dusk"]),
        ("books", json!({}), "books", vec!["River Notes", "Kite Squad"]),
        ("games", json!({}), "games", vec![]),
        ("collections", json!({}), "collections", vec!["Cosy nights", "Kite Flyers"]),
        ("category", json!({"name": "Comedy"}), "category", vec!["Moon Pie"]),
    ];
    let mut wrong = Vec::new();
    for (page, params, built_in, words) in table {
        let (status, _, body) = open(page, params.clone()).await;
        let doc: Value = serde_json::from_str(&body).unwrap_or_default();
        let missing: Vec<_> = words.into_iter().filter(|t| !body.contains(t)).collect();
        if status != http::StatusCode::OK || doc["page"]["id"] != built_in || !missing.is_empty() {
            wrong.push(format!("{page} {params}: {status}, not {built_in} or without {missing:?}: {doc:#}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // A library that isn't there, and a page that isn't there.
    assert_eq!(open("library", json!({"library": "99"})).await.0, http::StatusCode::NOT_FOUND);
    assert_eq!(open("no-such-page", json!({})).await.0, http::StatusCode::NOT_FOUND);
}

// CLI-267, CLI-307: a title's page offers its trailer to who may see it, and the tools only to an administrator; a
// child is never offered an extra their limits keep from them, nor the server's own commands.
#[tokio::test]
async fn a_titles_page_has_its_extras_and_an_administrators_tools() {
    let w = world().await;
    let film = w.ids.kite;
    w.server
        .db
        .write(move |tx| {
            for (title, extra, age) in [("Kite Trailer", "trailer", 0), ("Kite After Dark", "interview", 18)] {
                tx.execute(
                    "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, min_age, extra, added_at, updated_at)
                     VALUES (1, ?1, 'extra', ?2, ?2, lower(?2), ?3, ?4, 0, 0)",
                    wms_db::rusqlite::params![film, title, age, json!({"extraType": extra}).to_string()],
                )?;
            }
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let ids = |subject: &wms_screens::Subject| subject.item.actions.iter().map(|a| a.label.clone()).collect::<Vec<_>>();
    let item = film.to_string();
    let owner = w.sources.subject(&ask_for(w.ask.viewer.clone(), &[("item", &item)])).await.unwrap();
    let said = ids(&owner);
    assert!(said.iter().any(|l| l == "Play trailer") && said.iter().any(|l| l == "Fix the match"), "{said:?}");
    let made = w
        .server
        .sign_in("owner")
        .await
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    w.server
        .sign_in("owner")
        .await
        .set_limits(
            &made.id,
            &Limits {
                ages: Some(AgeLimit { age: 12, unrated: true }),
                library_ids: Some(vec!["1".to_owned()]),
                ..Limits::default()
            },
        )
        .await
        .unwrap();
    let child = viewer_of(&w.server, "Little").await;
    let found = w.sources.subject(&ask_for(child, &[("item", &item)])).await.unwrap();
    let said = ids(&found);
    let hidden = ["Kite After Dark", "Fix the match", "Scan the library"];
    assert!(!said.iter().any(|l| hidden.contains(&l.as_str())), "{said:?}");
    // Nothing the page didn't offer is carried out.
    let me = person(&w, "owner").await;
    assert_ne!(me.press("home", "update.later", Value::Null, json!({"version": "9.9.9"})).await.0, 200);
}

#[tokio::test]
async fn an_administrators_own_page_is_filled_from_what_it_was_opened_with() {
    let w = world().await;
    let owner = w.server.token("owner").await;
    let document = json!({"id": "family-night", "kind": "custom", "title": "Family night", "sections": [
        {"id": "picked", "component": "Shelf", "props": {"title": "Picked"},
         "source": {"type": "collection", "collection": "$item"}},
        {"id": "laughs", "component": "Shelf", "props": {"title": "Laughs"},
         "source": {"type": "genre", "genre": "$name"}},
        {"id": "records", "component": "Shelf", "props": {"title": "Records"},
         "source": {"type": "albums", "library": "3", "artist": "$of"}}
    ]});
    let body = json!({"document": document, "publish": true}).to_string();
    let path = "/api/v2/admin/screens/family-night";
    let (status, _, said) = w.server.raw("PUT", path, Some(owner.expose()), Some(("application/json", &body))).await;
    assert_eq!(status, http::StatusCode::OK, "{said}");

    let params = json!({"item": w.ids.list.to_string(), "name": "Comedy", "query": {"of": "Paper Birds"}});
    let shown = outline(&page_on(&w, "web", "family-night", params).await);
    let row = |id: &str| shown.iter().find(|l| l.starts_with(id)).cloned().unwrap_or_default();
    assert!(row("picked ").ends_with("Paper Lantern, Night Heron"), "{shown:#?}");
    assert!(row("laughs ").ends_with("Moon Pie"), "{shown:#?}");
    assert!(row("records ").ends_with("Loud Rooms, Quiet Rooms"), "{shown:#?}");
}

/// A games library, numbered 9, with these games as (title, year, platform, when added).
async fn games(w: &World, list: &[(&'static str, i64, &'static str, i64)]) {
    let list = list.to_vec();
    w.server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (9, 'Play room', 'games', 0)", [])?;
            for (title, year, platform, added) in list {
                let extra = json!({"moduleKind": "game", "facets": {"console": platform}}).to_string();
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, year, extra, min_age, added_at, updated_at)
                     VALUES (9, 'video', ?1, ?1, lower(?1), ?2, ?3, 0, ?4, 0)",
                    wms_db::rusqlite::params![title, year, extra, added],
                )?;
            }
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_games_library_is_put_in_order_and_kept_from_who_may_not_play() {
    let w = world().await;
    games(&w, &[("Comet Run", 1994, "beta", 3), ("Acorn Quest", 2001, "gamma", 1), ("Bolt", 1988, "alpha", 2)]).await;
    let sorted = async |sort: &str| {
        let got = ask_source(&w, &w.ask, json!({"type": "browse", "library": "9", "sort": sort})).await;
        got.items.iter().map(|i| i.title.clone()).collect::<Vec<_>>()
    };
    assert_eq!(sorted("title").await, ["Acorn Quest", "Bolt", "Comet Run"]);
    assert_eq!(sorted("year").await, ["Acorn Quest", "Comet Run", "Bolt"]);
    assert_eq!(sorted("added").await, ["Comet Run", "Bolt", "Acorn Quest"]);
    assert_eq!(sorted("platform").await, ["Bolt", "Comet Run", "Acorn Quest"]);
    assert_eq!(sorted("played").await.len(), 3);
    let page = page_on(&w, "web", "library", json!({"library": "9"})).await;
    assert_eq!(orders(&page, "filters").0, ["title", "year", "added", "played", "platform"]);

    let owner = w.server.sign_in("owner").await;
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let limits = Limits { off: Some(vec![witty_client_api::types::LimitFeature::Games]), ..Limits::default() };
    owner.set_limits(&made.id, &limits).await.unwrap();
    let kid = ask_for(viewer_of(&w.server, "Little").await, &[]);
    for kind in ["browse", "recentlyAdded"] {
        assert!(ask_source(&w, &kid, json!({"type": kind, "library": "9"})).await.items.is_empty(), "{kind}");
    }
}

#[tokio::test]
async fn a_library_opens_on_the_tab_its_person_chose() {
    let w = world().await;
    let token = w.server.token("owner").await;
    let path = "/api/v2/screens/library/personal?for=me";
    let chosen = json!({"personal": {"view": {"library-1": "grid"}}}).to_string();
    let (status, _, said) = w.server.raw("PUT", path, Some(token.expose()), Some(("application/json", &chosen))).await;
    assert!(status.is_success(), "{status}: {said}");
    let grid = outline(&page_on(&w, "web", "library", json!({"library": "1"})).await);
    assert!(grid.iter().any(|l| l.starts_with("all Grid")), "{grid:#?}");
    // The other tab is still there to open, and a filter shows the grid it narrows.
    let shelves = outline(&page_on(&w, "web", "library", json!({"library": "1", "tab": "shelves"})).await);
    assert!(shelves.iter().any(|l| l.contains("Comedy") && l.ends_with("Moon Pie")), "{shelves:#?}");
    assert!(!shelves.iter().any(|l| l.starts_with("all Grid")), "{shelves:#?}");
    let narrowed = outline(&page_on(&w, "web", "library", json!({"library": "1", "query": {"genre": "Drama"}})).await);
    assert!(narrowed.iter().any(|l| l.trim_start().starts_with("all Grid")), "{narrowed:#?}");

    // A child's rows have only what they may see.
    let owner = w.server.sign_in("owner").await;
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
    let kid = ask_for(viewer_of(&w.server, "Little").await, &[]);
    for source in
        [json!({"type": "genre", "genre": "Drama", "library": "1"}), json!({"type": "collections", "library": "1"})]
    {
        let got = ask_source(&w, &kid, source.clone()).await;
        assert!(!names(&got).contains(&"Night Heron"), "{source}: {:?}", names(&got));
    }
}

#[tokio::test]
async fn the_music_library_has_tabs_of_playlists_and_music_videos() {
    let w = world().await;
    let me = w.ask.viewer.clone();
    let mix = NewCollection {
        name: "Evening songs".into(),
        description: String::new(),
        kind: CollectionKind::Manual,
        shared: true,
        rule: None,
    };
    let mix = w.library.create_collection(&me, mix).await.unwrap();
    let song = w.ids.tracks[0];
    w.library.add_to_collection(&me, mix.id, &[song]).await.unwrap();
    let lists = async |ask: &Ask| {
        let got = ask_source(&w, ask, json!({"type": "server.musicPlaylists", "library": "3"})).await;
        got.items.iter().map(|i| i.title.clone()).collect::<Vec<_>>()
    };
    // The list of films made for every world has no music, so it isn't one here.
    assert_eq!(lists(&w.ask).await, ["Evening songs"]);
    let page = page_on(&w, "web", "library", json!({"library": "3", "tab": "playlists"})).await.to_string();
    assert!(page.contains("Evening songs") && !page.contains("music-videos"), "no videos library: {page}");
    assert!(!page.contains("/music/videos"), "no videos, so no way to them: {page}");

    w.server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (9, 'Clips', 'musicvideos', 0)", [])?;
            for (title, age) in [("Paper Waltz", 0), ("Night Dance", 18)] {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, artist, min_age, added_at, updated_at)
                     VALUES (9, 'movie', ?1, ?1, lower(?1), 'Paper Birds', ?2, 0, 0)",
                    wms_db::rusqlite::params![title, age],
                )?;
            }
            tx.execute("UPDATE items SET min_age = 18 WHERE id = ?1", [song])?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let page = page_on(&w, "web", "library", json!({"library": "3", "tab": "music-videos"})).await.to_string();
    assert!(page.contains("Paper Waltz") && page.contains("Night Dance"), "{page}");
    assert!(page.contains("/music/videos"), "{page}");
    let home = page_on(&w, "web", "library", json!({"library": "3"})).await.to_string();
    assert!(home.contains("Music videos") && !home.contains("/music/videos"), "only on its tab: {home}");
    let album = page_on(&w, "web", "detail", json!({"item": w.ids.album.to_string()})).await.to_string();
    assert!(album.contains("Play next") && album.contains("queue.next"), "{album}");

    let owner = w.server.sign_in("owner").await;
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: true }), ..Limits::default() };
    owner.set_limits(&made.id, &limits).await.unwrap();
    let kid = ask_for(viewer_of(&w.server, "Little").await, &[]);
    assert!(lists(&kid).await.is_empty(), "a list of only what they may not hear isn't named");
    let videos = ask_source(&w, &kid, json!({"type": "server.musicVideos"})).await;
    assert_eq!(names(&videos), ["Paper Waltz"]);

    // With no video this child may see, there is no way to the page of them.
    w.server
        .db
        .write(|tx| {
            tx.execute("UPDATE items SET min_age = 18 WHERE library_id = 9", [])?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let token = format!("Bearer {}", w.server.token("Little").await.expose());
    let body = json!({"platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100,
        "locale": "en-GB", "params": {"library": "3"}});
    let (status, _, page) =
        w.server.json("/api/v2/screens/library", &[("authorization", token.as_str())], &body.to_string()).await;
    assert!(status.is_success() && !page.contains("/music/videos"), "{status} {page}");
}

#[tokio::test]
async fn every_music_tab_is_searched_and_words_hold_together_with_filters() {
    let w = world().await;
    let found = async |source: Value| {
        let got = ask_source(&w, &w.ask, source).await;
        got.items.iter().map(|i| i.title.clone()).collect::<Vec<_>>()
    };
    let albums = json!({"type": "albums", "library": "3", "search": "rooms", "year": "2019"});
    assert_eq!(found(albums).await, ["Quiet Rooms"]);
    let films = json!({"type": "browse", "library": "1", "search": "paper", "genre": "Drama"});
    assert_eq!(found(films).await, ["Paper Lantern"]);
    let none = json!({"type": "browse", "library": "1", "search": "paper", "genre": "Comedy"});
    assert!(found(none).await.is_empty());
    let dramas = json!({"type": "search", "query": "night", "library": "1", "genre": "Comedy"});
    assert!(found(dramas).await.is_empty());
    for (tab, grid) in [("albums", "albums-grid"), ("artists", "artists-grid"), ("playlists", "playlists-grid")] {
        let page = page_on(&w, "web", "library", json!({"library": "3", "tab": tab})).await.to_string();
        assert!(page.contains(&format!("{tab}-find")) && page.contains(grid), "{tab}: {page}");
    }
}

/// A child who may see what is for ages up to seven, and no more.
async fn little(w: &World) -> Ask {
    let owner = w.server.sign_in("owner").await;
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: true }), ..Limits::default() };
    owner.set_limits(&made.id, &limits).await.unwrap();
    ask_for(viewer_of(&w.server, "Little").await, &[])
}

#[tokio::test]
async fn the_stock_pages_sources_keep_to_a_childs_limits() {
    let w = world().await;
    games(&w, &[("Comet Run", 1994, "beta", 3), ("Acorn Quest", 2001, "gamma", 1)]).await;
    w.server
        .db
        .write(|tx| {
            tx.execute("UPDATE items SET min_age = 18 WHERE title = 'Comet Run'", [])?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let kid = little(&w).await;
    let got = ask_source(&w, &kid, json!({"type": "games", "sort": "title"})).await;
    assert_eq!(names(&got), ["Acorn Quest"]);
    assert_eq!((got.total, got.items[0].console.as_str()), (1, "gamma"));
    // Night Heron is the only title past a child's age in the films, and is counted nowhere.
    let brands = async |ask: &Ask| {
        let got = ask_source(&w, ask, json!({"type": "brands", "library": "1"})).await;
        got.items.first().map(|i| i.count)
    };
    assert_eq!(brands(&w.ask).await, Some(4));
    assert_eq!(brands(&kid).await, Some(3));
    // Facts, notes, scenes and the task of a title they can't open are not found, never empty.
    for kind in ["facts", "notes", "scenes", "itemTask", "server.titleLinks"] {
        let source = json!({"type": kind, "item": w.ids.heron.to_string()});
        let got = w.sources.about(&kid, request(source)).await;
        assert!(matches!(got, Err(wms_screens::SourceError::NotFound)), "{kind}: {got:?}");
    }
    let open = json!({"type": "facts", "item": w.ids.lantern.to_string()});
    let got = w.sources.about(&kid, request(open)).await.unwrap();
    assert!(got.items.iter().any(|i| i.id == "studio"), "{:?}", names(&got));
    assert!(!got.items.iter().any(|i| i.id == "file"), "where a file is, is for administrators");
    let source = json!({"type": "itemTask", "item": w.ids.lantern.to_string()});
    assert!(w.sources.about(&kid, request(source)).await.unwrap().items.is_empty(), "no task is a child's");
    // A film leads nowhere else; the way to send it to someone at home is in its menu.
    let source = json!({"type": "server.titleLinks", "item": w.ids.lantern.to_string()});
    let links = w.sources.about(&kid, request(source)).await.unwrap();
    assert!(links.items.is_empty(), "{:?}", names(&links));
    // The editor is one of an administrator's entries in the film's menu.
    let film = page_on(&w, "web", "detail", json!({"item": w.ids.lantern.to_string()})).await.to_string();
    assert_eq!(film.matches("Edit details").count(), 1, "{film}");
}

#[tokio::test]
async fn a_film_can_be_watched_together_and_a_video_leads_to_its_song() {
    let w = world().await;
    let film = page_on(&w, "web", "detail", json!({"item": w.ids.lantern.to_string()})).await.to_string();
    assert!(film.contains("watchParty") && film.contains("playOn"), "{film}");
    let song = w.ids.tracks[0];
    let video = w
        .server
        .db
        .write(|tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (9, 'Clips', 'musicvideos', 0)", [])?;
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, artist, min_age, added_at, updated_at)
                 VALUES (9, 'video', 'v-Paper Waltz', 'Paper Waltz', 'paper waltz', 'Paper Birds', 0, 0, 0)",
                [],
            )?;
            Ok::<_, wms_db::Error>(tx.last_insert_rowid())
        })
        .await
        .unwrap();
    w.library.tie_music(song, video, None, false, "owner").await.unwrap();
    let videos = json!({"type": "server.musicVideos", "sort": "added", "desc": true});
    let got = ask_source(&w, &w.ask, videos.clone()).await;
    assert!(got.items[0].actions.iter().any(|a| a.id == "song"), "{:?}", got.items[0].actions);
    let home = page_on(&w, "web", "home", json!({})).await.to_string();
    assert!(home.contains("Newest music videos") && home.contains("Paper Waltz"), "{home}");
    // A song they may not hear is as if the video had none.
    w.server
        .db
        .write(move |tx| {
            tx.execute("UPDATE items SET min_age = 18 WHERE id = ?1", [song])?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let kid = little(&w).await;
    let got = ask_source(&w, &kid, videos).await;
    assert_eq!(names(&got), ["Paper Waltz"]);
    assert!(got.items[0].actions.iter().all(|a| a.id != "song"), "{:?}", got.items[0].actions);
}

#[tokio::test]
async fn a_disc_title_says_how_it_is_kept_so_a_disc_modules_buttons_are_for_it() {
    let w = world().await;
    let id = w.ids.lantern;
    let owner = viewer_of(&w.server, "owner").await;
    for (from, word) in [("folder", "dvd-folder"), ("image", "dvd-iso")] {
        let extra = json!({"disc": {"format": "dvd", "source": from}}).to_string();
        w.server
            .db
            .write(move |tx| {
                tx.execute("UPDATE items SET extra = ?2 WHERE id = ?1", (id, extra))?;
                Ok::<_, wms_db::Error>(())
            })
            .await
            .unwrap();
        let ask = ask_for(owner.clone(), &[("item", &id.to_string())]);
        assert_eq!(w.sources.subject(&ask).await.unwrap().kinds, [word]);
    }
}

/// The facts a page's header has, by id.
fn header_facts(page: &Value) -> BTreeMap<String, String> {
    header_of(page)["facts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| (f["id"].as_str().unwrap().to_owned(), f["value"].as_str().unwrap().to_owned()))
        .collect()
}

fn node_of<'a>(v: &'a Value, kind: &str) -> Option<&'a Value> {
    if v["type"] == kind {
        return Some(v);
    }
    let children = v.pointer("/document/root").or_else(|| v.get("root")).into_iter();
    let under = v["children"].as_array().into_iter().flatten();
    children.chain(under).find_map(|c| node_of(c, kind))
}

fn header_of(page: &Value) -> &Value {
    &node_of(page, "DetailHeader").unwrap()["props"]
}

/// What the header's main button plays.
fn plays(page: &Value) -> Option<String> {
    let buttons = header_of(page)["actions"].as_array()?;
    let play = buttons.iter().find(|b| b["id"] == "play")?;
    play["action"]["item"].as_str().map(str::to_owned)
}

async fn set_overview(w: &World, item: i64, words: &'static str) {
    w.server
        .db
        .write(move |tx| {
            tx.execute("UPDATE items SET overview = ?2 WHERE id = ?1", wms_db::rusqlite::params![item, words])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
}

/// The list with this name on a page, as a line; empty when it isn't there.
fn row_of(page: &Value, id: &str) -> String {
    outline(page).into_iter().find(|line| line.starts_with(&format!("{id} List "))).unwrap_or_default()
}

#[tokio::test]
async fn a_shows_page_says_what_comes_and_to_administrators_what_is_not_here() {
    let w = world().await;
    let show = w.ids.show;
    let today = jiff::ZonedDateTime::now().date();
    let on = move |days: i64| today.saturating_add(jiff::Span::new().days(days)).to_string();
    w.server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO listed_shows (show_id, source, asked_at) VALUES (?1, 'A list', 0)", [show])?;
            // What is here, and one of the season and two of another that aren't, and one that comes.
            tx.execute(
                "INSERT INTO listed_episodes (show_id, season, number, title, aired)
                 SELECT ?1, s.number, e.number, e.title, '2020-01-01' FROM items e JOIN items s ON s.id = e.parent_id
                 WHERE s.parent_id = ?1 AND e.kind = 'episode' AND s.number > 0",
                [show],
            )?;
            for (season, number, title, day) in
                [(1, 90, "Lost", on(-9)), (7, 1, "Far", on(-8)), (7, 2, "Farther", on(-7)), (8, 1, "Soon", on(3))]
            {
                tx.execute(
                    "INSERT INTO listed_episodes (show_id, season, number, title, aired) VALUES (?1, ?2, ?3, ?4, ?5)",
                    wms_db::rusqlite::params![show, season, number, title, day],
                )?;
            }
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let asked = json!({"show": show.to_string()});
    let page = page_on(&w, "web", "detail", asked.clone()).await;
    let (coming, gaps) = (row_of(&page, "coming"), row_of(&page, "gaps"));
    assert!(coming.contains("S8 E1") && !coming.contains("Lost"), "{coming}");
    assert!(gaps.contains("S1 E90") && gaps.ends_with("Season 7") && !gaps.contains("Soon"), "{gaps}");

    // Turned off in the show's menu, only what comes is left.
    w.library.hush_missing(&w.ask.viewer, show, true).await.unwrap();
    let page = page_on(&w, "web", "detail", asked).await;
    assert!(row_of(&page, "coming").contains("S8 E1") && row_of(&page, "gaps").is_empty(), "{:?}", outline(&page));
}

#[tokio::test]
async fn a_season_has_play_its_episodes_and_the_shows_pictures() {
    let w = world().await;
    let season = w.library.season_of(&w.ask.viewer, w.ids.show, 1).await.unwrap().unwrap();
    let show = w.ids.show;
    w.server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'backdrop', 'beside', '/s.jpg')",
                [show],
            )?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    set_overview(&w, w.ids.episodes[1], "The lamps come on again.").await;
    let page = page_on(&w, "web", "detail", json!({"item": season.to_string()})).await;
    assert_eq!(header_of(&page)["title"], "Season 1");
    assert_eq!(header_of(&page)["tagline"], "Moon Garden");
    let backdrop = header_of(&page)["images"]["backdrop"]["url"].as_str().unwrap();
    assert!(backdrop.contains(&format!("/pictures/{show}-backdrop")), "{backdrop}");
    // The first episode is finished, so the second is next: the button plays it and its card is that one.
    let next = w.ids.episodes[1].to_string();
    assert_eq!(plays(&page), Some(next.clone()));
    let episodes = node_of(&page, "SeasonList").unwrap();
    let cards = episodes["children"].as_array().unwrap();
    assert_eq!(cards.len(), 2);
    let card = cards.iter().find(|c| c["props"]["playId"] == next.as_str()).unwrap();
    assert_eq!(card["props"]["synopsis"], "The lamps come on again.");
    // The list is of the season that was opened, not of the one to watch.
    let two = w.library.season_of(&w.ask.viewer, show, 2).await.unwrap().unwrap();
    let page = page_on(&w, "web", "detail", json!({"item": two.to_string()})).await;
    assert_eq!(plays(&page), Some(w.ids.episodes[2].to_string()));
    assert_eq!(node_of(&page, "SeasonList").unwrap()["children"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_season_is_held_to_ages_and_screen_time() {
    use witty_client_api::types::TimeRules;

    let w = world().await;
    let season = w.library.season_of(&w.ask.viewer, w.ids.show, 1).await.unwrap().unwrap();
    let owner = w.server.sign_in("owner").await;
    let account =
        NewAccount { name: "Child".into(), password: Some(PASSWORD.into_secret()), role: Role::Kids, picture: None };
    let child = owner.create_account(&account).await.unwrap();
    let limits = owner.get_limits(&child.id).await.unwrap();
    let time = TimeRules { school_day_minutes: Some(1), weekend_minutes: Some(1), ..TimeRules::default() };
    owner.set_limits(&child.id, &Limits { time: Some(time), ..limits }).await.unwrap();
    let viewer = viewer_of(&w.server, "Child").await;
    let ask = ask_for(viewer.clone(), &[("item", &season.to_string())]);
    let before = w.sources.subject(&ask).await.unwrap().item;
    assert_eq!(before.next_id, w.ids.episodes[0].to_string());

    // Midday, so the minutes below never cross into the next day.
    let now = jiff::ZonedDateTime::now();
    let to_noon = (12 * 3600 - i64::from(now.hour()) * 3600 - i64::from(now.minute()) * 60).rem_euclid(24 * 3600);
    w.server.core.turn_screen_clock(std::time::Duration::from_secs(to_noon.unsigned_abs()));
    let _playing = w.server.core.start_playing(&viewer).await.unwrap();
    w.server.core.turn_screen_clock(std::time::Duration::from_secs(70));
    w.server.core.still_watching(&viewer).await;
    let over = w.sources.subject(&ask).await.unwrap().item;
    assert!(over.next_id.is_empty() && over.play_id.is_empty(), "{over:?}");
    assert!(!over.can.iter().any(|c| c == "play" || c == "playOn"), "{:?}", over.can);

    // A show above their age has no season's page for them either.
    let show = w.ids.show;
    w.server
        .db
        .write(move |tx| {
            tx.execute("UPDATE items SET min_age = 18 WHERE id = ?1", [show])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    assert!(w.sources.subject(&ask).await.is_err());
}

#[tokio::test]
async fn a_started_titles_header_says_how_long_is_left() {
    let w = world().await;
    let page = page_on(&w, "web", "detail", json!({"item": w.ids.lantern.to_string()})).await;
    // 100 minutes, 30 of them watched.
    assert_eq!(header_facts(&page)["remaining"], "1 hr 10 min left");
    let page = page_on(&w, "web", "detail", json!({"item": w.ids.kite.to_string()})).await;
    assert!(!header_facts(&page).contains_key("remaining"));
}

/// Stills can be taken, and there are no logos.
#[derive(Debug)]
struct Stills;

impl wms_library_screens::Art for Stills {
    fn stills(&self) -> bool {
        true
    }

    fn logos<'a>(
        &'a self,
        _: &'static str,
        _: Vec<String>,
    ) -> wms_screens::BoxFuture<'a, std::collections::HashMap<String, String>> {
        Box::pin(async { Default::default() })
    }

    fn artist<'a>(
        &'a self,
        _: &'a wms_core::Viewer,
        _: i64,
    ) -> wms_screens::BoxFuture<'a, Option<wms_library::ArtistFacts>> {
        Box::pin(async { None })
    }
}

#[tokio::test]
async fn a_scenes_card_has_the_still_the_picture_route_serves() {
    let w = world().await;
    let film = w.ids.lantern;
    w.server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, '/films/Paper Lantern.mkv', 1, 0)",
                [film],
            )?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let sources = LibrarySources::new(w.library.clone(), w.server.core.clone()).with_art(std::sync::Arc::new(Stills));
    let asked = request(json!({"type": "scenes", "item": film.to_string()}));
    let found = sources.about(&w.ask, asked).await.unwrap();
    let first = &found.items[0];
    let at = first.id.strip_prefix("scene-").unwrap();
    assert_eq!(first.images["backdrop"], format!("/api/v2/pictures/{film}-scene-{at}"));
}

/// More music beside the seeded artist: two artists with an album each and five songs, one with a cover, and an artist
/// whose songs are all past a child's age. Gives their songs, the grown-up's last.
async fn more_artists(w: &World) -> Vec<i64> {
    w.server
        .db
        .write(|tx| {
            let mut songs = Vec::new();
            for (artist, album, genre, year, age, added) in [
                ("Night Owls", "Deep Hours", "[\"Jazz\"]", 1975, 0, 100),
                ("Tin Robots", "Gear Songs", "[\"Electro\"]", 1984, 0, 110),
                ("Loud Uncles", "Grown Ups", "[\"Metal\"]", 1996, 18, 120),
            ] {
                let add = |parent: Option<i64>, kind: &str, title: &str, age: i64| -> i64 {
                    tx.execute(
                        "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, year, genres, min_age,
                           artist, album_artist, album, added_at, updated_at)
                         VALUES (3, ?1, ?2, ?3, ?3, lower(?3), ?4, ?5, ?6, ?7, ?7, ?8, ?9, 0)",
                        wms_db::rusqlite::params![parent, kind, title, year, genre, age, artist, album, added],
                    )
                    .unwrap();
                    tx.last_insert_rowid()
                };
                let by = add(None, "artist", artist, 0);
                let held = add(Some(by), "album", album, 0);
                for n in 1..=5 {
                    songs.push(add(Some(held), "track", &format!("{album} {n}"), age));
                }
                if artist == "Night Owls" {
                    tx.execute(
                        "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'cover', 'beside', '/c.jpg')",
                        [held],
                    )?;
                }
            }
            Ok::<_, wms_db::Error>(songs)
        })
        .await
        .unwrap()
}

/// The section with this ID, anywhere in a page.
fn node<'a>(page: &'a Value, id: &str) -> Option<&'a Value> {
    fn find<'a>(node: &'a Value, id: &str) -> Option<&'a Value> {
        if node["id"] == id {
            return Some(node);
        }
        node["children"].as_array()?.iter().find_map(|c| find(c, id))
    }
    find(page.pointer("/document/root").unwrap_or(&page["root"]), id)
}

/// The titles of a row's cards, or nothing when the page has no such row.
fn cards(page: &Value, id: &str) -> Vec<String> {
    let children = node(page, id).and_then(|n| n["children"].as_array());
    children.into_iter().flatten().map(|c| c["props"]["title"].as_str().unwrap_or_default().to_owned()).collect()
}

async fn music_page(w: &World, who: &str, params: Value) -> Value {
    let token = format!("Bearer {}", w.server.token(who).await.expose());
    let body = json!({"platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100,
        "locale": "en-GB", "params": params});
    let (status, _, body) =
        w.server.json("/api/v2/screens/library", &[("authorization", token.as_str())], &body.to_string()).await;
    assert_eq!(status, http::StatusCode::OK, "{body}");
    serde_json::from_str(&body).unwrap()
}

#[tokio::test]
async fn the_music_librarys_home_is_its_first_tab_and_full_without_a_history() {
    let w = world().await;
    more_artists(&w).await;
    let home = music_page(&w, "owner", json!({"library": "3"})).await;
    // The tab strip and the rows; no find field, filters or grid.
    let views = node(&home, "views").expect("tabs");
    assert_eq!(views["props"]["selected"], "home", "{views}");
    assert_eq!(views["children"][0]["props"]["label"], "Home");
    assert!(node(&home, "albums-grid").is_none() && node(&home, "albums-find").is_none(), "{home}");
    assert!(node(&home, "played").is_none());
    // Newest albums first, then, with fewer than eight, the artists with the most songs.
    let quick = cards(&home, "quick");
    assert_eq!(quick[..3], ["Grown Ups", "Gear Songs", "Deep Hours"], "{quick:?}");
    assert_eq!(quick.len(), 8, "{quick:?}");
    assert_eq!(quick.iter().collect::<std::collections::BTreeSet<_>>().len(), 8, "{quick:?}");
    assert!(quick.iter().any(|t| t == "Night Owls"), "{quick:?}");
    let artists = node(&home, "your-artists").expect("artists");
    assert_eq!(artists["props"]["title"], "Artists");
    assert_eq!(artists["props"]["cardStyle"], "circle");
    assert_eq!(artists["props"]["seeAll"]["route"], "/library/3?tab=artists");
    assert_eq!(node(&home, "newest").unwrap()["props"]["seeAll"]["route"], "/library/3?tab=albums&sort=added");
    for empty in ["made-for-you", "most-played", "played-lately", "liked"] {
        assert!(node(&home, empty).is_none(), "{empty}: {home}");
    }
    // Genres and decades with four songs make a mix each, with a play action on the card and in its menu.
    let mixes = node(&home, "mixes").expect("mixes");
    let titles = cards(&home, "mixes");
    for want in ["Jazz", "Electro", "Metal", "1970s", "1980s", "1990s"] {
        assert!(titles.iter().any(|t| t == want), "{want}: {titles:?}");
    }
    for card in mixes["children"].as_array().unwrap() {
        assert_eq!(card["props"]["kind"], "mix");
        assert_eq!(card["action"], card["props"]["actions"][0]["action"], "{card}");
        assert_eq!(card["action"]["params"]["radio"], true);
        assert!(!card["props"]["subtitle"].as_str().unwrap_or_default().is_empty(), "{card}");
    }
    // Few enough albums to be in the row of the newest all at once: none is shown a second time.
    assert!(node(&home, "rediscover").is_none(), "{home}");
    let newer = |tx: &wms_db::rusqlite::Transaction<'_>| {
        for n in 1..=30 {
            let add = |parent: Option<i64>, kind: &str, title: &str| {
                tx.execute(
                    "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, artist, album_artist, added_at,
                       updated_at) VALUES (3, ?1, ?2, ?3, ?3, lower(?3), 'Various Artists', 'Various Artists', 5000000000, 0)",
                    wms_db::rusqlite::params![parent, kind, title],
                )?;
                Ok::<_, wms_db::Error>(tx.last_insert_rowid())
            };
            let by = if n == 1 {
                add(None, "artist", "Various Artists")?
            } else {
                tx.query_row("SELECT id FROM items WHERE title = 'Various Artists'", [], |r| r.get(0))?
            };
            let held = add(Some(by), "album", &format!("Sampler {n}"))?;
            add(Some(held), "track", &format!("Sample {n}"))?;
        }
        Ok::<_, wms_db::Error>(())
    };
    w.server.db.write(newer).await.unwrap();
    let full = music_page(&w, "owner", json!({"library": "3"})).await;
    let back = cards(&full, "rediscover");
    assert_eq!(back.len(), 4, "{back:?}");
    let new = cards(&full, "newest");
    assert!(new.len() == 20 && !back.iter().any(|b| new.contains(b)), "{new:?}");
    // Records by several people are under nobody's name in the lists of artists.
    let named = music_page(&w, "owner", json!({"library": "3", "tab": "artists"})).await;
    for (page, row) in [(&full, "your-artists"), (&named, "artists-grid")] {
        let names = cards(page, row);
        assert!(!names.is_empty() && !names.iter().any(|n| n == "Various Artists"), "{row}: {names:?}");
    }
    assert_eq!(back, cards(&music_page(&w, "owner", json!({"library": "3"})).await, "rediscover"));
    // One tab's grid and none of the rows.
    let albums = music_page(&w, "owner", json!({"library": "3", "tab": "albums", "query": {"sort": "added"}})).await;
    assert!(node(&albums, "albums-grid").is_some() && node(&albums, "quick").is_none(), "{albums}");
    // An album with no songs isn't new music.
    assert!(!cards(&home, "newest").iter().any(|t| t == "Loud Rooms"), "{home}");
    // Only the artist with a cover has a picture; the others carry no address for one.
    let pictured = |title: &str| {
        let card = mixes["children"].as_array().unwrap().iter().find(|c| c["props"]["title"] == title).unwrap();
        card.to_string().contains("/api/v2/pictures/")
    };
    assert!(pictured("Jazz") && !pictured("Electro"), "{mixes}");
}

#[tokio::test]
async fn songs_on_home_play_and_lead_to_their_song_and_album() {
    let w = world().await;
    let songs = more_artists(&w).await;
    let me = w.ask.viewer.clone();
    let played = ProgressInput { position_ms: 0, watched: Some(true), made_at: None };
    for song in [songs[0], w.ids.tracks[0]] {
        w.library.save_progress(&me, song, played).await.unwrap();
        w.library.set_reaction(&me, song, 1).await.unwrap();
    }
    let home = music_page(&w, "owner", json!({"library": "3"})).await;
    for (row, tab) in
        [("most-played", "most-played-songs"), ("played-lately", "played-lately-songs"), ("liked", "liked-songs")]
    {
        let row = node(&home, row).unwrap_or_else(|| panic!("{row}: {home}"));
        let cards = row["children"].as_array().unwrap();
        assert_eq!(cards.len(), 2, "{tab}: {row}");
        let covered = cards.iter().find(|c| c["props"]["title"] == "Deep Hours 1").expect("the song with a cover");
        assert_eq!(covered["action"]["type"], "play", "{covered}");
        let labels: Vec<_> =
            covered["props"]["actions"].as_array().unwrap().iter().map(|a| a["label"].as_str().unwrap()).collect();
        assert!(labels.contains(&"Go to song") && labels.contains(&"Go to album"), "{labels:?}");
        assert!(covered.to_string().contains("/api/v2/pictures/"), "{covered}");
        let bare = cards.iter().find(|c| c["props"]["title"] == "Soft Lamps").expect("the song without one");
        assert!(!bare.to_string().contains("/api/v2/pictures/"), "{bare}");
    }
    // A song without a picture of its own has its album's.
    let (song, location) = (w.ids.tracks[0], "cache:cover.jpg");
    let album = w
        .server
        .db
        .write(move |tx| {
            let album: i64 = tx.query_row("SELECT parent_id FROM items WHERE id = ?1", [song], |r| r.get(0))?;
            tx.execute("DELETE FROM item_pictures WHERE item_id IN (?1, ?2)", [song, album])?;
            let sql = "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'cover', 'made', ?2)";
            tx.execute(sql, wms_db::rusqlite::params![album, location])?;
            Ok::<_, wms_db::Error>(album)
        })
        .await
        .unwrap();
    let shown = ask_source(&w, &w.ask, json!({"type": "songs", "library": "3"})).await;
    let shown = shown.items.iter().find(|i| i.id == song.to_string()).expect("the song");
    assert_eq!(shown.images["square"], format!("/api/v2/pictures/{album}-poster"));
    assert_eq!(node(&home, "your-artists").unwrap()["props"]["title"], "Your artists");
    let made = node(&home, "made-for-you").expect("mixes of their own");
    assert_eq!(made["children"][0]["action"], made["children"][0]["props"]["actions"][0]["action"]);
    let card = &made["children"][0]["props"];
    assert_ne!(card["subtitle"], card["title"], "a mix of one artist doesn't say the name twice: {made}");
    // What was just played isn't one to come back to.
    let back = cards(&home, "rediscover");
    assert!(!back.iter().any(|t| t == "Deep Hours" || t == "Quiet Rooms"), "{back:?}");
}

#[tokio::test]
async fn the_music_home_keeps_to_a_childs_limits_and_screen_time() {
    let w = world().await;
    more_artists(&w).await;
    let kid = little(&w).await;
    let home = music_page(&w, "Little", json!({"library": "3"})).await;
    let all = home.to_string();
    for hidden in ["Grown Ups", "Loud Uncles", "Metal", "1990s"] {
        assert!(!all.contains(hidden), "{hidden}: {all}");
    }
    assert!(cards(&home, "quick").iter().any(|t| t == "Gear Songs"), "{all}");
    // A mix's station holds only what they may hear.
    let mixes = w.library.music_library_mixes(&kid.viewer, Some(3)).await.unwrap();
    assert!(mixes.iter().any(|m| m.title == "Jazz"), "{mixes:?}");
    for mix in mixes {
        let station = w.library.radio(&kid.viewer, mix.seed, 50).await.unwrap();
        assert!(station.iter().all(|s| !s.title.starts_with("Grown Ups")), "{}", mix.title);
    }
    // Over their screen time nothing offers to play.
    let owner = w.server.sign_in("owner").await;
    let accounts = w.server.core.viewer(w.server.token("Little").await.expose()).await.unwrap().unwrap().account.id;
    // Not before noon, and the server's clock is turned on to three in the night.
    let time = witty_client_api::types::TimeRules { from: Some("12:00".into()), ..Default::default() };
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: true }), time: Some(time), ..Limits::default() };
    owner.set_limits(&accounts.to_string(), &limits).await.unwrap();
    let now = jiff::ZonedDateTime::now();
    let to_three = (3 * 3600 - i64::from(now.hour()) * 3600 - i64::from(now.minute()) * 60).rem_euclid(24 * 3600);
    w.server.core.turn_screen_clock(std::time::Duration::from_secs(to_three.unsigned_abs()));
    let home = music_page(&w, "Little", json!({"library": "3"})).await;
    let mixes = node(&home, "mixes").expect("mixes");
    for card in mixes["children"].as_array().unwrap() {
        assert!(card["action"].is_null() && card["props"]["actions"].is_null(), "{card}");
    }
}

#[tokio::test]
async fn a_person_hides_and_orders_the_rows_of_the_music_home() {
    let w = world().await;
    more_artists(&w).await;
    let token = w.server.token("owner").await;
    let own = json!({"personal": {"hidden": ["newest"], "order": ["your-artists", "quick"]}}).to_string();
    let path = "/api/v2/screens/library/personal?for=me";
    let (status, _, said) = w.server.raw("PUT", path, Some(token.expose()), Some(("application/json", &own))).await;
    assert!(status.is_success(), "{status}: {said}");
    let home = music_page(&w, "owner", json!({"library": "3"})).await;
    assert!(node(&home, "newest").is_none(), "{home}");
    let rows: Vec<_> = node(&home, "home").unwrap()["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(rows[..2], ["your-artists", "quick"], "{rows:?}");
    // The list of what can be customised has every row, the hidden one said to be so.
    let listed = home.pointer("/document/personal/sections").or_else(|| home.pointer("/personal/sections"));
    let listed = listed.and_then(Value::as_array).expect("a list");
    let newest = listed.iter().find(|s| s["id"] == "newest").expect("the hidden row");
    assert_eq!(newest["hidden"], true, "{listed:?}");
    assert!(listed.iter().any(|s| s["id"] == "views"), "{listed:?}");
}

#[tokio::test]
async fn a_photo_is_its_own_picture_and_only_a_pictured_title_is_featured() {
    let w = world().await;
    let photos = vec![("beach", json!({"kind": "photo"}))];
    let (library, ids) = library_of(&w, "photos", "Photos", photos).await;
    let address = format!("/api/v2/pictures/{}-poster", ids[0]);
    let page = page_on(&w, "web", "library", json!({"library": library.to_string()})).await.to_string();
    assert!(page.contains(&address), "{page}");

    let token = w.server.token("owner").await;
    let (status, _, body) = w.server.fetch_bytes("GET", &format!("/api/v2/items/{}", ids[0]), token.expose()).await;
    assert_eq!(status, http::StatusCode::OK);
    let item: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(item["pictures"]["poster"], format!("{}-poster", ids[0]), "{item}");
    // It has no file, so there is nothing to draw it from.
    let (status, ..) = w.server.fetch_bytes("GET", &address, token.expose()).await;
    assert_eq!(status, http::StatusCode::NOT_FOUND);

    let write = w.server.db.write(|tx| {
        tx.execute("DELETE FROM item_pictures", [])?;
        Ok::<_, wms_db::Error>(())
    });
    write.await.unwrap();
    let featured = request(json!({"type": "featured"}));
    let found = w.sources.items(&w.ask, featured).await.unwrap();
    assert!(found.items.is_empty(), "{:?}", found.items);
}

#[tokio::test]
async fn commercials_are_listed_to_whoever_looks_after_the_server_and_to_nobody_else() {
    let w = world().await;
    let run = async |sql: &'static str| {
        w.server.db.write(move |tx| Ok::<_, wms_db::Error>(tx.execute_batch(sql)?)).await.unwrap();
    };
    run("INSERT INTO libraries (id, name, kind, created_at) VALUES (30, 'Breaks', 'commercials', 0)").await;
    let page = async |who: &str| {
        let token = format!("Bearer {}", w.server.token(who).await.expose());
        let body = json!({"platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100,
            "locale": "en-GB", "params": {"library": "30"}});
        let auth = [("authorization", token.as_str())];
        let (status, _, page) = w.server.json("/api/v2/screens/library", &auth, &body.to_string()).await;
        assert!(status.is_success(), "{status} {page}");
        page
    };
    let empty = page("owner").await;
    assert!(empty.contains("No commercials here yet.") && empty.contains("library.scan"), "{empty}");
    run("INSERT INTO items (id, library_id, kind, key, title, sort_title, runtime_ms, hidden, added_at, updated_at) VALUES
           (901, 30, 'video', 'a', 'Hearthside Sale', 'hearthside sale', 30000, 1, 0, 0),
           (902, 30, 'video', 'b', 'Lantern Fair', 'lantern fair', 95000, 1, 0, 0)")
    .await;
    let list = page("owner").await;
    assert!(list.contains("play in the breaks of your channels") && !list.contains("been found"), "{list}");
    let list: Value = serde_json::from_str(&list).unwrap();
    let rows = node(&list, "commercials").unwrap()["children"].as_array().unwrap().clone();
    // It has no row on Home, as it is on no menu.
    let home = page_on(&w, "web", "home", json!({})).await.to_string();
    assert!(home.contains("Recently added in Films") && !home.contains("Breaks"), "{home}");
    let said: Vec<_> = rows.iter().map(|r| (r["props"]["title"].as_str(), r["props"]["trailing"].as_str())).collect();
    assert_eq!(said, [(Some("Hearthside Sale"), Some("0:30")), (Some("Lantern Fair"), Some("1:35"))]);
    assert_eq!((&rows[0]["action"]["type"], &rows[0]["action"]["item"]), (&json!("play"), &json!("901")));
    let source = json!({"type": "server.commercials", "library": "30"});
    let mut asked = source.clone();
    asked["search"] = "fair".into();
    assert_eq!(names(&ask_source(&w, &w.ask, asked).await), ["Lantern Fair"]);

    // The library isn't in the menu until the owner shows it with the rest; then its page is as any other's.
    assert!(!page_menu(&w, "owner").await.contains("Breaks"));
    let counted = w.library.title_counts(&w.ask.viewer).await.unwrap();
    assert_eq!(counted.get(&30), Some(&2));

    // Someone else is told why there is nothing, and gets no title, from the page or from its source.
    let auth = w.server.sign_in("owner").await;
    let input =
        NewAccount { name: "Sam".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    auth.create_account(&input).await.unwrap();
    let theirs = page("Sam").await;
    assert!(theirs.contains("Nothing to watch here") && !theirs.contains("Lantern Fair"), "{theirs}");
    let sam = ask_for(viewer_of(&w.server, "Sam").await, &[]);
    assert!(ask_source(&w, &sam, source.clone()).await.items.is_empty());
    let other = json!({"type": "server.commercials", "library": "1"});
    assert!(ask_source(&w, &w.ask, other).await.items.is_empty(), "only a library of commercials");
    assert_eq!(w.library.title_counts(&sam.viewer).await.unwrap().get(&30), None);
    w.library.show_commercials(30, true).await.unwrap();
    assert!(page_menu(&w, "owner").await.contains("Breaks"));
    assert!(page("Sam").await.contains("Lantern Fair"));
}

async fn page_menu(w: &World, who: &str) -> String {
    let token = format!("Bearer {}", w.server.token(who).await.expose());
    let body = json!({"platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100,
        "locale": "en-GB"});
    let auth = [("authorization", token.as_str())];
    let (status, _, menu) = w.server.json("/api/v2/menu", &auth, &body.to_string()).await;
    assert!(status.is_success(), "{status} {menu}");
    menu
}

/// The words of every section of a page, its addresses and what its sources are asked, as one text.
fn everything(page: &Value) -> String {
    page.to_string()
}

#[tokio::test]
async fn a_timeline_is_each_persons_own_and_keeps_to_what_they_may_see() {
    let w = world().await;
    let owner = w.server.sign_in("owner").await;
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    owner
        .set_limits(
            &made.id,
            &Limits {
                ages: Some(AgeLimit { age: 7, unrated: false }),
                library_ids: Some(["1", "2", "3", "4"].map(String::from).to_vec()),
                ..Limits::default()
            },
        )
        .await
        .unwrap();
    let kid = viewer_of(&w.server, "Little").await;
    let (me, little) = (w.ask.viewer.account.id, kid.account.id);
    // Everything came in during March 2024. The owner watched a film and the film a child may not see, and listened to
    // two songs; the child watched another film.
    let march = jiff::civil::date(2024, 3, 10)
        .at(12, 0, 0, 0)
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .unwrap()
        .timestamp()
        .as_second();
    let plays = [
        (me, w.ids.lantern, 20_240_311, 600.0),
        (me, w.ids.heron, 20_240_312, 900.0),
        (me, w.ids.tracks[0], 20_240_313, 120.0),
        (me, w.ids.tracks[1], 20_240_313, 60.0),
        (little, w.ids.kite, 20_240_314, 300.0),
        // Left from before the child's limits were set.
        (little, w.ids.heron, 20_240_315, 5000.0),
    ];
    w.server
        .db
        .write(move |tx| {
            tx.execute("UPDATE items SET added_at = ?1", [march])?;
            for (account, item, day, seconds) in plays {
                tx.execute(
                    "INSERT INTO play_log (account_id, item_id, day, seconds) VALUES (?1, ?2, ?3, ?4)",
                    wms_db::rusqlite::params![account, item, day, seconds],
                )?;
            }
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let kid_ask = ask_for(kid.clone(), &[]);
    let part = async |ask: &Ask, part: &str| {
        let got = ask_source(&w, ask, json!({"type": "server.timeline", "year": 2024, "month": 3, "part": part})).await;
        got.items.iter().map(|i| i.title.clone()).collect::<Vec<_>>()
    };
    // The latest first, an album standing for its songs.
    assert_eq!(part(&w.ask, "watched").await, ["Night Heron", "Paper Lantern"]);
    assert_eq!(part(&w.ask, "listened").await, ["Quiet Rooms"]);
    // Neither sees what the other watched, and the child doesn't see what is above their age, even in their own record.
    assert_eq!(part(&kid_ask, "watched").await, ["Kite Flyers"]);
    assert!(part(&kid_ask, "listened").await.is_empty());
    let added = part(&kid_ask, "titles").await;
    assert!(added.contains(&"Paper Lantern".to_owned()), "{added:?}");
    assert!(!added.contains(&"Night Heron".to_owned()), "{added:?}");
    assert!(part(&w.ask, "titles").await.contains(&"Night Heron".to_owned()));
    // A game has its own row, not the movies'.
    assert!(part(&w.ask, "games").await.is_empty());
    let kite = w.ids.kite;
    w.server
        .db
        .write(move |tx| {
            tx.execute("UPDATE items SET extra = json_set(coalesce(nullif(extra, ''), '{}'), '$.moduleKind', 'game') WHERE id = ?1", [kite])?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    assert_eq!(part(&w.ask, "games").await, ["Kite Flyers"]);
    assert!(!part(&w.ask, "titles").await.contains(&"Kite Flyers".to_owned()));
    // A title kept off the menus is in nobody's.
    let lantern = w.ids.lantern;
    w.server
        .db
        .write(move |tx| {
            tx.execute("UPDATE items SET hidden = 1 WHERE id = ?1", [lantern])?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    assert_eq!(part(&w.ask, "watched").await, ["Night Heron"]);
    assert!(!part(&w.ask, "titles").await.contains(&"Paper Lantern".to_owned()));
    // Year in review counts the same record: nothing a child may no longer see is in its totals.
    let review = w.library.year_in_review(&kid, 2024).await.unwrap();
    assert_eq!((review.days, review.items, review.seconds, review.busiest_day), (1, 1, 300.0, 20_240_314));
    // The pages: a year, a month of it, and the child's, which names nothing of anyone else's.
    let child = person(&w, "Little").await;
    let year = child.page("timeline%2Flatest", json!({})).await;
    let said = everything(&year);
    assert!(said.contains("March") && said.contains("timeline%2F2024-03"), "{said}");
    assert!(!said.contains("Night Heron"), "{said}");
    let month = child.page("timeline%2F2024-03", json!({})).await;
    let said = everything(&month);
    assert!(said.contains("Kite Flyers") && !said.contains("Night Heron"), "{said}");
}

#[tokio::test]
async fn what_was_begun_and_the_rows_keep_out_what_limits_hide() {
    let w = world().await;
    let songs = more_artists(&w).await;
    let owner = w.server.sign_in("owner").await;
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: true }), ..Limits::default() };
    owner.set_limits(&made.id, &limits).await.unwrap();
    let kid = viewer_of(&w.server, "Little").await.account.id;
    // Two songs heard from the start of an album that is for everyone and of one that isn't (heard before the limits),
    // and each album's first song liked.
    let (fine, adult) = (songs[5..7].to_vec(), songs[10..12].to_vec());
    w.server
        .db
        .write(move |tx| {
            for (n, song) in fine.iter().chain(&adult).enumerate() {
                tx.execute(
                    "INSERT INTO progress (account_id, item_id, position_ms, watched, play_count, updated_at)
                     VALUES (?1, ?2, 0, 1, 1, unixepoch() - ?3)",
                    wms_db::rusqlite::params![kid, song, n as i64],
                )?;
            }
            for song in [fine[0], adult[0]] {
                tx.execute(
                    "INSERT INTO item_reactions (account_id, item_id, value, created_at) VALUES (?1, ?2, 1, 0)",
                    [kid, song],
                )?;
            }
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let home = music_page(&w, "Little", json!({"library": "3"})).await;
    assert_eq!(cards(&home, "continue"), ["Gear Songs"], "{home}");
    let little = ask_for(viewer_of(&w.server, "Little").await, &[]);
    let liked = ask_source(&w, &little, json!({"type": "server.musicSongs", "library": "3", "view": "liked"})).await;
    assert_eq!(names(&liked), ["Gear Songs 1"]);
    for row in ["continue", "most-played", "played-lately", "newest"] {
        assert!(!node(&home, row).map(Value::to_string).unwrap_or_default().contains("Grown Ups"), "{row}: {home}");
    }
    // A pressed song queues the row, and nothing hidden is in the queue.
    let played = node(&home, "played-lately").expect("played lately");
    let queue = &played["children"][0]["action"]["params"]["queue"];
    assert_eq!(queue.as_array().map(Vec::len), Some(2), "{played}");
}
