// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The connection to a transcode manager through the typed client: its settings, a look at it and sending it files
//! (RT2-032 to RT2-035). The transcode manager is a separate product with no free copy to run here, so it is answered by
//! a fake at the transport, which records what the server sent.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::{Arc, Mutex};

use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::{Error, types::*};
use wms_play::convert::manager::{BoxFuture, HttpRequest, HttpResponse, Transport};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

#[derive(Default)]
struct Fake {
    seen: Mutex<Vec<HttpRequest>>,
}

impl Transport for Fake {
    fn send(&self, req: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, ()>> {
        let body = match req.url.rsplit('/').next().unwrap_or("") {
            "status" => r#"{"status":"good","version":"2.30"}"#,
            "get-nodes" => {
                r#"{"n1":{"nodeName":"Basement","workers":{"w1":{"file":"/m/a.mkv","percentage":40,"mode":"transcode"}}}}"#
            }
            "cruddb" => r#"[{"_id":"L1","name":"Films","folder":"/m/films"}]"#,
            _ => "{}",
        };
        self.seen.lock().unwrap().push(req);
        Box::pin(async move { Ok(HttpResponse { status: 200, body: body.as_bytes().to_vec() }) })
    }
}

fn save(url: &str, key: Option<&str>) -> TranscodeManagerSave {
    TranscodeManagerSave {
        enabled: true,
        url: url.into(),
        mappings: vec![TranscodeManagerMapping {
            library_id: "1".into(),
            manager_id: "L1".into(),
            from: "/data/films".into(),
            to: "/m/films".into(),
        }],
        api_key: key.map(IntoSecret::into_secret),
        clear_key: None,
    }
}

#[tokio::test]
async fn the_key_is_kept_apart_never_sent_back_and_stays_with_its_address() {
    let fake = Arc::new(Fake::default());
    let server = Server::start_managing(fake.clone()).await;
    let owner = server.owner().await;

    // Nothing is set up yet.
    let empty = owner.get_transcode_manager().await.unwrap();
    assert!(!empty.enabled && !empty.key_set && empty.url.is_empty());

    // A key can't be given without the password having been confirmed.
    assert_eq!(code(owner.set_transcode_manager(&save("manager.lan:8266", Some("s3cret"))).await), "confirm_needed");
    owner.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    let saved = owner.set_transcode_manager(&save("manager.lan:8266/", Some("s3cret"))).await.unwrap();
    assert!(saved.key_set && saved.url == "http://manager.lan:8266");
    let read = owner.get_transcode_manager().await.unwrap();
    assert_eq!(read, saved);
    assert!(!serde_json::to_string(&read).unwrap().contains("s3cret"), "the key is never given back");

    // Saving again with no key keeps it; the same address, so it stays.
    assert!(owner.set_transcode_manager(&save("http://manager.lan:8266", None)).await.unwrap().key_set);
    // Another address with no key forgets it, so it can't be sent somewhere it was not given for.
    assert!(!owner.set_transcode_manager(&save("http://elsewhere.lan:8266", None)).await.unwrap().key_set);

    // A bad address is refused, and a plain look uses the saved address with the saved key.
    assert!(owner.set_transcode_manager(&save("ftp://manager.lan", None)).await.is_err());
    owner.set_transcode_manager(&save("http://manager.lan:8266", Some("s3cret"))).await.unwrap();
    let look = owner.test_transcode_manager(&TranscodeManagerTest { url: None, api_key: None }).await.unwrap();
    assert!(look.ok && look.version.as_deref() == Some("2.30"));
    assert_eq!(look.nodes[0].name, "Basement");
    assert_eq!(look.nodes[0].workers[0].file, "/m/a.mkv");
    assert_eq!(look.libraries[0].id, "L1");
    assert!(fake.seen.lock().unwrap().iter().all(|r| r.headers.contains(&("x-api-key".into(), "s3cret".into()))));

    // Looking somewhere else never carries the saved key there.
    fake.seen.lock().unwrap().clear();
    let other = TranscodeManagerTest { url: Some("http://other.lan:8266".into()), api_key: None };
    assert!(owner.test_transcode_manager(&other).await.unwrap().ok);
    let seen = fake.seen.lock().unwrap();
    assert!(!seen.is_empty() && seen.iter().all(|r| r.url.starts_with("http://other.lan:8266/")));
    assert!(seen.iter().all(|r| r.headers.iter().all(|(k, _)| k != "x-api-key")));
}

#[tokio::test]
async fn files_are_sent_in_the_managers_terms_and_only_an_administrator_may() {
    let fake = Arc::new(Fake::default());
    let server = Server::start_managing(fake.clone()).await;
    let owner = server.owner().await;
    let folder = server.data.join("films");
    std::fs::create_dir_all(&folder).unwrap();
    let from = folder.to_string_lossy().into_owned();
    let (path, disc) = (format!("{from}/Lantern (2011).mkv"), format!("{from}/Kite (2012).iso"));
    let p = (from.clone(), path.clone(), disc.clone());
    let ids: Vec<i64> = server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [p.0])?;
            let mut ids = Vec::new();
            for (n, file) in [p.1, p.2].into_iter().enumerate() {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, added_at, updated_at) VALUES (1, 'movie', ?1, ?1, ?1, 1, 1)",
                    [format!("k{n}")],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1, 0)",
                    wms_db::rusqlite::params![id, file],
                )?;
                ids.push(id);
            }
            Ok::<_, wms_library::Error>(ids)
        })
        .await
        .unwrap();
    let send = |items: Vec<i64>| TranscodeManagerSend { library_id: "1".into(), items };

    // Not connected yet: refused with a reason.
    assert_eq!(code(owner.send_to_transcode_manager(&send(ids.clone())).await), "transcode_manager");

    let mut body = save("http://manager.lan:8266", None);
    body.mappings[0].from = from;
    owner.set_transcode_manager(&body).await.unwrap();
    let sent = owner.send_to_transcode_manager(&send(ids.clone())).await.unwrap();
    assert!(sent.message.contains("Sent 1 files") && sent.message.contains("1 couldn't"), "{}", sent.message);
    {
        let seen = fake.seen.lock().unwrap();
        let said: serde_json::Value = serde_json::from_slice(seen.last().unwrap().body.as_ref().unwrap()).unwrap();
        assert_eq!(said["data"]["scanConfig"]["arrayOrPath"][0], "/m/films/Lantern (2011).mkv");
        assert_eq!(said["data"]["scanConfig"]["dbID"], "L1");
    }

    // Nothing chosen asks it to look through the library's first folder.
    let all = owner.send_to_transcode_manager(&send(vec![])).await.unwrap();
    assert!(all.message.contains("look through"), "{}", all.message);

    // Someone not signed in gets nothing.
    let anyone = server.client();
    assert!(anyone.get_transcode_manager().await.is_err());
    assert!(anyone.send_to_transcode_manager(&send(ids)).await.is_err());
}

const WEB: &str =
    r#"{"platform":"web","formFactor":"web","width":1280,"height":800,"scalePercent":100,"locale":"en-GB"}"#;

async fn films(server: &Server) {
    server
        .db
        .write(|tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, '/data/films')", [])?;
            tx.execute(
                "INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at) VALUES (7, 1, 'movie', 'k', 'Paper Lantern', 'paper lantern', 1, 1)",
                [],
            )?;
            tx.execute(
                "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (7, 0, '/data/films/Paper Lantern (2011).mkv', 1, 0)",
                [],
            )?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn the_settings_page_is_for_administrators_and_its_rows_keep_the_key_secret() {
    use serde_json::json;
    use wms_library_screens::LibrarySources;
    use wms_screens::{Ask, Source, SourceRequest};

    let fake = Arc::new(Fake::default());
    let server = Server::start_managing(fake.clone()).await;
    let owner = server.owner().await;
    films(&server).await;
    owner.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    owner.set_transcode_manager(&save("manager.lan:8266", Some("s3cret"))).await.unwrap();

    let ask = |viewer| Ask {
        viewer,
        platform: "web".into(),
        form_factor: "web".into(),
        width: 1280,
        height: 800,
        scale_percent: 100,
        locale: "en-GB".into(),
        capabilities: Vec::new(),
        native_views: Vec::new(),
        params: Default::default(),
        away: None,
        reached: None,
        server: wms_screens::ServerCan::default(),
        clock: wms_screens::PersonClock::default(),
        kept: wms_screens::Kept::default(),
    };
    let request = |kind: &str, limit: usize| SourceRequest {
        source: json!({"type": kind, "library": "1"}).as_object().unwrap().clone(),
        filter: Default::default(),
        offset: 0,
        limit,
    };
    let secret = server.token("owner").await;
    let viewer = server.core.viewer(secret.expose()).await.unwrap().unwrap();
    let library = wms_library::Library::start(server.db.clone(), server.core.clone()).await.unwrap();
    let sources = LibrarySources::new(library, server.core.clone());

    // The form's rows: the address, and a key that is stored but never in a row.
    let rows = sources.items(&ask(viewer.clone()), request("transcodeManagerSettings", 60)).await.unwrap().items;
    let text = format!("{rows:?}");
    assert!(!text.contains("s3cret"), "the key is never in a row");
    let url = rows.iter().find(|r| r.id == "url").and_then(|r| r.control.as_ref()).unwrap();
    assert_eq!(url.value, Some(json!("http://manager.lan:8266")));
    let key = rows.iter().find(|r| r.id == "apiKey").and_then(|r| r.control.as_ref()).unwrap();
    assert!(key.kind == "secret" && key.has_value && key.value.is_none());
    assert!(rows.iter().any(|r| r.id == "from-1"), "a library's folders are rows too");

    // Test and send are offered once it is set up.
    let buttons = sources.items(&ask(viewer.clone()), request("transcodeManagerActions", 60)).await.unwrap().items;
    let ops: Vec<&str> = buttons.iter().filter_map(|b| b.action.as_ref()).map(|a| a.op.as_str()).collect();
    assert_eq!(ops, ["library.transcodeManager.test", "library.transcodeManager.send"]);

    // Where titles are listed, an administrator is offered to send each one.
    let found = sources.items(&ask(viewer.clone()), request("recentlyAdded", 20)).await.unwrap();
    let action = found.items[0].actions.iter().find(|a| a.id == "sendToTranscodeManager").expect("offered");
    assert_eq!(action.action.as_ref().unwrap().op, "library.transcodeManager.send");

    // The page is an administrator's: a child has none, and is offered nothing.
    owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let kid_token = server.token("Little").await;
    let kid_auth = format!("Bearer {}", kid_token.expose());
    let (status, _, _) =
        server.json("/api/v2/screens/transcode-manager", &[("authorization", kid_auth.as_str())], WEB).await;
    assert_eq!(status, http::StatusCode::NOT_FOUND);
    let kid_viewer = server.core.viewer(kid_token.expose()).await.unwrap().unwrap();
    assert!(
        sources
            .items(&ask(kid_viewer.clone()), request("recentlyAdded", 20))
            .await
            .unwrap()
            .items
            .iter()
            .all(|i| i.actions.is_empty())
    );
    // What isn't theirs is the same as nothing: no rows, and no word that there are any.
    for kind in ["transcodeManagerSettings", "transcodeManagerActions"] {
        let rows = sources.items(&ask(kid_viewer.clone()), request(kind, 60)).await.unwrap();
        assert!(rows.items.is_empty() && rows.total == 0, "{kind}: {rows:?}");
    }
}
