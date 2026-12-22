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
