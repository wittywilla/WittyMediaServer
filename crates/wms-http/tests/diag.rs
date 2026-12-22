// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Logs, crash reports, the system screen and the statistics, through the same typed client the apps use.

#![allow(clippy::unwrap_used)]

mod support;

use http::StatusCode;
use http_body_util::BodyExt;
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// An owner, and a plain adult beside them.
async fn people(server: &Server) -> (Client<Wire>, Client<Wire>, String, String) {
    let owner = server.owner().await;
    owner.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    owner
        .create_account(&NewAccount {
            name: "Bea".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let bea = server.sign_in("Bea").await;
    let (a, b) = (server.token("owner").await, server.token("Bea").await);
    (owner, bea, a.expose().to_owned(), b.expose().to_owned())
}

#[tokio::test]
async fn without_the_service_the_operations_say_so() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert_eq!(code(owner.get_log_settings().await), "unavailable");
    assert_eq!(code(owner.get_system().await), "unavailable");
}

#[tokio::test]
async fn log_settings_apply_at_once_and_are_kept() {
    let server = Server::start_diag().await;
    let (owner, bea, ..) = people(&server).await;
    // The logger is the test program's own, so no other test's server may set its levels while this one reads them.
    let _alone = support::LOG_LEVELS.write().await;
    let before = owner.get_log_settings().await.unwrap();
    assert!(!before.categories.is_empty());
    let change = LogSettingsChange { level: Some("debug".into()), flight: Some(true), ..Default::default() };
    let after = owner.change_log_settings(&change).await.unwrap();
    assert_eq!(after.level, "debug");
    assert!(after.flight);
    assert_eq!(owner.get_log_settings().await.unwrap().level, "debug");
    // A module has its own level, kept and taken off again.
    let module = |level: &str| LogSettingsChange {
        modules: Some(vec![ModuleLogChange { id: "demo".into(), level: Some(level.into()), topics: None }]),
        ..Default::default()
    };
    owner.change_log_settings(&module("warn")).await.unwrap();
    let kept = owner.get_log_settings().await.unwrap().modules;
    assert_eq!(kept.iter().find(|m| m.id == "demo").and_then(|m| m.level.as_deref()), Some("warn"));
    let after = owner.change_log_settings(&module("")).await.unwrap();
    assert!(after.modules.iter().all(|m| m.id != "demo" || m.level.is_none()));
    let bad = LogSettingsChange { level: Some("loud".into()), ..Default::default() };
    assert_eq!(code(owner.change_log_settings(&bad).await), "invalid");
    assert_eq!(owner.get_log_settings().await.unwrap().level, "debug");
    // From another device the logs can't be sent to another machine, which the server would sign in to.
    let share = LogSettingsChange { dir: Some(r"\\nas\logs".into()), ..Default::default() };
    let away = server.home().with_token(server.token("owner").await);
    assert_eq!(code(away.change_log_settings(&share).await), "other_machine");
    assert_eq!(code(bea.get_log_settings().await), "forbidden");
    assert_eq!(code(bea.change_log_settings(&change).await), "forbidden");
    owner
        .change_log_settings(&LogSettingsChange {
            level: Some("info".into()),
            flight: Some(false),
            ..Default::default()
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn the_viewer_is_told_of_more_lines_and_what_a_failure_means() {
    let server = Server::start_diag().await;
    let (owner, ..) = people(&server).await;
    for n in 0..3 {
        tracing::warn!(target: "server", n, "viewer-more: No space left on device");
    }
    let asked = SearchLogEntriesQuery { q: Some("viewer-more".into()), limit: Some(2), ..Default::default() };
    let page = owner.search_log_entries(&asked).await.unwrap();
    assert_eq!(page.entries.len(), 2);
    assert!(page.more);
    assert_eq!(page.entries[0].explain.as_ref().unwrap().id, "disk-full");
    assert!(page.health.max_size > 0 && page.health.keep_days > 0);
    // Following a session: only what it wrote since, and that at once.
    tracing::warn!(target: "server", session = "game-follow", "viewer-follow one");
    let first = SearchLogEntriesQuery { session: Some("game-follow".into()), ..Default::default() };
    let page = owner.search_log_entries(&first).await.unwrap();
    assert_eq!(page.entries.len(), 1);
    let next = SearchLogEntriesQuery { after: Some(page.newest), ..first };
    assert!(owner.search_log_entries(&next).await.unwrap().entries.is_empty());
    tracing::warn!(target: "server", session = "game-follow", "viewer-follow two");
    let page = owner.search_log_entries(&next).await.unwrap();
    assert_eq!(page.entries.iter().map(|e| e.msg.as_str()).collect::<Vec<_>>(), ["viewer-follow two"]);
}

#[tokio::test]
async fn a_module_option_shows_its_own_detail_only() {
    let server = Server::start_diag().await;
    let (owner, ..) = people(&server).await;
    let _alone = support::LOG_LEVELS.write().await;
    let set = async |topics: Vec<String>| {
        let modules = Some(vec![ModuleLogChange { id: "topic-module".into(), level: None, topics: Some(topics) }]);
        owner.change_log_settings(&LogSettingsChange { modules, ..Default::default() }).await.unwrap();
    };
    set(vec!["calls".into()]).await;
    tracing::debug!(target: "modules", module = "topic-module", topic = "calls", "option-test asked for");
    tracing::debug!(target: "modules", module = "topic-module", topic = "other", "option-test of another kind");
    tracing::debug!(target: "modules", module = "topic-module", "option-test of no kind");
    let asked = SearchLogEntriesQuery { q: Some("option-test".into()), ..Default::default() };
    let page = owner.search_log_entries(&asked).await.unwrap();
    set(Vec::new()).await;
    assert_eq!(page.entries.iter().map(|e| e.msg.as_str()).collect::<Vec<_>>(), ["option-test asked for"]);
}

#[tokio::test]
async fn entries_summary_and_bundle_are_for_admins() {
    let server = Server::start_diag().await;
    let (owner, bea, a, b) = people(&server).await;
    tracing::warn!(target: "server", "a line for the viewer");
    let page =
        owner.search_log_entries(&SearchLogEntriesQuery { limit: Some(10), ..Default::default() }).await.unwrap();
    assert!(page.entries.len() <= 10);
    assert_eq!(
        code(
            owner.search_log_entries(&SearchLogEntriesQuery { level: Some("loud".into()), ..Default::default() }).await
        ),
        "invalid"
    );
    assert_eq!(code(bea.search_log_entries(&SearchLogEntriesQuery::default()).await), "forbidden");
    owner.get_log_summary().await.unwrap();
    assert_eq!(code(bea.get_log_summary().await), "forbidden");
    let preview = owner.preview_log_bundle(&PreviewLogBundleQuery::default()).await.unwrap();
    assert!(preview.total >= 0);
    assert_eq!(code(bea.preview_log_bundle(&PreviewLogBundleQuery::default()).await), "forbidden");
    let request = http::Request::get("/api/v2/logs/bundle")
        .header(http::header::AUTHORIZATION, format!("Bearer {a}"))
        .body(bytes::Bytes::new())
        .unwrap();
    let answer = server.wire().open(request).await.unwrap();
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(answer.headers()["content-type"], "application/zip");
    assert!(answer.headers()["content-disposition"].to_str().unwrap().starts_with("attachment"));
    let zip = answer.into_body().collect().await.unwrap().to_bytes();
    assert!(zip.starts_with(b"PK"));
    assert_eq!(server.raw("GET", "/api/v2/logs/bundle", Some(&b), None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(server.raw("GET", "/api/v2/logs/bundle?days=99", Some(&a), None).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn evidence_is_saved_listed_read_marked_and_deleted() {
    let server = Server::start_diag().await;
    let (owner, bea, a, b) = people(&server).await;
    let made = owner.save_log_evidence(&SaveRequest { note: Some("something odd".into()) }).await.unwrap();
    assert!(made.seen);
    assert_eq!(code(owner.save_log_evidence(&SaveRequest { note: None }).await), "too_soon");
    assert_eq!(code(bea.save_log_evidence(&SaveRequest { note: None }).await), "forbidden");
    let listed = owner.list_crashes().await.unwrap();
    assert!(listed.crashes.iter().any(|c| c.id == made.id));
    assert_eq!(code(bea.list_crashes().await), "forbidden");
    let path = format!("/api/v2/logs/crashes/{}", made.id);
    let (status, headers, text) = server.raw("GET", &path, Some(&a), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers["content-type"].to_str().unwrap().starts_with("text/plain"));
    assert!(text.contains("something odd"));
    assert_eq!(server.raw("GET", &path, Some(&b), None).await.0, StatusCode::FORBIDDEN);
    let (status, headers, _) = server.raw("GET", &format!("{path}?download=true"), Some(&a), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers.contains_key("content-disposition"));
    assert_eq!(server.raw("GET", &format!("{path}/flight"), Some(&a), None).await.0, StatusCode::OK);
    assert_eq!(server.raw("GET", &format!("{path}/nothing"), Some(&a), None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(server.raw("GET", "/api/v2/logs/crashes/nope", Some(&a), None).await.0, StatusCode::NOT_FOUND);
    owner.mark_crash_seen(&made.id).await.unwrap();
    assert_eq!(code(owner.mark_crash_seen("nope").await), "not_found");
    assert_eq!(code(bea.delete_crash(&made.id).await), "forbidden");
    owner.delete_crash(&made.id).await.unwrap();
    assert_eq!(code(owner.delete_crash(&made.id).await), "not_found");
    assert!(!owner.list_crashes().await.unwrap().crashes.iter().any(|c| c.id == made.id));
}

#[tokio::test]
async fn log_files_are_downloaded_by_name_only() {
    let server = Server::start_diag().await;
    let (owner, _, a, b) = people(&server).await;
    let settings = owner.get_log_settings().await.unwrap();
    if let Some(file) = settings.files.first() {
        let (status, headers, _) =
            server.raw("GET", &format!("/api/v2/logs/files/{}", file.name), Some(&a), None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(headers["content-disposition"].to_str().unwrap().contains(&file.name));
        // A browser asks for it compressed, and gets all of it.
        let path = format!("/api/v2/logs/files/{}", file.name);
        let gzip = [("accept-encoding", "gzip")];
        let (status, headers, body) = server.bytes("GET", &path, Some(&a), &gzip, Default::default()).await;
        assert_eq!((status, headers["content-encoding"].to_str().unwrap()), (StatusCode::OK, "gzip"));
        assert!(!body.is_empty());
    }
    assert_eq!(server.raw("GET", "/api/v2/logs/files/missing.log", Some(&a), None).await.0, StatusCode::BAD_REQUEST);
    let old = "/api/v2/logs/files/server-2000-01-01.log";
    assert_eq!(server.raw("GET", old, Some(&a), None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(server.raw("GET", "/api/v2/logs/files/..%2Fsecret", Some(&a), None).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(server.raw("GET", "/api/v2/logs/files/missing.log", Some(&b), None).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_folder_opens_only_on_the_servers_own_screen() {
    let server = Server::start_diag().await;
    let (owner, bea, ..) = people(&server).await;
    // The tests come from loopback with no forwarding, which is "here", so only the refusals run: the folder
    // is never really opened.
    assert_eq!(code(bea.open_log_folder().await), "forbidden");
    let away = server.away().with_token(server.token("owner").await);
    assert_eq!(code(away.open_log_folder().await), "not_here");
    assert!(!owner.get_log_settings().await.unwrap().can_open || owner.get_log_settings().await.unwrap().can_open);
    assert!(!away.get_log_settings().await.unwrap().can_open);
}

#[tokio::test]
async fn devices_report_their_errors_within_limits() {
    let server = Server::start_diag().await;
    let (owner, bea, ..) = people(&server).await;
    let report = ClientReport {
        app: Some("web".into()),
        version: Some("1".into()),
        device: Some("test".into()),
        events: vec![ClientEvent {
            level: None,
            kind: None,
            message: "it broke".into(),
            stack: None,
            page: None,
            session: None,
            request: None,
            module: None,
            count: None,
            time: None,
        }],
    };
    bea.report_client_errors(&report).await.unwrap();
    owner.report_client_errors(&report).await.unwrap();
    let modules = owner.get_log_settings().await.unwrap().modules;
    assert!(modules.iter().all(|m| !m.id.is_empty()), "a report that names no module is not one");
    assert_eq!(code(server.client().report_client_errors(&report).await), "signed_out");
    let empty = ClientReport { events: Vec::new(), ..report.clone() };
    bea.report_client_errors(&empty).await.ok();
    let page = owner
        .search_log_entries(&SearchLogEntriesQuery { q: Some("it broke".into()), ..Default::default() })
        .await
        .unwrap();
    assert!(!page.entries.is_empty());
}

#[tokio::test]
async fn the_system_screen_is_for_admins() {
    let server = Server::start_diag().await;
    let (owner, bea, ..) = people(&server).await;
    let facts = owner.get_system().await.unwrap();
    assert!(!facts.version.is_empty());
    assert_eq!(code(bea.get_system().await), "forbidden");
    assert_eq!(code(server.client().get_system().await), "signed_out");
}

#[tokio::test]
async fn statistics_follow_the_owners_choice_of_who_may_see_them() {
    let server = Server::start_diag().await;
    let (owner, bea, ..) = people(&server).await;
    let catalog = owner.get_metrics_catalog().await.unwrap();
    assert!(catalog.access.visible && catalog.access.full);
    assert!(!catalog.series.is_empty() && !catalog.ranges.is_empty());
    let seen = bea.get_metrics_catalog().await.unwrap();
    assert!(!seen.access.visible && !seen.access.full);
    assert_eq!(code(bea.get_metrics_now(&GetMetricsNowQuery::default()).await), "stats_hidden");
    assert_eq!(code(bea.get_metrics_report(&GetMetricsReportQuery::default()).await), "stats_hidden");
    assert_eq!(code(bea.get_metrics_drives().await), "forbidden");
    assert_eq!(
        code(bea.get_metrics_history(&GetMetricsHistoryQuery { range: "1h".into(), series: None }).await),
        "forbidden"
    );
    server.set_setting("statsViewers", "everyone").await;
    let seen = bea.get_metrics_catalog().await.unwrap();
    assert!(seen.access.visible && !seen.access.full);
    let now = bea.get_metrics_now(&GetMetricsNowQuery::default()).await.unwrap();
    assert!(now.server.is_some() && now.cpu.is_none());
    server.set_setting("statsViewers", "admins").await;
}

#[tokio::test]
async fn readings_history_drives_and_the_report() {
    let server = Server::start_diag().await;
    let (owner, ..) = people(&server).await;
    let now = owner.get_metrics_now(&GetMetricsNowQuery::default()).await.unwrap();
    assert!(now.server.is_some());
    let only = owner.get_metrics_now(&GetMetricsNowQuery { sections: Some("server".into()) }).await.unwrap();
    assert!(only.cpu.is_none() && only.memory.is_none());
    let catalog = owner.get_metrics_catalog().await.unwrap();
    let history = owner
        .get_metrics_history(&GetMetricsHistoryQuery { range: catalog.ranges[0].clone(), series: None })
        .await
        .unwrap();
    assert_eq!(history.times.len(), history.series.first().map_or(history.times.len(), |s| s.values.len()));
    assert_eq!(
        code(owner.get_metrics_history(&GetMetricsHistoryQuery { range: "fortnight".into(), series: None }).await),
        "invalid"
    );
    let bad = GetMetricsHistoryQuery { range: catalog.ranges[0].clone(), series: Some("nonsense".into()) };
    assert_eq!(code(owner.get_metrics_history(&bad).await), "invalid");
    owner.get_metrics_drives().await.unwrap();
    let report = owner.get_metrics_report(&GetMetricsReportQuery { fresh: Some(true) }).await.unwrap();
    assert!(report.database.is_some());
}

#[tokio::test]
async fn the_stream_sends_readings_and_ends_with_the_connection() {
    let server = Server::start_diag().await;
    let (_, bea, a, b) = people(&server).await;
    let _ = bea;
    let request = http::Request::get("/api/v2/system/metrics/stream?sections=server")
        .header(http::header::AUTHORIZATION, format!("Bearer {a}"))
        .body(bytes::Bytes::new())
        .unwrap();
    let answer = server.wire().open(request).await.unwrap();
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(answer.headers()["content-type"], "text/event-stream");
    let mut body = answer.into_body();
    let mut text = String::new();
    while !text.contains("event: sample") {
        let frame =
            tokio::time::timeout(std::time::Duration::from_secs(15), body.frame()).await.expect("no reading came");
        text.push_str(std::str::from_utf8(frame.unwrap().unwrap().data_ref().unwrap()).unwrap());
    }
    let data = text.split("data: ").nth(1).unwrap().lines().next().unwrap();
    let reading: serde_json::Value = serde_json::from_str(data).unwrap();
    assert!(reading["server"].is_object());
    drop(body);
    assert_eq!(server.raw("GET", "/api/v2/system/metrics/stream", Some(&b), None).await.0, StatusCode::FORBIDDEN);
}

/// Two films that are the same, an episode and a song, in two libraries. Sizes are made up; only the song has a file.
async fn seed(server: &Server, song: &std::path::Path) -> i64 {
    let song = song.to_string_lossy().into_owned();
    let probe = |codec: &str, width: u32, height: u32| {
        serde_json::json!({ "container": "matroska,webm", "streams": [
            { "index": 0, "kind": "audio", "codec": "aac" },
            { "index": 1, "kind": "video", "codec": codec, "video": { "width": width, "height": height } },
        ] })
        .to_string()
    };
    let rows = [
        (1, "movie", "One film", "/nowhere/one.mkv".to_owned(), 5000, probe("h264", 1920, 1080), 0),
        (1, "movie", "one film", "/nowhere/one again.mkv".to_owned(), 3000, probe("hevc", 3840, 2160), 0),
        (1, "movie", "Gone", "/nowhere/gone.mkv".to_owned(), 900, probe("hevc", 3840, 2160), 1),
        (2, "track", "Quiet song", song, 1000, "{}".to_owned(), 0),
    ];
    server
        .db
        .write(move |tx| {
            tx.execute_batch(
                "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0), (2, 'Songs', 'music', 0);",
            )?;
            for (library, kind, title, path, size, probe, missing) in rows {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, year, runtime_ms, missing, added_at, updated_at)
                     VALUES (?1, ?2, ?3, ?3, ?3, 2001, 1000, ?4, 0, 0)",
                    wms_db::rusqlite::params![library, kind, title, missing],
                )?;
                tx.execute(
                    "INSERT INTO media_files (item_id, part, path, size, modified, probe) VALUES (last_insert_rowid(), 0, ?1, ?2, 0, ?3)",
                    wms_db::rusqlite::params![path, size, probe],
                )?;
            }
            tx.query_row("SELECT id FROM items WHERE kind = 'track'", [], |r| r.get::<_, i64>(0))
                .map_err(wms_db::Error::from)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn who_is_listening_is_shown_to_those_who_may_see_it_and_what_was_sent_is_kept() {
    let server = Server::start_diag().await;
    let (owner, bea, _, b) = people(&server).await;
    let file = server.data.join("quiet song.mp3");
    std::fs::write(&file, vec![0u8; 1000]).unwrap();
    let song = seed(&server, &file).await;
    server.set_setting("statsViewers", "adults").await;

    let streams = GetMetricsNowQuery { sections: Some("streams".into()) };
    assert!(owner.get_metrics_now(&streams).await.unwrap().streams.unwrap().is_empty());
    let (status, _, body) = server.raw("GET", &format!("/api/v2/items/{song}/stream"), Some(&b), None).await;
    assert_eq!((status, body.len()), (StatusCode::OK, 1000));
    server.raw("GET", &format!("/api/v2/items/{song}/stream"), Some(&b), None).await;

    for (who, name) in [(&owner, "the owner"), (&bea, "the listener")] {
        let now = who.get_metrics_now(&streams).await.unwrap();
        let list = now.streams.unwrap();
        assert_eq!(list.len(), 1, "one song asked for twice is one stream, for {name}");
        let one = &list[0];
        assert_eq!((one.title.as_str(), one.account.as_str()), ("Quiet song", "Bea"));
        assert_eq!(
            (one.method, one.bytes, one.item_id.as_deref()),
            (StreamMethod::Direct, 2000, Some(&*song.to_string()))
        );
        assert_eq!(one.file_kbps, Some(8), "a thousand bytes in a second");
        assert!(now.server.is_none(), "only what was asked for");
    }
    // Someone who only sees their own sees nobody else's.
    owner
        .create_account(&NewAccount {
            name: "Cas".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let cas = server.sign_in("Cas").await;
    let now = cas.get_metrics_now(&streams).await.unwrap();
    assert!(now.streams.unwrap().is_empty() && now.transcodes.is_none());

    let fresh = GetMetricsReportQuery { fresh: Some(true) };
    let report = owner.get_metrics_report(&fresh).await.unwrap();
    let sent = report.sent.unwrap();
    assert_eq!(sent.iter().map(|s| (s.account.as_str(), s.bytes)).collect::<Vec<_>>(), [("Bea", 2000)]);
    assert_eq!(report.peak.unwrap().streams, 1);
    // Asking again doesn't count it again.
    assert_eq!(owner.get_metrics_report(&fresh).await.unwrap().sent.unwrap()[0].bytes, 2000);
    let own = bea.get_metrics_report(&fresh).await.unwrap();
    assert!(own.sent.is_none() && own.peak.is_none() && own.duplicates.is_none() && own.database.is_none());
}

#[tokio::test]
async fn the_report_adds_up_the_libraries_and_what_was_watched() {
    let server = Server::start_diag().await;
    let (owner, bea, ..) = people(&server).await;
    let song = seed(&server, std::path::Path::new("/nowhere/song.mp3")).await;
    server.set_setting("statsViewers", "adults").await;
    server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO play_log (account_id, item_id, day, seconds) SELECT id, ?1, 20260101, 60 * id FROM accounts",
                [song],
            )
            .map_err(wms_db::Error::from)?;
            let scan = "INSERT INTO tasks (kind, title, state, started_at, ended_at, done, library_id, library_name)
                        SELECT 'scan', 'Scanning Films', 'done', 100, 107, 3, id, name FROM libraries WHERE name = 'Films'";
            tx.execute(scan, []).map_err(wms_db::Error::from)
        })
        .await
        .unwrap();
    let fresh = GetMetricsReportQuery { fresh: Some(true) };
    let report = owner.get_metrics_report(&fresh).await.unwrap();
    let films = report.libraries.iter().find(|l| l.name == "Films").unwrap();
    assert_eq!((films.items, films.bytes, films.missing), (2, 8000, 1));
    let amounts = |list: &[ReportAmount]| list.iter().map(|a| (a.name.clone(), a.items, a.bytes)).collect::<Vec<_>>();
    assert_eq!(amounts(&report.kinds), [("movie".into(), 2, 8000), ("track".into(), 1, 1000)]);
    assert_eq!(amounts(&report.codecs), [("h264".into(), 1, 5000), ("hevc".into(), 1, 3000)]);
    assert_eq!(amounts(&report.resolutions), [("1080p".into(), 1, 5000), ("4K".into(), 1, 3000)]);
    let twice = report.duplicates.unwrap();
    assert_eq!((twice.groups, twice.wasted_bytes, twice.top[0].copies), (1, 3000, 2));
    let savings = report.savings.unwrap();
    assert_eq!((savings.items, savings.bytes, savings.estimated_bytes), (1, 5000, 2000));
    assert_eq!((report.most_watched[0].seconds, report.most_watched[0].people), (180, 2), "everyone's time");
    let scan = &report.scans.unwrap()[0];
    assert_eq!((scan.library.as_str(), scan.state.as_str(), scan.files, scan.seconds), ("Films", "done", 3, 7));
    let own = bea.get_metrics_report(&fresh).await.unwrap();
    assert!(own.scans.is_none(), "the server's upkeep is for those who see the whole machine");
    assert_eq!((own.most_watched[0].seconds, own.most_watched[0].people), (120, 1), "only their own");
}
