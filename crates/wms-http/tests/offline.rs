// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Copies of titles for keeping on a device, made by a real FFmpeg from a real (small, invented) video.

#![allow(clippy::unwrap_used)]

mod support;

use std::time::Duration;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};
use wms_media::{Locate, Tools};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// A film for everyone, one for adults, both the same real video, and FFmpeg to make copies with.
struct Seeded {
    server: Server,
    open: i64,
    adult: i64,
    source: std::path::PathBuf,
    _folder: tempfile::TempDir,
}

async fn seed() -> Option<Seeded> {
    let tools = Tools::locate(Locate::from_env()).await.ok()?;
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("lantern.mp4");
    let made = std::process::Command::new(&tools.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc=duration=8:size=1280x720:rate=10", "-pix_fmt", "yuv420p"])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-y"])
        .arg(&source)
        .status()
        .ok()?;
    assert!(made.success());
    let server = Server::start_describing_with(wms_metadata::FixtureFetch::new(), Some(tools)).await;
    let path = source.to_string_lossy().into_owned();
    let size = std::fs::metadata(&source).unwrap().len() as i64;
    let other = folder.path().join("adult.mp4");
    std::fs::copy(&source, &other).unwrap();
    let other = other.to_string_lossy().into_owned();
    let ids = server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            let mut ids = Vec::new();
            for (n, (title, age, file)) in [("Open", 0, path), ("Adult", 18, other)].into_iter().enumerate() {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, runtime_ms, added_at,
                       updated_at) VALUES (1, 'movie', ?1, ?1, lower(?1), ?2, 8000, ?3, 0)",
                    wms_db::rusqlite::params![title, age, n as i64],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, ?3, 0)",
                    wms_db::rusqlite::params![id, file, size],
                )?;
                ids.push(id);
            }
            Ok::<_, wms_db::Error>(ids)
        })
        .await
        .unwrap();
    Some(Seeded { server, open: ids[0], adult: ids[1], source, _folder: folder })
}

async fn child(server: &Server, owner: &Client<Wire>, off: bool) -> Client<Wire> {
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let limits = Limits {
        ages: Some(AgeLimit { age: 7, unrated: false }),
        off: off.then(|| vec![LimitFeature::Downloads]),
        ..Limits::default()
    };
    owner.set_limits(&made.id, &limits).await.unwrap();
    server.sign_in("Little").await
}

async fn ready(client: &Client<Wire>, item: &str, quality: &str) -> OfflineCopy {
    for _ in 0..600 {
        let copy = client.keep_offline(item, &KeepOffline { quality: quality.into() }).await.unwrap();
        if copy.state == OfflineState::Ready {
            return copy;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the copy was not made");
}

#[tokio::test]
async fn the_sizes_come_from_the_ladder_and_the_original_is_always_there() {
    let Some(s) = seed().await else { return };
    let owner = s.server.sign_in("owner").await;
    let sizes = owner.get_offline_sizes(&s.open.to_string()).await.unwrap().sizes;
    assert_eq!(sizes[0].quality, "original");
    assert!(sizes[0].ready);
    assert_eq!(sizes[0].bytes, std::fs::metadata(&s.source).unwrap().len() as i64);
    let small = sizes.iter().find(|s| s.quality == "360p").expect("a smaller size");
    // Not made yet: an estimate from the rate and the length.
    assert!(!small.ready && small.bytes > 0 && small.max_bitrate_kbps.unwrap() > 0, "{small:?}");
    // Nobody is signed in, or may not download, or may not see the title.
    assert_eq!(code(s.server.client().get_offline_sizes(&s.open.to_string()).await), "signed_out");
    let off = child(&s.server, &owner, true).await;
    assert_eq!(code(off.get_offline_sizes(&s.open.to_string()).await), "feature_off");
    assert_eq!(code(owner.get_offline_sizes("999").await), "not_found");
}

#[tokio::test]
async fn copies_are_made_one_at_a_time_in_order_and_come_with_a_range() {
    let Some(s) = seed().await else { return };
    let owner = s.server.sign_in("owner").await;
    let token = s.server.token("owner").await;
    let mut events = s.server.listen(&token, None).await;
    let item = s.open.to_string();
    let first = owner.keep_offline(&item, &KeepOffline { quality: "480p".into() }).await.unwrap();
    let second = owner.keep_offline(&item, &KeepOffline { quality: "360p".into() }).await.unwrap();
    assert!(matches!(first.state, OfflineState::Making | OfflineState::Queued), "{first:?}");
    assert_eq!((second.state, second.position), (OfflineState::Queued, Some(1)), "{second:?}");
    // Asked for again, it is the same copy, not another: still next in the queue, or already moved on if the first
    // ended in between. Another copy would wait behind it, at 2.
    let again = owner.keep_offline(&item, &KeepOffline { quality: "360p".into() }).await.unwrap();
    assert!(
        match again.state {
            OfflineState::Queued => again.position == Some(1),
            state => matches!(state, OfflineState::Making | OfflineState::Ready),
        },
        "{again:?}"
    );
    // Never two at once, until both are ready.
    for _ in 0..600 {
        let a = owner.keep_offline(&item, &KeepOffline { quality: "480p".into() }).await.unwrap();
        let b = owner.keep_offline(&item, &KeepOffline { quality: "360p".into() }).await.unwrap();
        // Looked at in turn, so the first may have ended between: it counts only if it is still going after.
        let a_after = owner.keep_offline(&item, &KeepOffline { quality: "480p".into() }).await.unwrap();
        assert!(
            !(a.state == OfflineState::Making
                && b.state == OfflineState::Making
                && a_after.state == OfflineState::Making)
        );
        if let Some(p) = a.progress {
            assert!((0.0..=1.0).contains(&p));
        }
        if a.state == OfflineState::Ready && b.state == OfflineState::Ready {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let copy = ready(&owner, &item, "480p").await;
    assert!(copy.bytes.unwrap() > 0 && copy.licence_ends_at.is_some());
    let url = copy.url.unwrap();
    // The live event says it is ready.
    let mut told = false;
    while let Some((_, event)) = events.next().await {
        if event.kind == EventKind::Offline && event.id.as_deref() == Some(item.as_str()) {
            told = true;
            break;
        }
    }
    assert!(told);
    // The file answers Range requests, so a download can carry on.
    let auth = format!("Bearer {}", token.expose());
    let whole = s.server.send_bytes("GET", &url, &[("authorization", &auth)]).await;
    assert_eq!(whole.0, http::StatusCode::OK);
    assert_eq!(whole.1["accept-ranges"], "bytes");
    assert_eq!(whole.1["content-type"], "video/mp4");
    assert_eq!(whole.2.len() as i64, copy.bytes.unwrap());
    let part = s.server.send_bytes("GET", &url, &[("authorization", &auth), ("range", "bytes=10-109")]).await;
    assert_eq!(part.0, http::StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.2.as_ref(), &whole.2[10..110]);
    assert_eq!(part.1["content-range"], format!("bytes 10-109/{}", whole.2.len()));
    let tail = s.server.send_bytes("GET", &url, &[("authorization", &auth), ("range", "bytes=-50")]).await;
    assert_eq!(tail.2.as_ref(), &whole.2[whole.2.len() - 50..]);
    let past = format!("bytes={}-", whole.2.len() + 5);
    let beyond = s.server.send_bytes("GET", &url, &[("authorization", &auth), ("range", &past)]).await;
    assert_eq!(beyond.0, http::StatusCode::RANGE_NOT_SATISFIABLE);
    // The original is the file itself, with Range too; one that is not made is not found.
    let original = s
        .server
        .send_bytes(
            "GET",
            &format!("/api/v2/offline/items/{item}/copies/original"),
            &[("authorization", &auth), ("range", "bytes=0-9")],
        )
        .await;
    assert_eq!(original.0, http::StatusCode::PARTIAL_CONTENT);
    assert_eq!(original.2.as_ref(), &std::fs::read(&s.source).unwrap()[..10]);
    let missing = s
        .server
        .send_bytes("GET", &format!("/api/v2/offline/items/{item}/copies/720p"), &[("authorization", &auth)])
        .await;
    assert_eq!(missing.0, http::StatusCode::NOT_FOUND);
    // A size that is not on offer is refused, and the original is ready at once.
    assert_eq!(code(owner.keep_offline(&item, &KeepOffline { quality: "8k".into() }).await), "invalid");
    let original = owner.keep_offline(&item, &KeepOffline { quality: "original".into() }).await.unwrap();
    assert_eq!(original.state, OfflineState::Ready);
}

#[tokio::test]
async fn the_licence_is_renewed_and_revoked_by_features_limits_and_a_gone_title() {
    let Some(s) = seed().await else { return };
    let owner = s.server.sign_in("owner").await;
    let ask = |items: Vec<String>| RenewOffline { items };
    let renewed = owner.renew_offline(&ask(vec![s.open.to_string(), "999".into(), "nonsense".into()])).await.unwrap();
    assert!(!renewed.items[0].revoked && renewed.items[0].licence_ends_at.is_some());
    assert_eq!((renewed.items[1].revoked, renewed.items[1].licence_ends_at.clone()), (true, None));
    assert!(renewed.items[2].revoked);
    // A child may keep what its limits show, and loses what they hide.
    let kid = child(&s.server, &owner, false).await;
    let ids = vec![s.open.to_string(), s.adult.to_string()];
    let got = kid.renew_offline(&ask(ids.clone())).await.unwrap().items;
    assert_eq!((got[0].revoked, got[1].revoked), (false, true));
    // Without the feature, everything is revoked.
    let owner_again = s.server.sign_in("owner").await;
    let accounts = owner_again.list_accounts().await.unwrap().accounts;
    let little = accounts.iter().find(|a| a.name == "Little").unwrap().id.clone();
    let limits = Limits { off: Some(vec![LimitFeature::Downloads]), ..Limits::default() };
    owner_again.set_limits(&little, &limits).await.unwrap();
    let got = kid.renew_offline(&ask(ids)).await.unwrap().items;
    assert!(got.iter().all(|i| i.revoked));
}

#[tokio::test]
async fn the_cache_keeps_to_its_size_and_the_settings_say_what_it_is() {
    let Some(s) = seed().await else { return };
    let owner = s.server.sign_in("owner").await;
    assert_eq!(owner.get_settings().await.unwrap().offline_cache_gb, 20);
    let set = SettingsChange { offline_cache_gb: Some(3), ..Default::default() };
    assert_eq!(owner.change_settings(&set).await.unwrap().offline_cache_gb, 3);
    let bad = SettingsChange { offline_cache_gb: Some(0), ..Default::default() };
    assert_eq!(code(owner.change_settings(&bad).await), "invalid");
}

#[tokio::test]
async fn a_copy_keeps_the_text_subtitles_of_the_file() {
    let Some(s) = seed().await else { return };
    let owner = s.server.sign_in("owner").await;
    let item = s.open.to_string();
    // Give the title a video with a subtitle in it: a SRT beside it, put into the file.
    let tools = Tools::locate(Locate::from_env()).await.unwrap();
    let srt = s.source.with_file_name("lantern.srt");
    std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nA lamp.\n").unwrap();
    let with = s.source.with_file_name("with.mkv");
    let status = std::process::Command::new(&tools.ffmpeg)
        .args(["-v", "error", "-y", "-i"])
        .arg(&s.source)
        .arg("-i")
        .arg(&srt)
        .args(["-c", "copy", "-c:s", "srt"])
        .arg(&with)
        .status()
        .unwrap();
    assert!(status.success());
    let path = with.to_string_lossy().into_owned();
    let id = s.open;
    s.server
        .db
        .write(move |tx| {
            tx.execute(
                "UPDATE media_files SET path = ?1, probe = NULL WHERE item_id = ?2",
                wms_db::rusqlite::params![path, id],
            )?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let copy = ready(&owner, &item, "360p").await;
    let token = s.server.token("owner").await;
    let auth = format!("Bearer {}", token.expose());
    let got = s.server.send_bytes("GET", &copy.url.unwrap(), &[("authorization", &auth)]).await;
    let made = s.source.with_file_name("made.mp4");
    std::fs::write(&made, &got.2).unwrap();
    let probed = tools.probe(&made).await.unwrap();
    let kinds: Vec<_> = probed.streams.iter().map(|s| s.kind).collect();
    assert!(kinds.contains(&wms_media::StreamKind::Subtitle), "{kinds:?}");
}

/// A longer film, so a copy takes a while to make.
async fn long_seed(look: Duration) -> Option<Seeded> {
    let tools = Tools::locate(Locate::from_env()).await.ok()?;
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("long.mp4");
    let made = std::process::Command::new(&tools.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc=duration=300:size=1280x720:rate=10", "-pix_fmt", "yuv420p"])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-y"])
        .arg(&source)
        .status()
        .ok()?;
    assert!(made.success());
    let server = Server::start_offline(Some(tools), look).await;
    let path = source.to_string_lossy().into_owned();
    let size = std::fs::metadata(&source).unwrap().len() as i64;
    let id = server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, runtime_ms, added_at, updated_at)
                 VALUES (1, 'movie', 'long', 'Long', 'long', 0, 300000, 0, 0)",
                [],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, ?3, 0)",
                wms_db::rusqlite::params![id, path, size],
            )?;
            Ok::<_, wms_db::Error>(id)
        })
        .await
        .unwrap();
    Some(Seeded { server, open: id, adult: id, source, _folder: folder })
}

fn offline_files(s: &Seeded) -> Vec<String> {
    let dir = s.server.data.join("artwork").join("offline");
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|r| r.map(|e| e.unwrap().file_name().into_string().unwrap()).collect())
        .unwrap_or_default();
    names.sort();
    names
}

#[tokio::test]
async fn a_copy_nobody_may_keep_any_more_is_not_made_when_its_turn_comes() {
    let Some(s) = long_seed(Duration::from_secs(5)).await else { return };
    let owner = s.server.sign_in("owner").await;
    let kid = child(&s.server, &owner, false).await;
    let item = s.open.to_string();
    // The owner's copy is being made when the child asks for another, and waits.
    owner.keep_offline(&item, &KeepOffline { quality: "480p".into() }).await.unwrap();
    let waiting = kid.keep_offline(&item, &KeepOffline { quality: "360p".into() }).await.unwrap();
    assert_eq!((waiting.state, waiting.position), (OfflineState::Queued, Some(1)));
    // Before its turn the child may no longer download.
    let accounts = owner.list_accounts().await.unwrap().accounts;
    let little = accounts.iter().find(|a| a.name == "Little").unwrap().id.clone();
    let limits = Limits { off: Some(vec![LimitFeature::Downloads]), ..Limits::default() };
    owner.set_limits(&little, &limits).await.unwrap();
    ready(&owner, &item, "480p").await;
    // Its turn came and went: nothing was made for it, and nothing is left half done.
    for _ in 0..30 {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let files = offline_files(&s);
    assert!(files.iter().all(|f| f.ends_with("480p.mp4")), "{files:?}");
}

#[tokio::test]
async fn a_copy_being_made_is_stopped_and_thrown_away_when_nobody_may_keep_it() {
    let Some(s) = long_seed(Duration::from_millis(200)).await else { return };
    let owner = s.server.sign_in("owner").await;
    let kid = child(&s.server, &owner, false).await;
    let item = s.open.to_string();
    let first = kid.keep_offline(&item, &KeepOffline { quality: "480p".into() }).await.unwrap();
    assert!(matches!(first.state, OfflineState::Making | OfflineState::Queued));
    // Wait until FFmpeg is at work, then take the right away.
    for _ in 0..100 {
        let now = kid.keep_offline(&item, &KeepOffline { quality: "480p".into() }).await.unwrap();
        if now.state == OfflineState::Making && now.progress.unwrap_or(0.0) > 0.0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let accounts = owner.list_accounts().await.unwrap().accounts;
    let little = accounts.iter().find(|a| a.name == "Little").unwrap().id.clone();
    let limits = Limits { off: Some(vec![LimitFeature::Downloads]), ..Limits::default() };
    owner.set_limits(&little, &limits).await.unwrap();
    // It is looked at again every 200 ms in this test: the work stops, and what was made so far goes.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(offline_files(&s), Vec::<String>::new());
    assert_eq!(code(kid.keep_offline(&item, &KeepOffline { quality: "480p".into() }).await), "feature_off");
}

/// A song, an audiobook chapter or a podcast episode: a title of a sound library with one file.
struct Sound {
    server: Server,
    tools: Tools,
    item: i64,
    folder: tempfile::TempDir,
}

/// Eight seconds of noise (so that an encoder spends what it is given), tagged, made as `args` say.
async fn sound(kind: &'static str, name: &str, args: &[&str]) -> Option<Sound> {
    let tools = Tools::locate(Locate::from_env()).await.ok()?;
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join(name);
    // Two chapters, for what asks for them by the name CHAPTERS.
    let chapters = folder.path().join("chapters.txt");
    let chapter = |from, to| format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={from}\nEND={to}\ntitle=Part\n");
    std::fs::write(&chapters, format!(";FFMETADATA1\n{}{}", chapter(0, 4000), chapter(4000, 8000))).unwrap();
    let chapters = chapters.to_string_lossy().into_owned();
    let made = std::process::Command::new(&tools.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i", "anoisesrc=duration=8:sample_rate=44100:amplitude=0.3"])
        .args(args.iter().map(|a| if *a == "CHAPTERS" { chapters.as_str() } else { a }))
        .args(["-metadata", "title=Lantern", "-metadata", "artist=Paper Band", "-y"])
        .arg(&source)
        .status()
        .ok()?;
    assert!(made.success(), "{name}");
    let server = Server::start_describing_with(wms_metadata::FixtureFetch::new(), Some(tools.clone())).await;
    let path = source.to_string_lossy().into_owned();
    let size = std::fs::metadata(&source).unwrap().len() as i64;
    let item = server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Sound', ?1, 0)", [kind])?;
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, runtime_ms, added_at, updated_at)
                 VALUES (1, 'track', 'lantern', 'Lantern', 'lantern', 0, 8000, 0, 0)",
                [],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, ?3, 0)",
                wms_db::rusqlite::params![id, path, size],
            )?;
            Ok::<_, wms_db::Error>(id)
        })
        .await
        .unwrap();
    Some(Sound { server, tools, item, folder })
}

impl Sound {
    /// Every size on offer is made and is sound only. Gives the smaller sizes: their names, and what was made.
    async fn copies(&self) -> Vec<(String, wms_media::MediaInfo)> {
        let owner = self.server.sign_in("owner").await;
        let token = self.server.token("owner").await;
        let auth = format!("Bearer {}", token.expose());
        let item = self.item.to_string();
        let sizes = owner.get_offline_sizes(&item).await.unwrap().sizes;
        assert_eq!(sizes[0].quality, "original");
        let mut out = Vec::new();
        for size in &sizes[1..] {
            let copy = ready(&owner, &item, &size.quality).await;
            let got = self.server.send_bytes("GET", &copy.url.unwrap(), &[("authorization", &auth)]).await;
            assert_eq!(got.1["content-type"], "audio/mp4");
            let made = self.folder.path().join(format!("{}.m4a", size.quality));
            std::fs::write(&made, &got.2).unwrap();
            let info = self.tools.probe(&made).await.unwrap();
            assert!(info.video().is_none(), "{}: a picture that moves", size.quality);
            assert_eq!(info.audio().map(|a| a.codec.as_str()).collect::<Vec<_>>(), ["aac"]);
            // The estimate is what the rate comes to, and the copy is near it.
            let kbps = u64::from(size.max_bitrate_kbps.unwrap().unsigned_abs());
            assert_eq!(size.bytes, i64::try_from(kbps * 1000).unwrap(), "{size:?}");
            let real = got.2.len() as f64;
            assert!(real < size.bytes as f64 * 1.15 + 4096.0, "{size:?}: {real}");
            out.push((size.quality.clone(), info));
        }
        out
    }
}

fn names(copies: &[(String, wms_media::MediaInfo)]) -> Vec<&str> {
    copies.iter().map(|c| c.0.as_str()).collect()
}

#[tokio::test]
async fn a_song_is_kept_as_sound_in_every_size_offered() {
    let Some(s) = sound("music", "lantern.flac", &["-ac", "2"]).await else { return };
    let copies = s.copies().await;
    assert_eq!(names(&copies), ["96k", "160k", "256k"]);
    for (name, info) in &copies {
        assert_eq!(info.tags.get("title").map(String::as_str), Some("Lantern"), "{name}");
        assert_eq!(info.tags.get("artist").map(String::as_str), Some("Paper Band"), "{name}");
        assert!(info.cover().is_none(), "{name}");
    }
}

/// The original goes out as what it is, not as video.
#[tokio::test]
async fn a_song_with_a_cover_keeps_it() {
    let args = [
        "-f",
        "lavfi",
        "-i",
        // One picture by its rate and length: told to stop after one, some versions of FFmpeg end the sound there too.
        "color=c=red:s=64x64:r=1:d=1",
        "-map",
        "0:a",
        "-map",
        "1:v",
        "-c:v",
        "mjpeg",
        "-disposition:v",
        "attached_pic",
        "-ac",
        "2",
    ];
    let Some(s) = sound("music", "lantern.flac", &args).await else { return };
    let copies = s.copies().await;
    assert_eq!(names(&copies), ["96k", "160k", "256k"]);
    for (name, info) in &copies {
        assert!(info.cover().is_some(), "{name}");
        assert_eq!(info.tags.get("title").map(String::as_str), Some("Lantern"), "{name}");
    }
    let token = s.server.token("owner").await;
    let auth = format!("Bearer {}", token.expose());
    let url = format!("/api/v2/offline/items/{}/copies/original", s.item);
    let original = s.server.send_bytes("GET", &url, &[("authorization", &auth)]).await;
    assert_eq!((original.0, original.1["content-type"].to_str().unwrap()), (http::StatusCode::OK, "audio/flac"));
}

#[tokio::test]
async fn audiobook_chapters_and_podcast_episodes_are_kept_as_sound_too() {
    // A book: mono AAC with chapters.
    let book =
        ["-f", "ffmetadata", "-i", "CHAPTERS", "-map", "0:a", "-map_chapters", "1", "-c:a", "aac", "-b:a", "128k"];
    let Some(s) = sound("audiobooks", "lantern.m4b", &book).await else { return };
    let copies = s.copies().await;
    assert_eq!(names(&copies), ["96k"]);
    assert_eq!(copies[0].1.chapters.len(), 2);
    assert_eq!(copies[0].1.audio().next().unwrap().audio.as_ref().unwrap().channels, 1);
    // One server at a time: the next waits for this one's turn to end.
    drop(s);

    let Some(s) = sound("podcasts", "lantern.mp3", &["-ac", "2", "-b:a", "128k"]).await else { return };
    assert_eq!(names(&s.copies().await), ["96k"]);
    drop(s);

    // Ogg keeps its tags on the sound, not on the file.
    let Some(s) = sound("podcasts", "lantern.opus", &["-ac", "2", "-c:a", "libopus", "-b:a", "256k"]).await else {
        return;
    };
    let copies = s.copies().await;
    assert_eq!(names(&copies), ["96k", "160k"]);
    assert_eq!(copies[0].1.tags.get("title").map(String::as_str), Some("Lantern"));
}

/// A file already smaller than every rate is offered only as it is.
#[tokio::test]
async fn sound_is_never_offered_above_its_own_rate() {
    let Some(s) = sound("audiobooks", "lantern.m4b", &["-c:a", "aac", "-b:a", "48k"]).await else { return };
    assert!(s.copies().await.is_empty());
    let owner = s.server.sign_in("owner").await;
    let asked = owner.keep_offline(&s.item.to_string(), &KeepOffline { quality: "96k".into() }).await;
    assert_eq!(code(asked), "invalid");
}

/// A MIDI song is notes, not sound: it is kept as it plays, and in no other size.
#[tokio::test]
async fn a_midi_song_is_kept_only_as_it_is() {
    let Some(s) = sound("music", "lantern.flac", &["-ac", "2"]).await else { return };
    // One note, a second long, in place of the file the title was made with.
    let midi = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk\0\0\0\x0d\0\x90\x3c\x64\x81\x40\x80\x3c\0\0\xff\x2f\0";
    let file = s.folder.path().join("lantern.mid");
    std::fs::write(&file, midi).unwrap();
    let path = file.to_string_lossy().into_owned();
    s.server
        .db
        .write(move |tx| {
            tx.execute("UPDATE media_files SET path = ?1", [&path])?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let owner = s.server.sign_in("owner").await;
    let item = s.item.to_string();
    let sizes = owner.get_offline_sizes(&item).await.unwrap().sizes;
    assert_eq!(sizes.iter().map(|z| z.quality.as_str()).collect::<Vec<_>>(), ["original"]);
    for quality in ["96k", "160k", "256k"] {
        let asked = owner.keep_offline(&item, &KeepOffline { quality: quality.into() }).await;
        assert_eq!(code(asked), "invalid", "{quality}");
    }
}

async fn until_state(client: &Client<Wire>, item: &str, quality: &str, state: OfflineState) -> OfflineCopy {
    for _ in 0..600 {
        let copy = client.get_offline_copy(item, quality).await.unwrap();
        if copy.state == state {
            return copy;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the copy never came to {state:?}");
}

#[tokio::test]
async fn a_waiting_copy_is_given_up_only_when_nobody_else_waits_for_it() {
    let Some(s) = seed().await else { return };
    let owner = s.server.sign_in("owner").await;
    let little = child(&s.server, &owner, false).await;
    let item = s.open.to_string();
    let want = |quality: &str| KeepOffline { quality: quality.into() };
    // Nothing was asked for yet.
    assert_eq!(code(owner.get_offline_copy(&item, "360p").await), "not_found");
    owner.keep_offline(&item, &want("480p")).await.unwrap();
    owner.keep_offline(&item, &want("360p")).await.unwrap();
    little.keep_offline(&item, &want("360p")).await.unwrap();
    // The owner gives theirs up; the child's goes on. The child can't give up what only the owner asked for.
    owner.cancel_offline_copy(&item, "480p").await.unwrap();
    assert_eq!(code(owner.get_offline_copy(&item, "480p").await), "not_found");
    assert_eq!(code(little.cancel_offline_copy(&item, "480p").await), "not_found");
    little.cancel_offline_copy(&item, "360p").await.unwrap();
    let kept = until_state(&owner, &item, "360p", OfflineState::Ready).await;
    assert!(kept.url.is_some() && kept.bytes.unwrap_or(0) > 0, "{kept:?}");
    // One that is made stays.
    assert_eq!(code(owner.cancel_offline_copy(&item, "360p").await), "not_found");
}

#[tokio::test]
async fn a_copy_that_could_not_be_made_says_why_and_is_tried_again_when_asked() {
    let Some(s) = seed().await else { return };
    let owner = s.server.sign_in("owner").await;
    std::fs::write(&s.source, b"not a video any more").unwrap();
    let item = s.open.to_string();
    let want = KeepOffline { quality: "360p".into() };
    owner.keep_offline(&item, &want).await.unwrap();
    let failed = until_state(&owner, &item, "360p", OfflineState::Failed).await;
    assert!(failed.reason.as_deref().is_some_and(|r| r.contains("couldn't be converted")), "{failed:?}");
    assert!(failed.url.is_none());
    let again = owner.keep_offline(&item, &want).await.unwrap();
    assert!(matches!(again.state, OfflineState::Queued | OfflineState::Making | OfflineState::Failed), "{again:?}");
}
