// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Creators' videos through the typed client: a scan reads who made them from their folders and the files beside them,
//! they are listed every way, one is opened and edited, and something is suggested after it. The names are invented.

#![allow(clippy::unwrap_used)]

mod support;

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// A file with nothing in it, and what an archiver wrote beside it.
fn put(root: &Path, file: &str, beside: Option<Value>) {
    let path = root.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::File::create(&path).unwrap().set_len(6 * 1024 * 1024).unwrap();
    if let Some(said) = beside {
        std::fs::write(path.with_extension("info.json"), said.to_string()).unwrap();
    }
}

async fn scan(owner: &Client<Wire>, library: &str) {
    owner.start_scan(library, &ScanRequest { mode: Some(ScanMode::Full) }).await.unwrap();
    for _ in 0..200 {
        let status = owner.get_scan(library).await.unwrap();
        if !status.scanning && status.result.is_some() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the scan did not end");
}

async fn library(owner: &Client<Wire>, root: &Path, name: &str, kind: LibraryKind) -> String {
    let folders = vec![root.join(name).to_string_lossy().into_owned()];
    let id = owner.create_library(&LibraryInput { name: name.into(), kind, folders }).await.unwrap().id;
    scan(owner, &id).await;
    id
}

/// Clips of two creators and one nobody made, scanned.
async fn clips(owner: &Client<Wire>, root: &Path) -> String {
    let lib = root.join("Clips");
    put(
        &lib,
        "Kite Flyer/Spring/first.mp4",
        Some(json!({
            "title": "First flight", "description": "Up it goes.", "channel": "Kite Flyer Official",
            "channel_id": "KC01", "uploader_id": "@kites", "channel_url": "https://example.test/kites",
            "webpage_url": "https://example.test/v/1", "extractor_key": "ExampleTab", "upload_date": "20240110",
            "view_count": 900, "like_count": 40, "tags": ["kites", "#Wind"], "categories": ["Hobbies"],
            "custom": {"camera": "Small one", "take": 3},
            "comments": [{"author": "Ann", "text": "Lovely.", "like_count": 2}, {"author": "Bo", "text": "More!"}],
        })),
    );
    put(&lib, "Kite Flyer/Spring/second 2024-02-20.mp4", None);
    put(
        &lib,
        "Kite Flyer/third.mp4",
        Some(json!({"title": "Third flight", "channel": "Kite Flyer Official", "channel_id": "KC01",
            "timestamp": 1_709_856_000, "view_count": 10, "extractor_key": "Example"})),
    );
    put(&lib, "Boat Maker/hull 2024-04-01.mp4", Some(json!({"title": "A hull", "tags": ["boats", "wind"]})));
    put(&lib, "loose 2023-05-06.mp4", None);
    std::fs::write(lib.join("Boat Maker/avatar.jpg"), b"not looked at").unwrap();
    std::fs::write(lib.join("Boat Maker/channel.json"), r#"{"handle":"@boats","description":"Wood and glue."}"#)
        .unwrap();
    library(owner, root, "Clips", LibraryKind::Shorts).await
}

async fn titles(client: &Client<Wire>, query: ListVideosQuery) -> Vec<String> {
    client.list_videos(&query).await.unwrap().videos.into_iter().map(|v| v.item.title).collect()
}

const ALL: [&str; 5] = ["A hull", "Third flight", "second 2024-02-20", "First flight", "loose 2023-05-06"];

#[tokio::test]
async fn creators_videos_are_scanned_and_listed_every_way() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let dir = tempfile::tempdir().unwrap();
    let lib = clips(&owner, dir.path()).await;
    let q = ListVideosQuery::default;
    let word = |s: &str| Some(s.to_owned());
    assert_eq!(titles(&owner, q()).await, ALL);

    // One channel, though one of its videos has nothing beside it that names it.
    let creators = owner.list_creators(&ListCreatorsQuery::default()).await.unwrap().creators;
    let kites = creators.iter().find(|c| c.videos == 3).unwrap();
    assert_eq!(
        (creators.len(), kites.handle.as_deref(), kites.platform.as_deref()),
        (3, Some("@kites"), Some("Example"))
    );
    let boats = creators.iter().find(|c| c.name == "Boat Maker").unwrap();
    assert!(boats.has_avatar && !boats.has_banner);
    assert_eq!((boats.handle.as_deref(), boats.description.as_deref()), (Some("@boats"), Some("Wood and glue.")));
    assert!(creators.iter().any(|c| c.name == "Unknown creator"));

    let found = owner.list_videos(&q()).await.unwrap().videos;
    let id = |title: &str| found.iter().find(|v| v.item.title == title).unwrap().item.id.clone();
    let first = owner.get_video(&id("First flight")).await.unwrap();
    assert_eq!(first.item.overview.as_deref(), Some("Up it goes."));
    assert_eq!((first.upload_date.as_deref(), first.item.year), (Some("2024-01-10"), Some(2024)));
    assert_eq!(first.source_url.as_deref(), Some("https://example.test/v/1"));
    assert_eq!(
        (first.playlist.as_deref(), first.orig_views, first.orig_likes, first.comments),
        (Some("Spring"), 900, 40, 2)
    );
    assert_eq!((first.views, first.likes, first.reaction), (0, 0, 0));
    let custom: Vec<_> = first.custom.iter().flatten().map(|d| (d.name.as_str(), d.value.as_str())).collect();
    assert_eq!(custom, [("camera", "Small one"), ("take", "3")]);

    // What a probe would have said of the picture, and of the length.
    let (upright, long, grown) = (id("A hull"), id("Third flight"), id("loose 2023-05-06"));
    server
        .db
        .write(move |tx| {
            tx.execute("UPDATE creator_items SET vertical = 1 WHERE item_id = ?1", [upright])?;
            tx.execute("UPDATE items SET runtime_ms = 1500000 WHERE id = ?1", [long])?;
            tx.execute("UPDATE items SET min_age = 18 WHERE id = ?1", [grown])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let watched = ViewEvent { seconds: Some(5.0), completed: Some(true), skipped: None };
    owner.record_view(&id("A hull"), &watched).await.unwrap();
    owner.set_reaction(&id("First flight"), &Reaction { value: 1 }).await.unwrap();
    owner.subscribe_to_creator(&boats.id, &SubscribeInput { on: true }).await.unwrap();

    let table: Vec<(&str, ListVideosQuery, Vec<&str>)> = vec![
        ("library", ListVideosQuery { library: Some(lib.clone()), ..q() }, ALL.to_vec()),
        ("creator", ListVideosQuery { creator: Some(boats.id.clone()), ..q() }, vec!["A hull"]),
        ("playlist", ListVideosQuery { playlist: word("Spring"), ..q() }, vec!["second 2024-02-20", "First flight"]),
        (
            "in no playlist",
            ListVideosQuery { playlist: word(""), ..q() },
            vec!["A hull", "Third flight", "loose 2023-05-06"],
        ),
        ("tag", ListVideosQuery { tag: word("boats"), ..q() }, vec!["A hull"]),
        ("platform", ListVideosQuery { platform: word("Example"), ..q() }, vec!["Third flight", "First flight"]),
        ("a title's words", ListVideosQuery { search: word("flight"), ..q() }, vec!["Third flight", "First flight"]),
        ("the description's", ListVideosQuery { search: word("up it"), ..q() }, vec!["First flight"]),
        ("the creator's", ListVideosQuery { search: word("boat maker"), ..q() }, vec!["A hull"]),
        ("no wildcards", ListVideosQuery { search: word("%"), ..q() }, vec![]),
        ("upright", ListVideosQuery { vertical: Some(true), ..q() }, vec!["A hull"]),
        ("wide", ListVideosQuery { vertical: Some(false), ..q() }, ALL[1..].to_vec()),
        ("long", ListVideosQuery { long: Some(true), ..q() }, vec!["Third flight"]),
        (
            "short",
            ListVideosQuery { long: Some(false), ..q() },
            vec!["A hull", "second 2024-02-20", "First flight", "loose 2023-05-06"],
        ),
        ("followed", ListVideosQuery { subscribed: Some(true), ..q() }, vec!["A hull"]),
        ("liked", ListVideosQuery { liked: Some(true), ..q() }, vec!["First flight"]),
        ("played", ListVideosQuery { history: Some(true), ..q() }, vec!["A hull"]),
        ("latest", ListVideosQuery { sort: Some(VideoOrder::Latest), ..q() }, ALL.to_vec()),
        ("oldest", ListVideosQuery { sort: Some(VideoOrder::Oldest), ..q() }, ALL.iter().rev().copied().collect()),
        (
            "title",
            ListVideosQuery { sort: Some(VideoOrder::Title), ..q() },
            vec!["First flight", "A hull", "loose 2023-05-06", "second 2024-02-20", "Third flight"],
        ),
        ("a page", ListVideosQuery { limit: Some(2), offset: Some(1), ..q() }, ALL[1..3].to_vec()),
    ];
    for (name, query, expected) in table {
        assert_eq!(titles(&owner, query).await, expected, "{name}");
    }
    let popular = titles(&owner, ListVideosQuery { sort: Some(VideoOrder::Popular), ..q() }).await;
    assert_eq!(popular[..3], ["First flight", "Third flight", "A hull"]);
    let by_creator = titles(&owner, ListVideosQuery { sort: Some(VideoOrder::Creator), ..q() }).await;
    assert_eq!((by_creator[0].as_str(), by_creator[4].as_str()), ("A hull", "loose 2023-05-06"));
    assert!(owner.list_videos(&ListVideosQuery { limit: Some(2), ..q() }).await.unwrap().more);
    let liked = owner.get_video(&id("First flight")).await.unwrap();
    assert_eq!((liked.likes, liked.reaction), (1, 1));
    assert_eq!(owner.get_video(&id("A hull")).await.unwrap().views, 1);

    let ask = ListVideoTagsQuery { library: lib.clone() };
    let tags: Vec<String> = owner.list_video_tags(&ask).await.unwrap().tags;
    assert_eq!((tags.len(), tags[0].to_lowercase()), (3, "wind".into()), "{tags:?}");
    // The feed has them all.
    let feed = owner.list_for_you(&lib, &ListForYouQuery::default()).await.unwrap();
    assert_eq!(feed.cards.len(), 5);

    // A library of films holds no creators' videos, and what an account may not see isn't there for it.
    put(dir.path(), "Films/Paper Lantern (2011).mkv", None);
    let films = library(&owner, dir.path(), "Films", LibraryKind::Movies).await;
    assert_eq!(code(owner.list_videos(&ListVideosQuery { library: Some(films.clone()), ..q() }).await), "not_found");
    assert_eq!(code(owner.list_video_tags(&ListVideoTagsQuery { library: films }).await), "not_found");
    let kid =
        NewAccount { name: "Little".into(), password: Some(PASSWORD.into_secret()), role: Role::Kids, picture: None };
    let kid = owner.create_account(&kid).await.unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: true }), ..Limits::default() };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    let kid = server.sign_in("Little").await;
    assert_eq!(titles(&kid, q()).await, ALL[..4]);
    assert_eq!(code(kid.get_video(&id("loose 2023-05-06")).await), "not_found");
    assert_eq!(
        code(kid.list_related_videos(&id("loose 2023-05-06"), &ListRelatedVideosQuery::default()).await),
        "not_found"
    );
    let related = kid.list_related_videos(&id("A hull"), &ListRelatedVideosQuery::default()).await.unwrap();
    assert_eq!(related.videos.len(), 3);
    assert_eq!(code(kid.edit_video(&id("A hull"), &VideoChange::default()).await), "forbidden");

    // After a video: its playlist, then its tags, then its creator, then what is played most.
    let after = |limit| ListRelatedVideosQuery { limit };
    let related = owner.list_related_videos(&id("First flight"), &after(None)).await.unwrap().videos;
    let related: Vec<_> = related.iter().map(|v| v.item.title.as_str()).collect();
    assert_eq!(related, ["second 2024-02-20", "A hull", "Third flight", "loose 2023-05-06"]);
    assert_eq!(owner.list_related_videos(&id("First flight"), &after(Some(1))).await.unwrap().videos.len(), 1);
}

#[tokio::test]
async fn a_videos_own_details_are_edited_and_a_scan_keeps_them() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let dir = tempfile::tempdir().unwrap();
    let lib = clips(&owner, dir.path()).await;
    let find = ListVideosQuery { search: Some("First flight".into()), ..Default::default() };
    let id = owner.list_videos(&find).await.unwrap().videos[0].item.id.clone();
    let detail = |name: &str, value: &str| VideoDetail { name: name.into(), value: value.into() };
    let change = VideoChange {
        platform: Some("Elsewhere".into()),
        source_url: Some("https://example.test/other".into()),
        upload_date: Some("20220304".into()),
        tags: Some(vec!["#Sky".into(), "sky".into(), " calm ".into()]),
        playlist: Some("Best of".into()),
        creator: Some("Sky Watcher".into()),
        custom: Some(vec![detail("lens", "wide")]),
    };
    let check = |v: &Video| {
        assert_eq!((v.platform.as_deref(), v.playlist.as_deref()), (Some("Elsewhere"), Some("Best of")));
        assert_eq!(v.source_url.as_deref(), Some("https://example.test/other"));
        assert_eq!((v.upload_date.as_deref(), v.item.year), (Some("2022-03-04"), Some(2022)));
        assert_eq!(v.creator, "Sky Watcher");
        assert_eq!(v.custom, Some(vec![detail("lens", "wide")]));
    };
    check(&owner.edit_video(&id, &change).await.unwrap());
    let tagged = ListVideosQuery { tag: Some("sky".into()), ..Default::default() };
    assert_eq!(titles(&owner, tagged).await.len(), 1);
    // As a scan finds it before anything has described it: that is when it writes a title from its file again.
    server
        .db
        .write(|tx| tx.execute("UPDATE items SET match_state = 'unmatched'", []).map_err(wms_db::Error::from))
        .await
        .unwrap();
    scan(&owner, &lib).await;
    check(&owner.get_video(&id).await.unwrap());
    let tagged = ListVideosQuery { tag: Some("sky".into()), ..Default::default() };
    assert_eq!(titles(&owner, tagged).await.len(), 1, "the tags they typed are still there");
    // What is left out stays, and what is wrong changes nothing.
    let one = VideoChange { playlist: Some(String::new()), ..Default::default() };
    let now = owner.edit_video(&id, &one).await.unwrap();
    assert_eq!((now.playlist, now.creator.as_str()), (None, "Sky Watcher"));
    for wrong in [
        VideoChange { source_url: Some("javascript:alert(1)".into()), ..Default::default() },
        VideoChange { upload_date: Some("last week".into()), ..Default::default() },
        VideoChange { creator: Some("  ".into()), ..Default::default() },
    ] {
        assert_eq!(code(owner.edit_video(&id, &wrong).await), "invalid");
    }
    assert_eq!(owner.get_video(&id).await.unwrap().source_url.as_deref(), Some("https://example.test/other"));
    assert_eq!(code(owner.edit_video("999999", &change).await), "not_found");
}

#[tokio::test]
async fn a_music_videos_artist_is_its_creator() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("Music videos");
    put(&lib, "Mixed/Ada Lowe - Dawn.mp4", None);
    put(&lib, "Mixed/Harbour Band - Slow Tide.mp4", None);
    std::fs::write(
        lib.join("Mixed/Harbour Band - Slow Tide.nfo"),
        "<musicvideo><title>Slow Tide (Live)</title><artist>The Harbour Band</artist><album>Low Water</album><year>2009</year></musicvideo>",
    )
    .unwrap();
    library(&owner, dir.path(), "Music videos", LibraryKind::Musicvideos).await;
    let found = owner
        .list_videos(&ListVideosQuery { sort: Some(VideoOrder::Creator), ..Default::default() })
        .await
        .unwrap()
        .videos;
    let said: Vec<_> = found.iter().map(|v| (v.creator.as_str(), v.item.title.as_str())).collect();
    assert_eq!(said, [("Ada Lowe", "Dawn"), ("The Harbour Band", "Slow Tide (Live)")]);
    assert_eq!(
        (found[1].playlist.as_deref(), found[1].upload_date.as_deref()),
        (Some("Low Water"), Some("2009-01-01"))
    );
}
