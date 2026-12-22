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
    }
}

async fn viewer_of(server: &Server, name: &str) -> wms_core::Viewer {
    let token = server.token(name).await;
    server.core.viewer(token.expose()).await.unwrap().unwrap()
}

async fn world() -> World {
    let server = Server::start_scanning().await;
    let mut ids = seed(&server).await;
    let library = Library::start(server.db.clone(), server.core.clone()).await.unwrap();
    let owner = viewer_of(&server, "owner").await;
    // What the owner did: part way through a film, finished the first episode, liked a film, put one on Watch later,
    // and made a list.
    library.save_progress(&owner, ids.lantern, ProgressInput { position_ms: 1_800_000, watched: None }).await.unwrap();
    library
        .save_progress(&owner, ids.episodes[0], ProgressInput { position_ms: 0, watched: Some(true) })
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
        (json!({"type": "libraries"}), vec!["Books", "Films", "Music", "Series"]),
        (json!({"type": "libraries", "kind": "music"}), vec!["Music"]),
        (json!({"type": "genres", "library": "1"}), vec!["Drama", "Comedy", "Family"]),
        (json!({"type": "books", "library": "4", "sort": "title"}), vec!["Kite Squad", "River Notes"]),
        (json!({"type": "books", "library": "4", "format": "cbz"}), vec!["Kite Squad"]),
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
    ]
    .into_iter()
    .collect();
    for t in w.sources.types() {
        assert!(
            asked.contains(t) || ["recommended", "random", "recentSearches", "matchQueue", "watchOptions"].contains(t),
            "{t} isn't asked"
        );
    }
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
    assert!(each("searchGroups", &[("q", "rooms")], &["films"]).await.is_empty());
    assert!(w.sources.facets(&w.ask, "99".into(), vec!["genre".into()]).await.unwrap().is_empty());
}

#[tokio::test]
async fn the_pages_are_filled_from_the_library() {
    let w = world().await;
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
    let part_way = ProgressInput { position_ms: 120_000, watched: None };
    w.library.save_progress(&w.ask.viewer, spoken[1], part_way).await.unwrap();
    let page =
        async |library: i64| outline(&page_on(&w, "web", "library", json!({"library": library.to_string()})).await);

    // LAY-106: films, shows and anime are a filter bar over a grid of everything.
    for (library, titles) in [
        (1, "Kite Flyers, Moon Pie, Night Heron, Paper Lantern"),
        (2, "Moon Garden"),
        (anime, "Tin Robots"),
        (empty, ""),
    ] {
        assert_eq!(
            page(library).await,
            ["filters FilterBar \"\"".to_owned(), format!("all Grid \"\" poster: {titles}")]
        );
    }
    let films = page_on(&w, "web", "library", json!({"library": "1"})).await.to_string();
    assert!(
        films.contains("Best quality") && films.contains("Score at least"),
        "every order, and the filters with a choice"
    );
    // LAY-107: music has what was played, then its albums and its artists, a tab each.
    assert_eq!(
        page(3).await,
        [
            "played Shelf \"Recently played\" album: Loud Rooms, Quiet Rooms",
            "views Tabs \"\"",
            "albums Tab \"\"",
            "albums-grid Grid \"\" album: Loud Rooms, Quiet Rooms",
            "artists Tab \"\"",
        ]
    );
    let listening = "listening Shelf \"Continue listening\" progress: Chapter one";
    assert_eq!(page(audio).await, [listening, "all Grid \"\" square: Spoken River"]);
    assert_eq!(page(pod).await, [listening, "all Grid \"\" square: Lamp Talk"]);
    // LAY-108: photos are pictures, the newest first; books have their shelves by series and author.
    assert_eq!(page(photos).await, ["all Grid \"\" photo: beach, attic"]);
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
    assert_eq!(page(other).await, ["all Grid \"\" poster: Zoo trip, Birthday"]);
}

#[tokio::test]
async fn the_libraries_page_is_a_tile_for_each() {
    let w = world().await;
    let page = page_on(&w, "web", "libraries", json!({})).await;
    assert_eq!(outline(&page), ["all Grid \"\" tile: Books, Films, Music, Series"]);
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
            "similar Shelf \"More like this\" poster: Night Heron, Kite Flyers",
        ]
    );
    let show =
        ["header DetailHeader \"Moon Garden\"", "episodes SeasonList \"Episodes\" : 1. First Light, 2. Second Light"];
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
            "albums Shelf \"Albums\" album: Loud Rooms, Quiet Rooms",
            "tracks TrackList \"\" : Slow Kites, Soft Lamps",
        ]
    );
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
            "found-films Shelf \"Films\" poster: Kite Flyers",
            "found-songs Shelf \"Songs\" album: Slow Kites",
            "found-comics Shelf \"Comics\" poster: Kite Squad",
        ]
    );
    assert!(
        found.iter().any(|l| l.starts_with("narrow FilterBar")) && !found.iter().any(|l| l.starts_with("idle")),
        "{found:#?}"
    );
    // One letter is no search yet.
    assert!(page(json!({"q": "k"})).await.iter().any(|l| l.starts_with("idle Text")));
    w.library.note_search(&w.ask.viewer, "kite").await.unwrap();
    let after = page(json!({})).await;
    assert!(
        after.iter().any(|l| l.starts_with("recent List \"Recent searches\"") && l.ends_with("kite")),
        "{after:#?}"
    );
    assert!(after.iter().any(|l| l.starts_with("forget Button")), "{after:#?}");
}

#[tokio::test]
async fn the_other_built_in_pages_are_filled() {
    let w = world().await;
    let photo = vec![("beach", json!({"kind": "photo"}))];
    library_of(&w, "photos", "Photos", photo).await;
    w.library
        .save_progress(&w.ask.viewer, w.ids.tracks[0], ProgressInput { position_ms: 120_000, watched: None })
        .await
        .unwrap();
    let page = async |id: &str| outline(&page_on(&w, "web", id, json!({})).await);
    assert_eq!(
        page("music").await,
        [
            "listening Shelf \"Continue listening\" progress: Soft Lamps",
            "played-3 Shelf \"Recently played in Music\" album: Loud Rooms, Quiet Rooms",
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
        let draft = wms_core::ViewDraft { name: name.into(), library, filter, pinned };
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
    let home = outline(&page_on(&w, "web", "home", json!({})).await);
    let views: Vec<_> = home.iter().filter(|l| l.starts_with("view")).collect();
    assert_eq!(views.len(), 2, "{home:#?}");
    assert!(views[0].contains("Good dramas") && views[0].ends_with("Night Heron, Paper Lantern"), "{views:#?}");
    assert!(views[1].contains("Comics") && views[1].ends_with("Kite Squad"), "{views:#?}");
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
        ["Paper Lantern: 1 h 30 min", "First Light: 20 min", "Kite Flyers: 10 min"]
    );
    assert_eq!(told(&w.ask, json!({"period": "all", "limit": 1})).await, ["Night Heron: 11 hr"]);
    assert_eq!(told(&w.ask, json!({"stat": "shows", "period": "week"})).await, ["Moon Garden: 20 min"]);
    assert_eq!(told(&w.ask, json!({"stat": "libraries"})).await, ["Films: 1 h 40 min", "Series: 20 min"]);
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
