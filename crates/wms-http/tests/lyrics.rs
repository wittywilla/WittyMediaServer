// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Lyrics through the typed client, over a real database and real files. The online sources are fixtures.

#![allow(clippy::unwrap_used)]

mod support;

use std::path::PathBuf;

use serde_json::json;
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};
use wms_metadata::FixtureFetch;

#[track_caller]
fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// A music library with a song (for adults only when `age` says so), and a music video tied to it.
struct Music {
    folder: tempfile::TempDir,
    song: String,
    video: String,
}

impl Music {
    fn song_file(&self) -> PathBuf {
        self.folder.path().join("Paper Lantern.mp3")
    }
}

async fn seed(server: &Server) -> Music {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("Paper Lantern.mp3"), b"not really sound").unwrap();
    let path = folder.path().join("Paper Lantern.mp3").to_string_lossy().into_owned();
    let (song, video) = server
        .db
        .write(move |tx| {
            tx.execute_batch(
                "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Tunes', 'music', 0);
                 INSERT INTO libraries (id, name, kind, created_at) VALUES (2, 'Clips', 'musicvideos', 0);",
            )?;
            let add = |library: i64, kind: &str, title: &str| -> i64 {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, artist, runtime_ms, min_age,
                       added_at, updated_at) VALUES (?1, ?2, ?3, ?3, lower(?3), 'The Invented', 40000, 12, 0, 0)",
                    wms_db::rusqlite::params![library, kind, title],
                )
                .unwrap();
                tx.last_insert_rowid()
            };
            let song = add(1, "track", "Paper Lantern");
            let video = add(2, "video", "Paper Lantern (video)");
            tx.execute(
                "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 16, 0)",
                wms_db::rusqlite::params![song, path],
            )?;
            Ok::<_, wms_library::Error>((song, video))
        })
        .await
        .unwrap();
    Music { folder, song: song.to_string(), video: video.to_string() }
}

async fn account(server: &Server, owner: &Client<Wire>, name: &str, role: Role) -> Client<Wire> {
    let new = NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None };
    owner.create_account(&new).await.unwrap();
    server.sign_in(name).await
}

fn get(fetch: bool) -> GetLyricsQuery {
    GetLyricsQuery { fetch: fetch.then_some(true), again: None }
}

fn choice(text: &str) -> LyricsChoice {
    LyricsChoice { text: Some(text.into()), ..Default::default() }
}

fn record() -> serde_json::Value {
    json!({"id": 5, "trackName": "Paper Lantern", "artistName": "The Invented", "duration": 40.0,
           "syncedLyrics": "[00:01.00]from online", "plainLyrics": "from online"})
}

fn sources() -> FixtureFetch {
    FixtureFetch::new().json("/api/get?", record()).json("/api/search?", json!([record()])).json("/api/get/5", record())
}

async fn settings(owner: &Client<Wire>, change: serde_json::Value) -> Result<Settings, Error> {
    owner.change_settings(&serde_json::from_value(change).unwrap()).await
}

#[tokio::test]
async fn online_lyrics_are_off_until_the_owner_turns_them_on() {
    let server = Server::start_lyrics(sources(), None).await;
    let owner = server.sign_in("owner").await;
    let music = seed(&server).await;
    let s = owner.get_settings().await.unwrap();
    assert!(!s.lyrics_online && s.values["lyricsLrclib"] == json!(true) && s.values["lyricsMirror"] == json!(""));
    assert!(!s.secrets_set.iter().any(|k| k == "lyricsMusixmatchKey"));
    let a = owner.get_lyrics(&music.song, &get(true)).await.unwrap();
    assert!(a.source.is_empty() && !a.online && a.lines.is_empty() && a.can_edit);
    assert_eq!(code(owner.search_lyrics(&music.song, &LyricsSearch::default()).await), "conflict");

    settings(&owner, json!({"lyricsOnline": true})).await.unwrap();
    let a = owner.get_lyrics(&music.song, &get(false)).await.unwrap();
    assert!(a.online && a.source.is_empty(), "nothing is asked without fetch");
    let a = owner.get_lyrics(&music.song, &get(true)).await.unwrap();
    assert_eq!((a.source.as_str(), a.plain.as_str()), ("lrclib", "from online"));
    assert_eq!((a.credit_name.as_deref(), a.lines[0].at_ms, a.synced), (Some("LRCLIB"), 1000, true));
}

#[tokio::test]
async fn the_settings_are_checked_and_the_key_is_never_shown() {
    let server = Server::start_lyrics(FixtureFetch::new(), None).await;
    let owner = server.sign_in("owner").await;
    for bad in ["ftp://x.example", "http://me:pw@x.example", "http://169.254.169.254", "http://[64:ff9b::a9fe:a9fe]"] {
        let refused = settings(&owner, json!({"lyricsOnline": true, "values": {"lyricsMirror": bad}})).await;
        assert_eq!(code(refused), "invalid", "{bad}");
    }
    assert!(!owner.get_settings().await.unwrap().lyrics_online, "all or none");
    let change = json!({"values": {"lyricsMirror": " http://192.168.1.20:3300 ",
                                   "lyricsMusixmatchKey": "sekrit-key", "lyricsLrclib": false}});
    let s = settings(&owner, change).await.unwrap();
    assert_eq!(s.values["lyricsMirror"], json!("http://192.168.1.20:3300"));
    assert_eq!(s.values["lyricsLrclib"], json!(false));
    assert!(s.secrets_set.iter().any(|k| k == "lyricsMusixmatchKey"));
    assert!(!serde_json::to_string(&owner.get_settings().await.unwrap()).unwrap().contains("sekrit"));
    let s = settings(&owner, json!({"values": {"lyricsMusixmatchKey": "", "lyricsMirror": ""}})).await.unwrap();
    assert!(s.values["lyricsMirror"] == json!("") && !s.secrets_set.iter().any(|k| k == "lyricsMusixmatchKey"));
}

#[tokio::test]
async fn an_admin_corrects_searches_and_forgets() {
    let server = Server::start_lyrics(sources(), None).await;
    let owner = server.sign_in("owner").await;
    let music = seed(&server).await;
    settings(&owner, json!({"lyricsOnline": true})).await.unwrap();
    std::fs::write(music.folder.path().join("Paper Lantern.lrc"), "[00:02.00]beside the song").unwrap();
    assert_eq!(owner.get_lyrics(&music.song, &get(true)).await.unwrap().source, "sidecar");

    let found = owner.search_lyrics(&music.song, &LyricsSearch::default()).await.unwrap().results;
    assert_eq!((found[0].provider.as_str(), found[0].synced), ("lrclib", true));
    let pick =
        LyricsChoice { provider: Some(found[0].provider.clone()), id: Some(found[0].id.clone()), ..Default::default() };
    owner.save_lyrics(&music.song, &pick).await.unwrap();
    let a = owner.get_lyrics(&music.song, &get(false)).await.unwrap();
    assert_eq!((a.source.as_str(), a.plain.as_str()), ("override", "from online"));

    owner.save_lyrics(&music.song, &choice("[00:03.00]typed")).await.unwrap();
    assert_eq!(owner.get_lyrics(&music.song, &get(false)).await.unwrap().lines[0].at_ms, 3000);
    let none = LyricsChoice { instrumental: Some(true), ..Default::default() };
    owner.save_lyrics(&music.song, &none).await.unwrap();
    assert!(owner.get_lyrics(&music.song, &get(false)).await.unwrap().instrumental);
    for bad in [choice("[ar:nothing]"), LyricsChoice::default()] {
        assert_eq!(code(owner.save_lyrics(&music.song, &bad).await), "invalid");
    }
    let unknown = LyricsChoice { provider: Some("mirror".into()), id: Some("1".into()), ..Default::default() };
    assert_eq!(code(owner.save_lyrics(&music.song, &unknown).await), "conflict");

    owner.forget_lyrics(&music.song).await.unwrap();
    assert_eq!(owner.get_lyrics(&music.song, &get(false)).await.unwrap().source, "sidecar");
    // Clearing the cache forgets what was found online.
    std::fs::remove_file(music.folder.path().join("Paper Lantern.lrc")).unwrap();
    assert_eq!(owner.get_lyrics(&music.song, &get(true)).await.unwrap().source, "lrclib");
    owner.clear_lyrics_cache().await.unwrap();
    assert_eq!(owner.get_lyrics(&music.song, &get(false)).await.unwrap().source, "");
}

#[tokio::test]
async fn who_may_do_what() {
    let server = Server::start_lyrics(sources(), None).await;
    let owner = server.sign_in("owner").await;
    let music = seed(&server).await;
    let adult = account(&server, &owner, "Ada", Role::Adult).await;
    let child = account(&server, &owner, "Little", Role::Kids).await;
    let made = owner.list_accounts().await.unwrap();
    let little = made.accounts.iter().find(|a| a.name == "Little").unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: false }), ..Limits::default() };
    owner.set_limits(&little.id, &limits).await.unwrap();
    owner.save_lyrics(&music.song, &choice("words")).await.unwrap();

    let a = adult.get_lyrics(&music.song, &get(false)).await.unwrap();
    assert!(a.plain == "words" && !a.can_edit);
    // What a profile may not hear, it can't read the words of.
    assert_eq!(code(child.get_lyrics(&music.song, &get(false)).await), "not_found");
    assert_eq!(
        code(child.set_lyrics_offset(&music.song, &LyricsOffset { offset_ms: Some(1), shared: None }).await),
        "not_found"
    );
    assert_eq!(code(server.client().get_lyrics(&music.song, &get(false)).await), "signed_out");
    for refused in [
        adult.save_lyrics(&music.song, &choice("mine")).await,
        adult.forget_lyrics(&music.song).await,
        adult.clear_lyrics_cache().await,
        adult.search_lyrics(&music.song, &LyricsSearch::default()).await.map(|_| ()),
        adult.set_lyrics_offset(&music.song, &LyricsOffset { offset_ms: Some(5), shared: Some(true) }).await,
    ] {
        assert!(["not_allowed", "admins_only", "forbidden"].contains(&code(refused).as_str()));
    }
    assert_eq!(code(owner.get_lyrics("999999", &get(false)).await), "not_found");
}

#[tokio::test]
async fn own_and_shared_offsets_and_a_videos_share() {
    let server = Server::start_lyrics(FixtureFetch::new(), None).await;
    let owner = server.sign_in("owner").await;
    let music = seed(&server).await;
    let adult = account(&server, &owner, "Ada", Role::Adult).await;
    owner.save_lyrics(&music.song, &choice("[00:01.00]line")).await.unwrap();
    let move_to = |ms: Option<i64>, shared: bool| LyricsOffset { offset_ms: ms, shared: shared.then_some(true) };
    let at = async |who: &Client<Wire>, item: &str| who.get_lyrics(item, &get(false)).await.unwrap().offset_ms;

    adult.set_lyrics_offset(&music.song, &move_to(Some(800), false)).await.unwrap();
    owner.set_lyrics_offset(&music.song, &move_to(Some(-300), true)).await.unwrap();
    assert_eq!((at(&adult, &music.song).await, at(&owner, &music.song).await), (800, -300));
    adult.set_lyrics_offset(&music.song, &move_to(None, false)).await.unwrap();
    assert_eq!(at(&adult, &music.song).await, -300);
    assert_eq!(code(adult.set_lyrics_offset(&music.song, &move_to(Some(120_001), false)).await), "invalid");

    // The video tied to the song has its words, timed from where the song starts in it.
    let tie =
        MusicTie { song_id: music.song.clone(), video_id: music.video.clone(), sync_ms: Some(5000), no_sync: None };
    owner.tie_music(&tie).await.unwrap();
    let a = adult.get_lyrics(&music.video, &get(false)).await.unwrap();
    assert_eq!((a.plain.as_str(), a.song_id.as_deref()), ("line", Some(music.song.as_str())));
    assert_eq!((a.offset_ms, a.start_ms), (5000, 5000));
    adult.set_lyrics_offset(&music.video, &move_to(Some(5500), false)).await.unwrap();
    assert_eq!((at(&adult, &music.video).await, at(&adult, &music.song).await), (5500, -300));
}

#[tokio::test]
async fn a_song_is_timed_by_listening_to_it() {
    let Ok(tools) = wms_media::Tools::locate(wms_media::Locate::default()).await else {
        eprintln!("no FFmpeg here: skipped");
        return;
    };
    let ffmpeg = tools.ffmpeg.clone();
    let server = Server::start_lyrics(FixtureFetch::new(), Some(tools)).await;
    let owner = server.sign_in("owner").await;
    let music = seed(&server).await;
    // A voice in the middle of the mix, one second after each line of the file beside the song.
    let lines = [3.0, 7.3, 12.0, 18.5, 23.1, 29.9];
    let on: Vec<String> = lines.iter().map(|s| format!("between(t,{},{})", s + 1.0, s + 1.9)).collect();
    let voice = format!("0.5*sin(2*PI*600*t)*({})", on.join("+"));
    let expr = format!("aevalsrc=exprs='{voice}|{voice}':s=8000:d=36");
    let made = std::process::Command::new(&ffmpeg)
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &expr])
        .arg(music.song_file())
        .status()
        .unwrap();
    assert!(made.success());
    let lrc: String = lines.iter().map(|s| format!("[00:{s:05.2}]a line\n")).collect();
    std::fs::write(music.folder.path().join("Paper Lantern.lrc"), lrc).unwrap();
    let mut a = owner.get_lyrics(&music.song, &get(false)).await.unwrap();
    assert_eq!(a.timing, LyricsTiming::Working);
    for _ in 0..600 {
        if a.timing != LyricsTiming::Working {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        a = owner.get_lyrics(&music.song, &get(false)).await.unwrap();
    }
    assert_eq!(a.timing, LyricsTiming::Set);
    assert!((a.offset_ms - 1000).abs() <= 150 && a.timing_ms == Some(a.offset_ms), "{a:?}");
}

/// A song whose vocals are already on their own is timed from those, not from the mix. Nothing is separated for it.
#[tokio::test]
async fn a_separated_voice_is_what_is_listened_to() {
    let Ok(tools) = wms_media::Tools::locate(wms_media::Locate::default()).await else {
        eprintln!("no FFmpeg here: skipped");
        return;
    };
    let ffmpeg = tools.ffmpeg.clone();
    let server = Server::start_lyrics(FixtureFetch::new(), Some(tools.clone())).await;
    let data = server.data.clone();
    server.app.enable_karaoke(wms_http::KaraokeSetup {
        extras_dir: data.join("media-extras"),
        work_dir: data.join("karaoke-work"),
        command: None,
        tools: Some(tools),
        machine: wms_config::MachineClass::Roomy,
        busy: std::sync::Arc::new(|| false),
    });
    let owner = server.sign_in("owner").await;
    let music = seed(&server).await;
    let lines = [3.0, 7.3, 12.0, 18.5, 23.1, 29.9];
    let make = |expr: String, to: &std::path::Path| {
        let source = format!("aevalsrc=exprs='{expr}|{expr}':s=8000:d=36");
        let made = std::process::Command::new(&ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", &source])
            .arg(to)
            .status()
            .unwrap();
        assert!(made.success());
    };
    // The mix is one unchanging tone, which says nothing about where the lines belong.
    make("0.5*sin(2*PI*600*t)".into(), &music.song_file());
    let on: Vec<String> = lines.iter().map(|s| format!("between(t,{},{})", s + 1.0, s + 1.9)).collect();
    make(format!("0.5*sin(2*PI*600*t)*({})", on.join("+")), &music.folder.path().join("Paper Lantern.vocals.flac"));
    let lrc: String = lines.iter().map(|s| format!("[00:{s:05.2}]a line\n")).collect();
    std::fs::write(music.folder.path().join("Paper Lantern.lrc"), lrc).unwrap();
    let mut a = owner.get_lyrics(&music.song, &get(false)).await.unwrap();
    for _ in 0..600 {
        if a.timing != LyricsTiming::Working {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        a = owner.get_lyrics(&music.song, &get(false)).await.unwrap();
    }
    assert_eq!(a.timing, LyricsTiming::Set, "{a:?}");
    assert!((a.offset_ms - 1000).abs() <= 150, "{a:?}");
}

fn timed(lines: serde_json::Value) -> WittyInfoEdit {
    let info =
        json!({"format": "wittyaudio", "version": 2, "lyrics": [{"id": "words", "kind": "words", "lines": lines}]});
    WittyInfoEdit { info: info.as_object().unwrap().clone() }
}

#[tokio::test]
async fn lyrics_saved_in_a_wittyaudio_come_back_and_outrank_what_is_beside() {
    let server = Server::start_lyrics(FixtureFetch::new(), None).await;
    let owner = server.sign_in("owner").await;
    let music = seed(&server).await;
    std::fs::write(music.folder.path().join("Paper Lantern.lrc"), "[00:02.00]beside the song").unwrap();
    let edit = timed(json!([
        {"id": "l1", "start": 1.5, "text": "one two", "syllables": [{"start": 1.5, "text": "one "}, {"start": 2.2, "text": "two"}]},
        {"id": "l2", "start": 2.0, "end": 3.0, "text": "ah", "background": true},
        {"id": "l3", "start": 4.0, "end": 6.0, "text": "three"}
    ]));
    let query = PutWittyinfoQuery::default();

    // No folder to write in: the server keeps it.
    let saved = owner.put_wittyinfo("item", &music.song, &query, &edit).await.unwrap();
    assert_eq!(saved.origin, "stored");
    let a = owner.get_lyrics(&music.song, &get(false)).await.unwrap();
    assert_eq!((a.source.as_str(), a.synced, a.lines.len()), ("wittyaudio", true, 2));
    assert_eq!((a.lines[0].at_ms, a.lines[0].end_ms, a.lines[1].end_ms), (1500, Some(4000), Some(6000)));
    let words: Vec<_> = a.lines[0].words.iter().map(|w| (w.at_ms, w.text.as_str())).collect();
    assert_eq!(words, [(1500, "one "), (2200, "two")]);

    // With the library's folder known, it is written beside the song.
    let folder = music.folder.path().to_string_lossy().into_owned();
    server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [folder])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let saved = owner.put_wittyinfo("item", &music.song, &query, &edit).await.unwrap();
    assert_eq!(saved.origin, "file");
    assert!(music.folder.path().join("Paper Lantern.wittyaudio").is_file());
    assert_eq!(owner.get_lyrics(&music.song, &get(false)).await.unwrap().source, "wittyaudio");

    // A correction made here still wins, and forgetting it brings the file's words back.
    owner.save_lyrics(&music.song, &choice("[00:03.00]typed")).await.unwrap();
    assert_eq!(owner.get_lyrics(&music.song, &get(false)).await.unwrap().source, "override");
    owner.forget_lyrics(&music.song).await.unwrap();
    assert_eq!(owner.get_lyrics(&music.song, &get(false)).await.unwrap().source, "wittyaudio");

    // One line without a time: the words, without following the song.
    let part = timed(json!([{"start": 1.0, "text": "timed"}, {"text": "not yet"}]));
    owner.put_wittyinfo("item", &music.song, &query, &part).await.unwrap();
    let a = owner.get_lyrics(&music.song, &get(false)).await.unwrap();
    assert_eq!((a.synced, a.plain.as_str()), (false, "timed\nnot yet"));
}

#[tokio::test]
async fn a_wittyaudios_words_are_read_only_by_who_may_play_the_song() {
    let server = Server::start_lyrics(FixtureFetch::new(), None).await;
    let owner = server.sign_in("owner").await;
    let music = seed(&server).await;
    let adult = account(&server, &owner, "Ada", Role::Adult).await;
    let child = account(&server, &owner, "Little", Role::Kids).await;
    let made = owner.list_accounts().await.unwrap();
    let little = made.accounts.iter().find(|a| a.name == "Little").unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: false }), ..Limits::default() };
    owner.set_limits(&little.id, &limits).await.unwrap();
    let edit = timed(json!([{"start": 1.0, "text": "for grown ups"}]));
    owner.put_wittyinfo("item", &music.song, &PutWittyinfoQuery::default(), &edit).await.unwrap();

    assert_eq!(adult.get_lyrics(&music.song, &get(false)).await.unwrap().plain, "for grown ups");
    assert_eq!(code(child.get_lyrics(&music.song, &get(false)).await), "not_found");
    let refused = adult.put_wittyinfo("item", &music.song, &PutWittyinfoQuery::default(), &edit).await;
    assert_eq!(code(refused), "forbidden");
}

#[tokio::test]
async fn a_song_and_its_album_are_named_in_the_readers_language_and_found_by_it() {
    let server = Server::start_lyrics(FixtureFetch::new(), None).await;
    let owner = server.sign_in("owner").await;
    let token = server.token("owner").await;
    let music = seed(&server).await;
    let song: i64 = music.song.parse().unwrap();
    let album = server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, added_at, updated_at)
                 VALUES (1, 'album', 'album', 'Night Lamps', 'night lamps', 0, 0)",
                [],
            )?;
            let album = tx.last_insert_rowid();
            tx.execute("UPDATE items SET parent_id = ?2 WHERE id = ?1", [song, album])?;
            Ok::<_, wms_library::Error>(album)
        })
        .await
        .unwrap();
    let named = |own: &str, de: &str| {
        let info = json!({"format": "wittyaudio", "version": 2, "language": "en", "details": {"title": own},
            "translations": {"de": {"details": {"title": de}}, "de-AT": {"details": {"tagline": "Leise."}}}});
        WittyInfoEdit { info: info.as_object().unwrap().clone() }
    };
    let query = PutWittyinfoQuery::default();
    owner.put_wittyinfo("item", &music.song, &query, &named("Paper Lantern", "Papierlaterne")).await.unwrap();
    let saved = owner.put_wittyinfo("album", &album.to_string(), &query, &named("Night Lamps", "Nachtlichter")).await;
    assert_eq!(saved.unwrap().own.unwrap()["title"], "Night Lamps", "what a translator works from");

    let bearer = format!("Bearer {}", token.expose());
    let title = async |id: &str, reads: &str| {
        let headers = [("authorization", bearer.as_str()), ("accept-language", reads)];
        let (status, _, body) = server.send("GET", &format!("/api/v2/items/{id}"), &headers).await;
        assert_eq!(status, 200, "{body}");
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["title"].as_str().unwrap().to_owned()
    };
    let album = album.to_string();
    assert_eq!(title(&music.song, "de-AT").await, "Papierlaterne", "the region has no name, its language does");
    assert_eq!(title(&album, "de").await, "Nachtlichter");
    assert_eq!(title(&music.song, "en").await, title(&music.song, "fr").await);

    let found = async |word: &str| {
        let headers = [("authorization", bearer.as_str())];
        let (status, _, body) = server.send("GET", &format!("/api/v2/items?search={word}"), &headers).await;
        assert_eq!(status, 200, "{body}");
        body
    };
    assert!(found("papierlaterne").await.contains("Paper Lantern"));
    assert!(found("nachtlichter").await.contains("Night Lamps"));
    // Taken out of the file, it is no longer found.
    owner.delete_wittyinfo("item", &music.song, &Default::default()).await.unwrap();
    assert!(!found("papierlaterne").await.contains("Paper Lantern"));
}
