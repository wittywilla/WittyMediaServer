// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a show, an artist, an album or a playlist puts in the queue, in which order, and what it never lets through.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{AgeLimit, Core, Limits, Role, Viewer};
use wms_db::Db;
use wms_library::{CollectionKind, CollectionPlay, Error, Library, NewCollection, Place, Queue, QueueStart};

const HERE: wms_core::Origin = wms_core::Origin {
    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
    here: true,
    home: true,
    secure: false,
    proxied: false,
};

struct World {
    _dir: tempfile::TempDir,
    db: Db,
    core: Core,
    library: Library,
    me: Viewer,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let signed =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let me = core.viewer(&signed.token).await.unwrap().unwrap();
    core.finish_first_run("0.10.0").await.unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    World { _dir: dir, db, core, library, me }
}

/// A title to put in the library.
#[derive(Clone, Copy, Default)]
struct New {
    kind: &'static str,
    title: &'static str,
    parent: Option<i64>,
    disc: Option<i64>,
    number: Option<i64>,
    year: Option<i64>,
    age: Option<i64>,
}

async fn add(w: &World, new: New) -> i64 {
    w.db.write(move |tx| {
        tx.execute("INSERT OR IGNORE INTO libraries (id, name, kind, created_at) VALUES (1, 'Mixed', 'music', 0)", [])?;
        tx.execute(
            "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, disc_number, number, year, min_age,
               runtime_ms, added_at, updated_at)
             VALUES (1, ?1, ?2, ?3 || coalesce(?1, 0), ?3, lower(?3), ?4, ?5, ?6, ?7, 1000, 1, 0)",
            wms_db::rusqlite::params![new.parent, new.kind, new.title, new.disc, new.number, new.year, new.age],
        )?;
        Ok::<_, Error>(tx.last_insert_rowid())
    })
    .await
    .unwrap()
}

/// Someone with an age limit of 7, unrated titles left out.
async fn child(w: &World) -> Viewer {
    w.core.create_account(&w.me, "Little", Role::Kids, None, None).await.unwrap();
    let signed = w.core.sign_in("Little", None, None, "test".into(), HERE).await.unwrap();
    let mut child = w.core.viewer(&signed.token).await.unwrap().unwrap();
    child.limits = Limits { ages: Some(AgeLimit { age: 7, unrated: false }), ..Limits::default() };
    child
}

fn titles(q: &Queue) -> Vec<&str> {
    q.items.iter().map(|e| e.title.as_str()).collect()
}

async fn start(w: &World, who: &Viewer, items: &[i64], start: Option<usize>, shuffle: bool) -> Result<Queue, Error> {
    let version = w.library.queue(who).await.unwrap().version;
    w.library.queue_start(who, version, QueueStart::Items { items: items.to_vec(), start, shuffle }).await
}

async fn list(w: &World, who: &Viewer, items: &[i64]) -> i64 {
    let new = NewCollection {
        name: "Mix".into(),
        description: String::new(),
        kind: CollectionKind::Manual,
        shared: false,
        rule: None,
    };
    let list = w.library.create_collection(who, new).await.unwrap();
    w.library.add_to_collection(who, list.id, items).await.unwrap();
    list.id
}

#[tokio::test]
async fn everything_comes_in_its_natural_order() {
    let w = world().await;
    let artist = add(&w, New { kind: "artist", title: "Singer", ..New::default() }).await;
    let later =
        add(&w, New { kind: "album", title: "A later one", parent: Some(artist), year: Some(2010), ..New::default() })
            .await;
    let first =
        add(&w, New { kind: "album", title: "The first", parent: Some(artist), year: Some(2001), ..New::default() })
            .await;
    let song = |title, parent, disc, number| New {
        kind: "track",
        title,
        parent: Some(parent),
        disc,
        number,
        ..New::default()
    };
    add(&w, song("Later 1", later, None, Some(1))).await;
    add(&w, song("Disc 2 song 1", first, Some(2), Some(1))).await;
    add(&w, song("Disc 1 song 2", first, Some(1), Some(2))).await;
    add(&w, song("No number", first, Some(1), None)).await;
    add(&w, song("Disc 1 song 1", first, None, Some(1))).await;
    let of_artist = start(&w, &w.me, &[artist], None, false).await.unwrap();
    let whole = ["Disc 1 song 1", "Disc 1 song 2", "No number", "Disc 2 song 1", "Later 1"];
    assert_eq!(titles(&of_artist), whole);
    // Which of what was asked plays first.
    let second = start(&w, &w.me, &[later, first], Some(1), false).await.unwrap();
    let current = second.items.iter().find(|e| Some(e.entry_id) == second.current).unwrap();
    assert_eq!(current.title, "Disc 1 song 1");

    let show = add(&w, New { kind: "show", title: "Series", ..New::default() }).await;
    for (season, title) in [(0, "Special"), (2, "Second"), (1, "First")] {
        let s =
            add(&w, New { kind: "season", title, parent: Some(show), number: Some(season), ..New::default() }).await;
        add(&w, New { kind: "episode", title, parent: Some(s), number: Some(1), ..New::default() }).await;
    }
    let q = start(&w, &w.me, &[show], None, false).await.unwrap();
    assert_eq!(titles(&q), ["First", "Second", "Special"], "the specials come last");
    // To play next, and at the end.
    let q = w.library.queue_add(&w.me, q.version, vec![later], Place::Next).await.unwrap();
    assert_eq!(titles(&q), ["First", "Later 1", "Second", "Special"]);
}

#[tokio::test]
async fn shuffled_has_every_title_once_and_starts_with_the_one_that_was_asked() {
    let w = world().await;
    let album = add(&w, New { kind: "album", title: "Record", ..New::default() }).await;
    let mut songs = Vec::new();
    for n in 1..=9 {
        let title = ["a", "b", "c", "d", "e", "f", "g", "h", "i"][n as usize - 1];
        songs.push(add(&w, New { kind: "track", title, parent: Some(album), number: Some(n), ..New::default() }).await);
    }
    let q = start(&w, &w.me, &[album], None, true).await.unwrap();
    assert!(q.shuffle);
    assert_eq!(q.current, Some(q.items[0].entry_id));
    let mut all: Vec<i64> = q.items.iter().map(|e| e.item_id).collect();
    all.sort_unstable();
    assert_eq!(all, songs);
    let q = start(&w, &w.me, &songs, Some(4), true).await.unwrap();
    assert_eq!((q.items[0].item_id, q.items.len()), (songs[4], 9));
}

#[tokio::test]
async fn nothing_a_profile_may_not_see_comes_in_at_any_step() {
    let w = world().await;
    let kid = child(&w).await;
    let fine = Some(0);
    let show = add(&w, New { kind: "show", title: "Series", age: fine, ..New::default() }).await;
    let season =
        add(&w, New { kind: "season", title: "One", parent: Some(show), number: Some(1), age: fine, ..New::default() })
            .await;
    let episode = |title, age, number| New {
        kind: "episode",
        title,
        parent: Some(season),
        number: Some(number),
        age,
        ..New::default()
    };
    add(&w, episode("Gentle", fine, 1)).await;
    let scary = add(&w, episode("Scary", Some(16), 2)).await;
    let gone = add(&w, episode("Gone", fine, 3)).await;
    let hidden = add(&w, episode("Hidden", fine, 4)).await;
    w.db.write(move |tx| {
        tx.execute("UPDATE items SET missing = 1 WHERE id = ?1", [gone])?;
        tx.execute("UPDATE items SET hidden = 1 WHERE id = ?1", [hidden])?;
        Ok::<_, Error>(())
    })
    .await
    .unwrap();
    // A show for grown-ups, whose episode says nothing bad about itself.
    let late = add(&w, New { kind: "show", title: "Late", age: Some(16), ..New::default() }).await;
    let part =
        add(&w, New { kind: "season", title: "Late one", parent: Some(late), number: Some(1), ..New::default() }).await;
    let inside =
        add(&w, New { kind: "episode", title: "Inside", parent: Some(part), number: Some(1), ..New::default() }).await;

    let everything = [show, season, scary, gone, hidden, late, part, inside];
    let q = start(&w, &kid, &everything, None, false).await.unwrap();
    assert_eq!(titles(&q), ["Gentle", "Gentle"], "once for the show and once for the season");
    let q = start(&w, &kid, &everything, Some(5), true).await.unwrap();
    assert_eq!(titles(&q), ["Gentle", "Gentle"]);
    let q = w.library.queue_add(&kid, q.version, vec![late, inside], Place::End).await.unwrap();
    assert_eq!(q.items.len(), 2);
    let q = start(&w, &w.me, &[show, late], None, false).await.unwrap();
    assert_eq!(titles(&q), ["Gentle", "Scary", "Inside"], "the owner has them, but nothing missing or hidden");
}

#[tokio::test]
async fn a_playlist_is_queued_as_its_viewer_sees_it() {
    let w = world().await;
    let kid = child(&w).await;
    let film = |title, age| New { kind: "movie", title, age: Some(age), ..New::default() };
    let (one, two) = (add(&w, film("One", 0)).await, add(&w, film("Two", 0)).await);
    let scary = add(&w, film("Scary", 16)).await;
    let mine = list(&w, &w.me, &[two, scary, one]).await;
    let play = |first, shuffle| CollectionPlay::Start { first, shuffle };
    let q = w.library.queue_collection(&w.me, 0, mine, play(None, false)).await.unwrap();
    assert_eq!(titles(&q), ["Two", "Scary", "One"]);
    let q = w.library.queue_collection(&w.me, q.version, mine, play(Some(one), false)).await.unwrap();
    assert_eq!(q.current, Some(q.items[2].entry_id));
    let q = w.library.queue_collection(&w.me, q.version, mine, CollectionPlay::Add(Place::End)).await.unwrap();
    assert_eq!(q.items.len(), 6);
    let wrong = w.library.queue_collection(&w.me, q.version, mine, play(Some(999), false)).await;
    assert!(matches!(wrong, Err(Error::Invalid { .. })), "{wrong:?}");

    // Somebody else's own list isn't there.
    let private = w.library.queue_collection(&kid, 0, mine, play(None, false)).await;
    assert!(matches!(private, Err(Error::NotFound)), "{private:?}");
    w.db.write(move |tx| {
        tx.execute("UPDATE collections SET shared = 1 WHERE id = ?1", [mine])?;
        Ok::<_, Error>(())
    })
    .await
    .unwrap();
    // One that is shared comes without what the viewer may not see, and a start there tells nothing of it.
    let hidden = w.library.queue_collection(&kid, 0, mine, play(Some(scary), false)).await;
    assert!(matches!(hidden, Err(Error::Invalid { .. })), "{hidden:?}");
    let q = w.library.queue_collection(&kid, 0, mine, play(None, false)).await.unwrap();
    assert_eq!(titles(&q), ["Two", "One"]);
}

#[tokio::test]
async fn more_than_a_queue_holds_is_refused_and_the_queue_stays() {
    let w = world().await;
    let film = add(&w, New { kind: "movie", title: "Film", ..New::default() }).await;
    let album = add(&w, New { kind: "album", title: "Endless", ..New::default() }).await;
    w.db.write(move |tx| {
        tx.execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1001)
             INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, number, runtime_ms, added_at, updated_at)
             SELECT 1, ?1, 'track', 'song ' || i, 'Song', 'song', i, 1000, 1, 0 FROM n",
            [album],
        )?;
        Ok::<_, Error>(())
    })
    .await
    .unwrap();
    start(&w, &w.me, &[film], None, false).await.unwrap();
    assert!(matches!(start(&w, &w.me, &[album], None, false).await, Err(Error::Full)));
    assert_eq!(titles(&w.library.queue(&w.me).await.unwrap()), ["Film"]);
}
