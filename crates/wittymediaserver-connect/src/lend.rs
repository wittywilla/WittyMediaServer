// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Keeping what this server lends as a relay to the speed its owner chose.
//!
//! libp2p's relay limits how long a connection through it lasts and how much it carries, and passes bytes on as fast as
//! they come. So the pace is kept one layer below: everything read from a computer that has a connection through this
//! relay is counted, and the next read waits until it's paid for. The sender feels that as a slow line, as on any
//! other. Computers with no such connection, which is nearly always everyone, aren't slowed or counted.

use std::{
    collections::HashMap,
    io,
    pin::Pin,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll},
    time::{Duration, Instant},
};

use futures::{AsyncRead, AsyncWrite};
use libp2p::{
    PeerId,
    core::muxing::{StreamMuxer, StreamMuxerBox, StreamMuxerEvent, SubstreamBox},
};
use tokio::time::Sleep;

use crate::forward::Pace;

/// The connections through this relay, and the pace everything in them keeps together.
#[derive(Debug)]
pub struct Lent {
    /// What one connection is given, in kilobits a second (0: no limit).
    each_kbps: u32,
    /// What all of them are given together (0: no limit).
    total_kbps: u32,
    any: AtomicBool,
    peers: Mutex<HashMap<PeerId, Share>>,
    total: Pace,
}

/// One computer's connections through this relay.
#[derive(Debug, Default)]
struct Share {
    connections: u32,
    pace: Pace,
}

impl Lent {
    /// With no connection yet.
    pub fn new(each_kbps: u32, total_kbps: u32) -> Arc<Lent> {
        let (any, peers, total) = Default::default();
        Arc::new(Lent { each_kbps, total_kbps, any, peers, total })
    }

    fn peers(&self) -> MutexGuard<'_, HashMap<PeerId, Share>> {
        self.peers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Two computers are connected through this relay.
    pub fn opened(&self, ends: [PeerId; 2]) {
        let mut peers = self.peers();
        for peer in ends {
            peers.entry(peer).or_default().connections += 1;
        }
        self.any.store(true, Ordering::Relaxed);
    }

    /// Their connection has ended.
    pub fn closed(&self, ends: [PeerId; 2]) {
        let mut peers = self.peers();
        for peer in ends {
            if let Some(share) = peers.get_mut(&peer) {
                share.connections = share.connections.saturating_sub(1);
            }
        }
        peers.retain(|_, share| share.connections > 0);
        self.any.store(!peers.is_empty(), Ordering::Relaxed);
    }

    /// A computer has gone, and everything it had with it.
    pub fn gone(&self, peer: &PeerId) {
        let mut peers = self.peers();
        peers.remove(peer);
        self.any.store(!peers.is_empty(), Ordering::Relaxed);
    }

    /// Counts `bytes` that came from `peer`, and says how long to wait before reading more.
    fn wait_for(&self, peer: &PeerId, bytes: usize) -> Duration {
        if !self.any.load(Ordering::Relaxed) {
            return Duration::ZERO;
        }
        let now = Instant::now();
        let peers = self.peers();
        // Each connection has two ends, and each end is read from: every byte is counted once.
        let Some(share) = peers.get(peer) else { return Duration::ZERO };
        let own = share.pace.wait_for(bytes, self.each_kbps.saturating_mul(share.connections), now);
        own.max(self.total.wait_for(bytes, self.total_kbps, now))
    }
}

/// A connection to `peer` whose streams keep to the pace while it uses this relay.
pub fn paced(peer: PeerId, connection: StreamMuxerBox, lent: Arc<Lent>) -> StreamMuxerBox {
    StreamMuxerBox::new(Paced { inner: connection, peer, lent })
}

struct Paced {
    inner: StreamMuxerBox,
    peer: PeerId,
    lent: Arc<Lent>,
}

impl Paced {
    fn stream(&self, inner: SubstreamBox) -> PacedStream<SubstreamBox> {
        PacedStream { inner, peer: self.peer, lent: self.lent.clone(), wait: None }
    }
}

impl StreamMuxer for Paced {
    type Substream = PacedStream<SubstreamBox>;
    type Error = io::Error;

    fn poll_inbound(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<Self::Substream>> {
        let polled = Pin::new(&mut self.inner).poll_inbound(cx);
        polled.map_ok(|stream| self.stream(stream))
    }

    fn poll_outbound(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<Self::Substream>> {
        let polled = Pin::new(&mut self.inner).poll_outbound(cx);
        polled.map_ok(|stream| self.stream(stream))
    }

    fn poll_close(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_close(cx)
    }

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<StreamMuxerEvent>> {
        Pin::new(&mut self.inner).poll(cx)
    }
}

/// A stream whose next read waits until what was read before is paid for.
struct PacedStream<S> {
    inner: S,
    peer: PeerId,
    lent: Arc<Lent>,
    wait: Option<Pin<Box<Sleep>>>,
}

impl<S: AsyncRead + Unpin> AsyncRead for PacedStream<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut [u8]) -> Poll<io::Result<usize>> {
        if let Some(wait) = &mut self.wait {
            if wait.as_mut().poll(cx).is_pending() {
                return Poll::Pending;
            }
            self.wait = None;
        }
        let read = Pin::new(&mut self.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(n)) = read {
            let wait = self.lent.wait_for(&self.peer, n);
            if !wait.is_zero() {
                self.wait = Some(Box::pin(tokio::time::sleep(wait)));
            }
        }
        read
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for PacedStream<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_close(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_close(cx)
    }
}

#[cfg(test)]
mod tests {
    use futures::AsyncReadExt;

    use super::*;

    #[test]
    fn only_those_connected_through_the_relay_are_counted() {
        let lent = Lent::new(800, 1600);
        let (a, b, c) = (PeerId::random(), PeerId::random(), PeerId::random());
        // 800 kbit/s is 100,000 bytes a second, and two seconds' worth go at once.
        assert_eq!(lent.wait_for(&a, 1_000_000), Duration::ZERO, "no connection yet");
        lent.opened([a, b]);
        assert_eq!(lent.wait_for(&c, 1_000_000), Duration::ZERO, "someone else");
        assert_eq!(lent.wait_for(&a, 200_000), Duration::ZERO);
        let wait = lent.wait_for(&a, 100_000);
        assert!(wait > Duration::from_millis(800) && wait <= Duration::from_secs(1), "{wait:?}");
        // The other end has a pace of its own, within what everyone has together: 200,000 bytes a second.
        let wait = lent.wait_for(&b, 200_000);
        assert!(wait > Duration::from_millis(300) && wait <= Duration::from_millis(500), "{wait:?}");
        lent.closed([a, b]);
        assert_eq!(lent.wait_for(&a, 1_000_000), Duration::ZERO, "ended");
        lent.opened([a, b]);
        lent.gone(&a);
        assert_eq!(lent.wait_for(&a, 1_000_000), Duration::ZERO, "gone");
    }

    #[tokio::test]
    async fn a_stream_is_read_no_faster_than_the_pace() {
        let lent = Lent::new(800, 0);
        let (peer, other) = (PeerId::random(), PeerId::random());
        lent.opened([peer, other]);
        let inner = futures::io::Cursor::new(vec![7_u8; 260_000]);
        let mut stream = PacedStream { inner, peer, lent, wait: None };
        let (began, mut read) = (Instant::now(), Vec::new());
        stream.read_to_end(&mut read).await.expect("read");
        assert_eq!(read.len(), 260_000);
        let took = began.elapsed();
        assert!(took >= Duration::from_millis(300), "{took:?}");
    }
}
