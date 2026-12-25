// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Screen time on the streams modules start: every file of one is refused once the person's time is up, what they fetch
//! is counted, and others who watch go on. Only media made here, and nothing is ever played.

#![allow(clippy::unwrap_used)]

#[path = "../../wms-modules/tests/support/package.rs"]
mod package;
mod support;

use std::time::Duration;

use serde_json::{Value, json};
use support::{IntoSecret, PASSWORD, Server, people::People};
use witty_client_api::types::*;
use wms_modules::host_api::TranscodeRequest;

/// Not a test: the module's process. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    if std::env::var(witty_api::wire::env::PROCESS).is_ok() {
        let _ = witty::Module::new().run().await;
    }
}

/// A server with a module that has a clip to stream, at midday. Nothing where this machine has no FFmpeg.
async fn start() -> Option<Server> {
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let command = [&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec();
    let server = Server::start_media_modules_diag(command).await?;
    let asks = [("transcode", false), ("data", false)];
    let by = wms_modules::Actor::default();
    let view = json!({"views": {"player": {"root": "web", "title": "Player", "fallback": false}}});
    let page = [("web/index.html", json!("a page"))];
    let file = package::package(&server.data, &package::manifest("tv", &asks, view.clone()), &page);
    server.modules.install_trusted(&file, &by).await.unwrap();
    // Another module with a view, which has no stream.
    let file = package::package(&server.data, &package::manifest("other", &[], view), &page);
    server.modules.install_trusted(&file, &by).await.unwrap();
    server.modules.set("other", true, vec![], &by).await.unwrap();
    server.modules.set("tv", true, vec!["transcode".into(), "data".into()], &by).await.unwrap();
    server.modules.set_server(std::sync::Arc::new(People(server.core.clone()))).unwrap();
    let clip = server.data.join("module-data/tv/clip.mkv");
    std::fs::create_dir_all(clip.parent().unwrap()).unwrap();
    let tools = wms_media::Tools::locate(wms_media::Locate::from_env()).await.unwrap();
    let made = std::process::Command::new(&tools.ffmpeg)
        .args(["-loglevel", "error", "-nostdin", "-f", "lavfi", "-i", "testsrc=size=160x120:rate=25:duration=12"])
        .args(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo", "-shortest", "-c:v", "mpeg2video", "-c:a", "aac"])
        .arg(&clip)
        .status()
        .unwrap();
    assert!(made.success());
    // Midday, so nothing here crosses into the next day.
    let now = jiff::ZonedDateTime::now();
    let to_noon = (12 * 3600 - i64::from(now.hour()) * 3600 - i64::from(now.minute()) * 60).rem_euclid(24 * 3600);
    server.core.turn_screen_clock(Duration::from_secs(to_noon.unsigned_abs()));
    Some(server)
}

fn minutes(n: i32) -> TimeRules {
    TimeRules { school_day_minutes: Some(n), weekend_minutes: Some(n), ..TimeRules::default() }
}

/// A child's account with these time rules, and its sign-in.
async fn child_with(server: &Server, name: &str, time: TimeRules) -> (Account, String) {
    let owner = server.sign_in("owner").await;
    let new = NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role: Role::Kids, picture: None };
    let kid = owner.create_account(&new).await.unwrap();
    let limits = Limits { time: Some(time), ..owner.get_limits(&kid.id).await.unwrap() };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    (kid, server.token(name).await.expose().to_owned())
}

/// The folder of a stream the module starts for whoever has this token: its files' addresses begin so.
async fn stream(server: &Server, token: &str, ask: TranscodeRequest) -> String {
    let viewer = server.core.viewer(token).await.unwrap().unwrap();
    let person = wms_http::module_person(&viewer.account, &viewer.limits);
    let host = server.modules.host_client_in("tv", person, viewer.session).unwrap();
    let ask = TranscodeRequest { input: Some("clip.mkv".into()), ..ask };
    host.transcode(&ask).await.unwrap().url.strip_suffix("index.m3u8").unwrap().to_owned()
}

/// The code of a stream's start being refused to whoever has this token.
async fn refused_start(server: &Server, token: &str) -> String {
    let viewer = server.core.viewer(token).await.unwrap().unwrap();
    let person = wms_http::module_person(&viewer.account, &viewer.limits);
    let host = server.modules.host_client_in("tv", person, viewer.session).unwrap();
    let ask = TranscodeRequest { input: Some("clip.mkv".into()), ..TranscodeRequest::default() };
    host.transcode(&ask).await.unwrap_err().code
}

/// The status and code of a file of a stream.
async fn file(server: &Server, folder: &str, name: &str, token: &str) -> (u16, String) {
    let (status, _, body) = server.raw("GET", &format!("{folder}{name}"), Some(token), None).await;
    let code = serde_json::from_str::<Value>(&body).ok().and_then(|v| Some(v["code"].as_str()?.to_owned()));
    (status.as_u16(), code.unwrap_or_default())
}

const FILES: [&str; 4] = ["index.m3u8", "init.mp4", "seg0.m4s", "work.json"];

async fn all_refused(server: &Server, folder: &str, token: &str) {
    for name in FILES {
        assert_eq!(file(server, folder, name, token).await, (403, "screen_time".into()), "{name}");
    }
}

async fn used(server: &Server, id: &str) -> i64 {
    server.sign_in("owner").await.get_screen_time(id).await.unwrap().used_seconds
}

#[tokio::test(flavor = "multi_thread")]
async fn a_modules_stream_is_counted_and_refused_when_the_time_is_up() {
    let Some(server) = start().await else { return };
    let owner = server.owner().await;
    let (kid, token) = child_with(&server, "kid", minutes(2)).await;
    let folder = stream(&server, &token, TranscodeRequest::default()).await;
    for name in FILES {
        assert_eq!(file(&server, &folder, name, &token).await.0, 200, "{name}");
    }
    assert_eq!(server.core.playing_now(), 1, "one person watching, however many files");

    // Only the pieces count: a playlist is asked for while a player is paused too.
    server.core.turn_screen_clock(Duration::from_secs(200));
    for _ in 0..3 {
        assert_eq!(file(&server, &folder, "index.m3u8", &token).await.0, 200);
        server.core.turn_screen_clock(Duration::from_secs(30));
    }
    assert!(used(&server, &kid.id).await <= 5, "paused");
    assert_eq!(file(&server, &folder, "seg0.m4s", &token).await.0, 200);
    server.core.turn_screen_clock(Duration::from_secs(30));
    assert_eq!(file(&server, &folder, "seg1.m4s", &token).await.0, 200);
    tokio::time::sleep(Duration::from_millis(300)).await; // it's written down beside the answer
    assert!((30..=36).contains(&used(&server, &kid.id).await));

    // The same person on another device at the same time counts once.
    let tablet = server.token("kid").await.expose().to_owned();
    let there = stream(&server, &tablet, TranscodeRequest::default()).await;
    assert_eq!(file(&server, &there, "seg0.m4s", &tablet).await.0, 200);
    server.core.turn_screen_clock(Duration::from_secs(20));
    assert_eq!(file(&server, &folder, "seg1.m4s", &token).await.0, 200);
    assert_eq!(file(&server, &there, "seg1.m4s", &tablet).await.0, 200);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let both = used(&server, &kid.id).await;
    assert!((50..=60).contains(&both), "{both}");

    // Nobody asks for anything: it ends by itself, on both, and every file is refused as a film is.
    server.core.turn_screen_clock(Duration::from_secs(80));
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(server.core.playing_now(), 0, "let go of");
    all_refused(&server, &folder, &token).await;
    all_refused(&server, &there, &tablet).await;

    // A parent gives more, and it goes on where it was.
    owner.give_extra_time(&kid.id, &ExtraTime { minutes: 30 }).await.unwrap();
    assert_eq!(file(&server, &folder, "seg0.m4s", &token).await.0, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_viewers_time_runs_out_and_the_other_goes_on() {
    let Some(server) = start().await else { return };
    let _owner = server.owner().await;
    let adult = server.token("owner").await.expose().to_owned();
    let (_, token) = child_with(&server, "kid", minutes(1)).await;
    let (hers, his) = (
        stream(&server, &adult, TranscodeRequest::default()).await,
        stream(&server, &token, TranscodeRequest::default()).await,
    );
    assert_eq!(file(&server, &hers, "seg0.m4s", &adult).await.0, 200);
    assert_eq!(file(&server, &his, "seg0.m4s", &token).await.0, 200);
    server.core.turn_screen_clock(Duration::from_secs(61));
    tokio::time::sleep(Duration::from_secs(2)).await;
    all_refused(&server, &his, &token).await;
    for name in FILES {
        assert_eq!(file(&server, &hers, name, &adult).await.0, 200, "nothing limits her: {name}");
    }
    // A stream that isn't theirs isn't there, whatever time they have.
    assert_eq!(file(&server, &hers, "seg0.m4s", &token).await.0, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn outside_the_hours_nothing_of_a_stream_is_given() {
    let Some(server) = start().await else { return };
    let owner = server.owner().await;
    // It's midday: this child may watch from the afternoon on.
    let afternoon = TimeRules { from: Some("15:00".into()), ..TimeRules::default() };
    let (kid, token) = child_with(&server, "kid", TimeRules::default()).await;
    let set = async |time| {
        let limits = Limits { time: Some(time), ..owner.get_limits(&kid.id).await.unwrap() };
        owner.set_limits(&kid.id, &limits).await.unwrap();
    };
    let folder = stream(&server, &token, TranscodeRequest::default()).await;
    // With sound alone it's no different.
    let sound = TranscodeRequest {
        profile: wms_modules::host_api::TranscodeRequestProfile::AudioHls,
        ..TranscodeRequest::default()
    };
    let radio = stream(&server, &token, sound).await;
    set(afternoon).await;
    all_refused(&server, &folder, &token).await;
    all_refused(&server, &radio, &token).await;
    assert_eq!(refused_start(&server, &token).await, "WM4012", "nor does a new one start");

    // Rules that change while they watch hold from the next file on.
    set(TimeRules::default()).await;
    assert_eq!(file(&server, &folder, "seg0.m4s", &token).await.0, 200);
    set(TimeRules { from: Some("15:00".into()), ..TimeRules::default() }).await;
    all_refused(&server, &folder, &token).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_day_that_cannot_be_read_gives_nothing() {
    let Some(server) = start().await else { return };
    let _owner = server.owner().await;
    let adult = server.token("owner").await.expose().to_owned();
    let (_, token) = child_with(&server, "kid", minutes(60)).await;
    let free = stream(&server, &adult, TranscodeRequest::default()).await;
    let hide = server.db.write(|tx| {
        tx.execute("ALTER TABLE screen_time RENAME TO elsewhere", []).map(drop).map_err(wms_db::Error::from)
    });
    hide.await.unwrap();
    refused_start(&server, &token).await;
    assert_eq!(file(&server, &free, "seg0.m4s", &adult).await.0, 200, "who has no time rules isn't held up");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_live_tv_module_is_not_there_for_whom_its_channels_are_off() {
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let command = [&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec();
    let server = Server::start_running(command).await;
    let by = wms_modules::Actor::default();
    for id in ["wittytuner", "wittytv"] {
        let file = package::package(&server.data, &package::manifest(id, &[("data", false)], json!({})), &[]);
        server.modules.install_trusted(&file, &by).await.unwrap();
        server.modules.set(id, true, vec!["data".into()], &by).await.unwrap();
    }
    let owner = server.owner().await;
    let adult = server.token("owner").await.expose().to_owned();
    // A child may watch the channels made from the libraries, a guest none.
    let (_, kid) = child_with(&server, "kid", TimeRules::default()).await;
    let guest =
        NewAccount { name: "guest".into(), password: Some(PASSWORD.into_secret()), role: Role::Guest, picture: None };
    owner.create_account(&guest).await.unwrap();
    let guest = server.token("guest").await.expose().to_owned();
    for (token, tuner, made) in [(&adult, 200, 200), (&kid, 404, 200), (&guest, 404, 404)] {
        for (id, expected) in [("wittytuner", tuner), ("wittytv", made)] {
            let path = format!("/api/v2/modules/{id}/storage");
            let (status, _, body) = server.raw("GET", &path, Some(token), None).await;
            assert_eq!(status.as_u16(), expected, "{id}: {body}");
        }
    }
}

/// Who is watching what, as this person may see it. None when the statistics are kept from them.
async fn watched(server: &Server, name: &str) -> Option<Vec<StreamNow>> {
    let ask = GetMetricsNowQuery { sections: Some("streams".into()) };
    server.sign_in(name).await.get_metrics_now(&ask).await.ok().and_then(|now| now.streams)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_modules_stream_is_among_what_is_watched_until_it_ends() {
    let Some(server) = start().await else { return };
    let _owner = server.owner().await;
    let adult = server.token("owner").await.expose().to_owned();
    let (kid, token) = child_with(&server, "kid", minutes(60)).await;
    let folder = stream(&server, &token, TranscodeRequest::default()).await;
    // A playlist is no watching: nothing is there before a piece is sent.
    assert_eq!(file(&server, &folder, "index.m3u8", &token).await.0, 200);
    assert_eq!(watched(&server, "owner").await.unwrap().len(), 0);
    assert_eq!(file(&server, &folder, "seg0.m4s", &token).await.0, 200);
    let hers = stream(&server, &adult, TranscodeRequest::default()).await;
    assert_eq!(file(&server, &hers, "seg0.m4s", &adult).await.0, 200);

    let all = watched(&server, "owner").await.unwrap();
    let row = all.iter().find(|s| s.account_id == kid.id).unwrap();
    assert_eq!((all.len(), row.title.as_str()), (2, "Echo"), "named by the module, which plays a file of its own");
    assert!(row.bytes > 0);
    // Nobody else's watching is told to who may not see it.
    assert!(watched(&server, "kid").await.is_none_or(|own| own.iter().all(|s| s.account_id == kid.id)));

    // Ended: gone from the list at once.
    let session = folder.trim_end_matches('/').rsplit('/').next().unwrap().to_owned();
    let host = server.modules.host_client("tv", None).unwrap();
    host.end_transcode(&session).await.unwrap();
    let left = watched(&server, "owner").await.unwrap();
    assert!(left.iter().all(|s| s.account_id != kid.id), "{left:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disc_is_listed_once_and_leaves_with_its_person() {
    let Some(server) = start().await else { return };
    let _owner = server.owner().await;
    let (kid, token) = child_with(&server, "kid", minutes(60)).await;
    let rows = async || watched(&server, "owner").await.unwrap().iter().filter(|s| s.account_id == kid.id).count();

    // A disc's menu: however many pieces, one row.
    let menu = stream(&server, &token, TranscodeRequest::default()).await;
    for name in ["seg0.m4s", "seg1.m4s", "seg0.m4s"] {
        assert_eq!(file(&server, &menu, name, &token).await.0, 200, "{name}");
    }
    assert_eq!(rows().await, 1);

    // On to its film: the module makes another stream and ends the one before, and it is still one row.
    let film = stream(&server, &token, TranscodeRequest::default()).await;
    assert_eq!(file(&server, &film, "seg0.m4s", &token).await.0, 200);
    let before = menu.trim_end_matches('/').rsplit('/').next().unwrap().to_owned();
    server.modules.host_client("tv", None).unwrap().end_transcode(&before).await.unwrap();
    assert_eq!(rows().await, 1);

    // They go, and the module ends what they watched: the row goes too.
    let last = film.trim_end_matches('/').rsplit('/').next().unwrap().to_owned();
    server.modules.host_client("tv", None).unwrap().end_transcode(&last).await.unwrap();
    assert_eq!(rows().await, 0);
}

/// Asks for a signed address of a stream for a module's view, as an app does.
async fn signed(server: &Server, module: &str, folder: &str, token: &str) -> Result<String, u16> {
    let ask = json!({"kind": "stream", "path": format!("{folder}index.m3u8")}).to_string();
    let at = format!("/api/v2/modules/{module}/views/player/sign");
    let (status, _, body) = server.raw("POST", &at, Some(token), Some(("application/json", &ask))).await;
    if status.as_u16() != 200 {
        return Err(status.as_u16());
    }
    let url = serde_json::from_str::<Value>(&body).unwrap()["url"].as_str().unwrap().to_owned();
    Ok(url.strip_suffix("index.m3u8").unwrap().to_owned())
}

/// What a frame gets, which has no sign-in, and whether it may read it.
async fn framed(server: &Server, url: &str) -> (u16, bool) {
    let (status, headers, _) = server.raw("GET", url, None, None).await;
    (status.as_u16(), headers.get("access-control-allow-origin").is_some_and(|o| o == "*"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_modules_view_plays_its_own_stream_and_no_other() {
    let Some(server) = start().await else { return };
    let owner = server.owner().await;
    let (kid, token) = child_with(&server, "kid", minutes(60)).await;
    let folder = stream(&server, &token, TranscodeRequest::default()).await;
    assert_eq!(
        framed(&server, &format!("{folder}index.m3u8")).await.0,
        404,
        "the stream's own address needs a sign-in"
    );

    let at = signed(&server, "tv", &folder, &token).await.unwrap();
    for name in FILES {
        assert_eq!(framed(&server, &format!("{at}{name}")).await, (200, true), "{name}");
    }
    assert_eq!(server.core.playing_now(), 1, "it counts as watching");

    // Only this stream, only of this module, and only for whom it was made.
    let mine = stream(&server, &token, TranscodeRequest { start: Some(2.0), ..Default::default() }).await;
    let id = |folder: &str| folder.trim_end_matches('/').rsplit('/').next().unwrap().to_owned();
    assert_ne!(id(&mine), id(&folder));
    for odd in [format!("{at}../{}/index.m3u8", id(&mine)), format!("{at}wms.db"), at.replace("/tv/", "/other/")] {
        assert_ne!(framed(&server, &odd).await.0, 200, "{odd}");
    }
    assert_eq!(signed(&server, "other", &folder, &token).await, Err(404), "another module's view");
    let elsewhere = server.token("owner").await.expose().to_owned();
    assert_eq!(signed(&server, "tv", &folder, &elsewhere).await, Err(404), "another person");
    let tablet = server.token("kid").await.expose().to_owned();
    assert_eq!(signed(&server, "tv", &folder, &tablet).await, Err(404), "another sign-in of the same person");
    for wrong in ["/api/v2/modules/tv/", "/api/v2/module-transcodes/", "https://example.org/x/"] {
        assert_eq!(signed(&server, "tv", wrong, &token).await, Err(400), "{wrong}");
    }

    // Hours that change hold here as well, from the next file on, and the player is told.
    let limits = Limits {
        time: Some(TimeRules { from: Some("15:00".into()), ..TimeRules::default() }),
        ..owner.get_limits(&kid.id).await.unwrap()
    };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    for name in FILES {
        assert_eq!(framed(&server, &format!("{at}{name}")).await, (403, true), "{name}");
    }
    let limits = Limits { time: Some(minutes(60)), ..limits };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    assert_eq!(framed(&server, &format!("{at}index.m3u8")).await.0, 200);

    // It ends with the sign-in it was made in.
    server.raw("DELETE", "/api/v2/sessions/current", Some(&token), None).await;
    assert_eq!(server.raw("GET", "/api/v2/me", Some(&token), None).await.0.as_u16(), 401, "signed out");
    assert_ne!(framed(&server, &format!("{at}index.m3u8")).await.0, 200);
}
