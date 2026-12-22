// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Titles, search, progress and logos through the typed client, over a real database.

#![allow(clippy::unwrap_used)]

mod support;

use bytes::Bytes;
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

#[track_caller]
fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// What a scan would have found: seven films, and a show with one season of two episodes. The films named D and E are
/// for adults only.
struct Seeded {
    films: Vec<i64>,
    show: i64,
    episodes: Vec<i64>,
}

async fn seed(server: &Server) -> Seeded {
    server
        .db
        .write(|tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            let add = |kind: &str, title: &str, age: i64, parent: Option<i64>, n: i64| -> i64 {
                tx.execute(
                    "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, min_age, runtime_ms,
                       added_at, updated_at) VALUES (1, ?1, ?2, ?3, ?4, lower(?4), ?5, 3600000, ?6, 0)",
                    wms_db::rusqlite::params![parent, kind, format!("{title}-{n}"), title, age, n],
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
            let titles = ["Lantern A", "Lantern B", "Lantern C", "Lantern D", "Lantern E", "Kite F", "Kite G"];
            let films = titles
                .iter()
                .enumerate()
                .map(|(n, t)| add("movie", t, if n == 3 || n == 4 { 18 } else { 0 }, None, n as i64))
                .collect();
            let show = add("show", "Paper Show", 0, None, 20);
            let season = add("season", "Season 1", 0, Some(show), 21);
            let episodes =
                vec![add("episode", "Pilot", 0, Some(season), 22), add("episode", "Second", 0, Some(season), 23)];
            Ok::<_, wms_library::Error>(Seeded { films, show, episodes })
        })
        .await
        .unwrap()
}

/// A child who may see what's fit for seven-year-olds.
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

/// A search for these words.
fn words(q: &str) -> SearchItemsQuery {
    SearchItemsQuery { q: q.into(), library: None, kind: None, limit: None, cursor: None }
}

fn titles(page: &ItemPage) -> Vec<&str> {
    page.items.iter().map(|i| i.title.as_str()).collect()
}

#[tokio::test]
async fn titles_come_in_pages_without_repeats() {
    let server = Server::start().await;
    let owner = server.owner().await;
    seed(&server).await;
    let mut seen = Vec::new();
    let mut cursor = None;
    loop {
        let query = ListItemsQuery { limit: Some(3), cursor: cursor.clone(), ..Default::default() };
        let page = owner.list_items(&query).await.unwrap();
        assert_eq!(page.total, 8, "seven films and a show, not the season or its episodes");
        seen.extend(page.items.iter().map(|i| i.title.clone()));
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    assert_eq!(seen.len(), 8);
    let mut sorted = seen.clone();
    sorted.sort_by_key(|t| t.to_lowercase());
    assert_eq!(seen, sorted, "by title");
    let reversed = ListItemsQuery { descending: Some(true), limit: Some(1), ..Default::default() };
    assert_eq!(titles(&owner.list_items(&reversed).await.unwrap()), ["Paper Show"]);
    let films = ListItemsQuery { kind: Some(ItemKind::Movie), ..Default::default() };
    assert_eq!(owner.list_items(&films).await.unwrap().total, 7);
    assert_eq!(
        code(owner.list_items(&ListItemsQuery { cursor: Some("nonsense".into()), ..Default::default() }).await),
        "invalid"
    );
}

#[tokio::test]
async fn what_is_inside_a_title_is_listed_by_its_parent() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let seeded = seed(&server).await;
    let seasons = owner
        .list_items(&ListItemsQuery { parent: Some(seeded.show.to_string()), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(titles(&seasons), ["Season 1"]);
    let season = seasons.items[0].id.clone();
    let episodes =
        owner.list_items(&ListItemsQuery { parent: Some(season.clone()), ..Default::default() }).await.unwrap();
    assert_eq!(titles(&episodes), ["Pilot", "Second"]);
    assert_eq!(episodes.items[0].parent_id.as_deref(), Some(season.as_str()));
    assert_eq!(
        code(owner.list_items(&ListItemsQuery { parent: Some("9999".into()), ..Default::default() }).await),
        "not_found"
    );
    assert_eq!(
        code(owner.list_items(&ListItemsQuery { parent: Some("nope".into()), ..Default::default() }).await),
        "not_found"
    );
}

#[tokio::test]
async fn a_child_sees_only_what_their_limits_allow() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let seeded = seed(&server).await;
    let kid = child(&server, &owner).await;
    let all = kid.list_items(&ListItemsQuery { kind: Some(ItemKind::Movie), ..Default::default() }).await.unwrap();
    assert_eq!(all.total, 5, "the two for adults are not counted");
    assert!(!titles(&all).contains(&"Lantern D"));
    // Paging still fills pages and ends at the true total.
    let first = kid
        .list_items(&ListItemsQuery { kind: Some(ItemKind::Movie), limit: Some(4), ..Default::default() })
        .await
        .unwrap();
    assert_eq!((first.items.len(), first.total, first.next_cursor.is_some()), (4, 5, true));
    // A title they may not see isn't there by its address either, nor can they keep where they got to in it.
    let hidden = seeded.films[3].to_string();
    assert_eq!(code(kid.get_item(&hidden).await), "not_found");
    assert_eq!(code(kid.get_progress(&hidden).await), "not_found");
    let input = ProgressInput { position_ms: 1000, watched: None };
    assert_eq!(code(kid.save_progress(&hidden, &input).await), "not_found");
    assert_eq!(kid.get_item(&seeded.films[0].to_string()).await.unwrap().title, "Lantern A");
    // Nor in search.
    let found = kid.search_items(&words("lantern")).await.unwrap();
    assert_eq!(found.total, 3);
    let found = owner.search_items(&words("lantern")).await.unwrap();
    assert_eq!(found.total, 5);
}

/// Every answer about titles keeps to the account's limits, by library, kind and rating, through the one condition
/// the library builds them with. Pictures, offline copies and logo credits have tests of their own (pictures.rs,
/// offline.rs, credits_name_only_the_brands_a_limited_account_can_see).
#[tokio::test]
async fn every_answer_keeps_to_the_limits() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let seeded = seed(&server).await;
    let lantern = seeded.films[0];
    let (book, older_book, elsewhere, night, night_season, open_extra, hidden_extra) = server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (2, 'Books', 'books', 0)", [])?;
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (3, 'Private', 'movies', 0)", [])?;
            let add = |library: i64, kind: &str, title: &str, age: i64, parent: Option<i64>| -> i64 {
                tx.execute(
                    "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, min_age, runtime_ms,
                       added_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4, lower(?4), ?5, 60000, 100, 0)",
                    wms_db::rusqlite::params![library, parent, kind, title, age],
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
            let book = add(2, "book", "Ribbon Picture Book", 0, None);
            let older_book = add(2, "book", "Ribbon Older Book", 5, None);
            let elsewhere = add(3, "movie", "Ribbon Elsewhere", 0, None);
            let night = add(1, "show", "Ribbon Night Show", 18, None);
            let night_season = add(1, "season", "Night Season", 0, Some(night));
            add(1, "episode", "Night Pilot", 0, Some(night_season));
            let open_extra = add(1, "extra", "Lantern Feature", 0, Some(lantern));
            let hidden_extra = add(1, "extra", "Lantern Trailer", 18, Some(lantern));
            Ok::<_, wms_library::Error>((book, older_book, elsewhere, night, night_season, open_extra, hidden_extra))
        })
        .await
        .unwrap();
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let age = |age, unrated| Some(AgeLimit { age, unrated });
    let limits = Limits {
        ages: age(7, false),
        kinds: Some(KindAges { book: age(3, false), ..KindAges::default() }),
        library_ids: Some(vec!["1".into(), "2".into()]),
        ..Limits::default()
    };
    owner.set_limits(&made.id, &limits).await.unwrap();
    let kid = server.sign_in("Little").await;
    let id = |n: i64| n.to_string();

    // Libraries: the one left out isn't listed, nor opened, nor listed from.
    let libraries = kid.list_libraries().await.unwrap().libraries;
    assert_eq!(libraries.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Books", "Films"]);
    assert_eq!(code(kid.get_library("3").await), "not_found");
    let from = ListItemsQuery { library: Some("3".into()), ..Default::default() };
    assert_eq!(code(kid.list_items(&from).await), "not_found");
    assert_eq!(owner.list_items(&from).await.unwrap().total, 1);

    // Lists and search: by library, by a kind's own age limit, and by rating.
    let found = |page: &ItemPage| page.items.iter().map(|i| i.title.clone()).collect::<Vec<_>>();
    let search = kid.search_items(&words("ribbon")).await.unwrap();
    assert_eq!(found(&search), ["Ribbon Picture Book"], "the older book, the other library and the late show go");
    assert_eq!(owner.search_items(&words("ribbon")).await.unwrap().total, 4);
    let books = kid.list_items(&ListItemsQuery { library: Some("2".into()), ..Default::default() }).await.unwrap();
    assert_eq!((found(&books), books.total), (vec!["Ribbon Picture Book".to_owned()], 1));

    // By its address: the title, what is inside it, and what is held in it.
    for hidden in [older_book, elsewhere, night, night_season] {
        assert_eq!(code(kid.get_item(&id(hidden)).await), "not_found", "{hidden}");
        let inside = ListItemsQuery { parent: Some(id(hidden)), ..Default::default() };
        assert_eq!(code(kid.list_items(&inside).await), "not_found", "inside {hidden}");
        assert_eq!(code(kid.set_watched(&id(hidden)).await), "not_found");
        assert_eq!(code(kid.clear_watched(&id(hidden)).await), "not_found");
        assert_eq!(code(kid.get_music_links(&id(hidden)).await), "not_found");
    }
    assert_eq!(kid.get_item(&id(book)).await.unwrap().title, "Ribbon Picture Book");

    // Extras: only the ones it may see are attached, and a hidden one isn't there by its address.
    let attached = |item: Item| item.attached.unwrap_or_default().into_iter().map(|a| a.title).collect::<Vec<_>>();
    assert_eq!(attached(kid.get_item(&id(lantern)).await.unwrap()), ["Lantern Feature"]);
    assert_eq!(attached(owner.get_item(&id(lantern)).await.unwrap()), ["Lantern Feature", "Lantern Trailer"]);
    assert_eq!(code(kid.get_item(&id(hidden_extra)).await), "not_found");
    assert!(kid.get_item(&id(open_extra)).await.is_ok());

    // The owner is never limited.
    for any in [older_book, elsewhere, night, hidden_extra] {
        assert!(owner.get_item(&id(any)).await.is_ok());
    }
}

#[tokio::test]
async fn search_finds_words_and_the_start_of_the_last_one() {
    let server = Server::start().await;
    let owner = server.owner().await;
    seed(&server).await;
    let search = words;
    assert_eq!(titles(&owner.search_items(&search("kit")).await.unwrap()), ["Kite F", "Kite G"]);
    assert_eq!(titles(&owner.search_items(&search("paper sho")).await.unwrap()), ["Paper Show"]);
    assert_eq!(owner.search_items(&search("nothing here")).await.unwrap().total, 0);
    assert_eq!(owner.search_items(&search("--")).await.unwrap().total, 0, "no words, no titles");
    let few = SearchItemsQuery { limit: Some(2), ..words("lantern") };
    let page = owner.search_items(&few).await.unwrap();
    assert_eq!((page.items.len(), page.total, page.next_cursor.is_some()), (2, 5, true));
    let films = SearchItemsQuery { kind: Some(ItemKind::Show), ..words("pilot") };
    assert_eq!(owner.search_items(&films).await.unwrap().total, 0);
}

#[tokio::test]
async fn where_you_got_to_is_kept_for_you_alone() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let seeded = seed(&server).await;
    let film = seeded.films[0].to_string();
    assert_eq!(owner.get_progress(&film).await.unwrap(), Progress { position_ms: 0, watched: false });
    owner.save_progress(&film, &ProgressInput { position_ms: 120_000, watched: None }).await.unwrap();
    assert_eq!(owner.get_progress(&film).await.unwrap(), Progress { position_ms: 120_000, watched: false });
    // It shows in the title and in lists.
    assert_eq!(owner.get_item(&film).await.unwrap().progress, Some(Progress { position_ms: 120_000, watched: false }));
    let list = owner.list_items(&ListItemsQuery::default()).await.unwrap();
    let started = list.items.iter().find(|i| i.id == film).unwrap();
    assert_eq!(started.progress.as_ref().map(|p| p.position_ms), Some(120_000));
    assert!(list.items.iter().filter(|i| i.id != film).all(|i| i.progress.is_none()));
    // Near the end counts as watched, and starts over.
    owner.save_progress(&film, &ProgressInput { position_ms: 3_500_000, watched: None }).await.unwrap();
    assert_eq!(owner.get_progress(&film).await.unwrap(), Progress { position_ms: 0, watched: true });
    owner.save_progress(&film, &ProgressInput { position_ms: 0, watched: Some(false) }).await.unwrap();
    assert!(!owner.get_progress(&film).await.unwrap().watched);
    // Somebody else's progress is their own.
    let kid = child(&server, &owner).await;
    assert_eq!(kid.get_progress(&film).await.unwrap(), Progress { position_ms: 0, watched: false });
    // A negative position is refused by the contract.
    assert_eq!(code(owner.save_progress(&film, &ProgressInput { position_ms: -5, watched: None }).await), "invalid");
    assert_eq!(code(owner.get_progress("9999").await), "not_found");
}

#[tokio::test]
async fn a_show_is_marked_watched_with_everything_in_it() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let seeded = seed(&server).await;
    let mut events = server.listen(&server.token("owner").await, None).await;
    assert_eq!(events.kind().await, Some(EventKind::Resync));
    owner.set_watched(&seeded.show.to_string()).await.unwrap();
    assert_eq!(events.kind().await, Some(EventKind::Progress));
    for episode in &seeded.episodes {
        assert!(owner.get_progress(&episode.to_string()).await.unwrap().watched);
    }
    owner.clear_watched(&seeded.show.to_string()).await.unwrap();
    assert!(!owner.get_progress(&seeded.episodes[0].to_string()).await.unwrap().watched);
    // A whole show has no position to keep.
    let input = ProgressInput { position_ms: 5, watched: None };
    assert_eq!(code(owner.save_progress(&seeded.show.to_string(), &input).await), "invalid");
    assert_eq!(code(owner.set_watched("9999").await), "not_found");
    assert_eq!(code(server.client().list_items(&ListItemsQuery::default()).await), "signed_out");
}

/// A small PNG with a shape in it.
fn png() -> Bytes {
    let mut picture = image::RgbaImage::new(64, 32);
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        *pixel = if (8..56).contains(&x) && (8..24).contains(&y) {
            image::Rgba([200, 30, 30, 255])
        } else {
            image::Rgba([0, 0, 0, 0])
        };
    }
    let mut out = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut out, image::ImageFormat::Png).unwrap();
    Bytes::from(out.into_inner())
}

fn lookup(names: &[(LogoKind, &str)]) -> LogoLookup {
    LogoLookup { logos: names.iter().map(|(kind, name)| LogoRef { kind: *kind, name: (*name).into() }).collect() }
}

#[tokio::test]
async fn only_an_administrator_adds_names_and_changes_logos() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = child(&server, &owner).await;
    // A child is shown what is known, and a name nobody asked about is not added for them.
    let blank = kid.lookup_logos(&lookup(&[(LogoKind::Studio, "Paper Lantern Pictures")])).await.unwrap();
    assert_eq!(blank.logos[0].id, "0");
    assert_eq!(owner.list_logos(&ListLogosQuery::default()).await.unwrap().total, 0);
    let made = owner.lookup_logos(&lookup(&[(LogoKind::Studio, "Paper Lantern Pictures")])).await.unwrap();
    let id = made.logos[0].id.clone();
    assert_ne!(id, "0");
    assert_eq!(owner.list_logos(&ListLogosQuery::default()).await.unwrap().total, 1);
    // Everything that changes one is for administrators.
    let change = LogoChange { status: Some(LogoStatus::Text), ..Default::default() };
    assert_eq!(code(kid.list_logos(&ListLogosQuery::default()).await), "forbidden");
    assert_eq!(code(kid.get_logo(&id).await), "forbidden");
    assert_eq!(code(kid.change_logo(&id, &change).await), "forbidden");
    assert_eq!(code(kid.upload_logo(&id, "image/png", png()).await), "forbidden");
    assert_eq!(
        code(kid.set_logo_consent(&LogoConsentInput { accepted: true, remove_downloaded: None }).await),
        "forbidden"
    );
    assert_eq!(code(kid.set_logo_drawing(&id, &LogoDrawing { draw: LogoDraw::Shape, cut: None }).await), "forbidden");
    assert_eq!(code(kid.list_logo_candidates(&id, &ListLogoCandidatesQuery::default()).await), "forbidden");
    assert_eq!(code(kid.remove_own_logo_variant(&id, "white").await), "forbidden");
    assert_eq!(code(server.client().lookup_logos(&lookup(&[])).await), "signed_out");
    // More than 200 names at a time is too many.
    let many = lookup(&vec![(LogoKind::Network, "x"); 201]);
    assert_eq!(code(owner.lookup_logos(&many).await), "invalid");
}

#[tokio::test]
async fn consent_gates_downloads_and_counts_are_for_administrators() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = child(&server, &owner).await;
    let before = kid.get_logo_service().await.unwrap();
    assert_eq!((before.consent, before.counts), (LogoConsent::Unasked, None));
    let id = owner.lookup_logos(&lookup(&[(LogoKind::Network, "Lantern Network")])).await.unwrap().logos[0].id.clone();
    assert_eq!(owner.get_logo_service().await.unwrap().counts.unwrap().pending, 1);
    // Nothing is fetched before the owner agrees.
    assert_eq!(code(owner.list_logo_candidates(&id, &ListLogoCandidatesQuery::default()).await), "logos_not_agreed");
    let preview = "/api/v2/logos/preview?src=https%3A%2F%2Fupload.wikimedia.org%2Fa.png";
    let token = server.token("owner").await;
    let (status, _, body) = server.raw("GET", preview, Some(token.expose()), None).await;
    assert_eq!(status, 409, "{body}");
    // Only Wikimedia's own addresses are fetched for a preview.
    let elsewhere = "/api/v2/logos/preview?src=http%3A%2F%2F127.0.0.1%2Fa.png";
    assert_eq!(server.raw("GET", elsewhere, Some(token.expose()), None).await.0, 400);
    let declined =
        owner.set_logo_consent(&LogoConsentInput { accepted: false, remove_downloaded: Some(true) }).await.unwrap();
    assert_eq!(declined.consent, LogoConsent::No);
    assert_eq!(kid.get_logo_service().await.unwrap().consent, LogoConsent::No);
    assert_eq!(code(owner.change_logo(&id, &LogoChange::default()).await), "invalid");
    assert_eq!(code(owner.get_logo("99").await), "not_found");
    assert_eq!(code(owner.get_logo("x").await), "not_found");
    assert_eq!(
        code(owner.list_logos(&ListLogosQuery { q: Some("x".into()), limit: Some(0), ..Default::default() }).await),
        "invalid"
    );
}

#[tokio::test]
async fn an_uploaded_logo_is_kept_drawn_and_served() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = child(&server, &owner).await;
    let id =
        owner.lookup_logos(&lookup(&[(LogoKind::Studio, "Paper Lantern Pictures")])).await.unwrap().logos[0].id.clone();
    let token = server.token("owner").await;
    // Not a picture, and not a kind of file the route takes.
    assert_eq!(code(owner.upload_logo(&id, "image/png", Bytes::from_static(b"not a picture")).await), "invalid");
    assert_eq!(code(owner.upload_logo(&id, "text/plain", png()).await), "wrong_type");
    let kept = owner.upload_logo(&id, "image/png", png()).await.unwrap();
    assert!(kept.has);
    assert_eq!(kept.status, LogoStatus::Found);
    assert_eq!(kept.source.as_deref(), Some("you"));
    for variant in ["white", "dark", "original"] {
        let (status, headers, _) =
            server.raw("GET", &format!("/api/v2/logos/{id}/image?variant={variant}"), Some(token.expose()), None).await;
        assert_eq!(status, 200, "{variant}");
        assert_eq!(headers["content-type"], "image/png");
    }
    // Anyone signed in may see it, and the credits say where it came from.
    let (status, ..) = server
        .raw("GET", &format!("/api/v2/logos/{id}/image"), Some(server.token("Little").await.expose()), None)
        .await;
    assert_eq!(status, 200);
    // No title this child may see has that studio, so only the owner is credited it.
    let credits = owner.get_logo_credits().await.unwrap();
    assert_eq!((credits.logos.len(), credits.channels.len()), (1, 0));
    assert!(kid.get_logo_credits().await.unwrap().logos.is_empty());
    // How it is drawn, and a version of the administrator's own.
    let drawn = owner.set_logo_drawing(&id, &LogoDrawing { draw: LogoDraw::Shape, cut: Some(10) }).await.unwrap();
    assert_eq!((drawn.draw, drawn.cut), (Some(LogoDraw::Shape), Some(10)));
    assert!(drawn.version > kept.version);
    assert_eq!(
        code(owner.set_logo_drawing(&id, &LogoDrawing { draw: LogoDraw::Shape, cut: Some(2) }).await),
        "invalid"
    );
    let own = owner.upload_own_logo_variant(&id, "dark", "image/png", png()).await.unwrap();
    assert_eq!(own.own, Some(vec![LogoOwnVariant::Dark]));
    assert_eq!(owner.get_logo(&id).await.unwrap().own, Some(vec![LogoOwnVariant::Dark]));
    assert_eq!(code(owner.upload_own_logo_variant(&id, "grey", "image/png", png()).await), "invalid");
    assert_eq!(owner.remove_own_logo_variant(&id, "dark").await.unwrap().own, None);
    // The name alone, and an upload bigger than 8 MB.
    let text =
        owner.change_logo(&id, &LogoChange { status: Some(LogoStatus::Text), ..Default::default() }).await.unwrap();
    assert_eq!((text.has, text.status), (false, LogoStatus::Text));
    let (status, ..) = server.raw("GET", &format!("/api/v2/logos/{id}/image"), Some(token.expose()), None).await;
    assert_eq!(status, 404, "a logo with no picture has no image");
    let too_big = Bytes::from(vec![0u8; (8 << 20) + 1]);
    assert_eq!(code(owner.upload_logo(&id, "image/png", too_big).await), "too_large");
}

#[tokio::test]
async fn a_preview_is_fetched_by_the_server_and_made_again_from_its_pixels() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let log = seen.clone();
    let answer: wms_http::Fake = std::sync::Arc::new(move |asked| {
        log.lock().unwrap().push(asked.url.clone());
        let body = if asked.url.ends_with("/page.html") {
            b"<html>not a picture</html>".to_vec()
        } else if asked.url.ends_with("/missing.png") {
            return Ok(wms_pictures::logos::HttpReply { status: 404, body: Vec::new() });
        } else {
            // A picture with something hidden after it.
            let mut bytes = png().to_vec();
            bytes.extend_from_slice(b"HIDDEN-TRAILER");
            bytes
        };
        Ok(wms_pictures::logos::HttpReply { status: 200, body })
    });
    let server = Server::start_fake(answer).await;
    let owner = server.owner().await;
    let token = server.token("owner").await;
    let preview = |name: &str| format!("/api/v2/logos/preview?src=https%3A%2F%2Fupload.wikimedia.org%2Fx%2F{name}");
    // Nothing is asked of the internet before the owner agrees.
    assert_eq!(server.fetch_bytes("GET", &preview("a.png"), token.expose()).await.0, 409);
    assert!(seen.lock().unwrap().is_empty());
    owner.set_logo_consent(&LogoConsentInput { accepted: true, remove_downloaded: None }).await.unwrap();
    let (status, headers, body) = server.fetch_bytes("GET", &preview("a.png"), token.expose()).await;
    assert_eq!(status, 200);
    assert_eq!(headers["content-type"], "image/png");
    assert!(!body.windows(14).any(|w| w == b"HIDDEN-TRAILER"), "made again from its pixels");
    let made = image::load_from_memory(&body).unwrap();
    assert_eq!((made.width(), made.height()), (64, 32));
    assert!(seen.lock().unwrap().iter().any(|u| u.ends_with("/x/a.png")), "the server asked, not the browser");
    // What isn't a picture, and what the source hasn't got, is a bad answer from the source.
    assert_eq!(server.fetch_bytes("GET", &preview("page.html"), token.expose()).await.0, 502);
    assert_eq!(server.fetch_bytes("GET", &preview("missing.png"), token.expose()).await.0, 502);
}

#[tokio::test]
async fn credits_name_only_the_brands_a_limited_account_can_see() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let seeded = seed(&server).await;
    // Lantern A (for everyone) has one studio and Lantern D (adults only) another. The network is on the show.
    let (a, d, show) = (seeded.films[0], seeded.films[3], seeded.show);
    server
        .db
        .write(move |tx| {
            tx.execute("UPDATE items SET studios = '[\"Paper Lantern Pictures\"]' WHERE id = ?1", [a])?;
            tx.execute("UPDATE items SET studios = '[\"Midnight Reel Studios\"]' WHERE id = ?1", [d])?;
            tx.execute("UPDATE items SET extra = '{\"network\":\"Lantern Network\"}' WHERE id = ?1", [show])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let names = [
        (LogoKind::Studio, "Paper Lantern Pictures"),
        (LogoKind::Studio, "Midnight Reel Studios"),
        (LogoKind::Network, "Lantern Network"),
        (LogoKind::Network, "Elsewhere Network"),
        (LogoKind::Platform, "Any Service"),
    ];
    for (kind, name) in names {
        let logo = owner.lookup_logos(&lookup(&[(kind, name)])).await.unwrap().logos.remove(0);
        owner.upload_logo(&logo.id, "image/png", png()).await.unwrap();
    }
    let named = |credits: &LogoCredits| {
        let mut names: Vec<String> = credits.logos.iter().map(|l| l.name.clone()).collect();
        names.sort();
        names
    };
    assert_eq!(owner.get_logo_credits().await.unwrap().logos.len(), 5, "an account without limits is told everything");
    let kid = child(&server, &owner).await;
    assert_eq!(
        named(&kid.get_logo_credits().await.unwrap()),
        ["Any Service", "Lantern Network", "Paper Lantern Pictures"]
    );
}

#[tokio::test]
async fn anime_is_listed_where_the_owner_wants_it() {
    let server = Server::start().await;
    let owner = server.owner().await;
    server
        .db
        .write(|tx| {
            tx.execute_batch(
                "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Shows', 'shows', 0), (2, 'Anime', 'anime', 0);
                 INSERT INTO items (id, library_id, kind, key, title, sort_title, genres, added_at, updated_at) VALUES
                   (1, 1, 'show', 'a', 'Harbour Lights', 'harbour lights', '[\"Drama\"]', 0, 0),
                   (2, 1, 'show', 'b', 'Paper Foxes', 'paper foxes', '[\"Animation\",\"Anime\"]', 0, 0),
                   (3, 2, 'show', 'c', 'Tin Garden', 'tin garden', '[]', 0, 0);",
            )
            .map_err(wms_db::Error::from)
        })
        .await
        .unwrap();
    let names = async |library: &str| {
        let query = ListItemsQuery { library: Some(library.into()), ..ListItemsQuery::default() };
        let page = owner.list_items(&query).await.unwrap();
        assert_eq!(page.total, page.items.len() as i64);
        page.items.into_iter().map(|i| i.title).collect::<Vec<_>>()
    };
    // Both, unless the owner says otherwise.
    assert_eq!(names("1").await, ["Harbour Lights", "Paper Foxes"]);
    assert_eq!(names("2").await, ["Paper Foxes", "Tin Garden"]);
    server.set_setting("animeIn", "anime").await;
    assert_eq!(names("1").await, ["Harbour Lights"]);
    assert_eq!(names("2").await, ["Paper Foxes", "Tin Garden"]);
    // With no anime library it stays where it is: nothing may go missing.
    server
        .db
        .write(|tx| tx.execute("DELETE FROM libraries WHERE id = 2", []).map_err(wms_db::Error::from))
        .await
        .unwrap();
    assert_eq!(names("1").await, ["Harbour Lights", "Paper Foxes"]);
}

#[tokio::test]
async fn another_folder_of_a_kind_goes_where_the_owner_wants_it() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let dir = tempfile::tempdir().unwrap();
    let folder = |name: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path.to_string_lossy().into_owned()
    };
    let input = |name: &str, folder: &str| LibraryInput {
        name: name.into(),
        kind: LibraryKind::Movies,
        folders: vec![folder.into()],
    };
    let (one, two, three) = (folder("one"), folder("two"), folder("three"));
    let first = owner.add_library_folders(&input("Films", &one)).await.unwrap();
    // The library that is there takes it, and keeps its name.
    let joined = owner.add_library_folders(&input("More films", &two)).await.unwrap();
    assert_eq!((joined.id.as_str(), joined.name.as_str()), (first.id.as_str(), "Films"));
    assert_eq!(joined.folders, Some(vec![one.clone(), two.clone()]));
    // Not twice.
    assert!(owner.add_library_folders(&input("Films", &two)).await.is_err());
    // Another kind is another library.
    let shows = LibraryInput { kind: LibraryKind::Shows, ..input("Series", &three) };
    assert_ne!(owner.add_library_folders(&shows).await.unwrap().id, first.id);
    server.set_setting("libraryGrouping", "separate").await;
    let own = owner.add_library_folders(&input("More films", &three)).await.unwrap();
    assert_eq!((own.name.as_str(), own.folders), ("More films", Some(vec![three])));
    assert_ne!(own.id, first.id);
}
