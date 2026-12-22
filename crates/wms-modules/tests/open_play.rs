// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the app's own player plays for a module without a page. The module is this test program, started again.

#![allow(clippy::unwrap_used)]

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};

#[allow(dead_code, reason = "each test program uses what it needs")]
#[path = "support/run.rs"]
mod run;
#[path = "support/package.rs"]
mod support;

use run::{House, code, open};
use support::{manifest, package};
use witty::{
    Cx, Module, Problem,
    web::{Json, Router, get},
};
use witty_api::module::{Person, PlayOpen, PlayRef, Playing, PlayingKind, RatingValue};
use witty_screens::{Action, Queued, Stream};
use wms_modules::{Answer, Asker, Came, Found, Library, Modules, PlayReport, host_api::Item};

/// Not a test: the module.
#[tokio::test]
async fn child() {
    if std::env::var(witty_api::wire::env::PROCESS).is_err() {
        return;
    }
    async fn play(_: Cx, ask: PlayOpen) -> Result<Playing, Problem> {
        let station = |n: u32| Playing {
            kind: PlayingKind::Music,
            stream: format!("/live/{n}?quality=high"),
            title: format!("Station {n}"),
            ..Default::default()
        };
        let key = ask.key.unwrap_or_default();
        let rated = |n: u32, value: &str| Playing {
            rating: Some(RatingValue { system: "us-tv".into(), value: value.into() }),
            keep: Some(true),
            ..station(n)
        };
        Ok(match key.as_str() {
            // The item that was asked for.
            "" => Playing { at: ask.at, ..station(1) },
            "kept" => rated(1, "PG"),
            "over" => rated(1, "MA"),
            "unrated" => station(1),
            "of-item" => Playing { item: Some("2".into()), ..station(1) },
            "row" => {
                let next = PlayRef { key: Some("kept".into()), ..Default::default() };
                let queue = vec![rated(1, "PG"), rated(2, "MA"), Playing { next: Some(next), ..rated(3, "PG") }];
                Playing { queue: queue.clone(), start: Some(0), ..queue[0].clone() }
            }
            "song" => Playing { now_playing: Some("/now".into()), ttl: Some(600), ..rated(1, "PG") },
            "elsewhere" => Playing { stream: "https://elsewhere.example/live".into(), ..station(1) },
            "signed-in" => Playing { stream: "/hello".into(), ..station(1) },
            "climbs" => Playing { stream: "/live/../hello".into(), ..station(1) },
            "short" => Playing { ttl: Some(60), ..station(1) },
            "nameless" => Playing { title: " ".into(), ..station(1) },
            _ => return Err(Problem::new(404, "WM4001", "It isn't there", "no such key")),
        })
    }
    let who = async |cx: Cx| cx.person().map(|p| p.name.clone()).unwrap_or_default();
    let now = async || Json(json!({"title": "A made-up song", "subtitle": "Nobody"}));
    let routes = Router::new().route("/live/{n}", get(who)).route("/now", get(now)).route("/hello", get(who));
    let _ = Module::new().play(play).routes(routes).run().await;
}

fn routes() -> Value {
    let op = |id: &str, auth: &str, more: Value| {
        let mut op = json!({"operationId": id, "x-witty-auth": auth, "responses": {"200": {}}});
        op.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({ "get": op })
    };
    let n = json!({"parameters": [{"name": "n", "in": "path", "required": true, "schema": {"type": "string"}}]});
    json!({"openapi": "3.1.0", "info": {"title": "T", "version": "1"}, "paths": {
        "/live/{n}": op("live", "ticket", n),
        "/now": op("now", "ticket", json!({})),
        "/hello": op("hello", "user", json!({})),
    }})
}

/// Two items: a radio that the child may see, and a clip that no player opens.
struct Shelf;

impl Library for Shelf {
    fn item<'a>(&'a self, id: &'a str, _: Option<&'a Person>) -> Answer<'a, Option<Found>> {
        let kind = match id {
            "1" => Some("radio"),
            "3" => Some("clip"),
            _ => None,
        };
        let item = kind.map(|kind| Item { id: id.into(), kind: kind.into(), title: id.into(), ..Default::default() });
        Box::pin(async move { Ok(item.map(|item| Found { item, ..Default::default() })) })
    }
}

/// The module on, with the server and its library, and the two people of [`House`]: ada, and sam, a child who may only
/// see what is rated PG.
async fn started(dir: &Path) -> (Modules, Arc<House>) {
    let (_, m) = open(dir).await;
    let c = rusqlite::Connection::open(dir.join("data").join(wms_db::FILE)).unwrap();
    for (name, role) in [("ada", "admin"), ("sam", "kids")] {
        let sql = "INSERT INTO accounts (name, name_key, role, password_hash, created_at) VALUES (?1, ?1, ?2, '', 1)";
        c.execute(sql, [name, role]).unwrap();
    }
    let house = Arc::new(House::default());
    m.set_server(house.clone()).unwrap();
    m.set_library(Arc::new(Shelf)).unwrap();
    let more = json!({"extends": {"players": [{"mediaKinds": ["radio"], "open": true}]}});
    m.install_trusted(
        &package(dir, &manifest("radio", &[], more), &[("api.json", routes())]),
        &wms_modules::Actor::default(),
    )
    .await
    .unwrap();
    m.set("radio", true, vec![], &wms_modules::Actor::default()).await.unwrap();
    (m, house)
}

fn who(id: i64) -> Asker {
    let person = Person { id: id.to_string(), ..Default::default() };
    Asker { person, came: Came::from(Some(7)), locale: String::new() }
}

fn key(k: &str) -> PlayRef {
    PlayRef { key: Some(k.into()), ..Default::default() }
}

async fn stream(m: &Modules, id: i64, what: &str) -> Stream {
    m.open_play("radio", &who(id), &key(what), None).await.unwrap().as_stream().unwrap()
}

/// What an address answers somebody who isn't signed in.
async fn read(m: &Modules, url: &str) -> (StatusCode, String) {
    let path = url.strip_prefix("/api/v2/modules/radio").unwrap();
    match m.request("radio", None, None, Request::get(path).body(Body::empty()).unwrap()).await {
        Ok(a) => (a.status(), String::from_utf8(to_bytes(a.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap()),
        Err(p) => (StatusCode::from_u16(p.status).unwrap(), p.code),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_plays_by_a_route_of_the_modules_while_the_play_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let (m, _) = started(dir.path()).await;
    let s = stream(&m, 1, "unrated").await;
    assert_eq!((s.title.as_str(), s.kind.as_str(), s.ttl), ("Station 1", "music", 6 * 3600));
    assert!(s.url.starts_with("/api/v2/modules/radio/live/1?quality=high&ticket="), "{}", s.url);
    assert_eq!(read(&m, &s.url).await, (StatusCode::OK, "ada".into()), "for the person, without signing in");
    assert_eq!(read(&m, &s.url.replace("/live/1", "/live/2")).await.0, StatusCode::UNAUTHORIZED, "and no other");
    assert_eq!(m.now_playing()[0].title, "Station 1");

    // Fresh addresses, for whoever plays it alone.
    let fresh = m.renew_play(&s.session, 1).await.unwrap();
    assert!(fresh.url != s.url && fresh.session == s.session);
    assert_eq!(code(m.renew_play(&s.session, 2).await), "WM4001");
    assert!(!m.stop_open(&s.session, 2) && m.stop_open(&s.session, 1));
    assert!(m.now_playing().is_empty());
    for url in [&s.url, &fresh.url] {
        assert_eq!(read(&m, url).await.0, StatusCode::UNAUTHORIZED, "its addresses end with it");
    }
    assert_eq!(code(m.renew_play(&s.session, 1).await), "WM4001");
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_player_cannot_play_is_refused_and_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (m, _) = started(dir.path()).await;
    let ada = who(1);
    for bad in ["elsewhere", "signed-in", "climbs", "short", "nameless"] {
        assert_eq!(code(m.open_play("radio", &ada, &key(bad), None).await), "WM4058", "{bad}");
    }
    assert_eq!(code(m.open_play("radio", &ada, &key("gone"), None).await), "WM4001", "what the module says");
    assert_eq!(code(m.open_play("nope", &ada, &key("kept"), None).await), "WM5004");
    let item = |id: &str| PlayRef { item: Some(id.into()), ..Default::default() };
    for (what, said) in [
        (item("2"), "WM4001"),
        (PlayRef::default(), "WM3002"),
        (PlayRef { key: Some("kept".into()), ..item("1") }, "WM3002"),
    ] {
        assert_eq!(code(m.open_play("radio", &ada, &what, None).await), said, "{what:?}");
    }
    assert!(m.now_playing().is_empty());
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_childs_limits_hold_before_anything_plays() {
    let dir = tempfile::tempdir().unwrap();
    let (m, house) = started(dir.path()).await;
    let sam = who(2);
    // Over their limit, with no rating at all, or of an item they may not see: as if it weren't there.
    for hidden in ["over", "unrated", "of-item"] {
        assert_eq!(code(m.open_play("radio", &sam, &key(hidden), None).await), "WM4001", "{hidden}");
    }
    // What they may not play is left out of the queue.
    let a: Action = m.open_play("radio", &sam, &key("row"), None).await.unwrap();
    let (queue, start) = a.queued().unwrap();
    let titles: Vec<_> =
        queue.iter().map(|q| if let Queued::Stream(s) = q { s.title.clone() } else { panic!("{q:?}") }).collect();
    assert_eq!((titles, start), (vec!["Station 1".to_owned(), "Station 3".to_owned()], 0));
    let session = a.as_stream().unwrap().session;
    let next = m.play_on(&session, &sam, true).await.unwrap().unwrap().as_stream().unwrap();
    assert_eq!((next.title.as_str(), &next.session), ("Station 3", &session));
    // Past its end it is what the module said, and the play before is over.
    let past = m.play_on(&session, &sam, true).await.unwrap().unwrap().as_stream().unwrap();
    assert!(past.title == "Station 1" && past.session != session);
    assert_eq!(code(m.play_on(&session, &sam, true).await), "WM4001");
    assert!(m.play_on(&past.session, &sam, true).await.unwrap().is_none(), "nothing comes next");

    // Their time runs out: nothing begins, and nothing goes on.
    *house.no_play.lock().unwrap() = Some("WM4012");
    assert_eq!(code(m.open_play("radio", &sam, &key("kept"), None).await), "WM4012");
    m.person_changed(2);
    run::until("it to end", || async { m.now_playing().is_empty().then_some(()) }).await;
    assert_eq!(code(m.renew_play(&past.session, 2).await), "WM4012", "and the player hears why");
    assert_eq!(read(&m, &past.url).await.0, StatusCode::UNAUTHORIZED);
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_goes_on_where_they_stopped_in_a_key() {
    let dir = tempfile::tempdir().unwrap();
    let (m, _) = started(dir.path()).await;
    let at = |position: f64| PlayReport { position, ..Default::default() };
    let first = stream(&m, 2, "kept").await;
    assert!(first.keep && first.at == 0.0);
    assert_eq!(code(m.play_moved(&first.session, 2, at(-1.0)).await), "WM3002");
    assert_eq!(code(m.play_moved(&first.session, 1, at(5.0)).await), "WM4001", "it isn't theirs");
    m.play_moved(&first.session, 2, PlayReport { paused: true, ..at(42.5) }).await.unwrap();
    let now = m.now_playing();
    assert!(now[0].position == Some(42.5) && now[0].paused);
    assert_eq!(stream(&m, 2, "kept").await.at, 42.5);
    assert_eq!(stream(&m, 1, "kept").await.at, 0.0, "each person's own");
    // Played to its end, it begins again.
    m.play_moved(&first.session, 2, PlayReport { watched: Some(true), ..at(99.0) }).await.unwrap();
    assert_eq!(stream(&m, 2, "kept").await.at, 0.0);
    // One that isn't kept is only heard of.
    let live = stream(&m, 1, "unrated").await;
    m.play_moved(&live.session, 1, at(9.0)).await.unwrap();
    assert_eq!(stream(&m, 1, "unrated").await.at, 0.0);
    m.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_on_now_is_told_once() {
    let dir = tempfile::tempdir().unwrap();
    let (m, _) = started(dir.path()).await;
    let s = stream(&m, 1, "song").await;
    assert_eq!((s.ttl, s.now_playing), (600, format!("/api/v2/playbacks/{}/now", s.session)));
    let now = m.play_shows(&s.session, 1).await.unwrap().unwrap();
    assert_eq!((now.title.as_deref(), now.subtitle.as_deref()), (Some("A made-up song"), Some("Nobody")));
    assert_eq!(now.picture, None, "it stayed as it was");
    assert!(m.play_shows(&s.session, 1).await.unwrap().is_none(), "nothing changed since");
    assert_eq!(m.now_playing()[0].title, "A made-up song");
    m.stop().await;
}
