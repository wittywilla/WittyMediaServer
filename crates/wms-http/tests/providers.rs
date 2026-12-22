// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Testing a metadata provider's key, against a server on this computer that stands in for the provider.

#![allow(clippy::unwrap_used)]

mod support;

use std::sync::Arc;

use axum::{Router, extract::RawQuery, http::StatusCode, routing};
use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::{Error, types::*};
use wms_metadata::{Fetch, FetchError, Request, Response, Urls, fetch::BoxFuture};

/// Sends requests on to the stand-in, and nowhere else.
struct Local(wms_net::Client);

impl Fetch for Local {
    fn fetch(&self, req: Request) -> BoxFuture<'_, Result<Response, FetchError>> {
        Box::pin(async move {
            assert!(req.url.starts_with("http://127.0.0.1:"), "a test asked somewhere else");
            let failed = |e: wms_net::Error| FetchError::Network(e.to_string());
            let method = match req.method {
                wms_metadata::fetch::Method::Get => http::Method::GET,
                wms_metadata::fetch::Method::Post => http::Method::POST,
            };
            let mut out = wms_net::Request::new(method, req.url.parse().map_err(|_| FetchError::Refused)?);
            for (name, value) in &req.headers {
                out = out.header(name, value);
            }
            if let Some(body) = req.body {
                out = out.body(body);
            }
            let answer = self.0.send(out).await.map_err(failed)?;
            let status = answer.status().as_u16();
            let body = answer.read_all(1 << 20).await.map_err(failed)?;
            Ok(Response { status, headers: Vec::new(), body })
        })
    }
}

/// What TMDB and TheTVDB answer to a key: `good` works, any other is turned away.
async fn stand_in() -> String {
    let configuration = |RawQuery(q): RawQuery| async move {
        match q.as_deref().and_then(|q| q.strip_prefix("api_key=")) {
            Some("good") => (StatusCode::OK, "{}"),
            Some("broken") => (StatusCode::INTERNAL_SERVER_ERROR, "it broke for key broken"),
            _ => (StatusCode::UNAUTHORIZED, "{}"),
        }
    };
    let login = |body: String| async move {
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        if body["apikey"] == "good" && body["pin"] == "1234" {
            (StatusCode::OK, r#"{"data":{"token":"t"}}"#)
        } else {
            (StatusCode::UNAUTHORIZED, "{}")
        }
    };
    let app = Router::new().route("/configuration", routing::get(configuration)).route("/login", routing::post(login));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    address
}

#[tokio::test]
async fn a_provider_key_is_tried_before_it_is_saved() {
    let address = stand_in().await;
    let urls = Urls { tmdb: address.clone(), tvdb: address, ..Urls::default() };
    let client = wms_net::Client::new(wms_net::Options::new("test")).unwrap();
    let server = Server::start_metadata(Arc::new(Local(client)), urls).await;
    let owner = server.owner().await;
    let ask = |provider, key: &str, pin: Option<&str>| ProviderKey {
        provider,
        key: key.into_secret(),
        pin: pin.map(IntoSecret::into_secret),
    };
    let good = owner.test_metadata_key(&ask(MetadataProvider::Tmdb, " good ", None)).await.unwrap();
    assert_eq!((good.ok, good.error), (true, None));
    let good = owner.test_metadata_key(&ask(MetadataProvider::Tvdb, "good", Some("1234"))).await.unwrap();
    assert!(good.ok, "{good:?}");
    for refused in [ask(MetadataProvider::Tmdb, "bad", None), ask(MetadataProvider::Tvdb, "good", None)] {
        let told = owner.test_metadata_key(&refused).await.unwrap();
        assert!(!told.ok && told.error.is_some_and(|e| e.contains("not accepted")));
    }
    let broken = owner.test_metadata_key(&ask(MetadataProvider::Tmdb, "broken", None)).await.unwrap();
    assert!(!broken.ok);
    assert!(broken.error.is_some_and(|e| e.contains("500") && !e.contains("broken")), "the key is never repeated");

    let blank = ask(MetadataProvider::Tmdb, "   ", None);
    assert!(matches!(owner.test_metadata_key(&blank).await, Err(Error::Problem(p)) if p.code == "invalid"));
    let token = server.token("owner").await;
    let body = r#"{"provider":"other","key":"x"}"#;
    let path = "/api/v2/metadata/test";
    let (status, _, _) = server.raw("POST", path, Some(token.expose()), Some(("application/json", body))).await;
    assert_eq!(status, 400);

    let new =
        NewAccount { name: "adult".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&new).await.unwrap();
    let adult = server.sign_in("adult").await;
    let asked = adult.test_metadata_key(&ask(MetadataProvider::Tmdb, "good", None)).await;
    assert!(matches!(asked, Err(Error::Problem(p)) if p.code == "forbidden"));
}

/// A film list that knows one film, and answers only with its key.
async fn film_list() -> String {
    let find = |headers: http::HeaderMap, RawQuery(q): RawQuery| async move {
        let key = headers.get("x-key").map(|v| v.to_str().unwrap().to_owned());
        match (key.as_deref(), q.as_deref()) {
            (Some("good"), Some("t=Paper+Lantern&y=2011&k=movie")) => (
                StatusCode::OK,
                r#"{"title":"The Paper Lantern","year":2011,"genres":["Drama"],"poster":"http://x.test/p.jpg"}"#,
            ),
            (Some("good"), _) => (StatusCode::NOT_FOUND, "{}"),
            _ => (StatusCode::UNAUTHORIZED, "{}"),
        }
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new().route("/find", routing::get(find));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    address
}

#[tokio::test]
async fn custom_agents_are_checked_tried_and_kept_with_their_keys_unseen() {
    let list = film_list().await;
    let client = wms_net::Client::new(wms_net::Options::new("test")).unwrap();
    let server = Server::start_metadata(Arc::new(Local(client)), Urls::default()).await;
    let owner = server.owner().await;
    assert!(owner.list_metadata_agents().await.unwrap().agents.is_empty());
    let agent = |id: &str, header: Option<&str>| MetadataAgentInput {
        id: id.into(),
        name: "Film club".into(),
        url: format!("{list}/find?t={{title}}&y={{year}}&k={{type}}"),
        header: header.map(IntoSecret::into_secret),
        kinds: vec![MetadataAgentKind::Movies],
        enabled: true,
    };
    let test = |agent, title: &str| MetadataAgentTest { agent, title: title.into(), year: Some(2011), kind: None };
    let code = |e: Error| match e {
        Error::Problem(p) => (p.code, p.errors.into_iter().flatten().map(|e| e.field).collect::<Vec<_>>()),
        other => panic!("{other:?}"),
    };

    // Tried before it is saved.
    let found = owner.test_metadata_agent(&test(agent("club", Some("X-Key: good")), "Paper Lantern")).await.unwrap();
    assert_eq!((found.title.as_str(), found.year, found.picture), ("The Paper Lantern", Some(2011), true));
    let nothing = owner.test_metadata_agent(&test(agent("club", Some("X-Key: good")), "Kite Flyers")).await;
    assert_eq!(code(nothing.unwrap_err()).0, "nothing_found");
    let refused = owner.test_metadata_agent(&test(agent("club", Some("X-Key: bad")), "Paper Lantern")).await;
    assert_eq!(code(refused.unwrap_err()).0, "agent_failed");

    // Saved with its key, which is never shown, and used again when it isn't given.
    let two = MetadataAgentsInput { agents: vec![agent("club", Some("X-Key: good")), agent("other", None)] };
    let kept = owner.set_metadata_agents(&two).await.unwrap().agents;
    assert_eq!(kept[0].header_name.as_deref(), Some("X-Key"));
    assert_eq!(kept[1].header_name, None);
    assert!(!serde_json::to_string(&owner.list_metadata_agents().await.unwrap()).unwrap().contains("good"));
    owner.test_metadata_agent(&test(agent("club", None), "Paper Lantern")).await.unwrap();
    // The key stays with the host it was given for.
    let elsewhere = MetadataAgentInput { url: "http://elsewhere.test/{title}".into(), ..agent("club", None) };
    let moved = owner.set_metadata_agents(&MetadataAgentsInput { agents: vec![elsewhere.clone()] }).await;
    assert_eq!(code(moved.unwrap_err()).1, ["/agents/0/header"]);
    let tried = owner.test_metadata_agent(&test(elsewhere, "Paper Lantern")).await;
    assert_eq!(code(tried.unwrap_err()).1, ["/agent/header"]);

    // What can't be used is said where it is.
    for (wrong, field) in [
        (MetadataAgentInput { url: format!("{list}/find"), ..agent("a", None) }, "/agents/0/url"),
        (MetadataAgentInput { kinds: Vec::new(), ..agent("a", None) }, "/agents/0/kinds"),
        (MetadataAgentInput { id: "Not One".into(), ..agent("a", None) }, "/agents/0/id"),
        (agent("a", Some("no colon")), "/agents/0/header"),
    ] {
        let refused = owner.set_metadata_agents(&MetadataAgentsInput { agents: vec![wrong] }).await;
        assert_eq!(code(refused.unwrap_err()).1, [field]);
    }
    let twins = MetadataAgentsInput { agents: vec![agent("a", None), agent("a", None)] };
    assert_eq!(code(owner.set_metadata_agents(&twins).await.unwrap_err()).1, ["/agents/1/id"]);
    assert_eq!(owner.list_metadata_agents().await.unwrap().agents.len(), 2, "a refused list changes nothing");

    let new =
        NewAccount { name: "adult".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&new).await.unwrap();
    let adult = server.sign_in("adult").await;
    assert_eq!(code(adult.list_metadata_agents().await.unwrap_err()).0, "forbidden");
}
