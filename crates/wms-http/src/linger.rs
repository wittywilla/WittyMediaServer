// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Ending a connection so that its last answer arrives. A request can be refused while its body is still being sent.
//! A system that closes a connection with unread data in it resets it, and Windows then throws the answer away at the
//! sender's end before it's read. So our side is closed first, and what still arrives is read and dropped for a moment.

use std::{
    future::Future,
    io::{self, IoSlice},
    pin::Pin,
    task::{Context, Poll, ready},
    time::Duration,
};

use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    time::{Instant, Sleep, sleep_until},
};

/// How long nothing may arrive before the connection is let go, and the longest it's held in all.
const QUIET: Duration = Duration::from_millis(500);
const LONGEST: Duration = Duration::from_secs(5);

/// A connection that ends in that way. It costs nothing until it ends.
#[derive(Debug)]
pub(crate) struct Lingering<T> {
    stream: T,
    ending: Option<Ending>,
}

#[derive(Debug)]
struct Ending {
    last: Instant,
    timer: Pin<Box<Sleep>>,
}

impl<T> Lingering<T> {
    pub fn new(stream: T) -> Self {
        Lingering { stream, ending: None }
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for Lingering<T> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl<T: AsyncRead + AsyncWrite + Unpin> AsyncWrite for Lingering<T> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let Lingering { stream, ending } = &mut *self;
        let ending = match ending {
            Some(ending) => ending,
            None => {
                ready!(Pin::new(&mut *stream).poll_shutdown(cx))?;
                let now = Instant::now();
                ending.insert(Ending { last: now + LONGEST, timer: Box::pin(sleep_until(now + QUIET)) })
            }
        };
        let mut room = [0; 4096];
        loop {
            let mut buf = ReadBuf::new(&mut room);
            match Pin::new(&mut *stream).poll_read(cx, &mut buf) {
                Poll::Ready(Ok(())) if !buf.filled().is_empty() => {
                    let now = Instant::now();
                    if now >= ending.last {
                        return Poll::Ready(Ok(()));
                    }
                    ending.timer.as_mut().reset((now + QUIET).min(ending.last));
                }
                // The other side has closed too, or is gone.
                Poll::Ready(_) => return Poll::Ready(Ok(())),
                Poll::Pending => return ending.timer.as_mut().poll(cx).map(Ok),
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};

    use super::*;

    #[tokio::test]
    async fn the_answer_arrives_though_the_sender_is_still_sending() {
        let (mut sender, server) = duplex(64);
        let mut server = Lingering::new(server);
        let ending = tokio::spawn(async move {
            server.write_all(b"no").await.unwrap();
            server.shutdown().await.unwrap();
        });
        // Far more than fits on the way: this ends only if somebody reads it.
        sender.write_all(&[7; 100_000]).await.unwrap();
        let mut answer = Vec::new();
        sender.read_to_end(&mut answer).await.unwrap();
        assert_eq!(answer, b"no");
        drop(sender);
        ending.await.unwrap();
    }

    #[tokio::test]
    async fn a_sender_that_says_nothing_more_isnt_waited_for() {
        let (_sender, server) = duplex(64);
        let started = Instant::now();
        Lingering::new(server).shutdown().await.unwrap();
        assert!((QUIET..LONGEST).contains(&started.elapsed()), "{:?}", started.elapsed());
    }

    #[tokio::test]
    async fn a_sender_that_never_stops_is_cut_off() {
        let (mut sender, server) = duplex(4096);
        let sending = tokio::spawn(async move { while sender.write_all(&[7; 512]).await.is_ok() {} });
        let started = Instant::now();
        let mut server = Lingering::new(server);
        server.shutdown().await.unwrap();
        drop(server);
        assert!(started.elapsed() < LONGEST * 2);
        sending.await.unwrap();
    }
}
