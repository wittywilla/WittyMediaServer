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
    server::{conn::auto, graceful::GracefulShutdown},
    service::TowerToHyperService,
};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::{net::TcpListener, sync::Semaphore};
use tower::ServiceExt;

use crate::Peer;

/// The most connections open at once. Past it, new ones wait to be accepted.
pub const MAX_CONNECTIONS: usize = 512;

/// How long open requests get to finish when the server stops.
const GOODBYE: Duration = Duration::from_secs(10);

/// Opens `address`. `[::]` answers on IPv4 as well on every system, and where there's no IPv6, on IPv4 alone.
pub fn bind(address: SocketAddr) -> io::Result<TcpListener> {
    match open(address) {
        Err(error)
            if address.is_ipv6() && address.ip().is_unspecified() && error.kind() != io::ErrorKind::AddrInUse =>
        {
            open((Ipv4Addr::UNSPECIFIED, address.port()).into())
        }
        opened => opened,
    }
}

fn open(address: SocketAddr) -> io::Result<TcpListener> {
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
    TcpListener::from_std(socket.into())
}

/// The way connections are spoken to, on either port.
fn builder() -> auto::Builder<TokioExecutor> {
    let mut http = auto::Builder::new(TokioExecutor::new());
    // Someone who opens a connection and says nothing doesn't keep it. The buffers are what a connection costs in
    // memory, so they're small: headers fit, and bodies are streamed through them.
    http.http1().timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(15)).max_buf_size(32 << 10);
    http.http2()
        .timer(TokioTimer::new())
        .keep_alive_interval(Duration::from_secs(60))
        .max_concurrent_streams(64)
        .initial_connection_window_size(256 << 10)
        .initial_stream_window_size(64 << 10)
        .max_send_buf_size(64 << 10)
        .max_header_list_size(32 << 10);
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
                http.serve_connection_with_upgrades(TokioIo::new(stream), TowerToHyperService::new(router));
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
    let http = builder();
    let open = GracefulShutdown::new();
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
        let connection = http.serve_connection_with_upgrades(TokioIo::new(stream), TowerToHyperService::new(router));
        let connection = open.watch(connection.into_owned());
        tokio::spawn(async move {
            let _place = place;
            if let Err(error) = connection.await {
                tracing::debug!(%error, "a connection ended badly");
            }
        });
    }
    drop(listener);
    if tokio::time::timeout(GOODBYE, open.shutdown()).await.is_err() {
        tracing::warn!("some requests were cut off");
    }
}
