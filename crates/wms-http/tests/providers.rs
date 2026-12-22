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
