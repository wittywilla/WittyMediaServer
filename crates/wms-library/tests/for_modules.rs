// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules are told of the library, and what they put in it, over a real database.

#![allow(clippy::unwrap_used, missing_docs)]

use std::{
    collections::BTreeSet,
    net::{IpAddr, Ipv4Addr},
};

use wms_core::{AgeLimit, Core, KindAges, Limits, Role, Viewer};
use wms_db::Db;
use wms_library::{
    Asked, ChangedItem, CollectionKind, CollectionRule, Edit, Entry, Error, ItemChange, Library, LibraryEvent, ListsOf,
    Marks, NewCollection, ToldFacet, ToldSort,
};

const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const ORIGIN: wms_core::Origin =
    wms_core::Origin { address: HERE, here: true, home: true, secure: false, proxied: false };

struct World {
    _dir: tempfile::TempDir,
    db: Db,
    core: Core,
    library: Library,
    admin: Viewer,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let signed =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, ORIGIN).await.unwrap();
    let admin = core.viewer(&signed.token).await.unwrap().unwrap();
    core.finish_first_run("0.10.0").await.unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let w = World { _dir: dir, db, core, library, admin };
    w.run("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Shelf', 'movies', 0)").await;
    w
}

impl World {
    async fn run(&self, sql: &str) {
        let sql = sql.to_owned();
        self.db
            .write(move |tx| {
                tx.execute_batch(&sql)?;
                Ok::<_, wms_library::Error>(())
            })
            .await
            .unwrap();
    }

    /// The names of what someone with these limits is told of.
    async fn told_to(&self, limits: &Limits) -> Vec<String> {
        let asked = Asked { limits: Some(limits.clone()), limit: 100, ..Asked::default() };
        self.library.told(asked).await.unwrap().into_iter().map(|t| t.title).collect()
    }
}

fn entry(path: &str, title: &str, rating: Option<(&str, &str)>) -> Entry {
    Entry {
        path: format!("shelf://{path}"),
        kind: "program".into(),
        title: title.into(),
        rating: rating.map(|(s, v)| (s.to_owned(), v.to_owned())),
        ..Entry::default()
    }
}

/// A film in a shared list, an episode whose show is in one, and lists other people keep to themselves.
#[tokio::test]
async fn a_module_is_never_told_of_a_list_someone_else_keeps_to_themselves() {
    let w = world().await;
    let owner = w.admin.account.id;
    let kim = w.core.create_account(&w.admin, "Kim", Role::Kids, None, None).await.unwrap().id;
    let lee = w.core.create_account(&w.admin, "Lee", Role::Kids, None, None).await.unwrap().id;
    w.run(
        "INSERT INTO items (id, library_id, parent_id, kind, key, title, sort_title, added_at, updated_at) VALUES
           (10, 1, NULL, 'movie', 'a', 'Paper Lanterns', 'a', 0, 0),
           (20, 1, NULL, 'show', 'b', 'The Pond', 'b', 0, 0),
           (21, 1, 20, 'season', 'c', 'Season 1', 'c', 0, 0),
           (22, 1, 21, 'episode', 'd', 'Frogs', 'd', 0, 0)",
    )
    .await;
    w.run(&format!(
        "INSERT INTO collections (id, owner_id, name, kind, shared, system, created_at, updated_at) VALUES
           (1, {kim}, 'For everyone', 'manual', 1, '', 0, 0),
           (2, {kim}, 'Kim only', 'manual', 0, '', 0, 0),
           (3, {lee}, 'Lee only', 'manual', 0, '', 0, 0),
           (4, {owner}, 'Owner only', 'manual', 0, '', 0, 0),
           (5, {kim}, 'Watch later', 'manual', 1, 'later-test', 0, 0);
         INSERT INTO collection_items (collection_id, item_id, added_at)
           SELECT c.id, i.id, 0 FROM collections c, items i WHERE i.id IN (10, 20)"
    ))
    .await;
    let names = async |of: ListsOf| -> Vec<Vec<String>> {
        let all = w.library.lists_with(vec![10, 20, 22], of).await.unwrap();
        [10, 20, 22]
            .map(|i| all.get(&i).into_iter().flatten().map(|(_, name)| name.clone()).collect::<Vec<_>>())
            .to_vec()
    };
    let person = |account| ListsOf::Person { account, blocked: BTreeSet::new() };
    let both = |all: &[&str]| -> Vec<Vec<String>> {
        let all: Vec<String> = all.iter().map(|n| (*n).to_owned()).collect();
        vec![all.clone(), all, vec![]]
    };
    assert_eq!(names(person(kim)).await, both(&["For everyone", "Kim only"]), "and the episode isn't in its show's");
    assert_eq!(names(person(lee)).await, both(&["For everyone", "Lee only"]));
    assert_eq!(names(person(owner)).await, both(&["For everyone", "Owner only"]), "nor for an administrator");
    assert_eq!(names(ListsOf::Server).await, both(&["For everyone", "Owner only"]), "the module itself");
    let kept_from = ListsOf::Person { account: lee, blocked: [1].into() };
    assert_eq!(names(kept_from).await, both(&["Lee only"]), "a shared one they may not see");
    let own = ListsOf::Person { account: kim, blocked: [1].into() };
    assert_eq!(names(own).await, both(&["For everyone", "Kim only"]), "their own stays theirs");
}

#[tokio::test]
async fn marks_are_told_for_a_page_at_once_and_what_a_person_set_goes_first() {
    let w = world().await;
    let ids = w.library.put_entries(1, "shelf", vec![entry("1", "One", None), entry("2", "Two", None)]).await.unwrap();
    w.run(&format!(
        "INSERT INTO markers (item_id, kind, start_ms, end_ms, source) VALUES
           ({0}, 'intro', 1000, 2000, 'chapters'), ({0}, 'intro', 5000, 9000, 'manual'),
           ({0}, 'credits', 80000, 90000, 'chapters')",
        ids[0]
    ))
    .await;
    let marks = w.library.intro_and_credits(ids.clone()).await.unwrap();
    assert_eq!(marks[&ids[0]], Marks { intro: Some((5000, 9000)), credits: Some(80000) });
    assert!(!marks.contains_key(&ids[1]));
}

/// An entry's rating holds it to each person's age limit, and one nobody knows is only for those without one.
#[tokio::test]
async fn an_entry_is_held_to_its_rating_and_an_unknown_one_is_refused() {
    let w = world().await;
    let entries = vec![
        entry("1", "For all", Some(("us-tv", "TV-G"))),
        entry("2", "For teens", Some(("us-tv", "TV-14"))),
        entry("3", "Odd value", Some(("us-tv", "TV-XX"))),
        entry("4", "Odd system", Some(("moon", "7"))),
        entry("5", "Not rated", Some(("mpaa", "NR"))),
        entry("6", "No rating", None),
    ];
    let ids = w.library.put_entries(1, "shelf", entries.clone()).await.unwrap();
    let ages = |age, unrated| Some(AgeLimit { age, unrated });
    let all = ["For all", "For teens", "Odd value", "Odd system", "Not rated", "No rating"];
    assert_eq!(w.told_to(&Limits::default()).await, all);
    let lax = Limits { ages: ages(21, true), ..Limits::default() };
    assert_eq!(w.told_to(&lax).await, ["For all", "For teens", "No rating"], "unknown isn't the same as none");
    let strict = Limits { ages: ages(12, false), ..Limits::default() };
    assert_eq!(w.told_to(&strict).await, ["For all"]);
    // A limit for television alone holds what is rated as television, and an unknown rating stays refused.
    let tv = KindAges { tv: ages(7, false), ..KindAges::default() };
    let tv = Limits { kinds: tv, ..Limits::default() };
    assert_eq!(w.told_to(&tv).await, ["For all", "No rating"]);

    // Nobody is told an age that isn't one.
    let odd = Asked { ids: Some(vec![ids[2]]), limit: 1, ..Asked::default() };
    let odd = w.library.told(odd).await.unwrap().remove(0);
    assert_eq!((odd.certificate.as_deref(), odd.min_age), (Some("TV-XX"), None));

    // A rating that changes, or goes, counts from then on.
    let mut entries = entries;
    entries[0].rating = Some(("us-tv".into(), "TV-MA".into()));
    entries[1].rating = None;
    assert_eq!(w.library.put_entries(1, "shelf", entries).await.unwrap(), ids);
    assert_eq!(w.told_to(&lax).await, ["For all", "For teens", "No rating"]);
    assert!(w.told_to(&strict).await.is_empty());
}

#[tokio::test]
async fn filling_a_library_tells_each_title_that_came_changed_or_went_once() {
    let w = world().await;
    let mut events = w.library.events();
    let mut heard = move || {
        let mut all = vec![];
        while let Ok(e) = events.try_recv() {
            if let LibraryEvent::Items { change, items, .. } = &*e {
                all.push((*change, items.clone()));
            }
        }
        all
    };
    let of = |ids: &[i64]| -> Vec<ChangedItem> {
        ids.iter().map(|i| ChangedItem { id: i.to_string(), kind: "program".into() }).collect()
    };
    let ids = w.library.put_entries(1, "shelf", vec![entry("1", "One", None), entry("2", "Two", None)]).await.unwrap();
    assert_eq!(heard(), [(ItemChange::Added, of(&ids))]);
    let now =
        w.library.put_entries(1, "shelf", vec![entry("2", "Second", None), entry("3", "Three", None)]).await.unwrap();
    assert_eq!(
        heard(),
        [
            (ItemChange::Removed, of(&ids[..1])),
            (ItemChange::Added, of(&now[1..])),
            (ItemChange::Changed, of(&now[..1]))
        ]
    );
    w.library.put_entries(1, "shelf", vec![entry("2", "Second", None), entry("3", "Three", None)]).await.unwrap();
    assert!(heard().is_empty(), "the same again is no news");
}

#[tokio::test]
async fn titles_are_told_by_their_library_and_score_and_in_the_order_asked() {
    let w = world().await;
    w.run(
        "INSERT INTO libraries (id, name, kind, created_at) VALUES (2, 'Other', 'shows', 0);
         INSERT INTO items (id, library_id, kind, key, title, sort_title, extra, year, rating, added_at, updated_at)
         VALUES (1, 1, 'movie', 'a', 'Cedar', 'cedar', '{\"moduleKind\":\"disc\"}', 1990, 8.0, 3, 0),
                (2, 1, 'movie', 'b', 'Birch', 'birch', '{}', NULL, 5.0, 2, 0),
                (3, 2, 'movie', 'c', 'Alder', 'alder', '{}', 1980, NULL, 1, 0)",
    )
    .await;
    let ids = async |asked: Asked| -> Vec<i64> {
        w.library.told(Asked { limit: 10, ..asked }).await.unwrap().into_iter().map(|t| t.id).collect()
    };
    assert_eq!(ids(Asked { kind: Some("disc".into()), ..Asked::default() }).await, [1], "by the module's word");
    assert_eq!(ids(Asked { kind: Some("movie".into()), ..Asked::default() }).await, [2, 3], "or the server's");
    assert_eq!(ids(Asked { library_kind: Some("shows".into()), ..Asked::default() }).await, [3]);
    assert_eq!(ids(Asked { min_score: Some(6.0), ..Asked::default() }).await, [1]);
    let by = |sort, desc| Asked { sort: Some(sort), desc, ..Asked::default() };
    assert_eq!(ids(by(ToldSort::Title, false)).await, [3, 2, 1]);
    assert_eq!(ids(by(ToldSort::Added, true)).await, [1, 2, 3]);
    assert_eq!(ids(by(ToldSort::Year, true)).await, [1, 3, 2], "one without a year comes last");
    assert_eq!(ids(Asked { skip: 1, ..by(ToldSort::Score, false) }).await, [1, 3]);
}

/// Filtering and counting by what titles have in common, and by what someone liked, never past their limits.
#[tokio::test]
async fn a_module_filters_and_counts_only_what_the_person_may_see() {
    let w = world().await;
    w.run(
        "INSERT INTO items (id, library_id, kind, key, title, sort_title, year, genres, tags, extra, content_rating,
           min_age, added_at, updated_at) VALUES
           (1, 1, 'movie', 'a', 'A', 'a', 1994, '[\"Drama\"]', '[]', '{\"fields\":{\"shelf.console\":\"snes\"}}', NULL,
            NULL, 0, 0),
           (2, 1, 'movie', 'b', 'B', 'b', 1999, '[\"Drama\",\"War\"]', '[]',
            '{\"fields\":{\"shelf.console\":[\"nes\",\"snes\"]}}', 'R', 17, 0, 0)",
    )
    .await;
    let genre = |v: &str| (ToldFacet::Genre, vec![v.to_owned()]);
    let console = (ToldFacet::named("shelf.console").unwrap(), vec!["nes".to_owned()]);
    let titles = async |asked: Asked| -> Vec<String> {
        w.library.told(Asked { limit: 100, ..asked }).await.unwrap().into_iter().map(|t| t.title).collect()
    };
    assert_eq!(titles(Asked { wanted: vec![genre("War")], ..Asked::default() }).await, ["B"]);
    assert_eq!(titles(Asked { wanted: vec![genre("Drama"), console], ..Asked::default() }).await, ["B"]);

    let by = vec![ToldFacet::Genre, ToldFacet::Decade, ToldFacet::named("shelf.console").unwrap()];
    let (all, counted) = w.library.told_facets(Asked::default(), by.clone()).await.unwrap();
    assert_eq!(all, 2);
    assert_eq!(counted[0], [("Drama".to_owned(), 2), ("War".to_owned(), 1)]);
    assert_eq!(counted[1], [("1990".to_owned(), 2)]);
    assert_eq!(counted[2], [("snes".to_owned(), 2), ("nes".to_owned(), 1)]);

    let child = Limits { ages: Some(AgeLimit { age: 12, unrated: false }), ..Limits::default() };
    let (all, counted) =
        w.library.told_facets(Asked { limits: Some(child.clone()), ..Asked::default() }, by).await.unwrap();
    assert!(all < 2 && counted[0].iter().all(|(word, _)| word != "War"), "nothing is counted that they may not see");

    let owner = w.admin.account.id;
    let mut heard = w.library.events();
    w.library.set_reaction_of(owner, 2, 1).await.unwrap();
    w.library.set_reaction_of(owner, 2, 1).await.unwrap();
    assert_eq!(titles(Asked { reaction: Some((owner, 1)), ..Asked::default() }).await, ["B"]);
    assert!(titles(Asked { reaction: Some((owner, -1)), ..Asked::default() }).await.is_empty());
    assert!(titles(Asked { limits: Some(child), reaction: Some((owner, 1)), ..Asked::default() }).await.is_empty());
    assert_eq!(*heard.try_recv().unwrap(), LibraryEvent::Reaction { item: 2, account: owner, value: 1 });
    assert!(heard.try_recv().is_err(), "the same again isn't told");
}

/// A title is in a smart playlist when its rule picks it, and someone else's own playlist is never named.
#[tokio::test]
async fn a_smart_playlist_is_among_a_titles_collections() {
    let w = world().await;
    w.run(
        "INSERT INTO items (id, library_id, kind, key, title, sort_title, year, added_at, updated_at) VALUES
           (1, 1, 'movie', 'a', 'A', 'a', 1994, 0, 0), (2, 1, 'movie', 'b', 'B', 'b', 2005, 0, 0)",
    )
    .await;
    let new = NewCollection {
        name: "Nineties".into(),
        description: String::new(),
        kind: CollectionKind::Smart,
        rule: Some(CollectionRule { year_from: 1990, year_to: 1999, ..CollectionRule::default() }),
        shared: false,
    };
    w.library.create_collection(&w.admin, new).await.unwrap();
    let held = w.library.lists_with(vec![1, 2], ListsOf::Server).await.unwrap();
    assert_eq!(held.get(&1).map(|l| l[0].1.as_str()), Some("Nineties"));
    assert!(!held.contains_key(&2));
    let kim = w.core.create_account(&w.admin, "Kim", Role::Kids, None, None).await.unwrap().id;
    let theirs = ListsOf::Person { account: kim, blocked: BTreeSet::new() };
    assert!(w.library.lists_with(vec![1, 2], theirs).await.unwrap().is_empty(), "it is the owner's alone");
}

/// A module that was only asked to describe a title gives it a route, and never takes another's.
#[tokio::test]
async fn only_a_module_that_was_asked_gives_a_route_and_never_over_anothers() {
    let w = world().await;
    w.run(
        "INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at) VALUES
           (1, 1, 'movie', 'a', 'A', 'a', 0, 0)",
    )
    .await;
    let set = async |module: &str, route: Option<&str>, owns: bool| {
        w.library.set_module_route(1, route.map(str::to_owned), module.to_owned(), owns).await.unwrap()
    };
    assert!(!set("dvd", Some("/a"), false).await, "nobody asked it");
    w.library.mark_described(1, "dvd".into()).await.unwrap();
    w.library.mark_described(1, "bluray".into()).await.unwrap();
    assert!(set("dvd", Some("/a"), false).await);
    assert!(!set("bluray", Some("/b"), false).await, "another's route");
    assert!(!set("bluray", None, false).await, "nor taken away");
    assert!(set("dvd", Some("/c"), false).await, "its own");
    assert!(set("holder", Some("/h"), true).await, "who owns the item may");
    assert!(!set("dvd", None, false).await);
}

/// What a module puts in its library says whose it is and its word for it, and is asked for by those.
#[tokio::test]
async fn an_entry_says_whose_it_is_and_is_picked_by_the_modules_word() {
    let w = world().await;
    let worded = Entry { module_kind: Some("cd".into()), ..entry("1", "One", None) };
    let ids = w.library.put_entries(1, "shelf", vec![worded, entry("2", "Two", None)]).await.unwrap();
    w.run(
        "INSERT INTO items (id, library_id, kind, key, title, sort_title, extra, identified_by, added_at, updated_at)
         VALUES (90, 1, 'video', 'o', 'Other', 'other', '{\"moduleWord\":\"cd\"}', 'another', 0, 0)",
    )
    .await;
    let told = async |asked: Asked| w.library.told(Asked { limit: 10, ..asked }).await.unwrap();
    let one = told(Asked { ids: Some(vec![ids[0]]), ..Asked::default() }).await.remove(0);
    assert_eq!(
        (one.kind.as_str(), one.identified_by.as_deref(), one.module_kind.as_deref()),
        ("program", Some("shelf"), Some("cd")),
        "its kind stays the one it was put with"
    );
    let word = Some("cd".to_owned());
    let of = |module: &str, held: Vec<i64>| Some((module.to_owned(), held));
    let picked: Vec<i64> = told(Asked { module: of("shelf", vec![1]), module_kind: word.clone(), ..Asked::default() })
        .await
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(picked, [ids[0]]);
    assert_eq!(told(Asked { module: of("shelf", vec![1]), ..Asked::default() }).await.len(), 2, "not another's");
    assert_eq!(told(Asked { module_kind: word, ..Asked::default() }).await.len(), 2, "every module's");
    let theirs = told(Asked { ids: Some(vec![90]), ..Asked::default() }).await.remove(0);
    assert_eq!(theirs.identified_by.as_deref(), Some("another"), "not relabelled");
}

fn rate(system: &str, value: &str) -> Edit {
    Edit { rating: Some((system.into(), value.into())), ..Edit::default() }
}

/// A rating given to an item later holds as one it was put with does, for a game and for a film, and one with no rating
/// follows the setting for unrated titles, for both alike.
#[tokio::test]
async fn a_rating_given_later_holds_at_once_for_games_as_for_films() {
    let w = world().await;
    w.run("INSERT INTO libraries (id, name, kind, created_at) VALUES (2, 'Games', 'games', 0)").await;
    let ages = |age, unrated| Some(AgeLimit { age, unrated });
    let kids = |unrated| Limits { ages: ages(12, unrated), ..Limits::default() };
    for library in [1, 2] {
        let id = w.library.put_entries(library, "shelf", vec![entry("1", "One", None)]).await.unwrap()[0];
        let there = async |limits: Limits| w.told_to(&limits).await.contains(&"One".to_owned());
        assert!(there(kids(true)).await && !there(kids(false)).await, "with no rating the setting decides: {library}");
        for (system, value, under) in [
            ("pegi", "7", true),
            ("pegi", "18", false),
            ("age", "12", true),
            ("age", "16", false),
            ("moon", "7", false),
            ("us-tv", "TV-XX", false),
            ("age", "young", false),
        ] {
            w.library.edit_for_module(id, rate(system, value)).await.unwrap();
            for unrated in [true, false] {
                assert_eq!(there(kids(unrated)).await, under, "{library}: {system} {value}, unrated {unrated}");
            }
            assert!(there(Limits::default()).await, "a grown-up has every one");
        }
        // The next time the library is filled without a rating, the one the item was given stays.
        w.library.edit_for_module(id, rate("age", "16")).await.unwrap();
        w.library.put_entries(library, "shelf", vec![entry("1", "One", None)]).await.unwrap();
        assert!(!there(kids(true)).await, "{library}");
        w.library.put_entries(library, "shelf", vec![entry("1", "One", Some(("age", "6")))]).await.unwrap();
        assert!(there(kids(false)).await, "an entry's own rating replaces it: {library}");
        w.library.put_entries(library, "shelf", vec![]).await.unwrap();
    }
    // A limit for games alone holds a game by it, and no film.
    let film = w.library.put_entries(1, "shelf", vec![entry("1", "Film", None)]).await.unwrap()[0];
    let game = w.library.put_entries(2, "shelf", vec![entry("1", "Game", None)]).await.unwrap()[0];
    for id in [film, game] {
        w.library.edit_for_module(id, rate("age", "16")).await.unwrap();
    }
    let games = Limits { kinds: KindAges { game: ages(12, true), ..KindAges::default() }, ..Limits::default() };
    assert_eq!(w.told_to(&games).await, ["Film"]);
}

/// What an administrator chose stays, whatever the module says after: with an edit, and with the whole library.
#[tokio::test]
async fn a_rating_an_administrator_chose_stays() {
    let w = world().await;
    let kids = Limits { ages: Some(AgeLimit { age: 12, unrated: true }), ..Limits::default() };
    for (n, chosen) in [r#"sources = '{"contentRating":"you"}'"#, r#"locks = '["contentRating"]'"#].iter().enumerate() {
        let rated = entry("1", "One", Some(("age", "6")));
        let id = w.library.put_entries(1, "shelf", vec![rated.clone()]).await.unwrap()[0];
        w.run(&format!("UPDATE items SET content_rating = '18', min_age = 18, {chosen} WHERE id = {id}")).await;
        let both = Edit { title: Some("Another".into()), ..rate("age", "3") };
        assert!(matches!(w.library.edit_for_module(id, both).await, Err(Error::Fixed(_))), "{n}");
        let one = Asked { ids: Some(vec![id]), limit: 1, ..Asked::default() };
        let told = w.library.told(one).await.unwrap().remove(0);
        assert_eq!((told.title.as_str(), told.min_age), ("One", Some(18)), "all of it or nothing");
        w.library.put_entries(1, "shelf", vec![rated]).await.unwrap();
        assert!(w.told_to(&kids).await.is_empty(), "{n}");
        w.library.put_entries(1, "shelf", vec![]).await.unwrap();
    }
}

/// A picture an administrator set stays, whether a module offers another or takes it away.
#[tokio::test]
async fn a_picture_an_administrator_chose_stays() {
    let w = world().await;
    let id = w.library.put_entries(1, "shelf", vec![entry("1", "One", None)]).await.unwrap()[0];
    let set = |at: Option<&str>| w.library.set_module_picture(id, "poster".into(), at.map(str::to_owned));
    assert_eq!(set(Some("/own")).await.unwrap(), None);
    assert_eq!(set(Some("/newer")).await.unwrap().as_deref(), Some("/own"), "its own it may change");
    w.run("UPDATE item_pictures SET source = 'you'").await;
    assert!(matches!(set(Some("/other")).await, Err(Error::Fixed(_))));
    assert!(matches!(set(None).await, Err(Error::Fixed(_))));
}

/// A module's picture is shown from the server's own folder for them, by its name alone, and from nowhere else.
#[tokio::test]
async fn a_modules_picture_comes_from_its_folder_only() {
    let w = world().await;
    let id = w.library.put_entries(1, "shelf", vec![entry("1", "One", None)]).await.unwrap()[0];
    let dir = tempfile::tempdir().unwrap();
    let (kept, outside) = (dir.path().join("module-pictures"), dir.path().join("private.jpg"));
    std::fs::create_dir_all(&kept).unwrap();
    std::fs::write(&outside, "not theirs").unwrap();
    std::fs::write(kept.join("one.jpg"), "a cover").unwrap();
    let at = async |location: &std::path::Path| {
        let location = location.to_string_lossy().into_owned();
        w.library.set_module_picture(id, "poster".into(), Some(location)).await.unwrap();
        w.library.module_picture_at(id, "poster".into()).await.unwrap()
    };
    assert_eq!(at(&kept.join("one.jpg")).await, None, "no folder is known yet");
    w.library.keep_module_pictures_in(kept.clone());
    assert_eq!(at(&kept.join("one.jpg")).await, Some(kept.join("one.jpg")));
    assert_eq!(at("/before/the/move/one.jpg".as_ref()).await, Some(kept.join("one.jpg")));
    for wrong in [outside.clone(), kept.join("../private.jpg"), kept.join(".."), kept.join("none.jpg")] {
        assert_eq!(at(&wrong).await, None, "{}", wrong.display());
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, kept.join("link.jpg")).unwrap();
        assert_eq!(at(&kept.join("link.jpg")).await, None, "a link out of it");
    }
}

/// Only what no item has any more is taken away, and nothing that was made a moment ago.
#[tokio::test]
async fn pictures_nobody_has_any_more_are_swept() {
    let w = world().await;
    let id = w.library.put_entries(1, "shelf", vec![entry("1", "One", None)]).await.unwrap()[0];
    let dir = tempfile::tempdir().unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    for (name, aged) in [("has.jpg", true), ("left.jpg", true), ("new.jpg", false)] {
        let f = std::fs::File::create(dir.path().join(name)).unwrap();
        if aged {
            f.set_modified(old).unwrap();
        }
    }
    let has = dir.path().join("has.jpg").to_string_lossy().into_owned();
    w.library.set_module_picture(id, "poster".into(), Some(has)).await.unwrap();
    assert_eq!(w.library.sweep_module_pictures().await.unwrap(), 0, "no folder is known yet");
    w.library.keep_module_pictures_in(dir.path().to_owned());
    assert_eq!(w.library.sweep_module_pictures().await.unwrap(), 1);
    let left = |n: &str| dir.path().join(n).exists();
    assert!(left("has.jpg") && !left("left.jpg") && left("new.jpg"));
}

/// Writing a title's details again, as looking it up does, loses no rating of its module's: not even one nobody knows,
/// which would leave the title as one without any.
#[tokio::test]
async fn a_modules_rating_outlives_the_details_being_written_again() {
    let w = world().await;
    let kids = Limits { ages: Some(AgeLimit { age: 12, unrated: true }), ..Limits::default() };
    let film = Entry { kind: "movie".into(), ..entry("1", "One", None) };
    let id = w.library.put_entries(1, "shelf", vec![film]).await.unwrap()[0];
    w.library.edit_for_module(id, rate("moon", "7")).await.unwrap();
    for kind in ["show", "movie"] {
        assert!(w.library.set_kind(id, kind.into()).await.unwrap().is_some());
        assert!(w.told_to(&kids).await.is_empty(), "as a {kind}");
    }
    // What a service says of it in the meantime is written over by the module's.
    w.run(&format!("UPDATE items SET content_rating = 'G', min_age = 0 WHERE id = {id}")).await;
    w.library.set_kind(id, "show".into()).await.unwrap();
    assert!(w.told_to(&kids).await.is_empty());
}

/// A module makes the rating of a service or a file stricter and never looser, however it gives its own, and may take
/// back only what it said itself.
#[tokio::test]
async fn a_module_never_loosens_what_something_else_said() {
    let w = world().await;
    let film = |rating| Entry { kind: "movie".into(), ..entry("1", "One", rating) };
    let id = w.library.put_entries(1, "shelf", vec![film(None)]).await.unwrap()[0];
    let age = async || {
        let one = Asked { ids: Some(vec![id]), limit: 1, ..Asked::default() };
        w.library.told(one).await.unwrap().remove(0).min_age
    };
    w.run(&format!(
        "UPDATE items SET content_rating = 'R', min_age = 17, sources = '{{\"contentRating\":\"tmdb\"}}' WHERE id = {id}"
    ))
    .await;
    for (value, held) in [("3", 17), ("18", 18), ("6", 17)] {
        w.library.edit_for_module(id, rate("age", value)).await.unwrap();
        assert_eq!(age().await, Some(held), "given to the item: {value}");
        w.library.set_kind(id, "show".into()).await.unwrap();
        w.library.set_kind(id, "movie".into()).await.unwrap();
        assert_eq!(age().await, Some(held), "with its details written again: {value}");
    }
    for (value, held) in [("3", 17), ("18", 18), ("6", 17)] {
        w.library.put_entries(1, "shelf", vec![film(Some(("age", value)))]).await.unwrap();
        assert_eq!(age().await, Some(held), "given with the entries: {value}");
    }
    w.library.put_entries(1, "shelf", vec![film(None)]).await.unwrap();
    assert_eq!(age().await, Some(17), "with none of the module's the other stays");
}

/// The rating that is kept for the next item of a file.
async fn rating_of_file(w: &World, file: &std::path::Path) -> Option<(String, String)> {
    let path = file.to_string_lossy().into_owned();
    let sql = "SELECT system, value FROM file_ratings WHERE path = ?1";
    let read = move |c: &wms_db::rusqlite::Connection| {
        Ok::<_, wms_library::Error>(c.query_row(sql, [&path], |r| Ok((r.get(0)?, r.get(1)?))).ok())
    };
    w.db.read(read).await.unwrap()
}

/// An administrator's rating of a file's own item goes with the file, whatever its module says of the entry.
#[tokio::test]
async fn an_entry_takes_in_what_an_administrator_chose_for_its_file() {
    let w = world().await;
    w.run(
        "INSERT INTO items (id, library_id, kind, key, title, sort_title, content_rating, min_age, sources, added_at, updated_at)
         VALUES (10, 1, 'movie', 'a', 'From the file', 'a', '18', 18, '{\"contentRating\":\"you\"}', 0, 0);
         INSERT INTO media_files (item_id, part, path, size, modified) VALUES (10, 0, '/x/one.mp3', 3, 0);",
    )
    .await;
    let taking = Entry { file: Some("/x/one.mp3".into()), ..entry("1", "Episode", Some(("age", "3"))) };
    let young = Limits { ages: Some(AgeLimit { age: 7, unrated: true }), ..Limits::default() };
    for _ in 0..2 {
        w.library.put_entries(1, "shelf", vec![taking.clone()]).await.unwrap();
        assert!(w.told_to(&young).await.is_empty());
    }
}

/// A file a module wrote becomes its entry's, keeps the limit it came with, and is let go again. What the scan made of
/// other files is left as it is.
#[tokio::test]
async fn an_entry_takes_in_a_file_and_never_loses_its_limit_by_it() {
    let w = world().await;
    let dir = tempfile::tempdir().unwrap();
    let (mine, theirs) = (dir.path().join("one.mp3"), dir.path().join("theirs.mp3"));
    std::fs::write(&mine, b"one").unwrap();
    w.run(
        "INSERT INTO items (id, library_id, kind, key, title, sort_title, content_rating, min_age, added_at, updated_at)
         VALUES (10, 1, 'movie', 'a', 'From the file', 'a', 'R', 17, 0, 0),
           (11, 1, 'movie', 'b', 'Theirs', 'b', NULL, NULL, 0, 0)",
    )
    .await;
    w.run(&format!(
        "INSERT INTO media_files (item_id, part, path, size, modified) VALUES
           (10, 0, '{}', 3, 0), (11, 0, '{}', 6, 0)",
        mine.display(),
        theirs.display()
    ))
    .await;
    let taking = Entry { file: Some(mine.clone()), ..entry("1", "Episode", None) };
    let ids = w.library.put_entries(1, "shelf", vec![taking.clone()]).await.unwrap();
    let held = || async { w.library.item_at(mine.to_string_lossy().into_owned()).await.unwrap() };
    assert_eq!(held().await, Some(ids[0]), "the item of the file it made by itself is gone");
    let everyone = Limits::default();
    assert_eq!(w.told_to(&everyone).await, ["Theirs", "Episode"]);
    let young = Limits { ages: Some(AgeLimit { age: 7, unrated: true }), ..Limits::default() };
    for _ in 0..2 {
        w.library.put_entries(1, "shelf", vec![taking.clone()]).await.unwrap();
        assert!(!w.told_to(&young).await.contains(&"Episode".to_owned()), "the file's rating stays");
    }
    // Let go, it is the scan's to make an item of again, which is held to the same.
    w.library.put_entries(1, "shelf", vec![entry("1", "Episode", None)]).await.unwrap();
    assert_eq!(held().await, None);
    assert_eq!(rating_of_file(&w, &mine).await, Some(("age".into(), "17".into())));
    w.library.put_entries(1, "shelf", vec![taking.clone()]).await.unwrap();
    assert!(!w.told_to(&young).await.contains(&"Episode".to_owned()), "and so is an entry that takes it in later");
    w.library.file_deleted(mine.to_string_lossy().into_owned()).await.unwrap();
    assert_eq!((held().await, w.told_to(&everyone).await.len()), (None, 2), "the entry stays, without it");
    w.library.put_entries(1, "shelf", vec![]).await.unwrap();
    assert_eq!(w.told_to(&everyone).await, ["Theirs"]);
}

/// What a module says of its titles is kept under its own name, however it says it, and found and counted there.
#[tokio::test]
async fn what_a_module_describes_is_kept_as_its_own_and_discs_are_found() {
    let w = world().await;
    w.run(
        "INSERT INTO items (id, library_id, kind, key, title, sort_title, extra, match_state, identified_by, added_at, updated_at)
         VALUES
           (1, 1, 'game', 'a', 'A', 'a', '{}', 'unmatched', 'shelf', 0, 0),
           (2, 1, 'game', 'b', 'B', 'b', '{\"facets\":{\"console\":\"snes\"}}', 'unmatched', 'shelf', 0, 0),
           (3, 1, 'movie', 'c', 'C', 'c', '{\"disc\":{\"format\":\"dvd\",\"source\":\"image\"}}', 'unmatched', NULL, 0, 0),
           (4, 1, 'movie', 'd', 'D', 'd', '{\"disc\":{\"format\":\"bluray\",\"source\":\"folder\"}}', 'unmatched', NULL, 0, 0)",
    )
    .await;
    let fields = [("console", "nes"), ("shelf.reading", "rtl"), ("other.secret", "x")];
    let fields = fields.map(|(k, v)| (k.to_owned(), v.into())).into();
    let said = wms_library::Description { fields, ..Default::default() };
    w.library.apply_description(1, "shelf".into(), said).await.unwrap();
    let all = w.library.told(Asked { limit: 10, ..Asked::default() }).await.unwrap();
    let names: Vec<_> = all[0].fields.keys().map(String::as_str).collect();
    assert_eq!(names, ["shelf.console", "shelf.other.secret", "shelf.reading"], "never as another module's");
    assert_eq!(all[1].fields["shelf.console"], "snes");
    assert_eq!(w.library.reading_direction(1).await.unwrap().as_deref(), Some("rtl"));

    let having = |facet: &str, value: &str| Asked {
        wanted: vec![(ToldFacet::named(facet).unwrap(), vec![value.to_owned()])],
        limit: 10,
        ..Asked::default()
    };
    for (facet, value, wanted) in [
        ("shelf.console", "nes", vec![1]),
        ("shelf.console", "snes", vec![2]),
        ("other.console", "snes", vec![]),
        ("disc", "dvd-iso", vec![3]),
        ("disc", "bluray-folder", vec![4]),
    ] {
        let found = w.library.told(having(facet, value)).await.unwrap();
        assert_eq!(found.iter().map(|t| t.id).collect::<Vec<_>>(), wanted, "{facet} {value}");
    }
}

#[tokio::test]
async fn a_commercial_off_the_menus_is_told_by_number_and_still_held_to_limits() {
    let w = world().await;
    w.run("INSERT INTO libraries (id, name, kind, created_at) VALUES (2, 'Breaks', 'commercials', 0)").await;
    let ids = w.library.put_entries(2, "shelf", vec![entry("1", "A break", Some(("us-tv", "TV-14")))]).await.unwrap();
    let film = w.library.put_entries(1, "shelf", vec![entry("2", "Hidden film", None)]).await.unwrap();
    w.run("UPDATE items SET hidden = 1").await;
    assert!(w.told_to(&Limits::default()).await.is_empty(), "off every list");
    let by_number =
        |limits: Limits| Asked { limits: Some(limits), ids: Some(vec![ids[0], film[0]]), limit: 2, ..Asked::default() };
    let told = w.library.told(by_number(Limits::default())).await.unwrap();
    assert_eq!(told.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["A break"], "nothing else that is hidden");
    let strict = Limits { ages: Some(AgeLimit { age: 7, unrated: false }), ..Limits::default() };
    assert!(w.library.told(by_number(strict)).await.unwrap().is_empty());
}
