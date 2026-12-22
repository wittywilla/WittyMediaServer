// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::{
    future::Future,
    io,
    net::{Ipv4Addr, SocketAddr},
    pin::pin,
    sync::Arc,
    time::Duration,
};

use axum::{Router, body::Body};
use hyper::{Request, body::Incoming};
use hyper_util::{
    rt::{TokioExecutor, TokioIo, TokioTimer},
    server::conn::auto,
    service::TowerToHyperService,
};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::{
    net::TcpListener,
    sync::{Semaphore, watch},
};
use tower::ServiceExt;

use crate::{Peer, linger::Lingering};

/// The most connections open at once when no limits are given. Past it, new ones wait to be accepted.
pub const MAX_CONNECTIONS: usize = 512;

/// How long open requests get to finish when the server stops.
const GOODBYE: Duration = Duration::from_secs(10);

/// Opens `address`. `[::]` answers on IPv4 as well on every system, and where there's no IPv6, on IPv4 alone.
pub fn bind(address: SocketAddr) -> io::Result<TcpListener> {
    TcpListener::from_std(open_port(address)?)
}

/// [`bind`], for before tokio runs: a move of the data folder answers on the server's port, then hands it over.
pub fn open_port(address: SocketAddr) -> io::Result<std::net::TcpListener> {
    match open(address) {
        Err(error)
            if address.is_ipv6() && address.ip().is_unspecified() && error.kind() != io::ErrorKind::AddrInUse =>
        {
            open((Ipv4Addr::UNSPECIFIED, address.port()).into())
        }
        opened => opened,
    }
}

fn open(address: SocketAddr) -> io::Result<std::net::TcpListener> {
    let socket = Socket::new(Domain::for_address(address), Type::STREAM, Some(Protocol::TCP))?;
    if address.is_ipv6() {
        // Windows and the BSDs would answer on IPv6 only.
        socket.set_only_v6(false)?;
    }
    // Elsewhere this lets a restart use the port at once. On Windows it would let two programs share it.
    #[cfg(not(windows))]
    socket.set_reuse_address(true)?;
    socket.bind(&address.into())?;
    socket.listen(256)?;
    socket.set_nonblocking(true)?;
    Ok(socket.into())
}

/// How long someone may take to send a request's headers on HTTP/1.1. Someone who opens a connection and says nothing
/// doesn't keep it.
const HEADER_READ: Duration = Duration::from_secs(15);

/// What an HTTP/1.1 connection buffers. The buffers are what a connection costs in memory, so they're small: headers
/// fit, and bodies are streamed through them.
const BUFFER: usize = 32 << 10;

/// The most requests one HTTP/2 connection may have open at once. 100 is what the standard suggests as the least a
/// server should allow; a page with many pictures stays well inside it.
const H2_STREAMS: u32 = 100;

/// The most header data one HTTP/2 request may carry, the same as an HTTP/1.1 connection's whole buffer.
const H2_HEADERS: u32 = BUFFER as u32;

/// What one HTTP/2 response may have waiting to be sent: two of the pieces files are read in. A body isn't asked for
/// more while this is full, so a slow viewer holds little memory.
const H2_SEND_BUFFER: usize = 128 << 10;

/// What a client may send ahead on one HTTP/2 request, and on the whole connection, before the server has read it.
const H2_STREAM_WINDOW: u32 = 64 << 10;
const H2_WINDOW: u32 = 256 << 10;

/// How often a quiet HTTP/2 connection is checked with a ping, and how long the answer may take before the connection
/// is taken to be gone. A phone that walked out of range doesn't hold its connection for ever.
const H2_PING: Duration = Duration::from_secs(30);
const H2_PING_ANSWER: Duration = Duration::from_secs(20);

/// The way both ports speak: HTTP/2 to whoever starts with it (over TLS, whoever asked for it in the handshake),
/// HTTP/1.1 to everyone else, with upgrades (such as websockets) on HTTP/1.1. A connection starts as HTTP/1.1 and turns into
/// HTTP/2 when its first bytes are HTTP/2's greeting, so the header-read timeout also covers a connection that says
/// nothing at all.
fn builder() -> auto::Builder<TokioExecutor> {
    let mut http = auto::Builder::new(TokioExecutor::new());
    http.http1().timer(TokioTimer::new()).header_read_timeout(HEADER_READ).max_buf_size(BUFFER);
    http.http2()
        .timer(TokioTimer::new())
        .max_concurrent_streams(H2_STREAMS)
        .max_header_list_size(H2_HEADERS)
        .max_send_buf_size(H2_SEND_BUFFER)
        .initial_stream_window_size(H2_STREAM_WINDOW)
        .initial_connection_window_size(H2_WINDOW)
        .keep_alive_interval(H2_PING)
        .keep_alive_timeout(H2_PING_ANSWER);
    http
}

/// What the encrypted port does with each connection that has finished its handshake: the same answers as the home
/// port, from the same router, in HTTP/2 or HTTP/1.1.
pub(crate) fn https_handler(router: Router) -> wms_remote::https::Handler {
    let http = Arc::new(builder());
    Arc::new(move |accepted: wms_remote::https::Accepted| {
        let (http, router) = (Arc::clone(&http), router.clone());
        tokio::spawn(async move {
            let wms_remote::https::Accepted { stream, peer, guard, mut closing } = accepted;
            let _guard = guard;
            let router = router.map_request(move |mut request: Request<Incoming>| {
                request.extensions_mut().insert(Peer(peer));
                request.extensions_mut().insert(crate::Secure);
                request.map(Body::new)
            });
            let connection = http
                .serve_connection_with_upgrades(TokioIo::new(Lingering::new(stream)), TowerToHyperService::new(router));
            let mut connection = pin!(connection);
            let ended = tokio::select! {
                ended = connection.as_mut() => ended,
                // The port was closed or changed: what is being answered is finished, then the connection closes.
                _ = closing.changed() => {
                    connection.as_mut().graceful_shutdown();
                    match tokio::time::timeout(GOODBYE, connection).await {
                        Ok(ended) => ended,
                        Err(_) => Ok(()),
                    }
                }
            };
            if let Err(error) = ended {
                tracing::debug!(%error, "an encrypted connection ended badly");
            }
        });
    })
}

/// Answers on `listener` until `stop` is done, then lets open requests finish. With `limits` (remote access's, which
/// the encrypted port shares), a connection over the total or over what one address may hold is refused at once;
/// the home network keeps some room of its own.
pub async fn serve(
    listener: TcpListener,
    router: Router,
    limits: Option<wms_remote::connlimit::ConnLimit>,
    stop: impl Future<Output = ()>,
) {
    let http = builder();
    // Stopping: every open connection is told to finish what it's answering and close. Each holds a place in `room`
    // until it's gone, so all the places coming back means everything finished.
    let (closing, _) = watch::channel(false);
    // With limits, one place more than they allow: a connection past them is still accepted, to be refused at once.
    let places = limits
        .as_ref()
        .map_or(MAX_CONNECTIONS, |l| l.total().saturating_add(wms_remote::connlimit::HOME_RESERVE + 1))
        .clamp(1, u32::MAX as usize)
        .min(Semaphore::MAX_PERMITS);
    let room = Arc::new(Semaphore::new(places));
    let mut stop = pin!(stop);
    loop {
        let accept = async {
            let place = Arc::clone(&room).acquire_owned().await;
            (place, listener.accept().await)
        };
        let (place, accepted) = tokio::select! {
            accepted = accept => accepted,
            () = &mut stop => break,
        };
        let (stream, peer) = match accepted {
            Ok(accepted) => accepted,
            Err(error) => {
                // Out of open files, most likely. Trying again at once would only use up a processor.
                tracing::warn!(%error, "a connection couldn't be accepted");
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
        let guard = match &limits {
            Some(limits) => match limits.enter(peer.ip()) {
                Some(guard) => Some(guard),
                None => {
                    // A reset, not a goodbye: refusing someone shouldn't leave anything waiting here.
                    let _ = socket2::SockRef::from(&stream).set_linger(Some(Duration::ZERO));
                    continue;
                }
            },
            None => None,
        };
        let _ = stream.set_nodelay(true);
        let router = router.clone().map_request(move |mut request: Request<Incoming>| {
            request.extensions_mut().insert(Peer(peer));
            request.map(Body::new)
        });
        let connection = http
            .serve_connection_with_upgrades(TokioIo::new(Lingering::new(stream)), TowerToHyperService::new(router))
            .into_owned();
        let mut told = closing.subscribe();
        tokio::spawn(async move {
            let (_place, _guard) = (place, guard);
            let mut connection = pin!(connection);
            let ended = tokio::select! {
                ended = connection.as_mut() => ended,
                // It only ever changes to "stop" (or goes away with the server), so any change means stop.
                _ = told.changed() => {
                    connection.as_mut().graceful_shutdown();
                    connection.await
                }
            };
            if let Err(error) = ended {
                tracing::debug!(%error, "a connection ended badly");
            }
        });
    }
    drop(listener);
    closing.send_replace(true);
    let all = room.acquire_many(u32::try_from(places).unwrap_or(u32::MAX));
    if tokio::time::timeout(GOODBYE, all).await.is_err() {
        tracing::warn!("some requests were cut off");
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    //! The encrypted port's two ways of speaking, through a real TLS handshake on 127.0.0.1.

    use axum::{
        extract::Request,
        http::{HeaderValue, StatusCode, Version, header},
        response::{Html, IntoResponse, Response},
        routing::get,
    };
    use bytes::Bytes;
    use http_body_util::{BodyExt, Empty};
    use hyper::client::conn::{http1 as client1, http2 as client2};
    use rustls::{
        ClientConfig, RootCertStore,
        pki_types::{CertificateDer, ServerName},
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_rustls::{TlsConnector, client::TlsStream};
    use wms_remote::https::{Https, HttpsConfig, HttpsMode};

    use super::*;

    const PAGE: &str = "<!doctype html><title>hello</title>";

    /// Answers 101 and then echoes five bytes back, as a websocket would after its handshake.
    async fn echo(mut request: Request) -> Response {
        let upgrade = hyper::upgrade::on(&mut request);
        tokio::spawn(async move {
            let Ok(upgraded) = upgrade.await else { return };
            let mut io = TokioIo::new(upgraded);
            let mut said = [0u8; 5];
            if io.read_exact(&mut said).await.is_ok() {
                let _ = io.write_all(&said).await;
            }
        });
        let mut answer = StatusCode::SWITCHING_PROTOCOLS.into_response();
        answer.headers_mut().insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
        answer.headers_mut().insert(header::UPGRADE, HeaderValue::from_static("echo"));
        answer
    }

    struct Port {
        _https: Https,
        _folder: tempfile::TempDir,
        addr: SocketAddr,
        root: Vec<u8>,
    }

    /// The encrypted port with a certificate of its own, serving a page, a file in ranges and an upgrade.
    async fn port() -> Port {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("file.bin");
        let bytes: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&file, bytes).unwrap();
        let router = Router::new()
            .route("/", get(|| async { Html(PAGE) }))
            .route(
                "/file",
                get(move |request: Request| {
                    let file = file.clone();
                    async move {
                        let range = request.headers().get(header::RANGE).and_then(|v| v.to_str().ok());
                        crate::files::send(file, range, 0).await.unwrap()
                    }
                }),
            )
            .route("/echo", get(echo));
        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
        let (cert, key) = (folder.path().join("cert.pem"), folder.path().join("key.pem"));
        std::fs::write(&cert, made.cert.pem()).unwrap();
        std::fs::write(&key, made.signing_key.serialize_pem()).unwrap();
        let https = Https::new(https_handler(router), folder.path());
        https
            .apply(HttpsConfig {
                mode: HttpsMode::Cert,
                host: "127.0.0.1".into(),
                port: 0,
                cert_file: cert,
                key_file: key,
                ..HttpsConfig::default()
            })
            .await
            .unwrap();
        let addr = https.addr().await.unwrap();
        Port { _https: https, _folder: folder, addr, root: made.cert.der().to_vec() }
    }

    /// A TLS connection to the port that offers `alpn`, and what the server chose.
    async fn connect(port: &Port, alpn: &[&[u8]]) -> (TlsStream<tokio::net::TcpStream>, Option<Vec<u8>>) {
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(port.root.clone())).unwrap();
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let mut config = ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        config.alpn_protocols = alpn.iter().map(|a| a.to_vec()).collect();
        let tcp = tokio::net::TcpStream::connect(port.addr).await.unwrap();
        let name = ServerName::try_from("localhost").unwrap();
        let tls = TlsConnector::from(Arc::new(config)).connect(name, tcp).await.unwrap();
        let chosen = tls.get_ref().1.alpn_protocol().map(<[u8]>::to_vec);
        (tls, chosen)
    }

    fn get_request(path: &str, range: Option<&str>) -> http::Request<Empty<Bytes>> {
        let builder = http::Request::get(format!("https://localhost{path}"));
        let builder = match range {
            Some(range) => builder.header(header::RANGE, range),
            None => builder,
        };
        builder.body(Empty::new()).unwrap()
    }

    #[tokio::test]
    async fn http2_is_offered_and_serves_a_page_and_a_ranged_file() {
        let port = port().await;
        let (tls, chosen) = connect(&port, &[b"h2", b"http/1.1"]).await;
        assert_eq!(chosen.as_deref(), Some(&b"h2"[..]), "the server picks HTTP/2 when it's offered");
        let (mut send, connection) = client2::handshake(TokioExecutor::new(), TokioIo::new(tls)).await.unwrap();
        tokio::spawn(connection);

        let page = send.send_request(get_request("/", None)).await.unwrap();
        assert_eq!((page.status(), page.version()), (StatusCode::OK, Version::HTTP_2));
        assert_eq!(page.into_body().collect().await.unwrap().to_bytes(), PAGE.as_bytes());

        // Two ranges at once on the one connection: HTTP/2 carries them side by side.
        let (a, b) = tokio::join!(
            send.clone().send_request(get_request("/file", Some("bytes=100000-199999"))),
            send.clone().send_request(get_request("/file", Some("bytes=-10"))),
        );
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!((a.status(), a.version()), (StatusCode::PARTIAL_CONTENT, Version::HTTP_2));
        assert_eq!(a.headers()[header::CONTENT_RANGE], "bytes 100000-199999/300000");
        let a = a.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(a.len(), 100_000);
        assert!(a.iter().enumerate().all(|(i, x)| usize::from(*x) == (100_000 + i) % 251));
        assert_eq!(b.headers()[header::CONTENT_RANGE], "bytes 299990-299999/300000");
        assert_eq!(b.into_body().collect().await.unwrap().to_bytes().len(), 10);
    }

    #[tokio::test]
    async fn http1_still_works_with_upgrades() {
        let port = port().await;
        let offers: [&[&[u8]]; 2] = [&[b"http/1.1"], &[]];
        for alpn in offers {
            let (tls, chosen) = connect(&port, alpn).await;
            assert_eq!(chosen.as_deref(), alpn.first().copied());
            let (mut send, connection) = client1::handshake(TokioIo::new(tls)).await.unwrap();
            tokio::spawn(connection.with_upgrades());

            let page = send.send_request(get_request("/", None)).await.unwrap();
            assert_eq!((page.status(), page.version()), (StatusCode::OK, Version::HTTP_11));
            assert_eq!(page.into_body().collect().await.unwrap().to_bytes(), PAGE.as_bytes());
            let part = send.send_request(get_request("/file", Some("bytes=0-9"))).await.unwrap();
            assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
            assert_eq!(part.into_body().collect().await.unwrap().to_bytes().len(), 10);

            let asked = http::Request::get("/echo")
                .header(header::HOST, "localhost")
                .header(header::CONNECTION, "upgrade")
                .header(header::UPGRADE, "echo")
                .body(Empty::<Bytes>::new())
                .unwrap();
            let switched = send.send_request(asked).await.unwrap();
            assert_eq!(switched.status(), StatusCode::SWITCHING_PROTOCOLS);
            let mut io = TokioIo::new(hyper::upgrade::on(switched).await.unwrap());
            io.write_all(b"hello").await.unwrap();
            let mut back = [0u8; 5];
            io.read_exact(&mut back).await.unwrap();
            assert_eq!(&back, b"hello");
        }
    }

    #[tokio::test]
    async fn a_connection_that_says_nothing_after_its_handshake_is_closed() {
        let port = port().await;
        let (mut tls, _) = connect(&port, &[b"h2", b"http/1.1"]).await;
        tokio::time::pause();
        let mut buf = [0u8; 16];
        // The header-read timeout is fifteen seconds; time is paused, so this doesn't wait that long.
        let read = tokio::time::timeout(Duration::from_secs(60), tls.read(&mut buf)).await;
        assert!(matches!(read, Ok(Ok(0)) | Ok(Err(_))), "{read:?}");
    }

    #[tokio::test]
    async fn the_home_port_keeps_to_the_connection_limits() {
        // No room at all for the internet leaves the home network's reserve; this computer counts as home.
        let limits = wms_remote::connlimit::ConnLimit::new(0, 0);
        let listener = bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = listener.local_addr().unwrap();
        let router = Router::new().route("/", get(|| async { Html(PAGE) }));
        tokio::spawn(serve(listener, router, Some(limits.clone()), std::future::pending()));
        let mut held = Vec::new();
        for _ in 0..wms_remote::connlimit::HOME_RESERVE {
            held.push(tokio::net::TcpStream::connect(addr).await.unwrap());
        }
        for _ in 0..200 {
            if limits.open() == wms_remote::connlimit::HOME_RESERVE {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(limits.open(), wms_remote::connlimit::HOME_RESERVE);
        // One more is refused with a reset at once, rather than left waiting.
        let mut refused = tokio::net::TcpStream::connect(addr).await.unwrap();
        let mut buf = [0u8; 1];
        let read = tokio::time::timeout(Duration::from_secs(5), refused.read(&mut buf)).await;
        assert!(matches!(read, Ok(Ok(0)) | Ok(Err(_))), "{read:?}");
        // The ones let in are answered.
        let mut first = held.remove(0);
        first.write_all(b"GET / HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n").await.unwrap();
        let mut answer = String::new();
        first.read_to_string(&mut answer).await.unwrap();
        assert!(answer.starts_with("HTTP/1.1 200") && answer.ends_with(PAGE), "{answer}");
        // A closed connection gives its place back.
        drop(held);
        for _ in 0..200 {
            if limits.open() == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(limits.open(), 0);
    }
}
