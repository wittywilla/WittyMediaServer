// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What plays next, and how much of what has played a queue keeps, over generated titles.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};

use wms_core::{Core, Viewer};
use wms_db::Db;
use wms_library::{Error, Library, Place, PlayAll, QueueStart, Reason};

const HERE: wms_core::Origin = wms_core::Origin {
    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
    here: true,
    home: true,
    secure: false,
    proxied: false,
};

struct World {
    core: Core,
    _dir: tempfile::TempDir,
    db: Db,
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
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    World { core, _dir: dir, db, library, me }
}

struct Tree {
    films: Vec<i64>,
    /// Two seasons of two episodes each.
    episodes: Vec<i64>,
    /// An artist, an album and three songs.
    tracks: Vec<i64>,
}

async fn seed(w: &World) -> Tree {
    w.db.write(|tx| {
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Mixed', 'movies', 0)", [])?;
        let add = |kind: &str, title: &str, parent: Option<i64>, number: Option<i64>| -> i64 {
            tx.execute(
                "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, number, runtime_ms,
                       added_at, updated_at) VALUES (1, ?1, ?2, ?3, ?3, lower(?3), ?4, 1000, 1, 0)",
                wms_db::rusqlite::params![parent, kind, title, number],
            )
            .unwrap();
            tx.last_insert_rowid()
        };
        let films = vec![add("movie", "One", None, None), add("movie", "Two", None, None)];
        let show = add("show", "Series", None, None);
        let mut episodes = Vec::new();
        for season in 1..=2 {
            let s = add("season", &format!("Season {season}"), Some(show), Some(season));
            for e in 1..=2 {
                episodes.push(add("episode", &format!("S{season}E{e}"), Some(s), Some(e)));
            }
        }
        let artist = add("artist", "Singer", None, None);
        let album = add("album", "Record", Some(artist), None);
        let tracks = (1..=3).map(|n| add("track", &format!("Song {n}"), Some(album), Some(n))).collect();
        Ok::<_, Error>(Tree { films, episodes, tracks })
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn what_plays_next_is_the_queue_then_the_collection_then_the_episode_or_song() {
    let w = world().await;
    let t = seed(&w).await;
    let session = w.me.session;
    // Episodes: the next one, and over to the next season; none after the last.
    let next = |item: i64| w.library.next_for(&w.me, session, item, None);
    let e = next(t.episodes[0]).await.unwrap().unwrap();
    assert_eq!((e.item_id, e.reason, e.autoplay, e.countdown_sec), (t.episodes[1], Reason::Episode, true, 8));
    assert_eq!(e.subtitle.as_deref(), Some("Series \u{b7} S1E2"));
    assert_eq!(next(t.episodes[1]).await.unwrap().unwrap().item_id, t.episodes[2]);
    assert!(next(t.episodes[3]).await.unwrap().is_none());
    // Songs go on without a count.
    let song = next(t.tracks[0]).await.unwrap().unwrap();
    assert_eq!((song.item_id, song.reason, song.countdown_sec), (t.tracks[1], Reason::Album, 0));
    assert_eq!(song.subtitle.as_deref(), Some("Singer"));
    assert!(next(t.tracks[2]).await.unwrap().is_none());
    assert!(next(t.films[0]).await.unwrap().is_none());
    // A collection being played through comes before the episode.
    let list = w
        .library
        .create_collection(
            &w.me,
            wms_library::NewCollection {
                name: "Mix".into(),
                description: String::new(),
                kind: wms_library::CollectionKind::Manual,
                shared: false,
                rule: None,
            },
        )
        .await
        .unwrap();
    w.library.add_to_collection(&w.me, list.id, &[t.episodes[0], t.films[1]]).await.unwrap();
    let c = w.library.next_for(&w.me, session, t.episodes[0], Some(list.id)).await.unwrap().unwrap();
    assert_eq!((c.item_id, c.reason, c.entry_id), (t.films[1], Reason::Collection, None));
    // The queue comes first of all.
    let q = w.library.queue(&w.me).await.unwrap();
    let started = w
        .library
        .queue_start(
            &w.me,
            q.version,
            QueueStart::Items { items: vec![t.episodes[0], t.tracks[2], t.films[0]], start: None, shuffle: false },
        )
        .await
        .unwrap();
    let q = w.library.next_for(&w.me, session, t.episodes[0], Some(list.id)).await.unwrap().unwrap();
    assert_eq!((q.item_id, q.reason, q.entry_id), (t.tracks[2], Reason::Queue, Some(started.items[1].entry_id)));
    // The end of the queue falls through to what is after the episode.
    let last = w.library.next_for(&w.me, session, t.films[0], None).await.unwrap();
    assert!(last.is_none());
}

#[tokio::test]
async fn only_the_last_hundred_played_stay_and_a_session_that_ends_takes_its_queue() {
    let w = world().await;
    let t = seed(&w).await;
    let many = vec![t.films[0]; 150];
    let q = w.library.queue(&w.me).await.unwrap();
    let mut q = w
        .library
        .queue_start(&w.me, q.version, QueueStart::Items { items: many, start: None, shuffle: false })
        .await
        .unwrap();
    // Play through them one by one: each one that is left behind counts as played.
    for _ in 0..140 {
        let from = q.current.unwrap();
        match w.library.queue_advance(&w.me, Some(q.version), wms_library::Direction::Next, from).await.unwrap() {
            wms_library::Advance::Moved(next, _) => q = next,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(q.items.iter().filter(|e| e.played).count(), 100);
    assert_eq!(q.items.len(), 110);
    let more = w.library.queue_add(&w.me, q.version, vec![t.films[1]], Place::End).await.unwrap();
    assert_eq!(more.items.len(), 111);
    // The queue is stored with its session and nowhere else.
    let rows = |sql: &'static str| w.db.read(move |c| Ok::<_, Error>(c.query_row(sql, [], |r| r.get::<_, i64>(0))?));
    assert_eq!(rows("SELECT count(*) FROM queues").await.unwrap(), 1);
    let session = w.me.session;
    w.db.write(move |tx| Ok::<_, Error>(tx.execute("DELETE FROM sessions WHERE id = ?1", [session])?)).await.unwrap();
    assert_eq!(rows("SELECT count(*) FROM queues").await.unwrap(), 0);
    assert_eq!(rows("SELECT count(*) FROM queue_entries").await.unwrap(), 0);
}

#[tokio::test]
async fn play_all_is_within_the_viewers_limits_and_with_nothing_leaves_the_queue_as_it_was() {
    let w = world().await;
    let t = seed(&w).await;
    let [first, second, third] = [t.tracks[0], t.tracks[1], t.tracks[2]];
    let album =
        w.db.write(move |tx| {
            tx.execute("UPDATE libraries SET kind = 'music' WHERE id = 1", [])?;
            tx.execute("UPDATE items SET hidden = 1 WHERE id = ?1", [second])?;
            tx.execute("UPDATE items SET genres = '[\"Loud\"]' WHERE id = ?1", [first])?;
            let album: i64 = tx.query_row("SELECT parent_id FROM items WHERE id = ?1", [first], |r| r.get(0))?;
            Ok::<_, Error>(album)
        })
        .await
        .unwrap();
    let played = |q: wms_library::Queue| q.items.iter().map(|e| e.item_id).collect::<Vec<_>>();
    let q = w.library.queue_play_all(&w.me, PlayAll::Title(album), false).await.unwrap();
    assert_eq!(q.current, q.items.first().map(|e| e.entry_id));
    assert_eq!(played(q), [first, third]);
    let mut mixed = played(w.library.queue_play_all(&w.me, PlayAll::Title(album), true).await.unwrap());
    mixed.sort_unstable();
    assert_eq!(mixed, [first, third]);

    // A child's blocked songs are left out.
    let mut child = w.me.clone();
    child.limits.blocked_genres = vec!["Loud".to_owned()];
    let q = played(w.library.queue_play_all(&child, PlayAll::Library(1), false).await.unwrap());
    assert!(q.contains(&third) && !q.contains(&first) && !q.contains(&second), "{q:?}");
    // And with nothing left it is an error, and the queue stays as it was.
    w.library.queue_play_all(&w.me, PlayAll::Title(album), false).await.unwrap();
    child.limits.libraries = Some(Default::default());
    let before = played(w.library.queue(&child).await.unwrap());
    let said = w.library.queue_play_all(&child, PlayAll::Library(1), false).await;
    assert!(matches!(said, Err(Error::Conflict(_))), "{said:?}");
    assert_eq!(played(w.library.queue(&w.me).await.unwrap()).len(), 2);
    assert_eq!(played(w.library.queue(&child).await.unwrap()), before);
}

/// A book or an album on several discs plays through one disc before the next, whatever the numbers on them.
#[tokio::test]
async fn what_is_on_several_discs_plays_by_disc_then_number() {
    let w = world().await;
    let t = seed(&w).await;
    // Song 2 becomes the first of disc 2, and the other two stay on the first disc.
    let second = t.tracks[1];
    w.db.write(move |tx| {
        tx.execute("UPDATE items SET disc_number = 2, number = 1 WHERE id = ?1", [second])?;
        Ok::<_, Error>(())
    })
    .await
    .unwrap();
    let next = |item: i64| w.library.next_for(&w.me, w.me.session, item, None);
    assert_eq!(next(t.tracks[0]).await.unwrap().unwrap().item_id, t.tracks[2]);
    assert_eq!(next(t.tracks[2]).await.unwrap().unwrap().item_id, second);
    assert!(next(second).await.unwrap().is_none());
}

/// Someone who wants episodes they haven't started kept from them gets neither their names nor their pictures from the
/// queue or from what plays next.
#[tokio::test]
async fn what_plays_next_gives_no_episode_away() {
    let w = world().await;
    let t = seed(&w).await;
    let (first, second) = (t.episodes[0], t.episodes[1]);
    w.db.write(move |tx| {
        for item in [first, second] {
            tx.execute("INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'thumbnail', 'beside', 'x.jpg')", [item])?;
        }
        Ok::<_, Error>(())
    })
    .await
    .unwrap();
    let begun = wms_library::ProgressInput { position_ms: 500, watched: None, made_at: None };
    w.library.save_progress(&w.me, first, begun).await.unwrap();
    let start = QueueStart::Items { items: vec![first, second], start: None, shuffle: false };
    let version = w.library.queue(&w.me).await.unwrap().version;
    w.library.queue_start(&w.me, version, start).await.unwrap();
    for (choice, name, picture) in
        [("shown", "S1E2", true), ("hidden", "S1E2", false), ("namesToo", "Episode 2", false)]
    {
        let change = serde_json::Map::from_iter([("spoilers".to_owned(), choice.into())]);
        w.core.change_my_preferences(&w.me, change).await.unwrap();
        let queue = w.library.queue(&w.me).await.unwrap().items;
        assert_eq!((queue[0].title.as_str(), queue[0].picture.is_some()), ("S1E1", true), "{choice}: it was started");
        assert_eq!((queue[1].title.as_str(), queue[1].picture.is_some()), (name, picture), "{choice}");
        let next = w.library.next_for(&w.me, w.me.session, first, None).await.unwrap().unwrap();
        assert_eq!((next.title.as_str(), next.picture.is_some()), (name, picture), "{choice}: next");
    }
}
