// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The server's settings that are one stored word each: kept, defaulted, checked and served, all from one list.

#![allow(clippy::unwrap_used)]

mod support;

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

/// The code of the problem a call ended in.
fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

fn change(key: &str, value: Value) -> SettingsChange {
    let mut values = Map::new();
    values.insert(key.into(), value);
    SettingsChange { values: Some(values), ..Default::default() }
}

/// Whether two JSON values are the same, a whole number and the same number with a point counting as equal.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

/// The settings without the clock, which is never the same twice.
fn still(mut s: Settings) -> Settings {
    s.time_zone_now.clear();
    s
}

/// What the database keeps for a setting.
async fn kept(server: &Server, key: &'static str) -> Option<String> {
    server
        .db
        .read(move |c| {
            let mut q = c.prepare("SELECT value FROM settings WHERE key = ?1").map_err(wms_db::Error::from)?;
            let mut rows = q.query([key]).map_err(wms_db::Error::from)?;
            let row = rows.next().map_err(wms_db::Error::from)?;
            row.map(|r| r.get::<_, String>(0)).transpose().map_err(wms_db::Error::from)
        })
        .await
        .unwrap()
}

/// For every setting in the list: a value that is allowed, and one that is not.
fn samples() -> Vec<(&'static str, Value, Value)> {
    vec![
        ("tmdbKey", json!("k-one"), json!(5)),
        ("tvdbKey", json!("k-two"), json!(true)),
        ("tvdbPin", json!("2468"), json!(["x"])),
        ("tvmaze", json!(false), json!("yes")),
        ("wikidata", json!(false), json!(0)),
        ("musicbrainz", json!(false), json!("0")),
        ("animeIn", json!("anime"), json!("other")),
        ("animeTitles", json!("romaji"), json!("klingon")),
        ("saveMetadata", json!(false), json!("1")),
        ("saveWittyinfo", json!(false), json!(2)),
        ("noPoster", json!("title"), json!("blank")),
        ("libraryGrouping", json!("combine"), json!("joined")),
        ("menuLanguage", json!("de"), json!("not a code!")),
        ("audioLanguage", json!("ja"), json!("x".repeat(13))),
        ("subtitleLanguage", json!("pt-BR"), json!("\u{e9}")),
        ("metadataLanguage", json!("pt-BR"), json!("not a code!")),
        ("timeZone", json!("Europe/London"), json!("Mars/Olympus")),
        ("maxHeight", json!(1080), json!(4321)),
        ("maxSpeed", json!(8), json!(17)),
        ("directPlay", json!(false), json!("off")),
        ("lowPower", json!(true), json!("1")),
        ("qualityMode", json!("expert"), json!("hard")),
        ("qualityProfile", json!("quality"), json!("fast")),
        ("x264Preset", json!("slow"), json!("placebo")),
        ("crf", json!(18), json!(52)),
        ("maxBitrate", json!("8M"), json!("8G")),
        ("audioBitrate", json!("192k"), json!("lots")),
        ("ffmpegVideoArgs", json!("-tune film"), json!("-i /etc/passwd")),
        ("ffmpegOutputArgs", json!("-g 48"), json!("-nothing 1")),
        ("gpuPathsOff", json!("pipeline:cuda"), json!("pipeline:bogus")),
        ("insertFx", json!(false), json!("no")),
        ("insertSound", json!(false), json!(null)),
        ("moduleUpdateCheck", json!("1"), json!("2")),
        ("moduleAutoInstall", json!(true), json!("1")),
        ("allowDeletingFiles", json!(true), json!("x")),
        ("foldersReadOnly", json!(true), json!("x")),
        ("uploads", json!(false), json!("x")),
        ("uploadMaxMb", json!(512), json!(0)),
        ("uploadAccountMb", json!(0), json!(1_073_741_825_i64)),
        ("shareLinks", json!(false), json!("x")),
        ("lanDiscovery", json!(false), json!("x")),
        ("wishes", json!(false), json!("x")),
        ("syncplay", json!(false), json!("x")),
        ("legalOwnerNotice", json!("Our house rules.\nBe kind."), json!("x".repeat(4001))),
        ("legalOwnerContact", json!("owner@example.test"), json!("two\nlines")),
        ("specialsArchive", json!(true), json!("x")),
        ("specialsCommons", json!(true), json!("x")),
        ("statsViewers", json!("everyone"), json!("nobody")),
        ("activityEnabled", json!(false), json!("x")),
        ("activityViewers", json!("adults"), json!("some")),
        ("activityKeepCount", json!(1000), json!(9)),
        ("activityKeepDays", json!(60), json!(0)),
        ("lyricsOnline", json!(true), json!("x")),
        ("lyricsLrclib", json!(false), json!("x")),
        ("lyricsMirror", json!("https://lyrics.example/api"), json!("ftp://x.example")),
        ("lyricsMusixmatchKey", json!("mm-key"), json!(false)),
        ("musicInfoOnline", json!(true), json!("x")),
        ("karaokeAuto", json!("admin"), json!("sometimes")),
        ("karaokeCacheMB", json!(100), json!(99)),
    ]
}

#[tokio::test]
async fn the_samples_cover_every_setting_in_the_list() {
    let listed: BTreeSet<&str> = wms_settings::TABLE.iter().map(|d| d.key).collect();
    let sampled: BTreeSet<&str> = samples().iter().map(|s| s.0).collect();
    assert_eq!(listed, sampled, "a setting added to the list needs a sample here");
}

#[tokio::test]
async fn every_setting_is_served_with_its_default() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let now = owner.get_settings().await.unwrap();
    assert!(now.secrets_set.is_empty(), "no key is saved yet");
    for d in wms_settings::TABLE {
        if d.is_secret() {
            assert!(!now.values.contains_key(d.key), "{} is a secret and is never listed", d.key);
        } else {
            let shown = now.values.get(d.key).unwrap_or_else(|| panic!("{} is not served", d.key));
            let expected = d.show(None);
            assert!(same(shown, &expected), "{}: {shown}", d.key);
        }
    }
    // A few from Go 0.9.5, by name, so a mistake in the list shows here too.
    for (key, default) in [
        ("saveMetadata", json!(true)),
        ("crf", json!(21)),
        ("maxSpeed", json!(4)),
        ("x264Preset", json!("veryfast")),
        ("uploadMaxMb", json!(4096)),
        ("uploadAccountMb", json!(102_400)),
        ("activityKeepCount", json!(500)),
        ("activityKeepDays", json!(30)),
        ("animeTitles", json!("english")),
        ("lyricsOnline", json!(false)),
        ("statsViewers", json!("admins")),
        ("menuLanguage", json!("en")),
    ] {
        assert!(same(&now.values[key], &default), "{key}");
    }
}

#[tokio::test]
async fn every_setting_is_saved_when_allowed_and_refused_when_not() {
    let server = Server::start().await;
    let owner = server.owner().await;
    for (key, good, bad) in samples() {
        let secret = wms_settings::find(key).unwrap().is_secret();
        let saved = owner.change_settings(&change(key, good.clone())).await.unwrap();
        let again = owner.get_settings().await.unwrap();
        assert_eq!(still(saved), still(again.clone()), "{key}: the change answers with the settings as they are now");
        if secret {
            assert!(again.secrets_set.iter().any(|k| k == key), "{key} is named as set");
            assert!(!again.values.contains_key(key), "{key} is never shown");
        } else {
            assert!(same(&again.values[key], &good), "{key}: {}", again.values[key]);
        }
        let before = still(again);
        assert_eq!(code(owner.change_settings(&change(key, bad.clone())).await), "invalid", "{key}: {bad}");
        assert_eq!(still(owner.get_settings().await.unwrap()), before, "{key}: a refused value changes nothing");
    }
}

#[tokio::test]
async fn a_value_is_kept_the_way_the_other_crates_read_it() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let mut values = Map::new();
    for (key, value) in [
        ("lanDiscovery", json!(false)),
        ("syncplay", json!(false)),
        ("saveMetadata", json!(false)),
        ("statsViewers", json!("everyone")),
        ("maxSpeed", json!(6)),
        ("gpuPathsOff", json!(" pipeline:qsv , tonemap:libplacebo ")),
        ("crf", json!(23)),
    ] {
        values.insert(key.into(), value);
    }
    owner.change_settings(&SettingsChange { values: Some(values), ..Default::default() }).await.unwrap();
    for (key, text) in [
        ("lanDiscovery", "0"),
        ("syncplay", "0"),
        ("saveMetadata", "0"),
        ("statsViewers", "everyone"),
        ("maxSpeed", "6"),
        ("gpuPathsOff", "pipeline:qsv,tonemap:libplacebo"),
        ("crf", "23"),
    ] {
        assert_eq!(kept(&server, key).await.as_deref(), Some(text), "{key}");
    }
}

#[tokio::test]
async fn a_key_or_pin_is_set_but_never_given_back() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let set = owner.change_settings(&change("tvdbPin", json!("2468"))).await.unwrap();
    assert_eq!(set.secrets_set, ["tvdbPin"]);
    assert!(!set.values.contains_key("tvdbPin"));
    assert_eq!(
        kept(&server, "tvdbPin").await.as_deref(),
        Some("2468"),
        "the server keeps it for the service that needs it"
    );
    let text = serde_json::to_string(&owner.get_settings().await.unwrap()).unwrap();
    assert!(!text.contains("2468"), "the answer never holds the PIN: {text}");
    // Changing something else leaves it alone, and empty text takes it away.
    let other = owner.change_settings(&change("tmdbKey", json!("abc"))).await.unwrap();
    assert_eq!(other.secrets_set, ["tmdbKey", "tvdbPin"]);
    let cleared = owner.change_settings(&change("tvdbPin", json!(""))).await.unwrap();
    assert_eq!(cleared.secrets_set, ["tmdbKey"]);
}

#[tokio::test]
async fn one_refused_value_leaves_the_rest_unsaved() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let mut values = Map::new();
    values.insert("saveMetadata".into(), json!(false));
    values.insert("crf".into(), json!(99));
    let both = SettingsChange { values: Some(values), server_name: Some("Elsewhere".into()), ..Default::default() };
    assert_eq!(code(owner.change_settings(&both).await), "invalid");
    let now = owner.get_settings().await.unwrap();
    assert_eq!(now.values["saveMetadata"], json!(true));
    assert_ne!(now.server_name, "Elsewhere");
    assert_eq!(kept(&server, "saveMetadata").await, None);
}

#[tokio::test]
async fn the_houses_region_is_told_before_signing_in_and_checked() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert_eq!(server.client().get_server().await.unwrap().region, None, "each device as it is set up");
    let mut choice = owner.get_settings().await.unwrap().region;
    assert!(choice.r#match);
    (choice.r#match, choice.region, choice.hours) = (false, "DE".into(), "24".into());
    let to = SettingsChange { region: Some(choice.clone()), ..Default::default() };
    assert_eq!(owner.change_settings(&to).await.unwrap().region, choice);
    assert_eq!(server.client().get_server().await.unwrap().region, Some(choice.clone()));
    choice.region = "Germany".into();
    let bad = SettingsChange { region: Some(choice), ..Default::default() };
    assert!(owner.change_settings(&bad).await.is_err());
    assert!(server.client().change_settings(&to).await.is_err(), "only an administrator");
}

#[tokio::test]
async fn a_name_the_list_does_not_have_is_refused() {
    let server = Server::start().await;
    let owner = server.owner().await;
    // `javaPath` is a Go setting older builds saved: here Java is named in the config file and never in the settings.
    for name in ["nonsense", "updateCheck", "serverName", "__proto__", "", "javaPath"] {
        assert_eq!(code(owner.change_settings(&change(name, json!(true))).await), "invalid", "{name:?}");
    }
}

#[tokio::test]
async fn only_an_administrator_reads_or_changes_them() {
    let server = Server::start().await;
    let owner = server.owner().await;
    owner
        .create_account(&NewAccount {
            name: "adult".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let other: Client<Wire> = server.sign_in("adult").await;
    assert_eq!(code(other.get_settings().await), "forbidden");
    assert_eq!(code(other.change_settings(&change("saveMetadata", json!(false))).await), "forbidden");
    assert_eq!(owner.get_settings().await.unwrap().values["saveMetadata"], json!(true));
}

#[tokio::test]
async fn the_time_zone_is_served_with_the_time_in_it_and_the_computers_own() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let now = owner.get_settings().await.unwrap();
    assert!(!now.time_zone_computer.is_empty() && !now.time_zone_restart);
    assert!(now.time_zone_now.contains('['), "{}", now.time_zone_now);
    let set = owner.change_settings(&change("timeZone", json!("Pacific/Auckland"))).await.unwrap();
    assert!(set.time_zone_now.ends_with("[Pacific/Auckland]"), "{}", set.time_zone_now);
    assert_eq!(set.values["timeZone"], json!("Pacific/Auckland"));
    assert!(!set.time_zone_restart, "no restart is needed to use it");
    assert_eq!(wms_settings::clock::zone().iana_name(), Some("Pacific/Auckland"), "the server goes by it");
}

#[tokio::test]
async fn a_setting_saved_by_name_is_the_one_the_server_goes_by() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let by_name = |pairs: Vec<(&str, Value)>| {
        let values = pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        SettingsChange { values: Some(values), ..Default::default() }
    };
    let now = owner
        .change_settings(&by_name(vec![
            ("saveMetadata", json!(false)),
            ("saveWittyinfo", json!(false)),
            ("noPoster", json!("title")),
            ("lyricsOnline", json!(true)),
            ("tmdbKey", json!("k-one")),
            ("tvdbKey", json!("k-two")),
            ("tvdbPin", json!("2468")),
        ]))
        .await
        .unwrap();
    assert!(!now.save_metadata && !now.save_wittyinfo && now.lyrics_online);
    assert_eq!(now.no_poster, NoPosterChoice::Title);
    assert!(now.tmdb_key_set && now.tvdb_key_set && now.tvdb_pin_set);
    // And the other way round: a field's change is what the list by name shows.
    let back = SettingsChange { save_metadata: Some(true), lyrics_online: Some(false), ..Default::default() };
    let now = owner.change_settings(&back).await.unwrap();
    assert!(same(&now.values["saveMetadata"], &json!(true)) && same(&now.values["lyricsOnline"], &json!(false)));
}

#[tokio::test]
async fn the_playing_settings_saved_by_name_are_the_ones_playing_goes_by() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let mut values = Map::new();
    for (key, value) in [
        ("directPlay", json!(false)),
        ("maxHeight", json!(720)),
        ("qualityMode", json!("expert")),
        ("qualityProfile", json!("quality")),
        ("x264Preset", json!("slow")),
        ("crf", json!(18)),
        ("maxBitrate", json!("8M")),
        ("audioBitrate", json!("192k")),
        ("ffmpegVideoArgs", json!("-tune film")),
        ("ffmpegOutputArgs", json!("-g 48")),
        ("gpuPathsOff", json!("pipeline:cuda")),
        ("lowPower", json!(true)),
        ("maxSpeed", json!(2)),
        ("audioLanguage", json!("de")),
        ("subtitleLanguage", json!("pt-BR")),
    ] {
        values.insert(key.into(), value);
    }
    let now = owner.change_settings(&SettingsChange { values: Some(values), ..Default::default() }).await.unwrap();
    let playback = serde_json::to_value(&now.playback).unwrap();
    for (field, value) in [
        ("directPlay", json!(false)),
        ("maxHeight", json!(720)),
        ("qualityMode", json!("expert")),
        ("qualityProfile", json!("quality")),
        ("preset", json!("slow")),
        ("crf", json!(18)),
        ("videoMaxKbps", json!(8000)),
        ("audioKbps", json!(192)),
        ("videoArgs", json!("-tune film")),
        ("outputArgs", json!("-g 48")),
        ("gpuPathsOff", json!(["pipeline:cuda"])),
        ("lowPower", json!(true)),
        ("maxSpeedPercent", json!(200)),
        ("audioLanguage", json!("de")),
        ("subtitleLanguage", json!("pt-BR")),
    ] {
        assert!(same(&playback[field], &value), "{field}: {}", playback[field]);
    }
    // A change through `playback` shows under the same names.
    let typed = PlaybackSettingsChange { max_height: Some(1080), video_max_kbps: Some(0), ..Default::default() };
    let now = owner.change_settings(&SettingsChange { playback: Some(typed), ..Default::default() }).await.unwrap();
    assert!(same(&now.values["maxHeight"], &json!(1080)), "{}", now.values["maxHeight"]);
    assert_eq!(now.values["maxBitrate"], json!(""));
    // A rate that can't be sent is refused by name too, and nothing changes.
    assert_eq!(code(owner.change_settings(&change("maxBitrate", json!("10k"))).await), "invalid");
    assert_eq!(owner.get_settings().await.unwrap().values["maxBitrate"], json!(""));
}

/// A TV library with an anime in it and an anime library: what the server's lists show follows "animeIn".
#[tokio::test]
async fn anime_in_a_tv_library_moves_with_its_setting() {
    let server = Server::start().await;
    let owner = server.owner().await;
    server
        .db
        .write(|tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'TV', 'shows', 0)", [])?;
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (2, 'Anime', 'anime', 0)", [])?;
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, genres, added_at, updated_at)
                 VALUES (1, 'show', 'd', 'Drawn Days', 'drawn days', '[\"Anime\"]', 0, 0)",
                [],
            )?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let tv = ListItemsQuery { library: Some("1".into()), ..Default::default() };
    assert_eq!(owner.list_items(&tv).await.unwrap().total, 1);
    owner.change_settings(&change("animeIn", json!("anime"))).await.unwrap();
    assert_eq!(owner.list_items(&tv).await.unwrap().total, 0);
    let anime = ListItemsQuery { library: Some("2".into()), ..Default::default() };
    assert_eq!(owner.list_items(&anime).await.unwrap().total, 1);
}

#[tokio::test]
async fn what_an_app_goes_by_is_told_to_anyone_signed_in() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let adult =
        NewAccount { name: "adult".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&adult).await.unwrap();
    let adult: Client<Wire> = server.sign_in("adult").await;
    let first = adult.get_app_choices().await.unwrap();
    assert!(first.insert_fx && first.insert_sound && first.share_links && first.uploads);
    assert_eq!((first.max_speed_percent, first.upload_max_mb), (400, 4096));
    let changes =
        [("insertFx", json!(false)), ("maxSpeed", json!(2)), ("shareLinks", json!(false)), ("uploadMaxMb", json!(50))];
    for (name, value) in changes {
        owner.change_settings(&change(name, value)).await.unwrap();
    }
    let now = adult.get_app_choices().await.unwrap();
    assert!(!now.insert_fx && now.insert_sound && !now.share_links && now.uploads);
    assert_eq!((now.max_speed_percent, now.upload_max_mb), (200, 50));
}
