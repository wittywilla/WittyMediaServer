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

use crate::Peer;

/// The most connections open at once. Past it, new ones wait to be accepted.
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

/// The way connections are spoken to, on either port: HTTP/1.1 only. HTTP/2 stays out of the program (it's about half
/// a megabyte), and the encrypted port offers only HTTP/1.1 in its TLS handshake to match.
fn builder() -> http1::Builder {
    let mut http = http1::Builder::new();
    // Someone who opens a connection and says nothing doesn't keep it. The buffers are what a connection costs in
    // memory, so they're small: headers fit, and bodies are streamed through them.
    http.timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(15)).max_buf_size(32 << 10);
    http
}

/// What the encrypted port does with each connection that has finished its handshake: the same answers as the home
/// port, from the same router.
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
            let connection =
                http.serve_connection(TokioIo::new(stream), TowerToHyperService::new(router)).with_upgrades();
            tokio::select! {
                done = connection => {
                    if let Err(error) = done {
                        tracing::debug!(%error, "an encrypted connection ended badly");
                    }
                }
                // The port was closed or changed: what is open is let go.
                _ = closing.changed() => {}
            }
        });
    })
}

/// Answers on `listener` until `stop` is done, then lets open requests finish.
pub async fn serve(listener: TcpListener, router: Router, stop: impl Future<Output = ()>) {
    // HTTP/1.1, and HTTP/2 for whoever starts with it: the apps, and browsers over TLS. One connection then carries
    // a page's many requests at once.
    let mut http = auto::Builder::new(TokioExecutor::new());
    // Someone who opens a connection and says nothing doesn't keep it. The buffers are what a connection costs in
    // memory, so they're small: headers fit, and bodies are streamed through them.
    http.http1().timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(15)).max_buf_size(32 << 10);
    // The same for HTTP/2: a few streams at once, small windows, and a quiet connection is asked if it's still there.
    http.http2()
        .timer(TokioTimer::new())
        .max_concurrent_streams(64)
        .initial_stream_window_size(64 << 10)
        .initial_connection_window_size(256 << 10)
        .max_send_buf_size(64 << 10)
        .max_header_list_size(32 << 10)
        .keep_alive_interval(Some(Duration::from_secs(30)))
        .keep_alive_timeout(Duration::from_secs(15));
    // Stopping: every open connection is told to finish what it's answering and close. Each holds a place in `room`
    // until it's gone, so all the places coming back means everything finished.
    let (closing, _) = watch::channel(false);
    let room = Arc::new(Semaphore::new(MAX_CONNECTIONS));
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
        let _ = stream.set_nodelay(true);
        let router = router.clone().map_request(move |mut request: Request<Incoming>| {
            request.extensions_mut().insert(Peer(peer));
            request.map(Body::new)
        });
        let connection =
            http.serve_connection_with_upgrades(TokioIo::new(stream), TowerToHyperService::new(router)).into_owned();
        let mut told = closing.subscribe();
        tokio::spawn(async move {
            let _place = place;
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
    let all = room.acquire_many(MAX_CONNECTIONS as u32);
    if tokio::time::timeout(GOODBYE, all).await.is_err() {
        tracing::warn!("some requests were cut off");
    }
}
