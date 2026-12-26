// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The whole of lyrics over a real database, real files and, where FFmpeg is installed, real sound.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use wms_core::Core;
use wms_db::Db;
use wms_library::Library;
use wms_lyrics::online::{Online, Provider, Query};
use wms_lyrics::service::Asked;
use wms_lyrics::{Error, Lyrics, Settings, Song, Source, Timing};
use wms_media::{Locate, Tools};
use wms_metadata::{FetchError, FixtureFetch};

struct Server {
    _dir: tempfile::TempDir,
    db: Db,
    lyrics: Lyrics,
    public: Arc<FixtureFetch>,
    music: PathBuf,
}

async fn server(public: FixtureFetch, tools: Option<Tools>) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    Library::start(db.clone(), Core::new(db.clone()).await.unwrap()).await.unwrap();
    db.write(|t| {
        t.execute_batch(
            "INSERT INTO accounts (id, name, name_key, role, password_hash, created_at)
             VALUES (1, 'Ada', 'ada', 'admin', 'x', 0), (2, 'Bo', 'bo', 'adult', 'x', 0);
             INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Tunes', 'music', 0);
             INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
             VALUES (10, 1, 'track', 'a', 'Paper Lantern', 'paper lantern', 0, 0),
                    (11, 1, 'video', 'b', 'Paper Lantern (video)', 'paper lantern', 0, 0);",
        )?;
        Ok::<_, wms_db::Error>(())
    })
    .await
    .unwrap();
    let public = Arc::new(public);
    let online = Online::new(public.clone(), Arc::new(FixtureFetch::new()));
    let lyrics = Lyrics::start(db.clone(), online).await.unwrap();
    if let Some(tools) = tools {
        lyrics.use_tools(tools);
    }
    let music = dir.path().join("music");
    std::fs::create_dir(&music).unwrap();
    Server { _dir: dir, db, lyrics, public, music }
}

fn song(s: &Server) -> Song {
    let path = s.music.join("Paper Lantern.flac");
    if !path.exists() {
        std::fs::write(&path, b"not really sound").unwrap();
    }
    Song {
        id: 10,
        path: Some(path),
        query: Query {
            artist: "The Invented".into(),
            title: "Paper Lantern".into(),
            album: String::new(),
            duration_ms: Some(40_000),
        },
        online_allowed: true,
        voice: None,
        companion: None,
    }
}

const ADA: Asked = Asked { account: 1, item: 10, default_ms: 0 };
const BO: Asked = Asked { account: 2, item: 10, default_ms: 0 };

fn online_on() -> Settings {
    Settings { online: true, ..Settings::default() }
}

fn found(synced: &str) -> serde_json::Value {
    json!({"id": 5, "trackName": "Paper Lantern", "artistName": "The Invented", "duration": 40.0, "syncedLyrics": synced})
}

#[tokio::test]
async fn correction_then_file_then_tags_then_online() {
    let s = server(FixtureFetch::new().json("/api/get?", found("[00:01.00]from online")), None).await;
    let song = song(&s);
    let off = Settings::default();
    // Off: nothing is asked, whatever the player sends.
    let a = s.lyrics.get(&song, ADA, &off, true, true).await.unwrap();
    assert!(a.source.is_none() && !a.online && s.public.requests().is_empty());
    // On, but not asked to fetch.
    let a = s.lyrics.get(&song, ADA, &online_on(), false, false).await.unwrap();
    assert!(a.source.is_none() && a.online && s.public.requests().is_empty());
    let a = s.lyrics.get(&song, ADA, &online_on(), true, false).await.unwrap();
    assert_eq!((a.source, a.doc.plain.as_str()), (Some(Source::Online(Provider::Lrclib)), "from online"));
    assert_eq!(a.source.unwrap().credit().unwrap().0, "LRCLIB");
    // Kept: not asked again, and still there with online turned off.
    let a = s.lyrics.get(&song, BO, &off, true, false).await.unwrap();
    assert_eq!((a.source.unwrap().id(), s.public.requests().len()), ("lrclib", 1));

    // A tag inside the song comes before online.
    let mut tag = id3::Tag::new();
    id3::TagLike::add_frame(
        &mut tag,
        id3::frame::Lyrics { lang: "eng".into(), description: String::new(), text: "from the tag".into() },
    );
    let mut bytes = Vec::new();
    tag.write_to(&mut bytes, id3::Version::Id3v24).unwrap();
    std::fs::write(song.path.as_ref().unwrap(), bytes).unwrap();
    let a = s.lyrics.get(&song, ADA, &online_on(), true, false).await.unwrap();
    assert_eq!((a.source, a.doc.plain.as_str()), (Some(Source::Embedded), "from the tag"));

    std::fs::write(s.music.join("Paper Lantern.lrc"), "[00:02.00]from the file").unwrap();
    let a = s.lyrics.get(&song, ADA, &online_on(), true, false).await.unwrap();
    assert_eq!((a.source, a.doc.plain.as_str()), (Some(Source::Sidecar), "from the file"));

    s.lyrics.save_text(10, 1, "[00:03.00]typed by an admin").await.unwrap();
    let a = s.lyrics.get(&song, ADA, &off, false, false).await.unwrap();
    assert_eq!((a.source, a.doc.lines[0].at_ms), (Some(Source::Override(None)), 3000));
    s.lyrics.save_instrumental(10, 1).await.unwrap();
    let a = s.lyrics.get(&song, ADA, &off, false, false).await.unwrap();
    assert!(a.instrumental && a.doc.is_empty());

    // Forgetting takes away the correction and the lookup, not the file.
    s.lyrics.forget(10).await.unwrap();
    let a = s.lyrics.get(&song, ADA, &off, false, false).await.unwrap();
    assert_eq!(a.source, Some(Source::Sidecar));
}

#[tokio::test]
async fn what_is_saved_is_limited() {
    let s = server(FixtureFetch::new(), None).await;
    for bad in [String::new(), "[ar:only tags]".into(), "x".repeat(wms_lyrics::MAX_BYTES + 1)] {
        assert!(matches!(s.lyrics.save_text(10, 1, &bad).await, Err(Error::Invalid(_))));
    }
    let long = "w".repeat(301);
    assert!(matches!(s.lyrics.search(&song(&s), &online_on(), &long).await, Err(Error::Invalid(_))));
    assert!(matches!(s.lyrics.search(&song(&s), &Settings::default(), "x").await, Err(Error::Off(_))));
    assert!(matches!(s.lyrics.choose(10, 1, &Settings::default(), Provider::Lrclib, "5").await, Err(Error::Off(_))));
}

#[tokio::test]
async fn a_search_result_chosen_by_hand_stays_until_forgotten() {
    let public = FixtureFetch::new()
        .json("/api/search?q=", json!([found("[00:01.00]the right one")]))
        .json("/api/get/5", found("[00:01.00]the right one"));
    let s = server(public, None).await;
    let song = song(&s);
    std::fs::write(s.music.join("Paper Lantern.txt"), "wrong words beside it").unwrap();
    let results = s.lyrics.search(&song, &online_on(), "lantern").await.unwrap();
    s.lyrics.choose(10, 1, &online_on(), results[0].provider, &results[0].id).await.unwrap();
    s.lyrics.clear_cache().await.unwrap();
    let a = s.lyrics.get(&song, ADA, &Settings::default(), false, false).await.unwrap();
    assert_eq!(a.source, Some(Source::Override(Some(Provider::Lrclib))));
    assert_eq!(a.doc.plain, "the right one");
}

#[tokio::test]
async fn nothing_found_is_remembered_and_failures_are_not() {
    let s = server(FixtureFetch::new().status("/api/get?", 404, "{}").json("/api/search?", json!([])), None).await;
    let song = song(&s);
    let a = s.lyrics.get(&song, ADA, &online_on(), true, false).await.unwrap();
    assert!(a.tried && a.source.is_none() && a.failed.is_none());
    let asked = s.public.requests().len();
    assert!(s.lyrics.get(&song, ADA, &online_on(), true, false).await.unwrap().tried);
    assert_eq!(s.public.requests().len(), asked, "not asked twice");
    // After two weeks it is asked again.
    s.db.write(|t| {
        t.execute("UPDATE lyrics_cache SET fetched_at = fetched_at - 15 * 86400", [])?;
        Ok::<_, wms_db::Error>(())
    })
    .await
    .unwrap();
    s.lyrics.get(&song, ADA, &online_on(), true, false).await.unwrap();
    assert!(s.public.requests().len() > asked);
    s.lyrics.clear_cache().await.unwrap();
    assert!(!s.lyrics.get(&song, ADA, &online_on(), false, false).await.unwrap().tried);

    let s = server(FixtureFetch::new().reply(None, "lrclib", |_| Err(FetchError::Timeout)), None).await;
    let a = s.lyrics.get(&self::song(&s), ADA, &online_on(), true, false).await.unwrap();
    assert!(a.failed.is_some() && !a.tried);
}

#[tokio::test]
async fn own_and_shared_offsets() {
    let s = server(FixtureFetch::new(), None).await;
    let song = song(&s);
    let at = async |who| s.lyrics.get(&song, who, &Settings::default(), false, false).await.unwrap().offset_ms;
    s.lyrics.set_offset(10, ADA, 700).await.unwrap();
    assert_eq!((at(ADA).await, at(BO).await), (700, 0));
    s.lyrics.set_shared_offset(ADA, Some(-200)).await.unwrap();
    assert_eq!((at(ADA).await, at(BO).await), (700, -200));
    // Back to what everyone has: nothing of theirs is kept, so a later shared change reaches them.
    s.lyrics.set_offset(10, ADA, -200).await.unwrap();
    s.lyrics.set_shared_offset(ADA, Some(300)).await.unwrap();
    assert_eq!(at(ADA).await, 300);
    s.lyrics.set_shared_offset(ADA, None).await.unwrap();
    assert_eq!(at(ADA).await, 0);
    assert!(matches!(s.lyrics.set_offset(10, ADA, 120_001).await, Err(Error::Invalid(_))));
    assert!(matches!(s.lyrics.set_shared_offset(ADA, Some(i64::MIN)).await, Err(Error::Invalid(_))));
    // A video has offsets of its own, around where its song starts in it.
    let video = Asked { account: 1, item: 11, default_ms: 200_000 };
    assert_eq!(at(video).await, 200_000);
    s.lyrics.set_offset(10, video, 201_000).await.unwrap();
    assert_eq!((at(video).await, at(ADA).await), (201_000, 0));
}

#[tokio::test]
async fn deleting_a_song_takes_its_lyrics_with_it() {
    let s = server(FixtureFetch::new(), None).await;
    s.lyrics.save_text(10, 1, "words").await.unwrap();
    s.lyrics.set_offset(10, ADA, 5).await.unwrap();
    s.db.write(|t| {
        t.execute("DELETE FROM items WHERE id = 10", [])?;
        let left: i64 = t.query_row(
            "SELECT (SELECT count(*) FROM lyrics_overrides) + (SELECT count(*) FROM lyrics_offsets)",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(left, 0);
        Ok::<_, wms_db::Error>(())
    })
    .await
    .unwrap();
}

/// A voice-like burst in the middle of the mix from each of these moments, over quiet noise at the sides.
fn sing(ffmpeg: &Path, to: &Path, starts: &[i64], seconds: u32) {
    let on: Vec<String> =
        starts.iter().map(|&s| format!("between(t,{},{})", s as f64 / 1000.0, (s + 900) as f64 / 1000.0)).collect();
    let voice = format!("0.5*sin(2*PI*600*t)*({})", on.join("+"));
    let expr = format!("aevalsrc=exprs='{voice}+0.01*sin(2*PI*900*t)|{voice}-0.01*sin(2*PI*900*t)':s=8000:d={seconds}");
    let status = std::process::Command::new(ffmpeg)
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &expr])
        .arg(to)
        .status()
        .unwrap();
    assert!(status.success());
}

#[tokio::test]
async fn times_lyrics_by_listening_and_keeps_what_it_learned() {
    let Ok(tools) = Tools::locate(Locate::default()).await else {
        eprintln!("no FFmpeg here: skipped");
        return;
    };
    let ffmpeg = tools.ffmpeg.clone();
    let s = server(FixtureFetch::new(), Some(tools)).await;
    let mut song = song(&s);
    let lines = [3000, 7300, 12_000, 18_500, 23_100, 29_900];
    // The song is sung 1.2 s after the file beside it says.
    sing(&ffmpeg, song.path.as_ref().unwrap(), &lines.map(|t| t + 1200), 36);
    let lrc: String = lines.iter().map(|t| format!("[00:{:05.2}]a line\n", *t as f64 / 1000.0)).collect();
    std::fs::write(s.music.join("Paper Lantern.lrc"), lrc).unwrap();
    let off = Settings::default();
    // Bo moved it by hand before anything was heard: theirs stays.
    s.lyrics.set_offset(10, BO, -400).await.unwrap();
    let first = s.lyrics.get(&song, ADA, &off, false, false).await.unwrap();
    assert_eq!((first.timing, first.offset_ms), (Timing::Working, 0));
    while s.lyrics.listening() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let heard = s.lyrics.get(&song, ADA, &off, false, false).await.unwrap();
    let Timing::Set(ms) = heard.timing else { panic!("{:?}", heard.timing) };
    assert!((ms - 1200).abs() <= 100 && heard.offset_ms == ms, "{ms}");
    assert_eq!(s.lyrics.get(&song, BO, &off, false, false).await.unwrap().offset_ms, -400);
    // A separated voice, when there is one, is listened to instead.
    let voice = s.music.join("voice.wav");
    sing(&ffmpeg, &voice, &lines, 36);
    song.voice = Some(voice);
    assert_eq!(s.lyrics.get(&song, ADA, &off, false, false).await.unwrap().timing, Timing::Working);
    while s.lyrics.listening() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // Its voice starts where the lines say, to within a step.
    let timing = s.lyrics.get(&song, ADA, &off, false, false).await.unwrap().timing;
    assert!(matches!(timing, Timing::Kept | Timing::Set(-50 | 50)), "{timing:?}");
    // A song that can't be decoded is tried once.
    s.lyrics.forget(10).await.unwrap();
    std::fs::write(song.voice.as_ref().unwrap(), b"broken").unwrap();
    assert_eq!(s.lyrics.get(&song, ADA, &off, false, false).await.unwrap().timing, Timing::Working);
    while s.lyrics.listening() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(s.lyrics.get(&song, ADA, &off, false, false).await.unwrap().timing, Timing::None);
}

#[tokio::test]
async fn reads_the_lyrics_tag_of_other_formats() {
    let Ok(tools) = Tools::locate(Locate::default()).await else {
        eprintln!("no FFmpeg here: skipped");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    for (name, extra) in [
        ("s.flac", &[][..]),
        // Not every FFmpeg makes Vorbis; the tag is the same whatever sound the file has.
        ("s.ogg", &["-c:a", "flac"][..]),
        ("s.m4a", &["-c:a", "aac"][..]),
        ("s.mp3", &["-c:a", "libmp3lame"][..]),
    ] {
        let song = dir.path().join(name);
        let status = std::process::Command::new(&tools.ffmpeg)
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=8000:d=1",
                "-metadata",
                "lyrics=[00:00.50]tagged words",
            ])
            .args(extra)
            .arg(&song)
            .status()
            .unwrap();
        assert!(status.success(), "{name}");
        let doc = wms_lyrics::tags::embedded(Some(&tools), &song).await;
        assert_eq!(doc.plain, "tagged words", "{name}");
        assert_eq!(doc.lines[0].at_ms, 500, "{name}");
    }
}

/// A server's handlers run on any thread, so everything they await has to be able to move between them.
#[tokio::test]
async fn everything_a_handler_awaits_can_move_between_threads() {
    fn send<T: Send>(_: T) {}
    let s = server(FixtureFetch::new(), None).await;
    let song = song(&s);
    let settings = online_on();
    send(s.lyrics.get(&song, ADA, &settings, true, false));
    send(s.lyrics.choose(10, 1, &settings, Provider::Lrclib, "1"));
    send(s.lyrics.search(&song, &settings, ""));
    send(s.lyrics.save_text(10, 1, "x"));
    send(s.lyrics.forget(10));
    send(s.lyrics.set_offset(10, ADA, 0));
}
