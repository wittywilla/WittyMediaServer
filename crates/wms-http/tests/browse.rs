// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Browsing through the typed client: every filter and order, the values to filter by with their counts, a library's
//! shelves, its studios and networks, and how an administrator arranges its categories. The titles are invented.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::{Value, json};
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

struct Ids {
    lantern: i64,
    heron: i64,
    person: i64,
}

/// Films (1), series (2) and music (3).
async fn stock(server: &Server) -> Ids {
    server
        .db
        .write(|tx| {
            for (id, name, kind) in [(1, "Films", "movies"), (2, "Series", "shows"), (3, "Music", "music")] {
                tx.execute(
                    "INSERT INTO libraries (id, name, kind, created_at) VALUES (?1, ?2, ?3, 0)",
                    wms_db::rusqlite::params![id, name, kind],
                )?;
            }
            let add = |library: i64, parent: Option<i64>, kind: &str, title: &str, f: Value| -> i64 {
                let words = |k: &str| f.get(k).cloned().unwrap_or_else(|| json!([])).to_string();
                tx.execute(
                    "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, year, genres, studios, tags,
                       rating, content_rating, min_age, number, extra, added_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, lower(?5), ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, 0)",
                    wms_db::rusqlite::params![
                        library,
                        parent,
                        kind,
                        format!("{kind}-{title}-{parent:?}"),
                        title,
                        f["year"].as_i64(),
                        words("genres"),
                        words("studios"),
                        words("tags"),
                        f["rating"].as_f64(),
                        f["content"].as_str(),
                        f["age"].as_i64().unwrap_or(0),
                        f["number"].as_i64(),
                        f.get("extra").cloned().unwrap_or_else(|| json!({})).to_string(),
                        f["added"].as_i64().unwrap_or(0),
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
            let lantern = add(
                1,
                None,
                "movie",
                "Paper Lantern",
                json!({"year": 1994, "genres": ["Sci-Fi", "Drama"], "studios": ["Small Pictures"], "tags": ["cosy"],
                    "rating": 8.2, "content": "PG", "added": 10,
                    "extra": {"width": 3840, "height": 2160, "audioLangs": ["eng", "fr"], "subLangs": ["ger"],
                        "audioFormat": "AC-3 5.1", "edition": "Director's Cut|Restored", "series": "Lantern Collection"}}),
            );
            let kite = add(
                1,
                None,
                "movie",
                "Kite Flyers",
                json!({"year": 1998, "genres": ["Science Fiction"], "studios": ["Small Pictures Inc."], "rating": 6.5,
                    "content": "U", "added": 30,
                    "extra": {"width": 1920, "height": 1080, "audioLangs": ["en"], "audioFormat": "AAC Stereo",
                        "series": "Lantern Collection"}}),
            );
            let _pie = add(
                1,
                None,
                "movie",
                "Moon Pie",
                json!({"year": 2018, "genres": ["comedy"], "studios": ["Other House"], "rating": 7.4, "added": 20,
                    "extra": {"disc": {"format": "dvd", "source": "image"}, "width": 720, "height": 480}}),
            );
            let heron = add(
                1,
                None,
                "movie",
                "Night Heron",
                json!({"year": 2020, "genres": ["Drama"], "rating": 9.0, "content": "18", "age": 18, "added": 40,
                    "extra": {"disc": {"format": "bluray", "source": "folder"}, "width": 1920, "height": 1080}}),
            );
            let show = add(
                2,
                None,
                "show",
                "Moon Garden",
                json!({"year": 2016, "genres": ["Drama"], "rating": 7.9, "added": 50, "extra": {"network": "Lantern TV"}}),
            );
            let season = add(2, Some(show), "season", "Season 1", json!({"number": 1}));
            let one = add(
                2,
                Some(season),
                "episode",
                "First Light",
                json!({"number": 1, "extra": {"width": 1280, "height": 720, "audioLangs": ["jpn"], "subLangs": ["eng"]}}),
            );
            add(
                2,
                Some(season),
                "episode",
                "Second Light",
                json!({"number": 2, "extra": {"width": 1920, "height": 1080, "audioLangs": ["jpn"],
                    "disc": {"format": "dvd", "source": "folder"}}}),
            );
            let artist = add(3, None, "artist", "Paper Birds", json!({}));
            let album = add(3, Some(artist), "album", "Quiet Rooms", json!({}));
            add(3, Some(album), "track", "Whole Disc", json!({"extra": {"disc": {"format": "cd", "source": "image"}}}));
            tx.execute(
                "INSERT INTO side_files (item_id, role, path, facts) VALUES (?1, 'subtitle', '/k.es.srt', '{\"language\":\"es\"}')",
                [kite],
            )?;
            tx.execute("INSERT INTO people (name, key, sort_name) VALUES ('Mira Vale', 'mira vale', 'Vale, Mira')", [])?;
            let person = tx.last_insert_rowid();
            for item in [lantern, one] {
                tx.execute(
                    "INSERT INTO credits (item_id, person_id, source, role) VALUES (?1, ?2, 'file', 'cast')",
                    [item, person],
                )?;
            }
            for item in [lantern, kite, heron] {
                tx.execute(
                    "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'poster', 'beside', '/x.jpg')",
                    [item],
                )?;
            }
            for item in [lantern, show] {
                tx.execute(
                    "INSERT INTO item_listings (item_id, service, name, offer, checked_at) VALUES (?1, 'example', 'Example Stream', 'subscription', 1)",
                    [item],
                )?;
            }
            Ok::<_, wms_library::Error>(Ids { lantern, heron, person })
        })
        .await
        .unwrap()
}

async fn listings(server: &Server, on: bool) {
    server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO describe_kv (key, value) VALUES ('listingsOn', ?1) ON CONFLICT (key) DO UPDATE SET value = ?1",
                [if on { "1" } else { "0" }],
            )?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
}

async fn titles(client: &Client<Wire>, query: BrowseTitlesQuery) -> Vec<String> {
    let page = client.browse_titles(&query).await.unwrap();
    assert_eq!(page.total, i64::try_from(page.items.len()).unwrap());
    page.items.into_iter().map(|i| i.title).collect()
}

fn counts(values: &[BrowseValue]) -> Vec<(&str, i64)> {
    values.iter().map(|v| (v.value.as_str(), v.count)).collect()
}

/// An account that may see nothing rated over 12.
async fn child(server: &Server, owner: &Client<Wire>) -> Client<Wire> {
    let account =
        NewAccount { name: "sprout".into(), password: Some(PASSWORD.into_secret()), role: Role::Kids, picture: None };
    let account = owner.create_account(&account).await.unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 12, unrated: true }), ..Default::default() };
    owner.set_limits(&account.id, &limits).await.unwrap();
    server.sign_in("sprout").await
}

#[tokio::test]
async fn titles_are_found_by_every_filter_and_in_every_order() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let ids = stock(&server).await;
    let q = BrowseTitlesQuery::default;
    let word = |s: &str| Some(s.to_owned());
    let all = ["Kite Flyers", "Moon Garden", "Moon Pie", "Night Heron", "Paper Lantern"];
    assert_eq!(titles(&owner, q()).await, all);
    let table: Vec<(&str, BrowseTitlesQuery, Vec<&str>)> = vec![
        ("library", BrowseTitlesQuery { library: word("2"), ..q() }, vec!["Moon Garden"]),
        ("search", BrowseTitlesQuery { search: word("moon"), ..q() }, vec!["Moon Garden", "Moon Pie"]),
        ("genre", BrowseTitlesQuery { genre: word("Science Fiction"), ..q() }, vec!["Kite Flyers", "Paper Lantern"]),
        (
            "a title's own word",
            BrowseTitlesQuery { genre: word("Sci-Fi"), ..q() },
            vec!["Kite Flyers", "Paper Lantern"],
        ),
        ("studio", BrowseTitlesQuery { studio: word("small pictures"), ..q() }, vec!["Kite Flyers", "Paper Lantern"]),
        ("network", BrowseTitlesQuery { network: word("Lantern TV"), ..q() }, vec!["Moon Garden"]),
        ("year", BrowseTitlesQuery { year: Some(1998), ..q() }, vec!["Kite Flyers"]),
        ("decade", BrowseTitlesQuery { decade: Some(1990), ..q() }, vec!["Kite Flyers", "Paper Lantern"]),
        ("content", BrowseTitlesQuery { content: word("PG"), ..q() }, vec!["Paper Lantern"]),
        ("score", BrowseTitlesQuery { min_rating: Some(8.0), ..q() }, vec!["Night Heron", "Paper Lantern"]),
        ("4k", BrowseTitlesQuery { resolution: word("4k"), ..q() }, vec!["Paper Lantern"]),
        (
            "1080p, in an episode too",
            BrowseTitlesQuery { resolution: word("1080p"), ..q() },
            vec!["Kite Flyers", "Moon Garden", "Night Heron"],
        ),
        ("720p", BrowseTitlesQuery { resolution: word("720p"), ..q() }, vec!["Moon Garden"]),
        ("sd", BrowseTitlesQuery { resolution: word("sd"), ..q() }, vec!["Moon Pie"]),
        ("audio", BrowseTitlesQuery { audio: word("en"), ..q() }, vec!["Kite Flyers", "Paper Lantern"]),
        ("an episode's audio", BrowseTitlesQuery { audio: word("ja"), ..q() }, vec!["Moon Garden"]),
        ("subtitles", BrowseTitlesQuery { subtitles: word("de"), ..q() }, vec!["Paper Lantern"]),
        ("a subtitle file", BrowseTitlesQuery { subtitles: word("es"), ..q() }, vec!["Kite Flyers"]),
        ("an episode's subtitles", BrowseTitlesQuery { subtitles: word("en"), ..q() }, vec!["Moon Garden"]),
        ("format", BrowseTitlesQuery { audio_format: word("AC-3 5.1"), ..q() }, vec!["Paper Lantern"]),
        ("tag", BrowseTitlesQuery { tag: word("cosy"), ..q() }, vec!["Paper Lantern"]),
        ("edition", BrowseTitlesQuery { edition: word("Restored"), ..q() }, vec!["Paper Lantern"]),
        ("part of an edition", BrowseTitlesQuery { edition: word("Cut"), ..q() }, vec![]),
        (
            "series",
            BrowseTitlesQuery { series: word("Lantern Collection"), ..q() },
            vec!["Kite Flyers", "Paper Lantern"],
        ),
        ("video", BrowseTitlesQuery { titles: Some(BrowseTitles::Video), ..q() }, vec!["Kite Flyers", "Paper Lantern"]),
        ("dvd", BrowseTitlesQuery { titles: Some(BrowseTitles::Dvd), ..q() }, vec!["Moon Pie"]),
        ("bluray", BrowseTitlesQuery { titles: Some(BrowseTitles::Bluray), ..q() }, vec!["Night Heron"]),
        (
            "disc",
            BrowseTitlesQuery { titles: Some(BrowseTitles::Disc), ..q() },
            vec!["Moon Pie", "Night Heron", "Whole Disc"],
        ),
        ("show", BrowseTitlesQuery { titles: Some(BrowseTitles::Show), ..q() }, vec!["Moon Garden"]),
        ("film discs", BrowseTitlesQuery { disc: Some(BrowseDisc::Movie), ..q() }, vec!["Moon Pie", "Night Heron"]),
        ("tv discs", BrowseTitlesQuery { disc: Some(BrowseDisc::Tv), ..q() }, vec!["Moon Garden"]),
        ("music discs", BrowseTitlesQuery { disc: Some(BrowseDisc::Music), ..q() }, vec!["Whole Disc"]),
        (
            "person",
            BrowseTitlesQuery { person: Some(ids.person.to_string()), ..q() },
            vec!["Moon Garden", "Paper Lantern"],
        ),
        ("listings off", BrowseTitlesQuery { service: word("example"), ..q() }, vec![]),
        ("two at once", BrowseTitlesQuery { genre: word("Drama"), decade: Some(2010), ..q() }, vec!["Moon Garden"]),
        (
            "added",
            BrowseTitlesQuery { sort: Some(BrowseOrder::Added), ..q() },
            vec!["Moon Garden", "Night Heron", "Kite Flyers", "Moon Pie", "Paper Lantern"],
        ),
        (
            "newest",
            BrowseTitlesQuery { sort: Some(BrowseOrder::Newest), ..q() },
            vec!["Night Heron", "Moon Pie", "Moon Garden", "Kite Flyers", "Paper Lantern"],
        ),
        (
            "oldest",
            BrowseTitlesQuery { sort: Some(BrowseOrder::Oldest), ..q() },
            vec!["Paper Lantern", "Kite Flyers", "Moon Garden", "Moon Pie", "Night Heron"],
        ),
        (
            "rating",
            BrowseTitlesQuery { sort: Some(BrowseOrder::Rating), ..q() },
            vec!["Night Heron", "Paper Lantern", "Moon Garden", "Moon Pie", "Kite Flyers"],
        ),
        (
            "quality",
            BrowseTitlesQuery { sort: Some(BrowseOrder::Quality), ..q() },
            vec!["Paper Lantern", "Kite Flyers", "Moon Garden", "Night Heron", "Moon Pie"],
        ),
        (
            "worst quality first",
            BrowseTitlesQuery { sort: Some(BrowseOrder::Quality), reverse: Some(true), ..q() },
            vec!["Moon Pie", "Kite Flyers", "Moon Garden", "Night Heron", "Paper Lantern"],
        ),
        (
            "title, reversed",
            BrowseTitlesQuery { sort: Some(BrowseOrder::Title), reverse: Some(true), ..q() },
            vec!["Paper Lantern", "Night Heron", "Moon Pie", "Moon Garden", "Kite Flyers"],
        ),
    ];
    for (name, query, expected) in table {
        assert_eq!(titles(&owner, query).await, expected, "{name}");
    }
    listings(&server, true).await;
    let listed = BrowseTitlesQuery { service: word("example"), ..q() };
    assert_eq!(titles(&owner, listed).await, ["Moon Garden", "Paper Lantern"]);

    // Watched is this account's own.
    owner.set_watched(&ids.lantern.to_string()).await.unwrap();
    assert_eq!(titles(&owner, BrowseTitlesQuery { watched: Some(true), ..q() }).await, ["Paper Lantern"]);
    assert_eq!(titles(&owner, BrowseTitlesQuery { watched: Some(false), ..q() }).await.len(), 4);

    // The pages of a shuffle hold each title once, and another seed is another order.
    let shuffled = |seed: i32, limit: i32, offset: i32| BrowseTitlesQuery {
        sort: Some(BrowseOrder::Shuffle),
        seed: Some(seed),
        limit: Some(limit),
        offset: Some(offset),
        ..q()
    };
    let whole = titles(&owner, shuffled(7, 5, 0)).await;
    let mut parts = Vec::new();
    for offset in [0, 2, 4] {
        let page = owner.browse_titles(&shuffled(7, 2, offset)).await.unwrap();
        assert_eq!(page.total, 5);
        parts.extend(page.items.into_iter().map(|i| i.title));
    }
    assert_eq!(parts, whole);
    let mut orders = std::collections::BTreeSet::new();
    for seed in 1..12 {
        orders.insert(titles(&owner, shuffled(seed, 5, 0)).await);
    }
    assert!(orders.len() > 1);

    // What an account may not see isn't found, counted or told about.
    let sprout = child(&server, &owner).await;
    assert!(!titles(&sprout, q()).await.contains(&"Night Heron".to_owned()));
    assert!(titles(&sprout, BrowseTitlesQuery { titles: Some(BrowseTitles::Bluray), ..q() }).await.is_empty());
}

#[tokio::test]
async fn the_filters_say_how_many_titles_each_value_has() {
    let server = Server::start().await;
    let owner = server.owner().await;
    stock(&server).await;
    let whole = GetBrowseFiltersQuery::default();
    let f = owner.get_browse_filters(&whole).await.unwrap();
    assert_eq!(counts(&f.genres), [("Drama", 3), ("Science Fiction", 2), ("Comedy", 1)]);
    assert_eq!((f.studios[0].count, f.studios.len()), (2, 2), "one studio, written two ways");
    assert_eq!(counts(&f.networks), [("Lantern TV", 1)]);
    assert_eq!(counts(&f.decades), [("2020", 1), ("2010", 2), ("1990", 2)]);
    assert_eq!(f.decades[0].label, "2020s");
    assert_eq!(counts(&f.years), [("2020", 1), ("2018", 1), ("2016", 1), ("1998", 1), ("1994", 1)]);
    assert_eq!(counts(&f.content), [("18", 1), ("PG", 1), ("U", 1)]);
    assert_eq!(counts(&f.resolutions), [("4k", 1), ("1080p", 3), ("720p", 1), ("sd", 1)]);
    assert_eq!(counts(&f.audio), [("en", 2), ("fr", 1), ("ja", 1)]);
    assert_eq!(f.audio[0].label, "English");
    assert_eq!(counts(&f.subtitles), [("de", 1), ("en", 1), ("es", 1)]);
    assert_eq!(counts(&f.audio_formats), [("AAC Stereo", 1), ("AC-3 5.1", 1)]);
    assert_eq!(counts(&f.tags), [("cosy", 1)]);
    assert_eq!(counts(&f.editions), [("Director's Cut", 1), ("Restored", 1)]);
    assert_eq!(counts(&f.series), [("Lantern Collection", 2)]);
    assert_eq!(counts(&f.titles), [("video", 2), ("dvd", 1), ("bluray", 1), ("show", 1)]);
    assert!(f.services.is_empty(), "listings are off");
    listings(&server, true).await;
    let films = GetBrowseFiltersQuery { library: Some("1".into()) };
    let f = owner.get_browse_filters(&films).await.unwrap();
    assert_eq!((counts(&f.services), &*f.services[0].label), (vec![("example", 1)], "Example Stream"));
    assert_eq!(counts(&f.titles), [("video", 2), ("dvd", 1), ("bluray", 1)]);
    assert!(f.networks.is_empty());

    let sprout = child(&server, &owner).await;
    let f = sprout.get_browse_filters(&films).await.unwrap();
    assert_eq!(counts(&f.titles), [("video", 2), ("dvd", 1)]);
    assert!(!f.content.iter().any(|c| c.value == "18"));
}

#[tokio::test]
async fn a_librarys_shelves_and_categories_are_arranged_by_an_administrator() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let ids = stock(&server).await;
    listings(&server, true).await;
    let list = CollectionInput {
        name: "Cosy nights".into(),
        description: None,
        kind: Some(CollectionKind::Manual),
        shared: Some(false),
        rule: None,
    };
    let list = owner.create_collection(&list).await.unwrap();
    owner
        .add_to_collection(&list.id, &CollectionTitles { items: Some(vec![ids.heron.to_string()]), shows: None })
        .await
        .unwrap();

    let films = |hidden: bool| GetBrowseShelvesQuery { library: Some("1".into()), hidden: Some(hidden) };
    let s = owner.get_browse_shelves(&films(false)).await.unwrap();
    let names = |all: &[Category]| all.iter().map(|c| (c.name.clone(), c.count)).collect::<Vec<_>>();
    let was = [("Drama".to_owned(), 2), ("Science Fiction".into(), 2), ("Comedy".into(), 1)];
    assert_eq!(names(&s.categories), was);
    // Each card starts with a picture no other has: the best scored film's, then another's.
    assert_eq!(s.categories[0].pictures[0], format!("{}-poster", ids.heron));
    assert_eq!(s.categories[1].pictures[0], format!("{}-poster", ids.lantern));
    assert!(s.categories[2].pictures.is_empty());
    assert_eq!(s.studios.iter().map(|b| b.count).collect::<Vec<_>>(), [2, 1]);
    assert!(s.studios[0].logo.as_ref().is_some_and(|l| !l.has && l.kind == LogoKind::Studio));
    assert!(s.networks.is_empty());
    let cards: Vec<_> = s.collections.iter().map(|c| (c.name.as_str(), c.count, c.id.as_deref())).collect();
    assert_eq!(cards, [("Lantern Collection", 2, None), ("Cosy nights", 1, Some(list.id.as_str()))]);
    assert_eq!(s.collections[0].picture, Some(format!("{}-poster", ids.lantern)));
    assert_eq!(s.services.len(), 1);

    // The networks and studios on their own, of one library or of all.
    let brands = |kind: BrandKind, library: Option<&str>| ListBrandsQuery { kind, library: library.map(str::to_owned) };
    let found = owner.list_brands(&brands(BrandKind::Network, None)).await.unwrap().brands;
    assert_eq!((found.len(), &*found[0].name, found[0].count), (1, "Lantern TV", 1));
    assert!(owner.list_brands(&brands(BrandKind::Network, Some("1"))).await.unwrap().brands.is_empty());
    assert_eq!(owner.list_brands(&brands(BrandKind::Studio, Some("1"))).await.unwrap().brands.len(), 2);

    // Renamed, hidden, folded together, pictured and put in order.
    let change =
        |key: &str| CategoryChange { key: key.into(), name: None, hidden: None, merge_into: None, picture_item: None };
    let body = CategoryArrangement {
        changes: Some(vec![
            CategoryChange { name: Some("Other worlds".into()), ..change("science fiction") },
            CategoryChange { hidden: Some(true), ..change("comedy") },
            CategoryChange { picture_item: Some(ids.lantern.to_string()), ..change("drama") },
        ]),
        order: Some(vec!["science fiction".into(), "drama".into()]),
    };
    let now = owner.arrange_categories("1", &body).await.unwrap().categories;
    assert_eq!(names(&now), [("Other worlds".to_owned(), 2), ("Drama".into(), 2), ("Comedy".into(), 1)]);
    assert!(now[2].hidden && now[0].position == 1 && now[1].position == 2);
    assert_eq!(now[1].pictures[0], format!("{}-poster", ids.lantern));
    let genre = |g: &str| BrowseTitlesQuery { library: Some("1".into()), genre: Some(g.into()), ..Default::default() };
    assert_eq!(titles(&owner, genre("Other worlds")).await, ["Kite Flyers", "Paper Lantern"]);
    // A hidden one is only for an administrator who asks for it.
    assert_eq!(owner.get_browse_shelves(&films(false)).await.unwrap().categories.len(), 2);
    assert_eq!(owner.get_browse_shelves(&films(true)).await.unwrap().categories.len(), 3);
    let sprout = child(&server, &owner).await;
    assert_eq!(sprout.get_browse_shelves(&films(true)).await.unwrap().categories.len(), 2);

    let into = |key: &str, other: &str| CategoryArrangement {
        changes: Some(vec![CategoryChange { merge_into: Some(other.into()), ..change(key) }]),
        order: None,
    };
    let now = owner.arrange_categories("1", &into("science fiction", "drama")).await.unwrap().categories;
    assert_eq!(names(&now), [("Drama".to_owned(), 3), ("Comedy".into(), 1)]);
    assert_eq!(now[0].merged, ["science fiction"]);
    assert_eq!(titles(&owner, genre("Drama")).await, ["Kite Flyers", "Night Heron", "Paper Lantern"]);
    assert_eq!(code(owner.arrange_categories("1", &into("drama", "science fiction")).await), "invalid");
    assert_eq!(code(owner.arrange_categories("1", &into("drama", "drama")).await), "invalid");
    let now = owner.arrange_categories("1", &into("science fiction", "")).await.unwrap().categories;
    assert_eq!(now.len(), 3);

    assert_eq!(code(owner.arrange_categories("99", &body).await), "not_found");
    assert_eq!(code(sprout.arrange_categories("1", &body).await), "forbidden");
    assert_eq!(code(sprout.reset_categories("1").await), "forbidden");
    assert_eq!(names(&owner.reset_categories("1").await.unwrap().categories), was);
}

#[tokio::test]
async fn a_list_in_order_of_name_can_be_started_at_a_letter() {
    let server = Server::start().await;
    stock(&server).await;
    let owner = server.sign_in("owner").await;
    let from = |letter: &str, reverse: bool| BrowseTitlesQuery {
        library: Some("1".into()),
        starts_at: Some(letter.into()),
        reverse: Some(reverse),
        ..Default::default()
    };
    let at = async |client: &Client<Wire>, query: BrowseTitlesQuery| {
        let page = client.browse_titles(&query).await.unwrap();
        (page.offset.unwrap(), page.items.into_iter().map(|i| i.title).collect::<Vec<_>>())
    };
    assert_eq!(at(&owner, from("N", false)).await, (2, vec!["Night Heron".to_owned(), "Paper Lantern".to_owned()]));
    // No title starts with it: the next one that does, or the end.
    assert_eq!(at(&owner, from("l", false)).await.0, 1);
    assert_eq!(at(&owner, from("z", false)).await, (4, vec![]));
    assert_eq!(at(&owner, from("#", false)).await.0, 0);
    // Turned around.
    assert_eq!(at(&owner, from("m", true)).await, (2, vec!["Moon Pie".to_owned(), "Kite Flyers".to_owned()]));
    // What a child may not see isn't counted.
    let child = child(&server, &owner).await;
    assert_eq!(at(&child, from("p", false)).await, (2, vec!["Paper Lantern".to_owned()]));
    // Only in order of name, and only a letter.
    let by_year = BrowseTitlesQuery { sort: Some(BrowseOrder::Newest), ..from("n", false) };
    assert_eq!(code(owner.browse_titles(&by_year).await), "invalid");
    assert_eq!(code(owner.browse_titles(&from("7", false)).await), "invalid");
    // Without it nothing is said of an offset.
    assert_eq!(owner.browse_titles(&BrowseTitlesQuery::default()).await.unwrap().offset, None);
}

#[tokio::test]
async fn a_search_puts_the_best_names_first_and_forgives_a_slip() {
    let server = Server::start().await;
    stock(&server).await;
    server
        .db
        .write(|tx| {
            for title in ["Paper Moon", "Moon"] {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, added_at, updated_at)
                     VALUES (1, 'movie', ?1, ?1, ?1, 0, 0)",
                    [title],
                )?;
                tx.execute(
                    "INSERT INTO items_search (rowid, title, original_title, people) VALUES (?1, ?2, '', '')",
                    wms_db::rusqlite::params![tx.last_insert_rowid(), title],
                )?;
            }
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let owner = server.sign_in("owner").await;
    let search = |words: &str| BrowseTitlesQuery {
        search: Some(words.into()),
        sort: Some(BrowseOrder::Relevance),
        ..Default::default()
    };
    // The name itself, then names beginning with it, then a word of a name.
    assert_eq!(titles(&owner, search("moon")).await, ["Moon", "Moon Garden", "Moon Pie", "Paper Moon"]);
    // Two letters swapped, one missing, one too many.
    assert_eq!(titles(&owner, search("lantren")).await, ["Paper Lantern"]);
    assert_eq!(titles(&owner, search("nigth heron")).await, ["Night Heron"]);
    assert_eq!(titles(&owner, search("flyer kitte")).await, ["Kite Flyers"]);
    // Short words are taken as typed, and nothing alike is nothing.
    assert!(titles(&owner, search("pxe")).await.is_empty());
    assert!(titles(&owner, search("quixotic")).await.is_empty());
    // Putting a word right shows nobody what they may not see.
    let child = child(&server, &owner).await;
    assert!(titles(&child, search("nigth heron")).await.is_empty());
}
