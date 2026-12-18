// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The play queue, through the typed client, over generated data.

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

struct Seeded {
    films: Vec<i64>,
    show: i64,
    episodes: Vec<i64>,
    adult: i64,
}

async fn seed(server: &Server) -> Seeded {
    server
        .db
        .write(|tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            let add = |kind: &str, title: &str, age: i64, parent: Option<i64>, number: Option<i64>| -> i64 {
                tx.execute(
                    "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, number, min_age,
                       runtime_ms, added_at, updated_at) VALUES (1, ?1, ?2, ?3, ?3, lower(?3), ?4, ?5, 600000, 100, 0)",
                    wms_db::rusqlite::params![parent, kind, title, number, age],
                )
                .unwrap();
                tx.last_insert_rowid()
            };
            let films: Vec<i64> =
                (b'A'..=b'F').map(|c| add("movie", &format!("Reel {}", c as char), 0, None, None)).collect();
            let adult = add("movie", "Reel X", 18, None, None);
            let show = add("show", "Paper Show", 0, None, None);
            let season = add("season", "Season 2", 0, Some(show), Some(2));
            let episodes = vec![
                add("episode", "Pilot", 0, Some(season), Some(1)),
                add("episode", "Second", 0, Some(season), Some(2)),
            ];
            Ok::<_, wms_library::Error>(Seeded { films, show, episodes, adult })
        })
        .await
        .unwrap()
}

fn ids(list: &[i64]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

fn titles(q: &Queue) -> Vec<&str> {
    q.items.iter().map(|e| e.title.as_str()).collect()
}

fn at(version: i64) -> StartQueueQuery {
    StartQueueQuery { version: Some(version) }
}

fn items(list: &[i64]) -> QueueStart {
    QueueStart { items: Some(ids(list)), start: None, shuffle: None, from: None }
}

fn device() -> PlaybackDevice {
    serde_json::from_value(serde_json::json!({
        "containers": [], "video": [], "audio": [], "subtitles": [], "hls": true
    }))
    .unwrap()
}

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

#[tokio::test]
async fn an_empty_queue_is_empty_and_a_stale_write_is_refused_with_the_queue() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let s = seed(&server).await;
    let empty = owner.get_queue().await.unwrap();
    assert_eq!((empty.version, empty.items.len(), empty.current.is_none()), (0, 0, true));
    let first = owner.start_queue(&at(0), &items(&[s.films[0], s.films[1]])).await.unwrap();
    assert_eq!((first.version, titles(&first)), (1, vec!["Reel A", "Reel B"]));
    assert_eq!(first.current.as_deref(), Some(first.items[0].entry_id.as_str()));
    // A write needs the version it was made from.
    let none = AddToQueueQuery { version: None };
    let add = QueueAdd { items: ids(&[s.films[2]]), at: QueuePlace::End };
    assert_eq!(code(owner.add_to_queue(&none, &add).await), "version_needed");
    // And an old one is refused, with the queue as it is now.
    match owner.add_to_queue(&AddToQueueQuery { version: Some(0) }, &add).await {
        Err(Error::Problem(p)) => {
            assert_eq!((p.status, p.code.as_str()), (412, "stale_queue"));
            assert_eq!(p.current.unwrap().version, 1);
        }
        other => panic!("{other:?}"),
    }
    let more = owner.add_to_queue(&AddToQueueQuery { version: Some(1) }, &add).await.unwrap();
    assert_eq!((more.version, titles(&more)), (2, vec!["Reel A", "Reel B", "Reel C"]));
}

#[tokio::test]
async fn titles_that_hold_titles_stand_for_them_and_places_can_be_chosen() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let s = seed(&server).await;
    let q = owner.start_queue(&at(0), &items(&[s.show, s.films[0]])).await.unwrap();
    assert_eq!(titles(&q), vec!["Pilot", "Second", "Reel A"]);
    assert_eq!(q.items[0].subtitle.as_deref(), Some("Paper Show \u{b7} S2E1"));
    assert!(q.items[0].has_video);
    // Next goes after the one playing; end goes last.
    let next = QueueAdd { items: ids(&[s.films[1]]), at: QueuePlace::Next };
    let q = owner.add_to_queue(&AddToQueueQuery { version: Some(q.version) }, &next).await.unwrap();
    assert_eq!(titles(&q), vec!["Pilot", "Reel B", "Second", "Reel A"]);
    // Move, make current, remove.
    let id = |q: &Queue, t: &str| q.items.iter().find(|e| e.title == t).unwrap().entry_id.clone();
    let moved = owner
        .move_in_queue(&id(&q, "Reel A"), &MoveInQueueQuery { version: Some(q.version) }, &QueuePosition { index: 0 })
        .await
        .unwrap();
    assert_eq!(titles(&moved), vec!["Reel A", "Pilot", "Reel B", "Second"]);
    let now = owner
        .set_queue_current(
            &SetQueueCurrentQuery { version: Some(moved.version) },
            &QueueCurrentInput { entry_id: id(&moved, "Reel B") },
        )
        .await
        .unwrap();
    assert_eq!(now.current, Some(id(&now, "Reel B")));
    assert!(now.items.iter().any(|e| e.title == "Pilot"));
    let gone = owner
        .remove_from_queue(&id(&now, "Reel B"), &RemoveFromQueueQuery { version: Some(now.version) })
        .await
        .unwrap();
    assert_eq!(titles(&gone), vec!["Reel A", "Pilot", "Second"]);
    assert_eq!(gone.current, Some(id(&gone, "Second")), "the one after it plays");
    assert_eq!(
        code(owner.remove_from_queue("999999", &RemoveFromQueueQuery { version: Some(gone.version) }).await),
        "not_found"
    );
}

#[tokio::test]
async fn shuffling_keeps_its_order_and_turning_it_off_restores_the_first() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let s = seed(&server).await;
    let q = owner.start_queue(&at(0), &items(&s.films)).await.unwrap();
    let original: Vec<String> = titles(&q).into_iter().map(str::to_owned).collect();
    let on = owner
        .change_queue(
            &ChangeQueueQuery { version: Some(q.version) },
            &QueueSettings { shuffle: Some(true), repeat: None },
        )
        .await
        .unwrap();
    assert!(on.shuffle);
    assert_eq!(on.items[0].title, "Reel A", "what plays stays first");
    let again = owner.get_queue().await.unwrap();
    assert_eq!(titles(&again), titles(&on), "reading it again doesn't shuffle it again");
    let mut sorted = titles(&on).into_iter().map(str::to_owned).collect::<Vec<_>>();
    sorted.sort();
    assert_eq!(sorted, original);
    // What is added goes where it was asked, and a shuffled queue keeps its order.
    let added = owner
        .add_to_queue(
            &AddToQueueQuery { version: Some(on.version) },
            &QueueAdd { items: ids(&[s.adult]), at: QueuePlace::End },
        )
        .await
        .unwrap();
    assert_eq!(&titles(&added)[..6], &titles(&on)[..]);
    let off = owner
        .change_queue(
            &ChangeQueueQuery { version: Some(added.version) },
            &QueueSettings { shuffle: Some(false), repeat: None },
        )
        .await
        .unwrap();
    let mut expected = original.clone();
    expected.push("Reel X".into());
    assert_eq!(titles(&off), expected);
    // Starting shuffled puts the chosen one first.
    let started = owner
        .start_queue(
            &at(off.version),
            &QueueStart { items: Some(ids(&s.films)), start: Some(3), shuffle: Some(true), from: None },
        )
        .await
        .unwrap();
    assert_eq!(started.items[0].title, "Reel D");
    assert_eq!(started.items.len(), 6);
}

#[tokio::test]
async fn advancing_goes_by_what_is_playing_and_repeat() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let s = seed(&server).await;
    let q = owner.start_queue(&at(0), &items(&s.films[..2])).await.unwrap();
    let (a, b) = (q.items[0].entry_id.clone(), q.items[1].entry_id.clone());
    let advance = |from: &str, direction| QueueAdvanceInput {
        direction,
        from: from.into(),
        device: device(),
        max_bitrate_kbps: None,
    };
    let ask = AdvanceQueueQuery { version: None };
    // Another device moved first: nothing changes, and the queue comes back.
    let same = owner.advance_queue(&ask, &advance(&b, QueueDirection::Next)).await.unwrap();
    assert_eq!((same.queue.version, same.playback.is_none(), same.ended), (1, true, None));
    // The one playing is asked from: the queue moves and a playback is asked for (these titles have no file).
    let moved = owner.advance_queue(&ask, &advance(&a, QueueDirection::Next)).await;
    assert!(moved.is_err(), "no file to play");
    let now = owner.get_queue().await.unwrap();
    assert_eq!(now.current.as_deref(), Some(b.as_str()));
    assert!(now.items[0].played);
    // At the end with repeat off, it ends and nothing changes.
    let end = owner.advance_queue(&ask, &advance(&b, QueueDirection::Next)).await.unwrap();
    assert_eq!((end.ended, end.playback.is_none(), end.queue.version), (Some(true), true, now.version));
    // Repeat all starts over, and everything counts as not played again.
    let all = owner
        .change_queue(
            &ChangeQueueQuery { version: Some(now.version) },
            &QueueSettings { shuffle: None, repeat: Some(RepeatMode::All) },
        )
        .await
        .unwrap();
    assert_eq!(all.repeat, RepeatMode::All);
    let _ = owner.advance_queue(&ask, &advance(&b, QueueDirection::Next)).await;
    let wrapped = owner.get_queue().await.unwrap();
    assert_eq!(wrapped.current.as_deref(), Some(a.as_str()));
    assert!(wrapped.items.iter().all(|e| !e.played));
    // Previous at the start of a queue that repeats goes to the last.
    let _ = owner.advance_queue(&ask, &advance(&a, QueueDirection::Previous)).await;
    assert_eq!(owner.get_queue().await.unwrap().current.as_deref(), Some(b.as_str()));
    // Repeat one stays where it is.
    let one = owner
        .change_queue(
            &ChangeQueueQuery { version: Some(owner.get_queue().await.unwrap().version) },
            &QueueSettings { shuffle: None, repeat: Some(RepeatMode::One) },
        )
        .await
        .unwrap();
    let _ = owner.advance_queue(&ask, &advance(&b, QueueDirection::Next)).await;
    assert_eq!(owner.get_queue().await.unwrap().current, one.current);
}

#[tokio::test]
async fn a_queue_holds_a_thousand_and_a_new_sign_in_starts_from_a_copy() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let s = seed(&server).await;
    let many = vec![s.films[0]; 1000];
    let full = owner.start_queue(&at(0), &items(&many)).await.unwrap();
    assert_eq!(full.items.len(), 1000);
    let one = QueueAdd { items: ids(&[s.films[1]]), at: QueuePlace::End };
    let over = owner.add_to_queue(&AddToQueueQuery { version: Some(full.version) }, &one).await;
    match over {
        Err(Error::Problem(p)) => assert_eq!((p.status, p.code.as_str()), (413, "queue_full")),
        other => panic!("{other:?}"),
    }
    let few = owner.start_queue(&at(full.version), &items(&[s.films[2], s.films[3]])).await.unwrap();
    // Another sign-in of the same profile starts with a copy, with its own entries, and changes it on its own.
    let phone = server.sign_in("owner").await;
    let copy = phone.get_queue().await.unwrap();
    assert_eq!((copy.version, titles(&copy)), (1, titles(&few)));
    assert_ne!(copy.items[0].entry_id, few.items[0].entry_id);
    assert_eq!(copy.current.is_some(), few.current.is_some());
    phone.add_to_queue(&AddToQueueQuery { version: Some(1) }, &one).await.unwrap();
    assert_eq!(owner.get_queue().await.unwrap().items.len(), 2);
    // The other sign-ins' queues are told in short, and one can be taken over.
    let others = owner.list_queues().await.unwrap().queues;
    assert_eq!(others.len(), 1);
    assert_eq!(others[0].current.as_ref().unwrap().title, "Reel C");
    let taken = owner
        .start_queue(
            &at(few.version),
            &QueueStart { items: None, start: None, shuffle: None, from: Some(others[0].session_id.clone()) },
        )
        .await
        .unwrap();
    assert_eq!(titles(&taken), vec!["Reel C", "Reel D", "Reel B"]);
    let both = QueueStart { items: Some(ids(&[s.films[0]])), start: None, shuffle: None, from: Some("1".into()) };
    assert_eq!(code(owner.start_queue(&at(taken.version), &both).await), "invalid");
}

#[tokio::test]
async fn a_childs_queue_holds_only_what_it_may_see() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let s = seed(&server).await;
    let kid = child(&server, &owner).await;
    let q = kid.start_queue(&at(0), &items(&[s.films[0], s.adult, s.films[1]])).await.unwrap();
    assert_eq!(titles(&q), vec!["Reel A", "Reel B"]);
    // The owner, with no limits, queues the same ids and keeps what the child's queue left out.
    let adult_q = owner.start_queue(&at(0), &items(&[s.films[0], s.adult])).await.unwrap();
    assert_eq!(titles(&adult_q), vec!["Reel A", "Reel X"]);
    let copy = server.sign_in("Little").await.get_queue().await.unwrap();
    assert_eq!(titles(&copy), vec!["Reel A", "Reel B"]);
    assert_eq!(kid.list_queues().await.unwrap().queues.len(), 1);
}
