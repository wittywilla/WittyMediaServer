// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a person sees and changes about themselves, and the parent's consent a child needs for it.

#![allow(clippy::unwrap_used)]

mod support;

use std::time::Duration;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

const PIN: &str = "2468";

/// The code of the problem a call ended in.
#[track_caller]
fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

async fn add(owner: &Client<Wire>, name: &str, role: Role) -> Account {
    let new = NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None };
    owner.create_account(&new).await.unwrap()
}

async fn set_pin(owner: &Client<Wire>) {
    let change = SettingsChange { parents_pin: Some(PIN.into_secret()), ..Default::default() };
    owner.change_settings(&change).await.unwrap();
}

/// A server with a parents' PIN, an owner and a child called `kid`.
async fn family() -> (Server, Client<Wire>, Client<Wire>, Account) {
    let server = Server::start().await;
    let owner = server.owner().await;
    set_pin(&owner).await;
    let kid = add(&owner, "kid", Role::Kids).await;
    let child = server.sign_in("kid").await;
    (server, owner, child, kid)
}

fn extra(minutes: i32) -> ExtraTimeRequest {
    ExtraTimeRequest { minutes, parents_pin: None, name: None, password: None, code: None }
}

fn with_pin(minutes: i32, pin: &str) -> ExtraTimeRequest {
    ExtraTimeRequest { parents_pin: Some(pin.into_secret()), ..extra(minutes) }
}

fn by(minutes: i32, name: &str, password: &str) -> ExtraTimeRequest {
    ExtraTimeRequest { name: Some(name.into()), password: Some(password.into_secret()), ..extra(minutes) }
}

fn change() -> MyLimitsChange {
    MyLimitsChange { time: None, max_age: None, kinds: None, parents_pin: None, name: None, password: None, code: None }
}

#[tokio::test]
async fn a_profile_reads_its_own_limits() {
    let (server, owner, child, _) = family().await;
    let mine = child.get_my_limits().await.unwrap();
    assert!(mine.limited);
    assert_eq!(mine.role, Role::Kids);
    assert_eq!(mine.ages.map(|a| (a.age, a.unrated)), Some((7, false)));
    assert_eq!(mine.kinds.and_then(|k| k.music).map(|a| a.age), Some(16));
    assert_eq!(mine.time.and_then(|t| t.school_day_minutes), Some(120));
    let f = mine.features;
    assert!(f.games && !f.sharing && !f.comments && !f.write_comments && !f.away && f.edit_layout);
    // Channels made from the libraries, and none from a tuner.
    assert!(f.live_tv && f.library_channels && !f.tuner_channels);
    assert!(mine.parents_pin_set && mine.pin_to_leave);

    let mine = owner.get_my_limits().await.unwrap();
    assert!(!mine.limited && mine.ages.is_none() && mine.time.is_none());
    assert!(mine.features.sharing && mine.features.write_comments && mine.features.live_tv && !mine.pin_to_leave);
    assert!(mine.features.tuner_channels && mine.features.library_channels);
    assert!(mine.screen_time.allowed);

    // A guest reads comments when allowed, and never writes them or makes share links.
    add(&owner, "guest", Role::Guest).await;
    let guest = server.sign_in("guest").await.get_my_limits().await.unwrap();
    assert!(!guest.features.live_tv && !guest.features.tuner_channels && !guest.features.library_channels);
    assert!(guest.features.comments && !guest.features.write_comments && !guest.features.sharing);
}

#[tokio::test]
async fn a_child_changes_limits_with_the_parents_pin() {
    let (server, owner, child, kid) = family().await;
    let before = owner.get_limits(&kid.id).await.unwrap();
    let time = TimeRules { weekend_minutes: Some(200), ..TimeRules::default() };
    let kinds = KindMaxAges { tv: Some(12), music: Some(-1), ..KindMaxAges::default() };
    let wanted = MyLimitsChange { time: Some(time), max_age: Some(12), kinds: Some(kinds), ..change() };

    // Without consent, or with half of it, nothing happens.
    assert_eq!(code(child.change_my_limits(&wanted).await), "not_allowed");
    let half = MyLimitsChange { name: Some("owner".into()), ..wanted.clone() };
    assert_eq!(code(child.change_my_limits(&half).await), "invalid");
    let wrong = MyLimitsChange { parents_pin: Some("0000".into_secret()), ..wanted.clone() };
    assert_eq!(code(child.change_my_limits(&wrong).await), "wrong_pin");
    assert_eq!(owner.get_limits(&kid.id).await.unwrap(), before, "a refusal changes nothing");

    let right = MyLimitsChange { parents_pin: Some(PIN.into_secret()), ..wanted };
    let after = child.change_my_limits(&right).await.unwrap();
    assert_eq!(after.ages.map(|a| (a.age, a.unrated)), Some((12, false)));
    let kinds = after.kinds.unwrap();
    assert_eq!(kinds.tv.map(|a| a.age), Some(12));
    assert_eq!(kinds.music.map(|a| (a.age, a.unrated)), Some((21, true)), "no limit for music");
    let time = after.time.unwrap();
    assert_eq!((time.weekend_minutes, time.school_day_minutes, time.from), (Some(200), None, None));
    let kept = owner.get_limits(&kid.id).await.unwrap();
    assert_eq!((kept.off, kept.kept_on_device), (before.off, before.kept_on_device), "nothing else changes");

    // -1 takes the general limit away, and empty time rules take the time limits away.
    let none = MyLimitsChange {
        max_age: Some(-1),
        time: Some(TimeRules::default()),
        parents_pin: Some(PIN.into_secret()),
        ..change()
    };
    let after = child.change_my_limits(&none).await.unwrap();
    assert!(after.ages.is_none() && after.time.is_none());

    // Grown-ups' limits aren't changed this way.
    add(&owner, "adult", Role::Adult).await;
    let asked = MyLimitsChange { max_age: Some(5), parents_pin: Some(PIN.into_secret()), ..change() };
    assert_eq!(code(owner.change_my_limits(&asked).await), "not_allowed");
    assert_eq!(code(server.sign_in("adult").await.change_my_limits(&asked).await), "not_allowed");
    add(&owner, "guest", Role::Guest).await;
    let guest = server.sign_in("guest").await.change_my_limits(&asked).await.unwrap();
    assert_eq!(guest.ages.map(|a| a.age), Some(5));
}

#[tokio::test]
async fn a_manager_gives_consent_with_a_name_and_password() {
    let (server, owner, child, kid) = family().await;
    add(&owner, "parent", Role::Adult).await;
    let time = TimeRules { school_day_minutes: Some(30), weekend_minutes: Some(30), ..TimeRules::default() };
    let limits = Limits { time: Some(time), ..owner.get_limits(&kid.id).await.unwrap() };
    owner.set_limits(&kid.id, &limits).await.unwrap();

    let more = child.ask_for_extra_time(&by(20, "Parent", PASSWORD)).await.unwrap();
    assert_eq!((more.extra_seconds, more.allowance_seconds), (1200, Some(3000)));
    let asked = MyLimitsChange {
        max_age: Some(12),
        name: Some("owner".into()),
        password: Some(PASSWORD.into_secret()),
        ..change()
    };
    assert_eq!(child.change_my_limits(&asked).await.unwrap().ages.map(|a| a.age), Some(12));

    // Once adults don't look after kids, an adult's password is no consent.
    let change = SettingsChange { adults_manage_kids: Some(false), ..Default::default() };
    owner.change_settings(&change).await.unwrap();
    assert_eq!(code(child.ask_for_extra_time(&by(20, "parent", PASSWORD)).await), "wrong_password");
    drop(server);
}

#[tokio::test]
async fn who_doesnt_manage_the_child_is_refused_and_gets_locked_out() {
    let (_server, owner, child, kid) = family().await;
    add(&owner, "sibling", Role::Kids).await;
    let before = child.get_screen_time(&kid.id).await.unwrap();
    // A right password of someone who doesn't manage this profile, the child's own included, and a wrong one.
    for (name, password) in [("sibling", PASSWORD), ("kid", PASSWORD), ("owner", "not it"), ("nobody", PASSWORD)] {
        assert_eq!(code(child.ask_for_extra_time(&by(30, name, password)).await), "wrong_password", "{name}");
    }
    let asked = MyLimitsChange {
        max_age: Some(18),
        name: Some("sibling".into()),
        password: Some(PASSWORD.into_secret()),
        ..change()
    };
    assert_eq!(code(child.change_my_limits(&asked).await), "wrong_password");
    // Five refusals: the sixth has to wait, even when it's right.
    assert_eq!(code(child.ask_for_extra_time(&by(30, "owner", PASSWORD)).await), "too_many_tries");
    let after = child.get_screen_time(&kid.id).await.unwrap();
    assert_eq!((after.extra_seconds, before.extra_seconds), (0, 0));
    assert_eq!(child.get_my_limits().await.unwrap().ages.map(|a| a.age), Some(7));
}

#[tokio::test]
async fn the_pin_cant_be_guessed_through_consent() {
    let (server, _, child, kid) = family().await;
    // Signed in before the wrong tries: they slow down signing in from this address too.
    let token = server.token("kid").await;
    for pin in ["0000", "1111", "2222", "3333", "4444"] {
        assert_eq!(code(child.ask_for_extra_time(&with_pin(30, pin)).await), "wrong_pin");
    }
    assert_eq!(code(child.ask_for_extra_time(&with_pin(30, PIN)).await), "too_many_tries");
    let asked = MyLimitsChange { max_age: Some(18), parents_pin: Some(PIN.into_secret()), ..change() };
    assert_eq!(code(child.change_my_limits(&asked).await), "too_many_tries");
    assert_eq!(child.get_screen_time(&kid.id).await.unwrap().extra_seconds, 0);
    let body = serde_json::to_string(&with_pin(30, PIN)).unwrap();
    let path = "/api/v2/me/screen-time/extra";
    let (status, headers, _) = server.raw("POST", path, Some(token.expose()), Some(("application/json", &body))).await;
    assert_eq!(status, 429);
    assert!(headers.contains_key("retry-after"));
    // Once the wait is over, the right PIN is taken.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(child.ask_for_extra_time(&with_pin(30, PIN)).await.unwrap().extra_seconds, 1800);
}

#[tokio::test]
async fn a_parent_with_two_factor_gives_the_code_too() {
    let (_server, owner, child, _) = family().await;
    owner.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    let setup = owner.start_two_factor().await.unwrap();
    let now = TwoFactorCode { code: wms_core::current_code(&setup.secret) };
    let codes = owner.turn_on_two_factor(&now).await.unwrap().codes;
    let mut asked = by(15, "owner", PASSWORD);
    assert_eq!(code(child.ask_for_extra_time(&asked).await), "code_needed");
    asked.code = Some(codes[0].clone());
    assert_eq!(child.ask_for_extra_time(&asked).await.unwrap().extra_seconds, 900);
}

#[tokio::test]
async fn extra_time_is_1_to_240_minutes_and_not_for_administrators() {
    let (_server, owner, child, _) = family().await;
    assert_eq!(code(child.ask_for_extra_time(&extra(30)).await), "not_allowed", "no consent");
    for minutes in [0, 241] {
        assert_eq!(code(child.ask_for_extra_time(&with_pin(minutes, PIN)).await), "invalid");
    }
    let both = ExtraTimeRequest { parents_pin: Some(PIN.into_secret()), ..by(5, "owner", PASSWORD) };
    assert_eq!(code(child.ask_for_extra_time(&both).await), "invalid");
    assert_eq!(code(owner.ask_for_extra_time(&with_pin(5, PIN)).await), "not_allowed");
    assert_eq!(child.ask_for_extra_time(&with_pin(1, PIN)).await.unwrap().extra_seconds, 60);
    assert_eq!(child.ask_for_extra_time(&with_pin(240, PIN)).await.unwrap().extra_seconds, 14_460);
}

fn choice(mode: StreamingChoiceMode) -> StreamingChoice {
    StreamingChoice {
        mode,
        max_height: None,
        max_kbps: None,
        video_codec: None,
        audio_kbps: None,
        audio_channels: None,
    }
}

#[tokio::test]
async fn streaming_choices_for_home_and_away() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let first = owner.get_my_streaming().await.unwrap();
    assert_eq!(first.prefs.home, Some(choice(StreamingChoiceMode::Auto)));
    assert_eq!((first.choice.mode, first.away), (StreamingChoiceMode::Auto, false));
    assert!(first.away_limits.max_height.is_none() && first.away_limits.max_kbps.is_none());

    let limits = StreamingChoice {
        max_height: Some(720),
        max_kbps: Some(4000),
        video_codec: Some(StreamingCodec::H264),
        audio_kbps: Some(128),
        audio_channels: Some(2),
        ..choice(StreamingChoiceMode::Limits)
    };
    let prefs = StreamingPrefs { home: Some(choice(StreamingChoiceMode::Original)), away: Some(limits.clone()) };
    assert_eq!(owner.set_my_streaming(&prefs).await.unwrap(), prefs);
    let home = owner.get_my_streaming().await.unwrap();
    assert_eq!((home.prefs.clone(), home.choice.mode), (prefs.clone(), StreamingChoiceMode::Original));

    // Away from home the owner's limits hold whatever was chosen.
    server.set_setting("remoteAccess", r#"{"maxHeight":480,"maxBitrate":"2M","method":"proxy"}"#).await;
    let away = server.away().with_token(server.token("owner").await);
    let seen = away.get_my_streaming().await.unwrap();
    assert!(seen.away);
    assert_eq!((seen.choice.max_height, seen.choice.max_kbps), (Some(480), Some(2000)));
    assert_eq!((seen.away_limits.max_height, seen.away_limits.max_kbps), (Some(480), Some(2000)));
    assert_eq!(seen.prefs, prefs, "what was chosen stays");

    // The owner's playback settings are the same limits, kept once: a change leaves the other remote access choices.
    let kept = owner.get_settings().await.unwrap().playback;
    assert_eq!((kept.remote_max_height, kept.remote_max_kbps), (480, 2000));
    let playback = PlaybackSettingsChange { remote_max_kbps: Some(1500), ..Default::default() };
    let change = SettingsChange { playback: Some(playback), ..Default::default() };
    assert_eq!(owner.change_settings(&change).await.unwrap().playback.remote_max_kbps, 1500);
    let seen = away.get_my_streaming().await.unwrap();
    assert_eq!((seen.away_limits.max_height, seen.away_limits.max_kbps), (Some(480), Some(1500)));
    let row = server.db.read(|c| {
        c.query_row("SELECT value FROM settings WHERE key = 'remoteAccess'", [], |r| r.get::<_, String>(0))
            .map_err(wms_db::Error::from)
    });
    let row: serde_json::Value = serde_json::from_str(&row.await.unwrap()).unwrap();
    assert_eq!(row, serde_json::json!({ "maxHeight": 480, "maxBitrate": "1500k", "method": "proxy" }));
    let row = server.db.read(|c| {
        c.query_row("SELECT value FROM settings WHERE key = 'playback'", [], |r| r.get::<_, String>(0))
            .map_err(wms_db::Error::from)
    });
    assert!(!row.await.unwrap().contains("remoteMax"), "kept once");

    // Left out is auto. Values that aren't offered are refused.
    let empty = StreamingPrefs { home: None, away: None };
    assert_eq!(owner.set_my_streaming(&empty).await.unwrap().away, Some(choice(StreamingChoiceMode::Auto)));
    for wrong in [
        choice(StreamingChoiceMode::Limits),
        StreamingChoice { audio_kbps: Some(100), ..choice(StreamingChoiceMode::Limits) },
        StreamingChoice { max_height: Some(100), ..choice(StreamingChoiceMode::Limits) },
        StreamingChoice { max_height: Some(720), ..choice(StreamingChoiceMode::Auto) },
    ] {
        let prefs = StreamingPrefs { home: Some(wrong), away: None };
        assert_eq!(code(owner.set_my_streaming(&prefs).await), "invalid");
    }

    // Each account has its own, and they go with the account.
    let kid = add(&owner, "kid", Role::Kids).await;
    let child = server.sign_in("kid").await;
    assert_eq!(child.get_my_streaming().await.unwrap().prefs.home, Some(choice(StreamingChoiceMode::Auto)));
    child.set_my_streaming(&prefs).await.unwrap();
    let key = format!("streaming.{}", kid.id);
    assert_eq!(rows(&server, key.clone()).await, 1);
    owner.delete_account(&kid.id).await.unwrap();
    assert_eq!(rows(&server, key).await, 0);
}

async fn rows(server: &Server, key: String) -> i64 {
    let count = server.db.read(move |c| {
        c.query_row("SELECT count(*) FROM settings WHERE key = ?1", [key], |r| r.get::<_, i64>(0))
            .map_err(wms_db::Error::from)
    });
    count.await.unwrap()
}

#[tokio::test]
async fn the_whats_new_notice_is_hidden_for_one_administrator() {
    let server = Server::start().await;
    let owner = server.owner().await;
    add(&owner, "adult", Role::Adult).await;
    assert!(!owner.get_my_whats_new().await.unwrap().hidden);
    assert!(owner.set_my_whats_new(&WhatsNewChoice { hidden: true }).await.unwrap().hidden);
    assert!(owner.get_my_whats_new().await.unwrap().hidden);
    // Kept as a row of their own.
    let me = owner.get_me().await.unwrap();
    assert_eq!(rows(&server, format!("{}{}", wms_core::WHATS_NEW_HIDDEN, me.id)).await, 1);
    assert!(!owner.set_my_whats_new(&WhatsNewChoice { hidden: false }).await.unwrap().hidden);
    let adult = server.sign_in("adult").await;
    assert_eq!(code(adult.get_my_whats_new().await), "forbidden");
    assert_eq!(code(adult.set_my_whats_new(&WhatsNewChoice { hidden: true }).await), "forbidden");
    let long = format!("{{\"hidden\":true{}}}", " ".repeat(2000));
    let token = server.token("owner").await;
    let (status, _, _) =
        server.raw("PUT", "/api/v2/me/whatsnew", Some(token.expose()), Some(("application/json", &long))).await;
    assert_eq!(status, 413);
}

#[tokio::test]
async fn a_parent_can_take_a_profiles_watch_history_from_it() {
    let (_server, owner, child, kid) = family().await;
    assert!(child.get_my_limits().await.unwrap().features.activity);
    assert!(child.get_watch_history(&Default::default()).await.is_ok());

    let mut limits = owner.get_limits(&kid.id).await.unwrap();
    limits.off.get_or_insert_default().push(LimitFeature::Activity);
    owner.set_limits(&kid.id, &limits).await.unwrap();
    assert!(!child.get_my_limits().await.unwrap().features.activity);
    assert!(child.get_watch_history(&Default::default()).await.is_err());
    assert!(child.get_year_in_review(&Default::default()).await.is_err());
    assert!(child.clear_watch_history().await.is_err());
    assert!(owner.get_watch_history(&Default::default()).await.is_ok());
}

#[tokio::test]
async fn a_child_asks_for_time_and_only_who_looks_after_it_answers() {
    let (server, owner, child, kid) = family().await;
    add(&owner, "parent", Role::Adult).await;
    let other = add(&owner, "other", Role::Kids).await;
    let ask = |minutes| ExtraTime { minutes };
    let free = Limits { time: None, ..owner.get_limits(&kid.id).await.unwrap() };
    owner.set_limits(&kid.id, &free).await.unwrap();
    assert_eq!(code(child.request_extra_time(&ask(30)).await), "conflict", "nothing limits it");
    let time = TimeRules { school_day_minutes: Some(30), weekend_minutes: Some(30), ..TimeRules::default() };
    let limits = Limits { time: Some(time.clone()), ..owner.get_limits(&kid.id).await.unwrap() };
    owner.set_limits(&kid.id, &limits).await.unwrap();

    let asked = child.request_extra_time(&ask(30)).await.unwrap();
    assert_eq!((asked.minutes, asked.given), (30, None));
    let mine = child.get_my_limits().await.unwrap();
    assert_eq!(mine.time_asked.as_ref().map(|a| a.minutes), Some(30));
    assert_eq!(mine.screen_time.extra_seconds, 0, "asking gives nothing");
    // Both who look after it are told, and nobody else.
    let notes = server.notify.as_ref().unwrap().notes();
    let id = |a: &str| a.parse::<i64>().unwrap();
    let parent = server.sign_in("parent").await;
    let people = owner.list_accounts().await.unwrap().accounts;
    let of = |name: &str| id(&people.iter().find(|a| a.name == name).unwrap().id);
    let link = format!("/page/profiles%2F{}%2Ftime", kid.id);
    for name in ["owner", "parent"] {
        let told = notes.list(of(name), 0, 10).await.unwrap();
        assert!(told.iter().any(|n| n.link == link), "{name}: {told:?}");
    }
    assert!(notes.list(id(&other.id), 0, 10).await.unwrap().iter().all(|n| n.link != link));

    // No child answers, for itself or for another.
    let sibling = server.sign_in("other").await;
    for client in [&child, &sibling] {
        assert_eq!(code(client.get_time_request(&kid.id).await), "forbidden");
        assert_eq!(code(client.refuse_extra_time(&kid.id).await), "forbidden");
        assert_eq!(code(client.give_extra_time(&kid.id, &ask(30)).await), "forbidden");
    }
    // An adult who doesn't look after kids doesn't either.
    let keep = |on| SettingsChange { adults_manage_kids: Some(on), ..Default::default() };
    owner.change_settings(&keep(false)).await.unwrap();
    assert_eq!(code(parent.get_time_request(&kid.id).await), "not_found");
    assert_eq!(code(parent.refuse_extra_time(&kid.id).await), "not_found");
    owner.change_settings(&keep(true)).await.unwrap();

    // Given: the child has it and is told, and the question is taken back.
    assert_eq!(parent.get_time_request(&kid.id).await.unwrap().given, None);
    assert_eq!(parent.give_extra_time(&kid.id, &ask(15)).await.unwrap().extra_seconds, 900);
    let mine = child.get_my_limits().await.unwrap();
    assert_eq!((mine.time_asked.unwrap().given, mine.screen_time.extra_seconds), (Some(15), 900));
    assert!(notes.list(of("owner"), 0, 10).await.unwrap().iter().all(|n| n.link != link));
    assert_eq!(notes.list(id(&kid.id), 0, 10).await.unwrap().len(), 1);
    assert_eq!(code(owner.refuse_extra_time(&kid.id).await), "conflict", "it was answered");

    // Refused: nothing is given, and the no stands for a while.
    child.request_extra_time(&ask(60)).await.unwrap();
    owner.refuse_extra_time(&kid.id).await.unwrap();
    let mine = child.get_my_limits().await.unwrap();
    assert_eq!((mine.time_asked.unwrap().given, mine.screen_time.extra_seconds), (Some(0), 900));
    assert_eq!(code(child.request_extra_time(&ask(15)).await), "conflict");
}

/// A film for everyone, one for adults, and a show for adults with one episode: their ids.
async fn titles(server: &Server) -> [String; 4] {
    let ids = server.db.write(|tx| {
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
        let mut ids: Vec<i64> = Vec::new();
        for (kind, title, age, under) in [
            ("movie", "Paper Boats", 0, None),
            ("movie", "Night Harbour", 18, None),
            ("show", "Long Winter", 18, None),
            ("episode", "First Snow", 18, Some(2)),
        ] {
            let parent: Option<i64> = under.map(|n: usize| ids[n]);
            tx.execute(
                "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, min_age, content_rating,
                   added_at, updated_at) VALUES (1, ?1, ?2, ?3, ?3, ?3, ?4, ?5, 0, 0)",
                wms_db::rusqlite::params![parent, kind, title, age, if age == 0 { "G" } else { "R" }],
            )?;
            let id = tx.last_insert_rowid();
            let sql = "INSERT INTO items_search (rowid, title, original_title, people) VALUES (?1, ?2, '', '')";
            tx.execute(sql, wms_db::rusqlite::params![id, title])?;
            ids.push(id);
        }
        Ok::<_, wms_db::Error>(ids)
    });
    let ids = ids.await.unwrap();
    [0, 1, 2, 3].map(|n: usize| ids[n].to_string())
}

fn ask_for(words: &str) -> TitleAsk {
    TitleAsk { words: words.into(), item_id: None }
}

fn say(answer: &str, item: Option<&String>) -> TitleRequestAnswer {
    let answer = match answer {
        "once" => TitleAnswerKind::Once,
        "today" => TitleAnswerKind::Today,
        _ => TitleAnswerKind::No,
    };
    TitleRequestAnswer { answer, item_id: item.cloned() }
}

#[tokio::test]
async fn a_child_asks_for_one_title_and_hears_the_same_whether_it_is_here() {
    let (server, owner, child, kid) = family().await;
    let [_, film, ..] = titles(&server).await;
    assert!(child.get_my_limits().await.unwrap().may_ask_for_titles);
    assert!(!owner.get_my_limits().await.unwrap().may_ask_for_titles);
    assert_eq!(code(owner.request_title(&ask_for("Night Harbour")).await), "conflict", "nothing is kept from them");

    let here = child.request_title(&ask_for(" Night\nHarbour ")).await.unwrap();
    let gone = child.request_title(&ask_for("No Such Film")).await.unwrap();
    let named = child.request_title(&TitleAsk { item_id: Some(film.clone()), ..ask_for("the sea one") }).await.unwrap();
    assert_eq!((here.words.as_str(), here.state), ("Night Harbour", TitleRequestState::Waiting));
    for asked in [&here, &gone, &named] {
        assert_eq!(asked.state, TitleRequestState::Waiting);
        assert!(asked.item_id.is_none() && asked.once.is_none() && asked.until.is_none(), "{asked:?}");
    }
    assert_eq!(code(child.get_item(&film).await), "not_found", "asking opens nothing");
    // Asked again, it is the same request, and nobody is told twice.
    assert_eq!(child.request_title(&ask_for("night harbour")).await.unwrap().id, here.id);
    let notes = server.notify.as_ref().unwrap().notes();
    assert!(notes.list(kid.id.parse().unwrap(), 0, 10).await.unwrap().is_empty(), "the child isn't told of a title");

    // The parent sees what each may mean.
    let all = owner.get_title_requests(&kid.id).await.unwrap().requests;
    let meant = |id: &str| {
        let one = all.iter().find(|a| a.request.id == id).unwrap();
        one.matches.iter().map(|m| m.id.clone()).collect::<Vec<_>>()
    };
    assert_eq!(meant(&here.id), [film.clone()]);
    assert!(meant(&gone.id).is_empty());
    assert_eq!(meant(&named.id)[0], film);

    // Only a few an hour, for time and for titles together.
    child.request_title(&ask_for("One")).await.unwrap();
    child.request_title(&ask_for("Two")).await.unwrap();
    assert_eq!(code(child.request_title(&ask_for("Three")).await), "too_many_tries");
}

#[tokio::test]
async fn only_who_looks_after_a_child_answers_for_a_title() {
    let (server, owner, child, kid) = family().await;
    add(&owner, "parent", Role::Adult).await;
    add(&owner, "other", Role::Kids).await;
    let [_, film, show, episode] = titles(&server).await;
    let asked = child.request_title(&ask_for("Night Harbour")).await.unwrap();
    let (parent, sibling) = (server.sign_in("parent").await, server.sign_in("other").await);
    for client in [&child, &sibling] {
        assert_eq!(code(client.get_title_requests(&kid.id).await), "forbidden");
        assert_eq!(
            code(client.answer_title_request(&kid.id, &asked.id, &say("today", Some(&film))).await),
            "forbidden"
        );
    }
    let keep = |on| SettingsChange { adults_manage_kids: Some(on), ..Default::default() };
    owner.change_settings(&keep(false)).await.unwrap();
    assert_eq!(code(parent.get_title_requests(&kid.id).await), "not_found");
    let yes = say("today", Some(&film));
    assert_eq!(code(parent.answer_title_request(&kid.id, &asked.id, &yes).await), "not_found");
    owner.change_settings(&keep(true)).await.unwrap();

    // A yes needs a title, and opens that one alone.
    assert_eq!(code(parent.answer_title_request(&kid.id, &asked.id, &say("once", None)).await), "invalid");
    let given = parent.answer_title_request(&kid.id, &asked.id, &say("once", Some(&film))).await.unwrap();
    assert_eq!((given.state, given.item_id.as_ref(), given.once), (TitleRequestState::Yes, Some(&film), Some(true)));
    assert_eq!(child.get_item(&film).await.unwrap().title, "Night Harbour");
    assert_eq!(code(child.get_item(&episode).await), "not_found");
    assert_eq!(code(sibling.get_item(&film).await), "not_found");
    assert_eq!(child.get_my_title_requests().await.unwrap().requests[0].state, TitleRequestState::Yes);
    // The limits themselves are as they were, also once they are saved again.
    let limits = owner.get_limits(&kid.id).await.unwrap();
    assert!(limits.allowed.is_none());
    owner.set_limits(&kid.id, &limits).await.unwrap();
    // The first answer stands.
    assert_eq!(code(owner.answer_title_request(&kid.id, &asked.id, &yes).await), "conflict");
    // Taken back, it is closed at once.
    let back = owner.answer_title_request(&kid.id, &asked.id, &say("no", None)).await.unwrap();
    assert_eq!((back.state, back.item_id), (TitleRequestState::Ended, None));
    assert_eq!(code(child.get_item(&film).await), "not_found");

    // A show is for today, with its episodes, even one a parent keeps out by name; and it ends by itself.
    let blocked = LimitTitles { item_ids: None, show_ids: Some(vec![show.clone()]), collection_ids: None };
    owner.set_limits(&kid.id, &Limits { blocked: Some(blocked), ..limits }).await.unwrap();
    let asked = child.request_title(&ask_for("Long Winter")).await.unwrap();
    assert_eq!(code(owner.answer_title_request(&kid.id, &asked.id, &say("once", Some(&show))).await), "invalid");
    owner.answer_title_request(&kid.id, &asked.id, &say("today", Some(&show))).await.unwrap();
    child.get_item(&show).await.unwrap();
    child.get_item(&episode).await.unwrap();
    let over = |tx: &wms_db::rusqlite::Transaction<'_>| -> Result<usize, wms_db::Error> {
        Ok(tx.execute("UPDATE title_asked SET lent_until = 1", [])?)
    };
    server.db.write(over).await.unwrap();
    assert_eq!(code(child.get_item(&show).await), "not_found");
    assert_eq!(code(child.get_item(&episode).await), "not_found");
    assert_eq!(child.get_my_title_requests().await.unwrap().requests[0].state, TitleRequestState::Ended);

    // One nobody answers is over after two hours, and a no stands for a while.
    let late = child.request_title(&ask_for("Night Harbour")).await.unwrap();
    server.core.turn_screen_clock(Duration::from_secs(2 * 3600 + 1));
    assert_eq!(code(owner.answer_title_request(&kid.id, &late.id, &yes).await), "conflict");
    let again = child.request_title(&ask_for("Night Harbour")).await.unwrap();
    owner.answer_title_request(&kid.id, &again.id, &say("no", None)).await.unwrap();
    assert_eq!(code(child.request_title(&ask_for("Night Harbour")).await), "conflict");
}

#[tokio::test]
async fn a_parent_answers_with_one_press() {
    let (server, owner, child, kid) = family().await;
    add(&owner, "parent", Role::Adult).await;
    let parent = server.sign_in("parent").await;
    let [_, film, ..] = titles(&server).await;
    let waiting = async |client: &Client<Wire>| {
        let query = ListNotificationsQuery::default();
        let all = client.list_notifications(&query).await.unwrap().notifications;
        all.into_iter()
            .filter(|n| n.actions.iter().any(|a| a.kind == NotificationActionKind::Answer))
            .collect::<Vec<_>>()
    };
    let press = |answer: &str| NotificationAnswer { answer: answer.into() };
    let answers = |n: &Notification| n.actions.iter().filter_map(|a| a.answer.clone()).collect::<Vec<_>>();

    child.request_title(&ask_for("Night Harbour")).await.unwrap();
    let (first, second) = (waiting(&owner).await.remove(0), waiting(&parent).await.remove(0));
    assert_eq!(answers(&first), ["once", "today", "no"]);
    assert_eq!(first.item.as_ref(), Some(&film));
    assert_eq!(code(child.answer_notification(&first.id, &press("today")).await), "not_found", "it isn't theirs");
    parent.answer_notification(&second.id, &press("today")).await.unwrap();
    child.get_item(&film).await.unwrap();
    assert!(waiting(&owner).await.is_empty() && waiting(&parent).await.is_empty(), "gone for both");

    // What nothing here is called has only a no in it.
    child.request_title(&ask_for("No Such Film")).await.unwrap();
    let asked = waiting(&owner).await.remove(0);
    assert_eq!(answers(&asked), ["no"]);
    assert_eq!(code(owner.answer_notification(&asked.id, &press("today")).await), "invalid");
    owner.answer_notification(&asked.id, &press("no")).await.unwrap();

    // The same for time: given once, however many press.
    let rules = TimeRules { school_day_minutes: Some(30), weekend_minutes: Some(30), ..TimeRules::default() };
    let limits = Limits { time: Some(rules), ..owner.get_limits(&kid.id).await.unwrap() };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    child.request_extra_time(&ExtraTime { minutes: 30 }).await.unwrap();
    let (first, second) = (waiting(&owner).await.remove(0), waiting(&parent).await.remove(0));
    assert_eq!(answers(&first), ["yes", "no"]);
    let yes = press("yes");
    let both = tokio::join!(
        owner.answer_notification(&first.id, &yes),
        parent.answer_notification(&second.id, &yes)
    );
    assert!(both.0.is_ok() != both.1.is_ok(), "{both:?}");
    assert_eq!(child.get_my_limits().await.unwrap().screen_time.extra_seconds, 1800);
}
