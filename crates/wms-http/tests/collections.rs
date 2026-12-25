// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Collections, Watch later, comments, creators and what accounts did, through the typed client, over generated data.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// What a scan would have left: six films (two for adults only) and a show of two episodes.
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
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (2, 'Clips', 'shorts', 0)", [])?;
            let add = |library: i64, kind: &str, title: &str, age: i64, parent: Option<i64>, genres: &str| -> i64 {
                tx.execute(
                    "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, min_age, runtime_ms,
                       genres, added_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4, lower(?4), ?5, 3600000, ?6, 100, 0)",
                    wms_db::rusqlite::params![library, parent, kind, title, age, genres],
                )
                .unwrap();
                tx.last_insert_rowid()
            };
            let films = vec![
                add(1, "movie", "Lantern A", 0, None, r#"["Comedy"]"#),
                add(1, "movie", "Lantern B", 0, None, r#"["Comedy","Drama"]"#),
                add(1, "movie", "Lantern C", 0, None, r#"["Drama"]"#),
                add(1, "movie", "Lantern D", 18, None, r#"["Comedy"]"#),
                add(1, "movie", "Kite E", 0, None, "[]"),
                add(1, "movie", "Kite F", 0, None, "[]"),
            ];
            let show = add(1, "show", "Paper Show", 0, None, "[]");
            let season = add(1, "season", "Season 1", 0, Some(show), "[]");
            let episodes = vec![
                add(1, "episode", "Pilot", 0, Some(season), "[]"),
                add(1, "episode", "Second", 0, Some(season), "[]"),
            ];
            Ok::<_, wms_library::Error>(Seeded { films, show, episodes })
        })
        .await
        .unwrap()
}

async fn make(owner: &Client<Wire>, name: &str, role: Role) -> Account {
    owner
        .create_account(&NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None })
        .await
        .unwrap()
}

/// A child who may see what's fit for seven-year-olds, and has no say in comments.
async fn child(server: &Server, owner: &Client<Wire>) -> Client<Wire> {
    let made = make(owner, "Little", Role::Kids).await;
    let limits = Limits {
        ages: Some(AgeLimit { age: 7, unrated: false }),
        off: Some(vec![LimitFeature::Comments]),
        ..Limits::default()
    };
    owner.set_limits(&made.id, &limits).await.unwrap();
    server.sign_in("Little").await
}

fn titles(items: &[String]) -> CollectionTitles {
    CollectionTitles { items: Some(items.to_vec()), shows: None }
}

fn ids(list: &[i64]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

fn names(items: &[Item]) -> Vec<&str> {
    items.iter().map(|i| i.title.as_str()).collect()
}

fn manual(name: &str) -> CollectionInput {
    CollectionInput { name: name.into(), description: None, kind: None, shared: None, rule: None }
}

fn open() -> GetCollectionQuery {
    GetCollectionQuery { limit: None, offset: None }
}

#[tokio::test]
async fn watch_later_is_a_toggle_that_guests_may_not_use() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let s = seed(&server).await;
    make(&owner, "Visitor", Role::Guest).await;
    let kid = child(&server, &owner).await;
    // Nothing yet: the list is made when it is first used.
    assert!(owner.list_collections().await.unwrap().collections.is_empty());
    // Titles are named by number or in the SDUI's words, and a show goes in as a title.
    let named = vec![s.films[0].to_string(), format!("show-{}", s.show)];
    let added = owner.add_to_watch_later(&titles(&named)).await.unwrap();
    assert_eq!(added.added, 2);
    assert_eq!(owner.add_to_watch_later(&titles(&named)).await.unwrap().added, 0, "already on it");
    let list = owner.list_collections().await.unwrap().collections;
    assert_eq!((list.len(), list[0].system.as_deref(), list[0].count, list[0].mine), (1, Some("watchlater"), 2, true));
    let held = owner
        .list_collections_holding(&ListCollectionsHoldingQuery { item: Some(s.films[0].to_string()), show: None })
        .await
        .unwrap();
    assert_eq!(held.ids, vec![list[0].id.clone()]);
    owner.remove_from_watch_later(&titles(&ids(&[s.films[0], 999_999]))).await.unwrap();
    let open = owner.get_collection(&added.collection_id, &open()).await.unwrap();
    assert_eq!(names(&open.items), vec!["Paper Show"]);
    // The list is its owner's own, and it can't be deleted or shared.
    assert_eq!(code(owner.delete_collection(&added.collection_id).await), "invalid");
    let change = CollectionChange { name: None, description: None, shared: Some(true), rule: None };
    assert!(!owner.update_collection(&added.collection_id, &change).await.unwrap().shared);
    // A child puts on only what it may see.
    let both = ids(&[s.films[0], s.films[3]]);
    assert_eq!(kid.add_to_watch_later(&titles(&both)).await.unwrap().added, 1);
    assert_eq!(code(owner.add_to_watch_later(&CollectionTitles { items: None, shows: None }).await), "invalid");
    assert_eq!(code(owner.add_to_watch_later(&titles(&["x".into()])).await), "invalid");
    // Guests can't.
    let guest = server.sign_in("Visitor").await;
    assert_eq!(code(guest.add_to_watch_later(&titles(&named)).await), "not_allowed");
    assert_eq!(code(guest.remove_from_watch_later(&titles(&named)).await), "not_allowed");
}

#[tokio::test]
async fn collections_manual_smart_shared_and_owned() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let s = seed(&server).await;
    let adult = make(&owner, "Parent", Role::Adult).await;
    let adult = {
        let _ = adult;
        server.sign_in("Parent").await
    };
    let kid = child(&server, &owner).await;
    // A manual one, in the order things were put in.
    let mine = owner.create_collection(&manual("Evening")).await.unwrap();
    assert_eq!((mine.kind, mine.mine, mine.count, mine.shared), (CollectionKind::Manual, true, 0, false));
    let two = ids(&[s.films[1], s.films[0]]);
    assert_eq!(owner.add_to_collection(&mine.id, &titles(&two)).await.unwrap().added, 2);
    let opened = owner.get_collection(&mine.id, &open()).await.unwrap();
    assert_eq!(opened.collection.count, 2);
    assert_eq!(names(&opened.items), vec!["Lantern B", "Lantern A"]);
    assert!(!opened.more);
    // Names are checked.
    assert_eq!(code(owner.create_collection(&manual("")).await), "invalid");
    assert_eq!(code(owner.create_collection(&manual(&"x".repeat(201))).await), "invalid");
    // A smart one needs a rule, and works it out when opened.
    let smart_without = CollectionInput { kind: Some(CollectionKind::Smart), ..manual("Comedy") };
    assert_eq!(code(owner.create_collection(&smart_without).await), "invalid");
    let rule = CollectionRule {
        genres: Some(vec!["comedy".into()]),
        sort: Some("title".into()),
        desc: Some(true),
        ..CollectionRule::default()
    };
    let smart = owner
        .create_collection(&CollectionInput {
            kind: Some(CollectionKind::Smart),
            shared: Some(true),
            rule: Some(rule.clone()),
            ..manual("Comedy")
        })
        .await
        .unwrap();
    assert_eq!((smart.count, smart.kind), (3, CollectionKind::Smart), "A, B and the film for adults");
    let opened = owner.get_collection(&smart.id, &open()).await.unwrap();
    assert_eq!(names(&opened.items), vec!["Lantern D", "Lantern B", "Lantern A"]);
    // A child sees the same list with what its limits allow, and it fills itself.
    let seen = kid.get_collection(&smart.id, &open()).await.unwrap();
    assert_eq!(names(&seen.items), vec!["Lantern B", "Lantern A"]);
    assert_eq!(seen.collection.count, 2);
    assert!(!seen.collection.mine);
    assert_eq!(code(owner.add_to_collection(&smart.id, &titles(&two)).await), "invalid");
    // One with nothing in it for them isn't there at all: what it is called may tell what is kept from them.
    let secret = owner.create_collection(&CollectionInput { shared: Some(true), ..manual("Secrets") }).await.unwrap();
    let grown = opened.items[0].id.parse::<i64>().unwrap();
    owner.add_to_collection(&secret.id, &titles(&ids(&[grown]))).await.unwrap();
    let told = async |who: &Client<Wire>| {
        let all = who.list_collections().await.unwrap().collections;
        all.into_iter().any(|c| c.name == "Secrets")
    };
    assert!(told(&adult).await && !told(&kid).await);
    assert_eq!(code(kid.get_collection(&secret.id, &open()).await), "not_found");
    owner.delete_collection(&secret.id).await.unwrap();
    // The rule can be tried before it is saved.
    let preview = owner.preview_collection_rule(&CollectionPreviewInput { rule: rule.clone() }).await.unwrap();
    assert_eq!((preview.count, preview.items.len()), (3, 3));
    let seen = kid.preview_collection_rule(&CollectionPreviewInput { rule }).await.unwrap();
    assert_eq!(seen.count, 2);
    let bad = CollectionRule { watched: Some("sometimes".into()), ..CollectionRule::default() };
    assert_eq!(code(owner.preview_collection_rule(&CollectionPreviewInput { rule: bad }).await), "invalid");
    // Only its owner changes a collection; one that isn't shared is not even there for others.
    let other = adult.get_collection(&mine.id, &open()).await;
    assert_eq!(code(other), "not_found");
    assert_eq!(code(adult.add_to_collection(&smart.id, &titles(&two)).await), "not_found");
    assert_eq!(code(adult.delete_collection(&smart.id).await), "not_found");
    let listed: Vec<String> = adult.list_collections().await.unwrap().collections.into_iter().map(|c| c.name).collect();
    assert_eq!(listed, vec!["Comedy"]);
    // A child can't make collections of its own.
    assert_eq!(code(kid.create_collection(&manual("Mine")).await), "forbidden");
    // Changing and deleting.
    let change = CollectionChange {
        name: Some("Late".into()),
        description: Some("After dark".into()),
        shared: Some(true),
        rule: None,
    };
    let changed = owner.update_collection(&mine.id, &change).await.unwrap();
    assert_eq!((changed.name.as_str(), changed.description.as_str(), changed.shared), ("Late", "After dark", true));
    owner.remove_from_collection(&mine.id, &titles(&ids(&[s.films[0]]))).await.unwrap();
    assert_eq!(owner.get_collection(&mine.id, &open()).await.unwrap().items.len(), 1);
    owner.delete_collection(&mine.id).await.unwrap();
    assert_eq!(code(owner.get_collection(&mine.id, &open()).await), "not_found");
    // Played through, the next one is the next in its order, as the viewer sees it.
    let line = owner.create_collection(&manual("Line")).await.unwrap();
    let three = ids(&[s.films[2], s.films[0], s.films[1]]);
    owner.add_to_collection(&line.id, &titles(&three)).await.unwrap();
    let after = |id: i64| GetNextInCollectionQuery { after: id.to_string() };
    assert_eq!(
        owner.get_next_in_collection(&line.id, &after(s.films[2])).await.unwrap().next_id,
        Some(s.films[0].to_string())
    );
    assert_eq!(owner.get_next_in_collection(&line.id, &after(s.films[1])).await.unwrap().next_id, None);
    assert_eq!(owner.get_next_in_collection(&line.id, &after(s.films[5])).await.unwrap().next_id, None);
    assert_eq!(code(adult.get_next_in_collection(&line.id, &after(s.films[2])).await), "not_found");
    // What a collection held stays.
    assert_eq!(owner.list_items(&ListItemsQuery::default()).await.unwrap().total, 7);
}

#[tokio::test]
async fn a_collection_can_be_hidden_by_a_childs_limits() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let s = seed(&server).await;
    let kid_account = make(&owner, "Little", Role::Kids).await;
    let hidden = owner.create_collection(&CollectionInput { shared: Some(true), ..manual("Grown-up") }).await.unwrap();
    owner.add_to_collection(&hidden.id, &titles(&ids(&[s.films[0], s.films[1]]))).await.unwrap();
    let limits = Limits {
        ages: Some(AgeLimit { age: 7, unrated: false }),
        blocked: Some(LimitTitles { collection_ids: Some(vec![hidden.id.clone()]), ..LimitTitles::default() }),
        ..Limits::default()
    };
    owner.set_limits(&kid_account.id, &limits).await.unwrap();
    let kid = server.sign_in("Little").await;
    assert!(kid.list_collections().await.unwrap().collections.is_empty());
    assert_eq!(code(kid.get_collection(&hidden.id, &open()).await), "not_found");
    // Its titles are hidden wherever they are listed, which is how a collection hides things.
    let page = kid.list_items(&ListItemsQuery::default()).await.unwrap();
    assert!(!names(&page.items).contains(&"Lantern A"));
    assert!(names(&page.items).contains(&"Lantern C"));
}

#[tokio::test]
async fn comments_follow_the_rules_of_the_house() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let s = seed(&server).await;
    make(&owner, "Parent", Role::Adult).await;
    let parent = server.sign_in("Parent").await;
    let kid = child(&server, &owner).await;
    let item = s.films[0].to_string();
    let none = ListCommentsQuery { limit: None, offset: None };
    let said =
        parent.add_comment(&item, &CommentInput { body: "  A good one.  ".into(), parent_id: None }).await.unwrap();
    assert_eq!((said.body.as_str(), said.mine, said.imported), ("A good one.", Some(true), false));
    let reply = owner
        .add_comment(&item, &CommentInput { body: "Agreed.".into(), parent_id: Some(said.id.clone()) })
        .await
        .unwrap();
    assert_eq!(reply.parent_id.as_deref(), Some(said.id.as_str()));
    // A reply must answer a comment on the same title.
    let elsewhere = s.films[1].to_string();
    assert_eq!(
        code(
            owner.add_comment(&elsewhere, &CommentInput { body: "Hm.".into(), parent_id: Some(said.id.clone()) }).await
        ),
        "invalid"
    );
    assert_eq!(code(owner.add_comment(&item, &CommentInput { body: "   ".into(), parent_id: None }).await), "invalid");
    assert_eq!(
        code(owner.add_comment("999999", &CommentInput { body: "Hi".into(), parent_id: None }).await),
        "not_found"
    );
    let page = parent.list_comments(&item, &none).await.unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.comments[0].body, "Agreed.", "the newest first");
    assert_eq!(page.comments.iter().filter(|c| c.mine == Some(true)).count(), 1);
    // Only the writer changes or deletes a comment.
    make(&owner, "Other", Role::Adult).await;
    let other = server.sign_in("Other").await;
    assert_eq!(code(other.edit_comment(&said.id, &CommentText { body: "Mine now".into() }).await), "not_found");
    assert_eq!(code(other.delete_comment(&said.id).await), "not_found");
    let edited = parent.edit_comment(&said.id, &CommentText { body: "Better.".into() }).await.unwrap();
    assert!(edited.edited_at.is_some());
    // A child can neither read nor write them, and can't make an adult's comment its own.
    assert_eq!(code(kid.list_comments(&item, &none).await), "feature_off");
    assert_eq!(code(kid.add_comment(&item, &CommentInput { body: "Hi".into(), parent_id: None }).await), "forbidden");
    assert_eq!(code(kid.delete_comment(&said.id).await), "feature_off");
    // A title a profile may not see has no comments for it.
    parent.delete_comment(&said.id).await.unwrap();
    assert_eq!(owner.list_comments(&item, &none).await.unwrap().total, 0, "the reply went with it");
    assert_eq!(code(parent.delete_comment(&said.id).await), "not_found");
}

#[tokio::test]
async fn creators_are_followed_by_those_who_may() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let s = seed(&server).await;
    make(&owner, "Visitor", Role::Guest).await;
    make(&owner, "Parent", Role::Adult).await;
    let clip = server
        .db
        .write(|tx| {
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, runtime_ms, added_at, updated_at)
                 VALUES (2, 'video', 'k1', 'Kite clip', 'kite clip', 0, 20000, 5, 0)",
                [],
            )?;
            let clip = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO creators (id, library_id, key, name, handle, added_at, updated_at)
                 VALUES (1, 2, 'kiteflyer', 'Kite Flyer', '@kites', 0, 0)",
                [],
            )?;
            tx.execute("INSERT INTO creators (id, library_id, key, name, added_at, updated_at) VALUES (2, 2, 'e', 'Empty', 0, 0)", [])?;
            tx.execute(
                "INSERT INTO creator_items (item_id, creator_id, platform, playlist) VALUES (?1, 1, 'tube', 'Spring')",
                [clip],
            )?;
            Ok::<_, wms_library::Error>(clip)
        })
        .await
        .unwrap();
    let _ = (&s, clip);
    let all = ListCreatorsQuery { library: None, search: None, subscribed: None };
    let list = owner.list_creators(&all).await.unwrap().creators;
    assert_eq!(list.len(), 1, "one with nothing to see isn't listed");
    assert_eq!((list[0].name.as_str(), list[0].videos, list[0].subscribed), ("Kite Flyer", 1, false));
    let page = owner.get_creator("1").await.unwrap();
    assert_eq!((page.playlists.len(), page.playlists[0].name.as_str(), page.playlists[0].count), (1, "Spring", 1));
    assert_eq!(code(owner.get_creator("2").await), "not_found");
    // A library of films holds no creators.
    let films = ListCreatorsQuery { library: Some("1".into()), search: None, subscribed: None };
    assert_eq!(code(owner.list_creators(&films).await), "not_found");
    let found = ListCreatorsQuery { library: Some("2".into()), search: Some("flyer".into()), subscribed: None };
    assert_eq!(owner.list_creators(&found).await.unwrap().creators.len(), 1);
    // Following.
    let parent = server.sign_in("Parent").await;
    assert!(parent.subscribe_to_creator("1", &SubscribeInput { on: true }).await.unwrap().subscribed);
    let mine = ListCreatorsQuery { library: None, search: None, subscribed: Some(true) };
    assert_eq!(parent.list_creators(&mine).await.unwrap().creators[0].subscribers, 1);
    assert!(owner.list_creators(&mine).await.unwrap().creators.is_empty());
    assert!(!parent.subscribe_to_creator("1", &SubscribeInput { on: false }).await.unwrap().subscribed);
    let guest = server.sign_in("Visitor").await;
    assert_eq!(code(guest.subscribe_to_creator("1", &SubscribeInput { on: true }).await), "not_allowed");
    // Only an administrator edits one.
    let change = CreatorChange {
        name: Some("Kite Master".into()),
        url: Some("https://example.test/kites".into()),
        ..CreatorChange::default()
    };
    assert_eq!(code(parent.update_creator("1", &change).await), "forbidden");
    assert_eq!(owner.update_creator("1", &change).await.unwrap().name, "Kite Master");
    let bad = CreatorChange { url: Some("javascript:alert(1)".into()), ..CreatorChange::default() };
    assert_eq!(code(owner.update_creator("1", &bad).await), "invalid");
    // It has no picture.
    let token = server.token("owner").await;
    let art =
        server.bytes("GET", "/api/v2/creators/1/art/avatar", Some(token.expose()), &[], bytes::Bytes::new()).await;
    assert_eq!(art.0, http::StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn history_statistics_and_recent_searches() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let s = seed(&server).await;
    // The owner watched a film for two minutes, and an episode, through their player.
    owner
        .record_view(&s.films[0].to_string(), &ViewEvent { seconds: Some(120.0), completed: Some(true), skipped: None })
        .await
        .unwrap();
    owner
        .record_view(&s.episodes[0].to_string(), &ViewEvent { seconds: Some(60.0), completed: None, skipped: None })
        .await
        .unwrap();
    let by =
        |by: &str| GetWatchStatsQuery { by: Some(by.into()), days: None, library: None, everyone: None, limit: None };
    let stats = owner.get_watch_stats(&by("title")).await.unwrap();
    assert_eq!(stats.totals.len(), 2);
    assert_eq!((stats.totals[0].name.as_str(), stats.totals[0].seconds), ("Lantern A", 120.0));
    let shows = owner.get_watch_stats(&by("show")).await.unwrap();
    assert_eq!((shows.totals[0].name.as_str(), shows.totals[0].titles), ("Paper Show", 1));
    let libraries = owner.get_watch_stats(&by("library")).await.unwrap();
    assert_eq!((libraries.totals[0].name.as_str(), libraries.totals[0].seconds), ("Films", 180.0));
    assert_eq!(code(owner.get_watch_stats(&by("colour")).await), "invalid");
    // The year in review is the same record.
    let review = owner.get_year_in_review(&GetYearInReviewQuery { year: None }).await.unwrap();
    assert_eq!((review.days, review.items, review.seconds), (1, 2, 180.0));
    assert_eq!(review.top_shows[0].name, "Paper Show");
    assert_eq!(review.top_titles[0].name, "Lantern A");
    assert_eq!(code(owner.get_year_in_review(&GetYearInReviewQuery { year: Some(1999) }).await), "invalid");
    // Everyone's time is for an administrator.
    make(&owner, "Parent", Role::Adult).await;
    let parent = server.sign_in("Parent").await;
    let everyone = GetWatchStatsQuery { everyone: Some(true), ..by("title") };
    assert_eq!(code(parent.get_watch_stats(&everyone).await), "not_allowed");
    assert!(parent.get_watch_stats(&by("title")).await.unwrap().totals.is_empty());
    assert_eq!(owner.get_watch_stats(&everyone).await.unwrap().totals[0].people, 1);
    // Clearing forgets it.
    owner.clear_watch_history().await.unwrap();
    assert!(owner.get_watch_stats(&by("title")).await.unwrap().totals.is_empty());
    assert_eq!(owner.get_year_in_review(&GetYearInReviewQuery { year: None }).await.unwrap().days, 0);
    // Likes and dislikes are kept for those who may.
    assert_eq!(owner.set_reaction(&s.films[0].to_string(), &Reaction { value: 1 }).await.unwrap().value, 1);
    make(&owner, "Visitor", Role::Guest).await;
    let guest = server.sign_in("Visitor").await;
    assert_eq!(code(guest.set_reaction(&s.films[0].to_string(), &Reaction { value: 1 }).await), "not_allowed");
    // Recent searches keep the newest ten, and a search that carries on takes the place of the one before.
    for q in ["lan", "lantern", "kite", "paper"] {
        owner.remember_search(&RememberedSearch { q: q.into() }).await.unwrap();
    }
    assert_eq!(owner.list_recent_searches().await.unwrap().recent, vec!["paper", "kite", "lantern"]);
    owner.forget_recent_searches(&ForgetRecentSearchesQuery { q: Some("kite".into()) }).await.unwrap();
    assert_eq!(owner.list_recent_searches().await.unwrap().recent, vec!["paper", "lantern"]);
    assert!(parent.list_recent_searches().await.unwrap().recent.is_empty(), "each account has its own");
    owner.forget_recent_searches(&ForgetRecentSearchesQuery { q: None }).await.unwrap();
    assert!(owner.list_recent_searches().await.unwrap().recent.is_empty());
    // A search made is a search remembered, without a call of its own; a guest keeps nothing.
    let ask = |q: &str| SearchItemsQuery {
        q: q.into(),
        library: None,
        kind: None,
        module: None,
        module_kind: None,
        limit: None,
        cursor: None,
    };
    owner.search_items(&ask("lantern")).await.unwrap();
    assert_eq!(owner.list_recent_searches().await.unwrap().recent, vec!["lantern"]);
    guest.search_items(&ask("paper")).await.unwrap();
    assert!(guest.list_recent_searches().await.unwrap().recent.is_empty());
}

#[tokio::test]
async fn continue_next_up_and_recommendations() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let s = seed(&server).await;
    let place = |ms: i64| ProgressInput { position_ms: ms, watched: None, paused: None, made_at: None };
    // Part way into a film, and into the first episode of a show.
    owner.save_progress(&s.films[0].to_string(), &place(600_000)).await.unwrap();
    owner.set_watched(&s.episodes[0].to_string()).await.unwrap();
    let limit = ListContinueWatchingQuery { limit: None };
    let cont = owner.list_continue_watching(&limit).await.unwrap();
    assert_eq!(names(&cont.items), vec!["Lantern A"]);
    assert_eq!(cont.items[0].progress.as_ref().unwrap().position_ms, 600_000);
    let next = owner.list_next_up(&ListNextUpQuery { limit: None }).await.unwrap();
    assert_eq!(names(&next.items), vec!["Second"], "the episode after the one watched");
    // Comedy is what was watched, so the other comedy is recommended and what was started isn't.
    owner.set_watched(&s.films[1].to_string()).await.unwrap();
    let picked = owner.list_recommended(&ListRecommendedQuery { limit: None }).await.unwrap();
    assert!(picked.because.contains("Comedy"), "{}", picked.because);
    assert!(!names(&picked.items).contains(&"Lantern A") && !names(&picked.items).contains(&"Lantern B"));
    assert!(names(&picked.items).contains(&"Lantern C") || names(&picked.items).contains(&"Lantern D"));
    // A child's picks never name what it may not see.
    let kid = child(&server, &owner).await;
    kid.save_progress(&s.films[0].to_string(), &place(600_000)).await.unwrap();
    let kid_picks = kid.list_recommended(&ListRecommendedQuery { limit: None }).await.unwrap();
    assert!(!names(&kid_picks.items).contains(&"Lantern D"));
}

#[tokio::test]
async fn the_for_you_feed_follows_likes_and_keeps_its_order() {
    let server = Server::start().await;
    let owner = server.owner().await;
    seed(&server).await;
    server
        .db
        .write(|tx| {
            tx.execute("INSERT INTO creators (id, library_id, key, name, added_at, updated_at) VALUES (1, 2, 'a', 'Ann', 0, 0)", [])?;
            tx.execute("INSERT INTO creators (id, library_id, key, name, added_at, updated_at) VALUES (2, 2, 'b', 'Bo', 0, 0)", [])?;
            for n in 0..8 {
                let (creator, tag) = if n % 2 == 0 { (1, "kites") } else { (2, "boats") };
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, tags, runtime_ms, added_at, updated_at)
                     VALUES (2, 'video', ?1, ?1, ?1, ?2, 10000, 1, 0)",
                    wms_db::rusqlite::params![format!("clip {n}"), format!("[\"{tag}\"]")],
                )?;
                tx.execute(
                    "INSERT INTO creator_items (item_id, creator_id, platform, vertical) VALUES (?1, ?2, 'tube', 1)",
                    wms_db::rusqlite::params![tx.last_insert_rowid(), creator],
                )?;
            }
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let ask = |seed: i64, limit: i32, offset: i32| ListForYouQuery {
        vertical: Some(true),
        limit: Some(limit),
        offset: Some(offset),
        seed: Some(seed),
    };
    let page = owner.list_for_you("2", &ask(5, 50, 0)).await.unwrap();
    assert_eq!((page.cards.len(), page.more), (8, false));
    // The same seed gives the same order, page by page.
    let first = owner.list_for_you("2", &ask(5, 3, 0)).await.unwrap();
    let second = owner.list_for_you("2", &ask(5, 5, 3)).await.unwrap();
    assert!(first.more && !second.more);
    let paged: Vec<&str> = first.cards.iter().chain(&second.cards).map(|c| c.item.title.as_str()).collect();
    let whole: Vec<&str> = page.cards.iter().map(|c| c.item.title.as_str()).collect();
    assert_eq!(paged, whole);
    // A like on a kite clip lifts the kite clips, and a dislike takes a clip away.
    let liked = page.cards.iter().find(|c| c.item.title == "clip 0").unwrap().item.id.clone();
    let disliked = page.cards.iter().find(|c| c.item.title == "clip 1").unwrap().item.id.clone();
    owner.set_reaction(&liked, &Reaction { value: 1 }).await.unwrap();
    owner.set_reaction(&disliked, &Reaction { value: -1 }).await.unwrap();
    let after = owner.list_for_you("2", &ask(5, 50, 0)).await.unwrap();
    assert_eq!(after.cards.len(), 7);
    assert!(after.cards.iter().all(|c| c.item.id != disliked));
    let kites_first: Vec<&str> = after.cards.iter().take(3).map(|c| c.item.title.as_str()).collect();
    assert!(
        kites_first.iter().filter(|t| ["clip 0", "clip 2", "clip 4", "clip 6"].contains(*t)).count() >= 2,
        "{kites_first:?}"
    );
    // A library of films has no creators' videos, so no feed.
    assert!(owner.list_for_you("1", &ask(5, 5, 0)).await.unwrap().cards.is_empty());
}

#[tokio::test]
async fn a_list_keeps_its_order_in_a_file_and_names_nothing_a_reader_may_not_see() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let s = seed(&server).await;
    let kid = child(&server, &owner).await;
    let made = owner.create_collection(&manual("The whole story")).await.unwrap();
    let all = ids(&[s.films[0], s.films[1], s.films[3], s.show, s.episodes[1]]);
    owner.add_to_collection(&made.id, &titles(&all)).await.unwrap();
    // The show first, then a film; the others follow as they stood.
    owner.order_collection(&made.id, &titles(&ids(&[s.show, s.films[1]]))).await.unwrap();
    let order = ["Paper Show", "Lantern B", "Lantern A", "Lantern D", "Second"];
    assert_eq!(names(&owner.get_collection(&made.id, &open()).await.unwrap().items), order);
    owner.add_to_collection(&made.id, &titles(&ids(&[s.films[4]]))).await.unwrap();
    assert_eq!(
        names(&owner.get_collection(&made.id, &open()).await.unwrap().items)[5],
        "Kite E",
        "what is new is last"
    );
    assert_eq!(code(kid.order_collection(&made.id, &titles(&all)).await), "not_found");
    assert_eq!(code(kid.export_collection(&made.id).await), "not_found");

    let file = owner.export_collection(&made.id).await.unwrap();
    assert_eq!((file.name.as_str(), file.titles.len()), ("The whole story", 6));
    assert!(file.titles.iter().all(|t| t.watched.is_none() && t.at.is_none() && t.days.is_none()));

    // Read in by a child, what they may not see is said to be missing, as if it weren't here.
    let read = kid.import_collection(&file).await.unwrap();
    assert!(read.read.missing.contains(&"Lantern D".to_owned()), "{:?}", read.read.missing);
    let list = read.collection.expect("a list");
    assert!(list.mine);
    let seen = kid.get_collection(&list.id, &open()).await.unwrap();
    assert!(!names(&seen.items).contains(&"Lantern D"));

    let nothing =
        CollectionFile { titles: vec![HistoryTitle { title: "Nowhere".into(), ..file.titles[1].clone() }], ..file };
    let read = owner.import_collection(&nothing).await.unwrap();
    assert!(read.collection.is_none() && read.read.found == 0);
}

/// A page as an app is sent it, in words.
async fn house_page(server: &Server, name: &str) -> String {
    let token = format!("Bearer {}", server.token(name).await.expose());
    let headers = [("authorization", token.as_str())];
    let body = serde_json::json!({
        "platform": "web", "formFactor": "web", "width": 1280, "height": 800, "scalePercent": 100,
        "locale": "en-GB", "params": {}
    });
    let (status, _, said) = server.json("/api/v2/screens/house%2Flist", &headers, &body.to_string()).await;
    assert_eq!(status, http::StatusCode::OK, "{said}");
    said
}

#[tokio::test]
async fn the_houses_list_tells_nobody_of_what_is_kept_from_them() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let s = seed(&server).await;
    make(&owner, "Visitor", Role::Guest).await;
    let kid = child(&server, &owner).await;
    let (open, adult) = (s.films[0].to_string(), s.films[3].to_string());
    owner.add_to_house_list(&open).await.unwrap();
    owner.add_to_house_list(&adult).await.unwrap();
    owner.add_to_house_list(&format!("show-{}", s.show)).await.unwrap();
    assert_eq!(owner.get_house_list().await.unwrap().entries.len(), 3);

    let seen = kid.get_house_list().await.unwrap().entries;
    assert_eq!(seen.iter().map(|e| e.item.title.as_str()).collect::<Vec<_>>(), ["Lantern A", "Paper Show"]);
    assert_eq!(code(kid.get_house_list_title(&adult).await), "not_found");
    assert_eq!(code(kid.add_to_house_list(&adult).await), "not_found");
    assert_eq!(code(kid.vote_on_house_list(&adult, &HouseVote { on: true }).await), "not_found");
    let page = house_page(&server, "Little").await;
    assert!(page.contains("Lantern A") && !page.contains("Lantern D"), "{page}");
    assert!(page.contains("house.vote"), "{page}");
    assert_eq!(kid.vote_on_house_list(&open, &HouseVote { on: true }).await.unwrap().votes, 2);

    let guest = server.sign_in("Visitor").await;
    assert_eq!(code(guest.add_to_house_list(&open).await), "not_allowed");
    assert_eq!(code(guest.vote_on_house_list(&open, &HouseVote { on: true }).await), "not_allowed");
    assert_eq!(code(guest.remove_from_house_list(&open).await), "not_allowed");
    assert_eq!(code(guest.clear_watched_from_house_list().await), "not_allowed");
    let page = house_page(&server, "Visitor").await;
    assert!(!page.contains("house.vote") && !page.contains("house.remove"), "{page}");
}
