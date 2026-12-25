// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module's views, as an app and a view's frame use them: the list, signed addresses, what a person keeps and sets.

#![allow(clippy::unwrap_used)]

mod support;

use std::{io::Write, path::Path};

use bytes::Bytes;
use http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Map, Value, json};
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{BASE_PATH, Client, Error, Secret, types::*};

const PAGE: &str = "<!doctype html><script type=module src=./app.js></script>";

/// Not a test: the module's process. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    use axum::routing::get;
    if std::env::var(witty_api::wire::env::PROCESS).is_err() {
        return;
    }
    let clip = async |cx: witty::Cx, uri: http::Uri| -> Result<_, witty_api::Problem> {
        let name = cx.person().map(|p| p.name.clone()).unwrap_or_default();
        // A module that would have a page of its own run as the server's.
        let headers = [("content-security-policy", "script-src 'self'"), ("clear-site-data", "\"cookies\"")];
        Ok((headers, format!("{name} {}", uri.path_and_query().map_or("", |p| p.as_str()))))
    };
    let wipe = async |cx: witty::Cx| -> Result<String, witty_api::Problem> {
        Ok(format!("{} {} {}", cx.confirmed(), cx.away(), cx.sign_in().is_some()))
    };
    let routes = axum::Router::new().route("/clips/{id}", get(clip)).route("/wipe", get(wipe));
    let m = witty::Module::new().routes(routes).socket("live", |cx: witty::Cx, mut s: witty::Socket| async move {
        let room = s.path("id").unwrap_or_default().to_owned();
        while let Some(m) = s.recv().await {
            if let witty::Message::Text(t) = m {
                if t == "how" {
                    let at = cx.reached().map(|r| format!("{}:{}", r.host, r.port)).unwrap_or_default();
                    s.send(witty::Message::Text(format!("{} {at}", cx.away()))).await?;
                    continue;
                }
                s.send(witty::Message::Text(format!("{room}: {t}"))).await?;
            }
        }
        Ok(())
    });
    let _ = m.run().await;
}

fn module(id: &str, more: Value) -> Vec<(String, Vec<u8>)> {
    let op = |id: &str, auth: &str, more: &str| {
        let path = r#""parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"}}],"#;
        let path = if ["admin", "wipe"].contains(&id) { "" } else { path };
        format!(r#"{{"operationId":"{id}","x-witty-auth":"{auth}",{more}{path}"responses":{{"200":{{}}}}}}"#)
    };
    let routes = format!(
        r#"{{"openapi":"3.1.0","info":{{"title":"T","version":"1"}},"paths":{{"/clips/{{id}}":{{"get":{}}},"/rooms/{{id}}/live":{{"get":{}}},"/admin":{{"get":{}}},"/wipe":{{"get":{}}}}}}}"#,
        op("clip", "user", ""),
        op("live", "user", r#""x-witty-socket":true,"#),
        op("admin", "admin", ""),
        op("wipe", "user", r#""x-witty-confirm":true,"#),
    );
    let settings = json!({"type": "object", "additionalProperties": false, "properties": {
        "folder": {"type": "string", "default": "/x"},
        "maps": {"type": "string", "format": "uri", "default": ""},
        "key": {"type": "string", "x-witty-secret": true},
        "speed": {"type": "number", "default": 1, "maximum": 4, "x-witty-scope": "person", "x-witty-page": "play"},
    }});
    let mut manifest = json!({"id": id, "name": "Echo", "version": "1.0.0", "publisher": "someone", "license": "MIT",
        "status": "stable", "summary": "Says hello.", "api": "7", "server": ">=0.10.0-alpha", "routes": "api.json",
        "settings": "settings.json",
        "settingsPages": [{"id": "main", "title": "Echo"}, {"id": "play", "title": "Playing"}],
        "processes": {"main": {"limits": {"memory": "100MB", "cpu": 1}}}, "permissions": [],
        "views": {"player": {"root": "web", "title": "Player", "fallback": false, "features": ["fullscreen"],
            "images": ["https://tiles.example.org"], "imageSettings": ["maps"]}},
        "extends": {"players": [{"mediaKinds": ["clip"], "view": "player"}]}});
    manifest.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let program = format!("bin/{}/main{}", wms_modules::platform(), if cfg!(windows) { ".exe" } else { "" });
    vec![
        ("api.json".into(), routes.into_bytes()),
        (program, b"started from the test's own program".to_vec()),
        ("settings.json".into(), settings.to_string().into_bytes()),
        ("web/app.js".into(), b"export {}".to_vec()),
        ("web/index.html".into(), PAGE.into()),
        ("witty.json".into(), manifest.to_string().into_bytes()),
    ]
}

fn pack(to: &Path, files: &[(String, Vec<u8>)]) {
    let list: String = files.iter().map(|(n, b)| format!("{}  {n}\n", wms_update::verify::sha256_hex(b))).collect();
    let mut z = zip::ZipWriter::new(std::fs::File::create(to).unwrap());
    let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
    for (name, bytes) in files.iter().chain([&("META-INF/DIGESTS".to_owned(), list.into_bytes())]) {
        z.start_file(name.as_str(), options).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap();
    let key = to.with_extension("key");
    // A newer version has to come from the same publisher.
    if !key.exists() {
        std::fs::write(&key, witty_engine::pack::keygen().0).unwrap();
    }
    witty_engine::pack::sign(to, &key).unwrap();
}

/// A server with the module on, its owner, and a person who isn't an administrator.
async fn start() -> (Server, Client<Wire>, Client<Wire>) {
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let server = Server::start_modules([&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec()).await;
    let owner = server.sign_in("owner").await;
    let file = server.data.join("echo.wmod");
    pack(&file, &module("echo", json!({})));
    let by = wms_modules::Actor::default();
    server.modules.install_trusted(&file, &by).await.unwrap();
    owner.set_module("echo", &ModuleChange { enabled: true, version: "1.0.0".into(), grants: vec![] }).await.unwrap();
    let ada =
        NewAccount { name: "ada".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&ada).await.unwrap();
    let ada = server.sign_in("ada").await;
    (server, owner, ada)
}

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result.unwrap_err() {
        Error::Problem(problem) => problem.code,
        other => panic!("not a problem: {other:?}"),
    }
}

fn ask(kind: ViewSignKind, path: Option<&str>) -> ViewSignRequest {
    ViewSignRequest { kind, path: path.map(Into::into), item: None, picture: None, width: None }
}

async fn sign(c: &Client<Wire>, kind: ViewSignKind, path: Option<&str>) -> Result<String, Error> {
    let made = c.sign_view_address("echo", "player", &ask(kind, path)).await?;
    Ok(made.url.expose().to_owned())
}

/// What a frame, which has no session, gets at an address.
async fn get(server: &Server, url: &str) -> (StatusCode, http::HeaderMap, String) {
    let host = server.address.to_string();
    let request = Request::get(url).header(header::ORIGIN, "null").header(header::HOST, host);
    let answer = server.wire().open(request.body(Bytes::new()).unwrap()).await.unwrap();
    let (parts, body) = answer.into_parts();
    let body = body.collect().await.unwrap().to_bytes();
    (parts.status, parts.headers, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_is_listed_and_its_files_load_without_a_session() {
    let (server, owner, ada) = start().await;
    let ids = |l: &ViewList| l.modules[0].operations.iter().map(|o| o.id.clone()).collect::<Vec<_>>();
    let all = ada.list_views().await.unwrap();
    let m = &all.modules[0];
    assert_eq!((m.module.as_str(), m.api.as_str(), m.views[0].name.as_str()), ("echo", "7", "player"));
    assert_eq!((m.views[0].fallback.as_deref(), &m.views[0].features[..]), (None, &[ViewFeature::Fullscreen][..]));
    assert_eq!(m.players[0].media_kinds, ["clip"]);
    assert_eq!(m.can, ["people"], "there is more than one person, and nothing else is promised");
    assert!(!ids(&all).contains(&"admin".to_owned()), "an administrator's route isn't for everyone");
    assert!(ids(&owner.list_views().await.unwrap()).contains(&"admin".to_owned()));
    assert!(m.operations.iter().any(|o| o.id == "live" && o.socket));

    let url = sign(&ada, ViewSignKind::Files, None).await.unwrap();
    assert!(url.starts_with(&format!("{BASE_PATH}/modules/echo/views/player/")) && url.ends_with('/'), "{url}");
    let (status, headers, body) = get(&server, &url).await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, PAGE));
    let rules = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    assert!(rules.starts_with("sandbox allow-scripts; default-src 'none'"), "{rules}");
    assert!(rules.contains(&format!("script-src http://{}{url} ", server.address)), "{rules}");
    assert!(rules.contains("https://tiles.example.org"), "{rules}");

    // An administrator says where else pictures come from: only from the internet, and at once.
    let everyone = SaveModuleSettingsQuery { scope: ModuleSettingsScope::Server };
    let maps = |to: &str| ModuleSettingsChange { values: Map::from_iter([("maps".to_owned(), json!(to))]) };
    let refused =
        ["http://maps.example.net/x", "https://127.0.0.1/x", "https://localhost/x", "https://a@maps.example.net/"];
    for bad in refused {
        assert_eq!(code(owner.save_module_settings("echo", &everyone, &maps(bad)).await), "WM4057", "{bad}");
    }
    owner.save_module_settings("echo", &everyone, &maps("https://maps.example.net/a/b.png")).await.unwrap();
    let (_, headers, _) = get(&server, &url).await;
    let rules = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    assert!(rules.contains("https://tiles.example.org https://maps.example.net;"), "{rules}");

    let (status, headers, _) = get(&server, &format!("{url}app.js")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "text/javascript");
    assert_eq!(headers[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*", "its scripts load in a frame of another origin");

    // Nothing else of the package, and nothing with another signature or for another use.
    for out in ["../witty.json", "%2e%2e/witty.json", "..%2fwitty.json", "nope.js"] {
        assert_eq!(get(&server, &format!("{url}{out}")).await.0, StatusCode::NOT_FOUND, "{out}");
    }
    let broken = format!("{}x/", url.trim_end_matches('/'));
    assert_eq!(get(&server, &broken).await.0, StatusCode::FORBIDDEN);
    let media = sign(&ada, ViewSignKind::Media, Some("/clips/1")).await.unwrap();
    let ticket = media.rsplit_once("signed=").unwrap().1;
    let other = format!("{BASE_PATH}/modules/echo/views/player/{ticket}/");
    assert_eq!(get(&server, &other).await.0, StatusCode::FORBIDDEN);

    // It ends with the sign-in, and with the module.
    let kept = sign(&owner, ViewSignKind::Files, None).await.unwrap();
    let mine = ada.list_sessions().await.unwrap().sessions.into_iter().find(|s| s.current).unwrap();
    ada.delete_session(&mine.id).await.unwrap();
    assert_eq!(get(&server, &url).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(get(&server, &kept).await.0, StatusCode::OK);
    owner.set_module("echo", &ModuleChange { enabled: false, version: "1.0.0".into(), grants: vec![] }).await.unwrap();
    assert_eq!(get(&server, &kept).await.0, StatusCode::NOT_FOUND);
    assert!(owner.list_views().await.unwrap().modules.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_that_was_open_before_an_update_loads_the_version_in_use() {
    let (server, _owner, ada) = start().await;
    let url = sign(&ada, ViewSignKind::Files, None).await.unwrap();
    assert_eq!(get(&server, &format!("{url}app.js")).await.2, "export {}");

    let mut files = module("echo", json!({"version": "1.0.1"}));
    files.iter_mut().find(|(n, _)| n == "web/app.js").unwrap().1 = b"export const newer = 1".to_vec();
    let file = server.data.join("echo.wmod");
    pack(&file, &files);
    server.modules.install_trusted(&file, &wms_modules::Actor::default()).await.unwrap();
    let (status, _, body) = get(&server, &format!("{url}app.js")).await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "export const newer = 1"), "the address it has still works");
}

#[tokio::test(flavor = "multi_thread")]
async fn signed_media_and_sockets_reach_the_module_as_the_person() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let (server, owner, ada) = start().await;
    let url = sign(&ada, ViewSignKind::Media, Some("/clips/a%20b?t=30")).await.unwrap();
    let only_data = |headers: &http::HeaderMap| {
        let rules = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        assert!(rules.contains("default-src 'none'") && rules.contains("sandbox") && !rules.contains("script-src"));
        assert!(!headers.contains_key("clear-site-data"));
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    };
    let (status, headers, body) = get(&server, &url).await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "ada /clips/a%20b?t=30"));
    only_data(&headers);
    // Asked for with the person's own sign-in it is the same.
    let token = server.token("ada").await;
    let (status, headers, _) = server.raw("GET", "/api/v2/modules/echo/clips/1", Some(token.expose()), None).await;
    assert_eq!(status, StatusCode::OK);
    only_data(&headers);
    // For that route only, as it was written.
    assert_eq!(get(&server, &url.replace("t=30", "t=31")).await.0, StatusCode::FORBIDDEN);
    assert_eq!(get(&server, &url.replace("a%20b", "c")).await.0, StatusCode::FORBIDDEN);

    let live = Some("/rooms/4/live");
    assert_eq!(code(sign(&ada, ViewSignKind::Media, live).await), "WM3002", "a socket isn't media");
    assert_eq!(code(sign(&ada, ViewSignKind::Socket, Some("/clips/1")).await), "WM3002");
    assert_eq!(code(sign(&ada, ViewSignKind::Media, Some("/admin")).await), "WM2007");
    assert_eq!(code(sign(&ada, ViewSignKind::Media, Some("//evil.example/")).await), "WM3002");
    assert_eq!(code(sign(&ada, ViewSignKind::Media, None).await), "invalid");
    sign(&owner, ViewSignKind::Media, Some("/admin")).await.unwrap();

    let url = format!("ws://{}{}", server.address, sign(&ada, ViewSignKind::Socket, live).await.unwrap());
    // As a view's frame opens it: from no origin, on the home network all the same.
    let mut request = tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(&url).unwrap();
    request.headers_mut().insert(header::ORIGIN, http::HeaderValue::from_static("null"));
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    for (said, answer) in [("hi", "4: hi".to_owned()), ("how", format!("false {}", server.address))] {
        socket.send(Message::text(said)).await.unwrap();
        let heard = loop {
            match socket.next().await.unwrap().unwrap() {
                Message::Text(t) => break t.to_string(),
                _ => continue,
            }
        };
        assert_eq!(heard, answer);
    }
    let again = tokio_tungstenite::connect_async(&url).await.unwrap_err();
    assert!(again.to_string().contains("403"), "a socket's address works once: {again}");
    // It closes when the person signs out.
    let mine = ada.list_sessions().await.unwrap().sessions.into_iter().find(|s| s.current).unwrap();
    ada.delete_session(&mine.id).await.unwrap();
    let closed = async { while let Some(Ok(_)) = socket.next().await {} };
    tokio::time::timeout(std::time::Duration::from_secs(10), closed).await.expect("the socket stayed open");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_route_that_asks_for_the_password_hears_only_that_it_was_right() {
    let (server, _owner, _ada) = start().await;
    // As an app calls a module's route: with its session, and the password beside it.
    let ada = server.token("ada").await;
    let call = async |password: Option<&str>, away: bool| {
        let url = format!("{BASE_PATH}/modules/echo/wipe");
        let mut r = Request::get(url).header(header::AUTHORIZATION, format!("Bearer {}", ada.expose()));
        // What an app says of itself is not believed.
        r = r.header("x-witty-confirm", "true").header("witty-confirmed", "true");
        if let Some(p) = password {
            r = r.header("x-wms-confirm-password", p);
        }
        if away {
            r = support::AWAY.into_iter().fold(r, |r, (name, value)| r.header(name, value));
        }
        let (parts, body) = server.wire().open(r.body(Bytes::new()).unwrap()).await.unwrap().into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        (parts.status, String::from_utf8_lossy(&body).into_owned())
    };
    let (status, said) = call(None, false).await;
    assert!(status == StatusCode::FORBIDDEN && said.contains("WM4062"), "{status} {said}");
    assert_eq!(call(Some(PASSWORD), false).await, (StatusCode::OK, "true false true".into()));
    assert_eq!(call(Some(PASSWORD), true).await, (StatusCode::OK, "true true true".into()), "from somewhere else");
    let (status, said) = call(Some("not the password"), false).await;
    assert!(status == StatusCode::FORBIDDEN && said.contains("WM2011"), "{status} {said}");
    assert!(call(None, false).await.1.contains("WM4062"), "it was for that request alone");
    // An address signed for it would run it without a password.
    let signed = sign(&server.client().with_token(ada), ViewSignKind::Media, Some("/wipe")).await;
    assert_eq!(code(signed), "WM4062");
}

/// Calls the route that asks for the password, with one and perhaps a code. Answers the status and what was said.
async fn wipe(server: &Server, token: &Secret, password: &str, code: Option<&str>, away: bool) -> (StatusCode, String) {
    let mut r = Request::get(format!("{BASE_PATH}/modules/echo/wipe"))
        .header(header::AUTHORIZATION, format!("Bearer {}", token.expose()))
        .header("x-wms-confirm-password", password);
    if let Some(code) = code {
        r = r.header("x-wms-confirm-code", code);
    }
    if away {
        r = support::AWAY.into_iter().fold(r, |r, (name, value)| r.header(name, value));
    }
    let (parts, body) = server.wire().open(r.body(Bytes::new()).unwrap()).await.unwrap().into_parts();
    let body = body.collect().await.unwrap().to_bytes();
    (parts.status, String::from_utf8_lossy(&body).into_owned())
}

/// How long an answer says to wait. Fails when it isn't one that does.
fn told_to_wait((status, said): (StatusCode, String)) -> std::time::Duration {
    let said: Value = serde_json::from_str(&said).unwrap();
    assert_eq!((status, &said["code"]), (StatusCode::TOO_MANY_REQUESTS, &json!("WM2013")), "{said}");
    std::time::Duration::from_secs(said["retryAfter"].as_u64().unwrap() + 1)
}

fn was_wrong((status, said): (StatusCode, String)) {
    assert!(status == StatusCode::FORBIDDEN && said.contains("WM2011"), "{status} {said}");
}

async fn sign_in_as_ada(server: &Server, password: &str) -> Result<SignedIn, Error> {
    let password = Some(password.into_secret());
    let with = Credentials { name: "ada".into(), password, code: None, device: "test".into() };
    server.client().create_session(&with).await
}

const WRONG: &str = "not the password";

#[tokio::test(flavor = "multi_thread")]
async fn wrong_confirmations_make_only_that_account_wait_and_never_a_sign_in() {
    let (server, _owner, _ada) = start().await;
    let (ada, owner) = (server.token("ada").await, server.token("owner").await);
    // They add up for the account, wherever they come from.
    for n in 0..5 {
        was_wrong(wipe(&server, &ada, WRONG, None, n % 2 == 1).await);
    }
    // Now the right one has to wait too, and the module isn't called. Two more wrong ones make the wait longer.
    for _ in 0..2 {
        tokio::time::sleep(told_to_wait(wipe(&server, &ada, PASSWORD, None, false).await)).await;
        was_wrong(wipe(&server, &ada, WRONG, None, false).await);
    }
    // Another account at the same address doesn't wait, and signing in to this one is as free as before.
    assert_eq!(wipe(&server, &owner, PASSWORD, None, false).await.0, StatusCode::OK);
    sign_in_as_ada(&server, PASSWORD).await.unwrap();
    // Having signed in doesn't end the wait, for that session or another.
    let wait = told_to_wait(wipe(&server, &ada, PASSWORD, None, false).await);
    tokio::time::sleep(wait).await;
    assert_eq!(wipe(&server, &ada, PASSWORD, None, false).await, (StatusCode::OK, "true false true".into()));
    // The right one ended the count: there are as many free tries as at first.
    for _ in 0..4 {
        was_wrong(wipe(&server, &ada, WRONG, None, false).await);
    }
    assert_eq!(wipe(&server, &ada, PASSWORD, None, false).await.0, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_sign_ins_never_keep_someone_from_confirming_and_confirming_does_not_forget_them() {
    let (server, _owner, _ada) = start().await;
    let ada = server.token("ada").await;
    for _ in 0..5 {
        assert_ne!(code(sign_in_as_ada(&server, WRONG).await), "too_many_tries");
    }
    // Two more, so that the wait is long enough for what follows.
    for wait in [2, 3] {
        tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
        assert_ne!(code(sign_in_as_ada(&server, WRONG).await), "too_many_tries");
    }
    assert_eq!(wipe(&server, &ada, PASSWORD, None, false).await.0, StatusCode::OK);
    assert_eq!(code(sign_in_as_ada(&server, PASSWORD).await), "too_many_tries");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_right_password_with_a_wrong_code_still_counts_as_a_wrong_confirmation() {
    let (server, _owner, _ada) = start().await;
    let token = server.token("ada").await;
    let ada = server.client().with_token(server.token("ada").await);
    ada.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    let setup = ada.start_two_factor().await.unwrap();
    let now = TwoFactorCode { code: wms_core::current_code(&setup.secret) };
    let recovery = ada.turn_on_two_factor(&now).await.unwrap().codes;
    // Turning it on signed the other devices out.
    assert_eq!(wipe(&server, &token, PASSWORD, None, false).await.0, StatusCode::UNAUTHORIZED);
    let with = Credentials {
        name: "ada".into(),
        password: Some(PASSWORD.into_secret()),
        code: Some(recovery[0].clone()),
        device: "test".into(),
    };
    let token = server.client().create_session(&with).await.unwrap().token;
    // Without a code nothing was tried, so nothing is counted.
    for _ in 0..6 {
        let (status, said) = wipe(&server, &token, PASSWORD, None, false).await;
        assert!(status == StatusCode::FORBIDDEN && said.contains("WM4062"), "{status} {said}");
    }
    for _ in 0..5 {
        was_wrong(wipe(&server, &token, PASSWORD, Some("not a code"), false).await);
    }
    let wait = told_to_wait(wipe(&server, &token, PASSWORD, Some(&recovery[1]), false).await);
    tokio::time::sleep(wait).await;
    // The code wasn't looked at while it waited, so it still works.
    assert_eq!(wipe(&server, &token, PASSWORD, Some(&recovery[1]), false).await.0, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn each_person_keeps_their_own_values() {
    let (_server, owner, ada) = start().await;
    let value = |json: &str| StorageValue { json: json.into() };
    ada.put_module_storage("echo", "place", &value(r#"{"page": 4}"#)).await.unwrap();
    assert_eq!(ada.get_module_storage("echo", "place").await.unwrap().json, r#"{"page":4}"#);
    assert_eq!(code(owner.get_module_storage("echo", "place").await), "WM4001", "it isn't the owner's");
    assert_eq!(code(ada.put_module_storage("echo", "place", &value("{nope")).await), "WM3002");
    assert_eq!(code(ada.put_module_storage("nope", "place", &value("1")).await), "WM5004");

    // 1 MiB for each person: 16 of these fit, and one more changes nothing.
    let large = value(&format!("\"{}\"", "x".repeat(65_000)));
    for n in 0..16 {
        ada.put_module_storage("echo", &format!("n{n:02}"), &large).await.unwrap();
    }
    assert_eq!(code(ada.put_module_storage("echo", "n16", &large).await), "WM4021");
    let kept = ada.list_module_storage("echo").await.unwrap();
    assert_eq!((kept.keys.len(), kept.keys[0].as_str()), (17, "n00"));
    assert!((16 * 65_000..=1 << 20).contains(&kept.bytes), "{}", kept.bytes);
    owner.put_module_storage("echo", "n16", &large).await.unwrap();
    ada.remove_module_storage("echo", "place").await.unwrap();
    ada.remove_module_storage("echo", "place").await.unwrap();
    assert_eq!(code(ada.get_module_storage("echo", "place").await), "WM4001");
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_are_the_servers_or_a_persons_and_secrets_stay() {
    let (server, owner, ada) = start().await;
    let mut events = server.listen(&server.token("ada").await, None).await;
    assert_eq!(events.kind().await, Some(EventKind::Resync));
    let person = GetModuleSettingsQuery { scope: ModuleSettingsScope::Person };
    let everyone = GetModuleSettingsQuery { scope: ModuleSettingsScope::Server };
    let save = |scope| SaveModuleSettingsQuery { scope };
    let change = |v: Value| ModuleSettingsChange { values: v.as_object().unwrap().clone() };
    let map = |v: Value| -> Map<String, Value> { v.as_object().unwrap().clone() };

    let mine = ada.get_module_settings("echo", &person).await.unwrap();
    assert_eq!((mine.values, mine.set.len()), (map(json!({"speed": 1})), 0));
    assert_eq!(mine.page["pages"][0]["id"], "play", "only the pages its settings are on");
    assert_eq!(mine.page["schema"]["properties"].as_object().unwrap().len(), 1);
    let now = save(ModuleSettingsScope::Person);
    let mine = ada.save_module_settings("echo", &now, &change(json!({"speed": 2}))).await.unwrap();
    assert_eq!((mine.values, mine.set), (map(json!({"speed": 2})), vec!["speed".to_owned()]));
    let (_, told) = events.next().await.unwrap();
    assert_eq!((told.kind, told.id.as_deref()), (EventKind::ModuleSettings, Some("echo")));
    assert_eq!(told.scope, Some(ModuleSettingsScope::Person));
    assert_eq!(owner.get_module_settings("echo", &person).await.unwrap().values, map(json!({"speed": 1})));
    for bad in [json!({"speed": 9}), json!({"folder": "/y"}), json!({"nope": 1})] {
        assert_eq!(code(ada.save_module_settings("echo", &now, &change(bad)).await), "WM3002");
    }

    // The server's are an administrator's, and a secret is never sent back, only that it's set.
    assert_eq!(code(ada.get_module_settings("echo", &everyone).await), "forbidden");
    let now = save(ModuleSettingsScope::Server);
    assert_eq!(code(ada.save_module_settings("echo", &now, &change(json!({"folder": "/y"}))).await), "forbidden");
    let all = change(json!({"folder": "/y", "key": PASSWORD}));
    let kept = owner.save_module_settings("echo", &now, &all).await.unwrap();
    assert_eq!(
        (kept.values, kept.set),
        (map(json!({"folder": "/y", "maps": ""})), vec!["folder".to_owned(), "key".to_owned()])
    );
    assert!(!wms_log::redact::redact(&format!("it said {PASSWORD}")).contains(PASSWORD), "nor is it in the log");
    let kept = owner.save_module_settings("echo", &now, &change(json!({"key": null, "folder": null}))).await.unwrap();
    assert_eq!((kept.values, kept.set.len()), (map(json!({"folder": "/x", "maps": ""})), 0));
    let asked = ListModuleEventsQuery { module: Some("echo".into()), before: None, limit: Some(2) };
    let events = owner.list_module_events(&asked).await.unwrap().events;
    let said = |i: usize| (events[i].what.as_str(), events[i].detail.as_deref(), events[i].actor.as_deref());
    assert_eq!(said(0), ("secret-removed", Some("key"), Some("owner")), "which one, never its value");
    assert_eq!(said(1), ("secret-set", Some("key"), Some("owner")));
}

/// Opens a socket of the module's as a view does.
async fn open_socket(
    server: &Server,
    who: &Client<Wire>,
) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>> {
    let url = sign(who, ViewSignKind::Socket, Some("/rooms/4/live")).await.unwrap();
    tokio_tungstenite::connect_async(format!("ws://{}{url}", server.address)).await.unwrap().0
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_view_hears_that_limits_changed_and_opens_again() {
    use futures_util::StreamExt;
    let (server, owner, ada) = start().await;
    let accounts = owner.list_accounts().await.unwrap().accounts;
    let id = accounts.iter().find(|a| a.name == "ada").unwrap().id.clone();
    let mark = ada.list_views().await.unwrap().mark;
    assert_eq!(ada.list_views().await.unwrap().mark, mark, "nothing changed");
    let mut socket = open_socket(&server, &ada).await;

    // A module hears of an age, so its sockets end. The list has another mark: the app opens the view again by it.
    let ages = Some(AgeLimit { age: 13, unrated: false });
    owner.set_limits(&id, &Limits { ages, ..Limits::default() }).await.unwrap();
    let closed = async { while let Some(Ok(_)) = socket.next().await {} };
    tokio::time::timeout(std::time::Duration::from_secs(10), closed).await.expect("the socket stayed open");
    let list = ada.list_views().await.unwrap();
    assert_ne!(list.mark, mark);
    assert_eq!(list.modules[0].views[0].name, "player", "the view is there still");
    let url = sign(&ada, ViewSignKind::Files, None).await.unwrap();
    assert_eq!(get(&server, &url).await.0, StatusCode::OK);
    drop(open_socket(&server, &ada).await);
    // Another's list says nothing of it.
    let others = owner.list_views().await.unwrap().mark;
    owner.set_limits(&id, &Limits::default()).await.unwrap();
    assert_eq!(owner.list_views().await.unwrap().mark, others);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_child_has_no_view_of_a_disc_module_and_no_grown_ups_address_opens_for_them() {
    let (server, owner, ada) = start().await;
    let file = server.data.join("echo.wmod");
    let extends = json!({"menus": [{"id": "open", "label": "Echo", "menu": "add", "run": {"view": "player"}}]});
    let more = json!({"version": "1.0.1", "categories": ["discs"], "extends": extends});
    pack(&file, &module("echo", more));
    server.modules.install_trusted(&file, &wms_modules::Actor::default()).await.unwrap();
    let tot =
        NewAccount { name: "tot".into(), password: Some(PASSWORD.into_secret()), role: Role::Kids, picture: None };
    owner.create_account(&tot).await.unwrap();
    let tot = server.sign_in("tot").await;
    let token = server.token("tot").await;

    assert!(tot.list_views().await.unwrap().modules.is_empty());
    assert_eq!(ada.list_views().await.unwrap().modules.len(), 1);
    // Nor an entry in a menu that opens one.
    assert!(tot.list_module_menus().await.unwrap().menus.is_empty());
    assert_eq!(ada.list_module_menus().await.unwrap().menus.len(), 1);
    assert_eq!(code(sign(&tot, ViewSignKind::Files, None).await), "not_found");
    assert_eq!(code(sign(&tot, ViewSignKind::Media, Some("/clips/1")).await), "not_found");

    let files = sign(&ada, ViewSignKind::Files, None).await.unwrap();
    let media = sign(&ada, ViewSignKind::Media, Some("/clips/1")).await.unwrap();
    for url in [&files, &media] {
        assert_eq!(get(&server, url).await.0, StatusCode::OK, "{url}");
        let (status, _, _) = server.raw("GET", url, Some(token.expose()), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{url}");
    }
    // The module's own routes, which play a disc, are still theirs.
    let (status, _, _) = server.raw("GET", "/api/v2/modules/echo/clips/1", Some(token.expose()), None).await;
    assert_eq!(status, StatusCode::OK);
}
