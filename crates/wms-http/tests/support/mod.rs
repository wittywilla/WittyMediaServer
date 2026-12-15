// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A real server on a free port, and what's needed to talk to it.

#![allow(dead_code, clippy::unwrap_used)]

use std::net::SocketAddr;

use bytes::Bytes;
use http::{Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper_util::{
    client::legacy::{Client as Http, connect::HttpConnector},
    rt::TokioExecutor,
};
use serde_json::Value;
use tempfile::TempDir;
use witty_client_api::{Client, Transport, types::*};
use wms_core::{Core, Db};
use wms_http::App;

/// A password that's fine, and easy to look for where it shouldn't be.
pub const PASSWORD: &str = "correct-horse-battery";

pub struct Server {
    pub address: SocketAddr,
    pub core: Core,
    _folder: TempDir,
}

#[derive(Debug, Clone)]
pub struct Wire {
    address: SocketAddr,
    http: Http<HttpConnector, Full<Bytes>>,
    extra: Vec<(&'static str, &'static str)>,
}

impl Transport for Wire {
    type Error = std::io::Error;

    async fn send(&self, request: Request<Bytes>) -> Result<Response<Bytes>, std::io::Error> {
        let (mut parts, body) = request.into_parts();
        parts.uri = format!("http://{}{}", self.address, parts.uri).parse().map_err(std::io::Error::other)?;
        for (name, value) in &self.extra {
            parts.headers.insert(*name, value.parse().unwrap());
        }
        let answer = self.http.request(Request::from_parts(parts, Full::new(body))).await;
        let (parts, body) = answer.map_err(std::io::Error::other)?.into_parts();
        Ok(Response::from_parts(parts, body.collect().await.map_err(std::io::Error::other)?.to_bytes()))
    }
}

impl Server {
    pub async fn start() -> Server {
        let folder = tempfile::tempdir().unwrap();
        let core = Core::new(Db::open(folder.path()).unwrap()).await.unwrap();
        let listener = wms_http::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = listener.local_addr().unwrap();
        let router = App::new(core.clone(), "test".into()).router();
        tokio::spawn(wms_http::serve(listener, router, std::future::pending()));
        Server { address, core, _folder: folder }
    }

    pub fn wire(&self) -> Wire {
        Wire { address: self.address, http: Http::builder(TokioExecutor::new()).build_http(), extra: Vec::new() }
    }

    /// A client that isn't signed in.
    pub fn client(&self) -> Client<Wire> {
        Client::new(self.wire())
    }

    /// The same, from somewhere else: a request that was passed on is never from the server's own computer.
    pub fn away(&self) -> Client<Wire> {
        Client::new(Wire { extra: vec![("x-forwarded-for", "192.0.2.1")], ..self.wire() })
    }

    /// Makes the first account, `owner`, and a client signed in as it.
    pub async fn owner(&self) -> Client<Wire> {
        let first = FirstAccount {
            name: "owner".into(),
            password: PASSWORD.into_secret(),
            device: "test".into(),
            setup_code: None,
        };
        let made = self.client().create_first_account(&first).await.unwrap();
        self.client().with_token(made.token)
    }

    pub async fn sign_in(&self, name: &str) -> Client<Wire> {
        let credentials = Credentials { name: name.into(), password: PASSWORD.into_secret(), device: "test".into() };
        let made = self.client().create_session(&credentials).await.unwrap();
        self.client().with_token(made.token)
    }

    /// One request, without the typed client.
    pub async fn raw(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<(&str, &str)>,
    ) -> (StatusCode, http::HeaderMap, String) {
        let mut request = Request::builder().method(method).uri(path);
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        if let Some((kind, _)) = body {
            request = request.header(header::CONTENT_TYPE, kind);
        }
        let body = Bytes::from(body.map(|(_, text)| text.to_owned()).unwrap_or_default());
        let answer = self.wire().send(request.body(body).unwrap()).await.unwrap();
        let (parts, body) = answer.into_parts();
        (parts.status, parts.headers, String::from_utf8(body.to_vec()).unwrap())
    }
}

pub trait IntoSecret {
    fn into_secret(self) -> witty_client_api::Secret;
}

impl IntoSecret for &str {
    fn into_secret(self) -> witty_client_api::Secret {
        witty_client_api::Secret::new(self)
    }
}

/// The contract, with every object closed: an answer with a field nobody wrote down fails.
pub fn contract() -> Value {
    let mut contract: Value = serde_json::from_str(wms_api::CONTRACT).unwrap();
    for schema in contract["components"]["schemas"].as_object_mut().unwrap().values_mut() {
        if schema["type"] == "object" {
            schema["additionalProperties"] = false.into();
        }
    }
    contract
}
