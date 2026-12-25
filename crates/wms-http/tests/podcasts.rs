// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Following podcasts through the client API: who may, what comes of a feed, and how an episode reaches a player.

#![allow(clippy::unwrap_used)]

mod support;

use std::time::Duration;

use axum::{body::Bytes, routing::get};
use http::{HeaderMap, StatusCode, header};
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

/// Bytes no player could take for anything: only that they arrive matters.
fn sound() -> Vec<u8> {
    (0..200_000u32).map(|n| (n % 251) as u8).collect()
}

/// A podcast's site on this computer: a feed at `/feed/<a password>`, and its sound.
async fn site() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let feed = format!(
        r#"<rss xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel><title>Made up talk</title>
        <itunes:author>Nobody</itunes:author>
        <item><title>For all</title><guid>1</guid><pubDate>Tue, 02 Jan 2024 10:00:00 GMT</pubDate>
          <itunes:duration>10:00</itunes:duration><enclosure url="{base}/one" type="audio/mpeg"/></item>
        <item><title>For grown-ups</title><guid>2</guid><pubDate>Wed, 03 Jan 2024 10:00:00 GMT</pubDate>
          <itunes:explicit>true</itunes:explicit><enclosure url="{base}/two" type="audio/mpeg"/></item>
        </channel></rss>"#
    );
    let send = async |headers: HeaderMap| {
        let all = sound();
        match headers.get(header::RANGE).map(|r| r.to_str().unwrap().to_owned()) {
            Some(range) => {
                assert_eq!(range, "bytes=100-199");
                let piece = [(header::CONTENT_RANGE, format!("bytes 100-199/{}", all.len()))];
                (StatusCode::PARTIAL_CONTENT, piece, Bytes::copy_from_slice(&all[100..200]))
            }
            None => (StatusCode::OK, [(header::CONTENT_RANGE, String::new())], Bytes::from(all)),
        }
    };
    let routes = axum::Router::new()
        .route("/feed/a-password", get(async move || feed))
        .route("/page", get(async || "<html><title>A page</title></html>"))
        .route("/one", get(send))
        .route("/two", get(send));
    tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
    base
}

fn status<T: std::fmt::Debug>(result: Result<T, Error>) -> i32 {
    match result {
        Err(Error::Problem(problem)) => problem.status,
        other => panic!("expected a problem, not {other:?}"),
    }
}

fn follow(url: &str) -> PodcastFollow {
    PodcastFollow { url: url.into_secret(), keep: None }
}

async fn library(server: &Server, owner: &Client<Wire>) -> String {
    let folder = server.data.join("casts");
    std::fs::create_dir_all(&folder).unwrap();
    let input: LibraryInput = serde_json::from_value(
        serde_json::json!({"name": "Casts", "kind": "podcasts", "folders": [folder.to_string_lossy()]}),
    )
    .unwrap();
    owner.create_library(&input).await.unwrap().id
}

#[tokio::test]
async fn an_administrator_follows_a_podcast_and_its_episodes_play_from_its_site() {
    let site = site().await;
    let server = Server::start_built(|app| app.podcasts_from(|ip| ip.is_loopback())).await;
    let owner = server.owner().await;
    let casts = library(&server, &owner).await;
    for (name, role) in [("sam", Role::Adult), ("kit", Role::Kids)] {
        let password = Some(PASSWORD.into_secret());
        owner.create_account(&NewAccount { name: name.into(), password, role, picture: None }).await.unwrap();
    }
    let feed = format!("{site}/feed/a-password");

    // Nobody but an administrator follows one, or learns the address.
    let sam = server.sign_in("sam").await;
    assert_eq!(status(sam.follow_podcast(&casts, &follow(&feed)).await), 403);
    assert_eq!(status(sam.list_podcasts(&casts).await), 403);
    assert_eq!(status(owner.follow_podcast(&casts, &follow(&format!("{site}/page"))).await), 400);
    let made = owner.follow_podcast(&casts, &follow(&feed)).await.unwrap();
    assert_eq!((made.title.as_str(), made.episodes, made.kept), ("Made up talk", 2, 0));
    assert_eq!(status(owner.follow_podcast(&casts, &follow(&feed)).await), 400, "twice");
    // Looking again doubles nothing.
    assert_eq!(owner.refresh_podcast(&made.id).await.unwrap().episodes, 2);

    let token = server.token("sam").await;
    let (_, _, all) = server.raw("GET", "/api/v2/items?kind=track&search=for", Some(token.expose()), None).await;
    assert!(!all.contains(&site), "where an episode comes from is told to nobody else: {all}");
    let all: serde_json::Value = serde_json::from_str(&all).unwrap();
    let named = |title: &str| {
        let items = all["items"].as_array().unwrap();
        items.iter().find(|i| i["title"] == title).unwrap_or_else(|| panic!("no {title}: {all}"))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (one, two) = (named("For all"), named("For grown-ups"));

    // It plays through the server, whole or a piece at a time.
    let device = serde_json::json!({"containers": [{"name": "mp3"}], "video": [], "audio": [{"codec": "mp3"}], "subtitles": [], "hls": true});
    let ask: PlaybackRequest = serde_json::from_value(serde_json::json!({ "device": device })).unwrap();
    let play = sam.start_playback(&one, &ask).await.unwrap();
    assert_eq!((play.mime_type.as_str(), play.runtime_ms), ("audio/mpeg", Some(600_000)));
    let url = play.url.expose().to_owned();
    assert!(!url.contains(&site));
    let bearer = format!("Bearer {}", token.expose());
    let (code, headers, body) = server.send_bytes("GET", &url, &[("authorization", &bearer)]).await;
    assert_eq!((code, body.to_vec()), (StatusCode::OK, sound()));
    assert_eq!(headers[header::CONTENT_TYPE], "audio/mpeg");
    let range = [("authorization", bearer.as_str()), ("range", "bytes=100-199")];
    let (code, headers, body) = server.send_bytes("GET", &url, &range).await;
    assert_eq!((code, &body[..]), (StatusCode::PARTIAL_CONTENT, &sound()[100..200]));
    assert_eq!(headers[header::CONTENT_RANGE], "bytes 100-199/200000");

    // An episode marked as not for children isn't there for a child.
    let kit = server.sign_in("kit").await;
    assert_eq!(status(kit.start_playback(&two, &ask).await), 404);

    // The newest is kept on the disk when asked for, and stays when the podcast is let go.
    assert_eq!(owner.change_podcast(&made.id, &PodcastChange { keep: 1 }).await.unwrap().keep, 1);
    let mut kept = 0;
    for _ in 0..100 {
        kept = owner.list_podcasts(&casts).await.unwrap().podcasts[0].kept;
        if kept == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(kept, 1);
    // The switch of an episode on the podcast's page has the other one there too, and takes it off again.
    let bearer = format!("Bearer {}", server.token("owner").await.expose());
    let screen = format!("podcasts/one/{}", made.id);
    for (on, there) in [(true, 2), (false, 1)] {
        // A command is taken from a page that offered it.
        let device =
            r#"{"platform":"web","formFactor":"web","width":1280,"height":800,"scalePercent":100,"locale":"en-GB"}"#;
        let to = format!("/api/v2/screens/{}", screen.replace('/', "%2F"));
        let (code, _, page) = server.json(&to, &[("authorization", bearer.as_str())], device).await;
        assert_eq!(code, StatusCode::OK, "{page}");
        let press =
            serde_json::json!({"screen": screen, "item": one, "params": {"value": on, "values": {format!("kept-{one}"): on}}})
                .to_string();
        let to = "/api/v2/commands/episode.keep";
        let (code, _, said) = server.json(to, &[("authorization", bearer.as_str())], &press).await;
        assert_eq!(code, StatusCode::OK, "{said}");
        assert_eq!(owner.list_podcasts(&casts).await.unwrap().podcasts[0].kept, there);
    }
    owner.unfollow_podcast(&made.id).await.unwrap();
    assert!(owner.list_podcasts(&casts).await.unwrap().podcasts.is_empty());
    assert!(sam.get_item(&two).await.is_ok());
    assert_eq!(status(sam.get_item(&one).await), 404);
}

#[tokio::test]
async fn a_feed_in_the_house_is_refused_and_nothing_is_said_of_what_is_there() {
    let site = site().await;
    let server = Server::start().await;
    let owner = server.owner().await;
    let casts = library(&server, &owner).await;
    match owner.follow_podcast(&casts, &follow(&format!("{site}/feed/a-password"))).await {
        Err(Error::Problem(p)) => {
            assert_eq!(p.status, 400);
            assert!(!format!("{p:?}").contains("a-password"));
        }
        other => panic!("{other:?}"),
    }
    assert!(owner.list_podcasts(&casts).await.unwrap().podcasts.is_empty());
}
