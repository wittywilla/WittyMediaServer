// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The client against small servers on this machine. Nothing here leaves the loopback address.

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use http::Uri;
use wms_net::{AddressFilter, Client, Error, Options, ProxyConfig, ProxyMode, Redirects, Request};

/// What a test server saw.
struct Seen {
    method: String,
    path: String,
    headers: String,
    body: Vec<u8>,
}

type Handler = dyn Fn(&Seen) -> Vec<u8> + Send + Sync;

fn read_request(stream: &mut (impl Read + Write)) -> Option<Seen> {
    let mut data = Vec::new();
    let mut byte = [0u8; 1];
    while !data.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).ok()? == 0 {
            return None;
        }
        data.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&data).into_owned();
    let mut lines = head.lines();
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?.to_owned(), first.next()?.to_owned());
    let length: usize = head
        .lines()
        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0)))
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body).ok()?;
    Some(Seen { method, path, headers: head.to_ascii_lowercase(), body })
}

fn reply(status: &str, extra: &str, body: &[u8]) -> Vec<u8> {
    let mut out =
        format!("HTTP/1.1 {status}\r\n{extra}content-length: {}\r\nconnection: close\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out
}

/// A plain HTTP server on a free loopback port.
fn serve(handler: impl Fn(&Seen) -> Vec<u8> + Send + Sync + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handler: Arc<Handler> = Arc::new(handler);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let handler = handler.clone();
            thread::spawn(move || {
                let mut stream = stream;
                if let Some(seen) = read_request(&mut stream) {
                    let _ = stream.write_all(&handler(&seen));
                }
            });
        }
    });
    port
}

fn uri(port: u16, path: &str) -> Uri {
    format!("http://127.0.0.1:{port}{path}").parse().expect("uri")
}

fn client() -> Client {
    Client::new(Options { proxy: ProxyMode::Off, ..Options::new("wms-net-test/1") }).expect("client")
}

#[tokio::test]
async fn get_sends_headers_and_reads_the_body() {
    let port = serve(|seen| {
        assert_eq!(seen.method, "GET");
        assert!(seen.headers.contains("user-agent: wms-net-test/1"));
        assert!(seen.headers.contains("accept: text/plain"));
        reply("200 OK", "etag: \"abc\"\r\n", format!("path={}", seen.path).as_bytes())
    });
    let res = client().send(Request::get(uri(port, "/hello")).header("Accept", "text/plain")).await.expect("send");
    assert_eq!(res.status().as_u16(), 200);
    assert_eq!(res.header("etag"), Some("\"abc\""));
    assert_eq!(res.read_all(1024).await.expect("body"), b"path=/hello");
}

#[tokio::test]
async fn post_sends_its_body() {
    let port = serve(|seen| {
        assert_eq!(seen.method, "POST");
        reply("201 Created", "", &seen.body)
    });
    let res = client().send(Request::post(uri(port, "/p"), b"some bytes".to_vec())).await.expect("send");
    assert_eq!(res.status().as_u16(), 201);
    assert_eq!(res.read_all(1024).await.expect("body"), b"some bytes");
}

#[tokio::test]
async fn error_statuses_are_answers_not_errors() {
    let port = serve(|_| reply("404 Not Found", "", b"nope"));
    let res = client().send(Request::get(uri(port, "/"))).await.expect("send");
    assert_eq!(res.status().as_u16(), 404);
}

#[tokio::test]
async fn a_body_past_the_limit_is_refused() {
    let port = serve(|_| reply("200 OK", "", &[7u8; 100]));
    let big = client().send(Request::get(uri(port, "/"))).await.expect("send");
    assert!(matches!(big.read_all(99).await, Err(Error::TooLarge)));
    let fits = client().send(Request::get(uri(port, "/"))).await.expect("send");
    assert_eq!(fits.read_all(100).await.expect("fits").len(), 100);
    let mut streamed = client().send(Request::get(uri(port, "/"))).await.expect("send").into_body().limit(10);
    assert!(matches!(streamed.chunk().await, Err(Error::TooLarge)), "the first piece is already past the limit");
}

#[tokio::test]
async fn redirects_are_not_followed_unless_asked() {
    let port = serve(|_| reply("302 Found", "location: /next\r\n", b""));
    let res = client().send(Request::get(uri(port, "/"))).await.expect("send");
    assert_eq!(res.status().as_u16(), 302);
}

#[tokio::test]
async fn redirects_are_followed_within_the_rules() {
    let port = serve(|seen| match seen.path.as_str() {
        "/" => reply("302 Found", "location: /a\r\n", b""),
        "/a" => reply("301 Moved Permanently", "location: /b\r\n", b""),
        _ => reply("200 OK", "", seen.path.as_bytes()),
    });
    let rules = Redirects::new(5, |to| to.host() == Some("127.0.0.1"));
    let res = client().send(Request::get(uri(port, "/")).follow(rules)).await.expect("send");
    assert_eq!(res.uri().path(), "/b");
    assert_eq!(res.read_all(100).await.expect("body"), b"/b");
}

#[tokio::test]
async fn a_redirect_the_rule_refuses_is_an_error() {
    let port = serve(|_| reply("302 Found", "location: http://elsewhere.test/x\r\n", b""));
    let rules = Redirects::new(5, |to| to.host() == Some("127.0.0.1"));
    let err = client().send(Request::get(uri(port, "/")).follow(rules)).await.err().expect("refused");
    assert!(matches!(err, Error::RedirectRefused));
}

#[tokio::test]
async fn too_many_redirects_are_refused() {
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    let port = serve(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        reply("302 Found", "location: /again\r\n", b"")
    });
    let err =
        client().send(Request::get(uri(port, "/")).follow(Redirects::new(3, |_| true))).await.err().expect("refused");
    assert!(matches!(err, Error::RedirectRefused));
    assert_eq!(hits.load(Ordering::SeqCst), 4, "the first answer plus three followed");
}

#[tokio::test]
async fn a_303_after_a_post_becomes_a_get() {
    let port = serve(|seen| match seen.path.as_str() {
        "/form" => reply("303 See Other", "location: /done\r\n", b""),
        _ => reply("200 OK", "", format!("{} {}", seen.method, seen.body.len()).as_bytes()),
    });
    let res = client()
        .send(Request::post(uri(port, "/form"), b"x".to_vec()).follow(Redirects::new(2, |_| true)))
        .await
        .expect("send");
    assert_eq!(res.read_all(100).await.expect("body"), b"GET 0");
}

#[tokio::test]
async fn a_silent_server_times_out() {
    let port = serve(|_| {
        thread::sleep(Duration::from_secs(3));
        reply("200 OK", "", b"late")
    });
    let quick =
        Client::new(Options { read_timeout: Duration::from_millis(300), proxy: ProxyMode::Off, ..Options::new("t") })
            .expect("client");
    let err = quick.send(Request::get(uri(port, "/"))).await.err().expect("times out");
    assert!(matches!(err, Error::Timeout), "{err}");
}

#[tokio::test]
async fn a_bad_address_is_refused() {
    let err = client().send(Request::get("/relative".parse().expect("uri"))).await.err().expect("refused");
    assert!(matches!(err, Error::BadAddress(_)));
}

/// A server certificate for these names, and the DER bytes a client trusts it by.
struct Pki {
    cert: Vec<u8>,
    key: Vec<u8>,
}

fn pki(names: &[&str]) -> Pki {
    let made =
        rcgen::generate_simple_self_signed(names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>()).expect("cert");
    Pki { cert: made.cert.der().to_vec(), key: made.signing_key.serialize_der() }
}

/// An HTTPS server on a free loopback port that answers every request with `secret`.
fn serve_tls(pki: &Pki) -> u16 {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(pki.cert.clone())],
            PrivateKeyDer::from(PrivatePkcs8KeyDer::from(pki.key.clone())),
        )
        .expect("config");
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    thread::spawn(move || {
        for tcp in listener.incoming().flatten() {
            let config = config.clone();
            thread::spawn(move || {
                let Ok(conn) = rustls::ServerConnection::new(config) else { return };
                let mut tls = rustls::StreamOwned::new(conn, tcp);
                if read_request(&mut tls).is_some() {
                    let _ = tls.write_all(&reply("200 OK", "", b"secret"));
                    let _ = tls.flush();
                    tls.conn.send_close_notify();
                    let _ = tls.flush();
                }
            });
        }
    });
    port
}

#[tokio::test]
async fn https_works_with_a_trusted_test_root() {
    let pki = pki(&["localhost"]);
    let port = serve_tls(&pki);
    let trusting =
        Client::new(Options { extra_roots: vec![pki.cert.clone()], proxy: ProxyMode::Off, ..Options::new("t") })
            .expect("client");
    let res =
        trusting.send(Request::get(format!("https://localhost:{port}/").parse().expect("uri"))).await.expect("send");
    assert_eq!(res.read_all(100).await.expect("body"), b"secret");
}

#[tokio::test]
async fn https_with_another_root_is_refused() {
    let server = pki(&["localhost"]);
    let other = pki(&["localhost"]);
    let port = serve_tls(&server);
    let client = Client::new(Options { extra_roots: vec![other.cert], proxy: ProxyMode::Off, ..Options::new("t") })
        .expect("client");
    let err = client
        .send(Request::get(format!("https://localhost:{port}/").parse().expect("uri")))
        .await
        .err()
        .expect("refused");
    assert!(matches!(err, Error::Network(_)), "{err}");
}

/// A tiny proxy: answers CONNECT, then copies bytes both ways to the local server on `target`. Reports the
/// host:port it was asked for.
fn serve_proxy(target: u16, asked: Arc<std::sync::Mutex<Vec<String>>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    thread::spawn(move || {
        for mut client in listener.incoming().flatten() {
            let asked = asked.clone();
            thread::spawn(move || {
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    if client.read(&mut byte).unwrap_or(0) == 0 {
                        return;
                    }
                    head.push(byte[0]);
                }
                let text = String::from_utf8_lossy(&head).into_owned();
                let mut words = text.split_whitespace();
                if words.next() != Some("CONNECT") {
                    let _ = client.write_all(b"HTTP/1.1 405 No\r\ncontent-length: 0\r\n\r\n");
                    return;
                }
                if let Ok(mut list) = asked.lock() {
                    list.push(words.next().unwrap_or("").to_owned());
                }
                let Ok(upstream) = TcpStream::connect(("127.0.0.1", target)) else { return };
                let _ = client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n");
                let (mut c2, mut u2) = (client.try_clone().expect("clone"), upstream.try_clone().expect("clone"));
                let mut upstream = upstream;
                let up = thread::spawn(move || {
                    let _ = std::io::copy(&mut c2, &mut u2);
                });
                let _ = std::io::copy(&mut upstream, &mut client);
                let _ = up.join();
            });
        }
    });
    port
}

#[tokio::test]
async fn https_goes_through_a_connect_proxy_and_loopback_does_not() {
    let pki = pki(&["secure.test"]);
    let target = serve_tls(&pki);
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let proxy = serve_proxy(target, asked.clone());
    let client = Client::new(Options {
        extra_roots: vec![pki.cert.clone()],
        proxy: ProxyMode::Config(ProxyConfig::fixed(&format!("http://127.0.0.1:{proxy}"), "bypass.test")),
        ..Options::new("t")
    })
    .expect("client");

    let res =
        client.send(Request::get("https://secure.test:4443/".parse().expect("uri"))).await.expect("through the proxy");
    assert_eq!(res.read_all(100).await.expect("body"), b"secret");
    assert_eq!(asked.lock().expect("lock").as_slice(), ["secure.test:4443"]);

    // A loopback address goes straight to the server, never to the proxy.
    let direct = serve(|_| reply("200 OK", "", b"direct"));
    let res = client.send(Request::get(uri(direct, "/"))).await.expect("direct");
    assert_eq!(res.read_all(100).await.expect("body"), b"direct");
    assert_eq!(asked.lock().expect("lock").len(), 1);
}

#[tokio::test]
async fn an_address_the_filter_refuses_is_never_connected_to() {
    let port = serve(|_| reply("200 OK", "", b"hi"));
    let mut options = Options::new("test");
    options.proxy = ProxyMode::Off;
    options.address_filter = Some(AddressFilter::new(|ip| !ip.is_loopback()));
    let client = Client::new(options).expect("client");
    for host in ["127.0.0.1", "localhost"] {
        let uri: Uri = format!("http://{host}:{port}/").parse().expect("uri");
        let refused = client.send(Request::get(uri)).await.err();
        assert!(matches!(refused, Some(Error::AddressRefused)), "{host}: {refused:?}");
    }
}
