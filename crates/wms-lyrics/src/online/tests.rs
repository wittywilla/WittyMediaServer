// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;
use wms_metadata::{FetchError, FixtureFetch, Secret};

use super::*;

fn song() -> Query {
    Query {
        artist: "The Invented".into(),
        title: "Paper Lantern".into(),
        album: "Nowhere".into(),
        duration_ms: Some(180_000),
    }
}

fn on() -> Settings {
    Settings { online: true, ..Settings::default() }
}

fn record(id: i64, sec: f64, synced: &str, plain: &str) -> serde_json::Value {
    json!({"id": id, "trackName": "Paper Lantern", "artistName": "The Invented", "albumName": "Nowhere",
           "duration": sec, "instrumental": false, "syncedLyrics": synced, "plainLyrics": plain})
}

/// An [`Online`] whose public and home sides are one fixture each, and the requests each saw.
fn online(public: FixtureFetch, home: FixtureFetch) -> (Online, Arc<FixtureFetch>, Arc<FixtureFetch>) {
    let (public, home) = (Arc::new(public), Arc::new(home));
    (Online::new(public.clone(), home.clone()), public, home)
}

fn urls(f: &FixtureFetch) -> Vec<String> {
    f.requests().into_iter().map(|r| r.url).collect()
}

fn mxm(status: i64, body: serde_json::Value) -> serde_json::Value {
    json!({"message": {"header": {"status_code": status}, "body": body}})
}

#[tokio::test]
async fn nothing_is_asked_while_off() {
    let (o, public, home) = online(FixtureFetch::new(), FixtureFetch::new());
    let mut s =
        Settings { mirror: "http://192.168.1.2".into(), musixmatch_key: Secret::new("k"), ..Settings::default() };
    assert_eq!(o.lookup(&s, &song(), true).await, Ok(None));
    assert_eq!(o.search(&s, &song(), "words").await, Ok(vec![]));
    assert_eq!(o.by_id(&s, Provider::Lrclib, "1").await, Ok(None));
    // On, but no title: nothing to ask about.
    s.online = true;
    assert_eq!(o.lookup(&s, &Query::default(), true).await, Ok(None));
    assert!(urls(&public).is_empty() && urls(&home).is_empty());
}

#[tokio::test]
async fn only_title_artist_album_and_length_are_sent() {
    let (o, public, _) =
        online(FixtureFetch::new().json("/api/get?", record(7, 180.0, "[00:01]x", "x")), FixtureFetch::new());
    let found = o.lookup(&on(), &song(), false).await.unwrap().unwrap();
    assert_eq!((found.provider, found.id.as_str(), found.text()), (Provider::Lrclib, "7", "[00:01]x"));
    let sent = public.requests();
    assert_eq!(
        sent[0].url,
        "https://lrclib.net/api/get?artist_name=The+Invented&track_name=Paper+Lantern&album_name=Nowhere&duration=180"
    );
    assert!(sent[0].body.is_none() && !sent[0].follow_redirects);
    let headers: Vec<&str> = sent[0].headers.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(headers, ["User-Agent", "Accept"]);
}

#[tokio::test]
async fn falls_back_on_a_search_and_takes_the_best_length_and_timing() {
    let rows = json!([
        record(1, 240.0, "[00:01]the long mix", ""),
        record(2, 180.0, "", "words only, exact length"),
        record(3, 183.0, "[00:01]timed, three seconds off", ""),
        record(4, 181.0, "[00:01]timed, one second off", ""),
        record(5, 180.0, "", ""),
    ]);
    let (o, ..) =
        online(FixtureFetch::new().status("/api/get?", 404, "{}").json("/api/search?", rows), FixtureFetch::new());
    assert_eq!(o.lookup(&on(), &song(), false).await.unwrap().unwrap().id, "4");
    // Words without times only when nothing timed fits.
    let rows = json!([record(2, 182.0, "", "words"), record(1, 240.0, "[00:01]no", "")]);
    let (o, ..) =
        online(FixtureFetch::new().status("/api/get?", 404, "{}").json("/api/search?", rows), FixtureFetch::new());
    assert_eq!(o.lookup(&on(), &song(), false).await.unwrap().unwrap().id, "2");
}

#[tokio::test]
async fn nothing_that_fits_is_nothing() {
    let rows = json!([record(1, 190.0, "[00:01]x", ""), record(2, 170.0, "", "y")]);
    let (o, ..) =
        online(FixtureFetch::new().status("/api/get?", 404, "{}").json("/api/search?", rows), FixtureFetch::new());
    assert_eq!(o.lookup(&on(), &song(), false).await, Ok(None));
}

#[tokio::test]
async fn instrumental_is_an_answer() {
    let mut r = record(9, 180.0, "", "");
    r["instrumental"] = json!(true);
    let (o, public, _) = online(FixtureFetch::new().json("/api/get?", r), FixtureFetch::new());
    let found = o.lookup(&on(), &song(), false).await.unwrap().unwrap();
    assert!(found.instrumental && found.text().is_empty());
    assert_eq!(urls(&public).len(), 1, "no search after an answer");
}

#[tokio::test]
async fn the_mirror_is_asked_first_through_the_home_side() {
    let (o, public, home) =
        online(FixtureFetch::new(), FixtureFetch::new().json("/api/get?", record(3, 180.0, "[00:01]mine", "")));
    let s = Settings { mirror: "http://192.168.1.2:3300/".into(), ..on() };
    assert_eq!(o.lookup(&s, &song(), false).await.unwrap().unwrap().provider, Provider::Mirror);
    assert!(urls(&home)[0].starts_with("http://192.168.1.2:3300/api/get?"));
    assert!(urls(&public).is_empty());
    // A mirror address the rules refuse is never used.
    let (o, _, home) = online(FixtureFetch::new(), FixtureFetch::new());
    let s = Settings { mirror: "http://169.254.169.254".into(), lrclib: false, ..on() };
    assert_eq!(o.lookup(&s, &song(), false).await, Ok(None));
    assert!(urls(&home).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_source_that_is_down_is_left_alone_for_a_while() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let public = FixtureFetch::new().reply(None, "lrclib.net", move |_| {
        count.fetch_add(1, Ordering::SeqCst);
        Err(FetchError::Timeout)
    });
    let (o, ..) = online(public, FixtureFetch::new());
    let down = Err(OnlineError::Unreachable("LRCLIB"));
    assert_eq!(o.lookup(&on(), &song(), false).await, down);
    assert_eq!(o.lookup(&on(), &song(), false).await, down);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(o.lookup(&on(), &song(), true).await, down, "asking again on purpose");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    tokio::time::advance(DOWN_FOR + Duration::from_secs(1)).await;
    assert_eq!(o.lookup(&on(), &song(), false).await, down);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn one_lookup_at_a_time() {
    let (o, ..) = online(FixtureFetch::new(), FixtureFetch::new());
    let held = o.turn().await.unwrap();
    assert!(matches!(o.turn().await, Err(OnlineError::Busy)));
    drop(held);
    assert!(o.turn().await.is_ok());
}

#[tokio::test]
async fn musixmatch_with_the_owners_key() {
    let s = Settings { lrclib: false, musixmatch_key: Secret::new("sekrit"), ..on() };
    let public = FixtureFetch::new()
        .json("matcher.subtitle.get", mxm(200, json!({"subtitle": {"subtitle_body": "[00:01]timed"}})));
    let (o, public, _) = online(public, FixtureFetch::new());
    let found = o.lookup(&s, &song(), false).await.unwrap().unwrap();
    assert_eq!((found.provider, found.text()), (Provider::Musixmatch, "[00:01]timed"));
    let url = &urls(&public)[0];
    assert!(url.starts_with("https://api.musixmatch.com/ws/1.1/matcher.subtitle.get?apikey=sekrit&"));
    assert!(url.contains("q_track=Paper+Lantern") && url.contains("f_subtitle_length=180"));
    assert!(!format!("{:?}", public.requests()).contains("sekrit"), "the key stays out of logs");
    // The result of a search can be asked for again.
    assert_eq!(o.by_id(&s, Provider::Musixmatch, &found.id).await.unwrap().unwrap().text(), "[00:01]timed");

    let public = FixtureFetch::new()
        .json("matcher.subtitle.get", mxm(404, json!([])))
        .json("matcher.lyrics.get", mxm(200, json!({"lyrics": {"lyrics_body": "words", "instrumental": 0}})));
    let (o, ..) = online(public, FixtureFetch::new());
    assert_eq!(o.lookup(&s, &song(), false).await.unwrap().unwrap().text(), "words");

    let public = FixtureFetch::new().json("matcher.", mxm(402, json!([])));
    let (o, ..) = online(public, FixtureFetch::new());
    assert_eq!(o.lookup(&s, &song(), false).await, Err(OnlineError::NeedsPlan));
}

#[tokio::test]
async fn searching_by_words_gathers_every_source() {
    let public = FixtureFetch::new()
        .json("lrclib.net/api/search?q=lantern+words", json!([record(1, 200.0, "[00:01]a", "")]))
        .json("matcher.subtitle.get", mxm(200, json!({"subtitle": {"subtitle_body": "[00:01]b"}})));
    let (o, ..) = online(public, FixtureFetch::new());
    let s = Settings { mirror: "http://192.168.1.2".into(), musixmatch_key: Secret::new("k"), ..on() };
    // The mirror is down here (a 404 to a search); the others still answer.
    let found = o.search(&s, &song(), "lantern words").await.unwrap();
    let from: Vec<_> = found.iter().map(|f| f.provider).collect();
    assert_eq!(from, [Provider::Musixmatch, Provider::Lrclib]);
    let alone = Settings { lrclib: false, musixmatch_key: Secret::new(""), ..s };
    assert_eq!(o.search(&alone, &song(), "x").await, Err(OnlineError::Unreachable("your LRCLIB server")));
    assert_eq!(o.by_id(&on(), Provider::Lrclib, "../secret").await, Err(OnlineError::Gone));
}
