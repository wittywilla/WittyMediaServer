// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Small servers and clients on the loopback address, for the tests.

use std::convert::Infallible;
use std::sync::Arc;

use bytes::Bytes;
use http::{HeaderMap, Request, Response, header::HeaderName, request::Parts};
use http_body_util::{BodyExt, Empty, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::client::legacy::Client;
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use wms_mpegts::PACKET_SIZE;

/// A server on 127.0.0.1 that answers every request with what the handler makes of it.
pub struct TestServer {
    /// Its address, as `http://127.0.0.1:port`.
    pub url: String,
    /// Its port.
    pub port: u16,
    task: JoinHandle<()>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Starts a server.
pub async fn serve(handler: impl Fn(&Parts) -> Response<Full<Bytes>> + Send + Sync + 'static) -> TestServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handler = Arc::new(handler);
    let task = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else { return };
            let handler = handler.clone();
            tokio::spawn(async move {
                let svc = service_fn(move |req: Request<Incoming>| {
                    let handler = handler.clone();
                    async move {
                        let (parts, _) = req.into_parts();
                        Ok::<_, Infallible>(handler(&parts))
                    }
                });
                let _ = http1::Builder::new().serve_connection(TokioIo::new(stream), svc).await;
            });
        }
    });
    TestServer { url: format!("http://127.0.0.1:{port}"), port, task }
}

/// A 200 answer with this text.
pub fn text(s: &str) -> Response<Full<Bytes>> {
    Response::new(Full::new(Bytes::from(s.to_owned())))
}

/// A 200 answer with these bytes.
pub fn bytes(b: Vec<u8>) -> Response<Full<Bytes>> {
    Response::new(Full::new(Bytes::from(b)))
}

/// What a GET came back with.
pub struct Got {
    pub code: u16,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Got {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Asks for an address, with these headers.
pub async fn get_with(addr: &str, headers: &[(&str, &str)]) -> Got {
    let client = Client::builder(TokioExecutor::new()).build_http::<Empty<Bytes>>();
    let mut req = Request::get(addr);
    for (k, v) in headers {
        req = req.header(HeaderName::from_bytes(k.as_bytes()).expect("name"), *v);
    }
    let res = client.request(req.body(Empty::new()).expect("request")).await.expect("response");
    let (parts, body) = res.into_parts();
    let body = body.collect().await.map(|b| b.to_bytes().to_vec()).unwrap_or_default();
    Got { code: parts.status.as_u16(), headers: parts.headers, body }
}

/// Asks for an address.
pub async fn get(addr: &str) -> Got {
    get_with(addr, &[]).await
}

/// The first address of the gate in a playlist.
pub fn first_gate_line(playlist: &str) -> String {
    playlist.lines().rfind(|l| l.starts_with("http://")).map(str::trim).unwrap_or_default().to_owned()
}

/// `n` packets of one PID, scrambled or not.
pub fn ts_data(n: usize, scrambled: bool) -> Vec<u8> {
    let mut p = [0x47u8; PACKET_SIZE];
    p[1] = 0x01;
    p[2] = 0x00;
    p[3] = 0x10;
    if scrambled {
        p[3] |= 0x80;
    }
    p.repeat(n)
}
