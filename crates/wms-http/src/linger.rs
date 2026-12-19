// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A connection's stream that doesn't let go in the middle of what the sender is still sending.
//!
//! When the server answers a request before its body has all arrived (a file that is too large, or not wanted) and
//! closes, a connection closed with unread data in it is reset on some systems (Windows), and the reset throws away
//! the answer before the sender has read it. So a stream dropped before the sender was seen to finish keeps reading
//! and throwing away for a moment, on its own short task, and is closed after that. A connection the sender closed
//! itself is dropped at once, with no task.

use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};

/// The most that is read and thrown away after the server is done with a connection.
const MOST: u64 = 64 << 20;
/// The longest that is spent on it.
const TIME: Duration = Duration::from_secs(3);

/// A stream that lingers when dropped before the sender finished. Reads and writes are the stream's own.
pub(crate) struct Linger<S: AsyncRead + Unpin + Send + 'static> {
    inner: Option<S>,
    /// The sender was seen to end, or the stream failed: nothing more is coming.
    ended: bool,
}

impl<S: AsyncRead + Unpin + Send + 'static> Linger<S> {
    pub fn new(stream: S) -> Self {
        Linger { inner: Some(stream), ended: false }
    }

    fn stream(&mut self) -> io::Result<&mut S> {
        self.inner.as_mut().ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "the stream is gone"))
    }
}

impl<S: AsyncRead + Unpin + Send + 'static> Drop for Linger<S> {
    fn drop(&mut self) {
        let Some(mut stream) = self.inner.take().filter(|_| !self.ended) else { return };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        runtime.spawn(async move {
            let _ = tokio::time::timeout(TIME, async {
                let mut gone = (&mut stream).take(MOST);
                let _ = tokio::io::copy(&mut gone, &mut tokio::io::sink()).await;
            })
            .await;
        });
    }
}

impl<S: AsyncRead + Unpin + Send + 'static> AsyncRead for Linger<S> {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let me = self.get_mut();
        let before = buf.filled().len();
        let polled = Pin::new(me.stream()?).poll_read(cx, buf);
        match &polled {
            Poll::Ready(Ok(())) if buf.filled().len() == before => me.ended = true,
            Poll::Ready(Err(_)) => me.ended = true,
            _ => {}
        }
        polled
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin + Send + 'static> AsyncWrite for Linger<S> {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, data: &[u8]) -> Poll<io::Result<usize>> {
        let me = self.get_mut();
        Pin::new(me.stream()?).poll_write(cx, data)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let me = self.get_mut();
        Pin::new(me.stream()?).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let me = self.get_mut();
        Pin::new(me.stream()?).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let me = self.get_mut();
        Pin::new(me.stream()?).poll_write_vectored(cx, data)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.as_ref().is_some_and(AsyncWrite::is_write_vectored)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    /// The server answers and lets go while the sender is still sending; the sender can read the answer.
    #[tokio::test]
    async fn a_sender_still_sending_reads_the_answer() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = Linger::new(stream);
            let mut first = [0u8; 16];
            stream.read_exact(&mut first).await.unwrap();
            stream.write_all(b"no thanks").await.unwrap();
            stream.shutdown().await.unwrap();
        });
        let mut client = TcpStream::connect(address).await.unwrap();
        client.write_all(&[1u8; 16]).await.unwrap();
        server.await.unwrap();
        // More comes after the server let go.
        for _ in 0..64 {
            let _ = client.write_all(&[2u8; 64 << 10]).await;
        }
        let mut answer = Vec::new();
        client.read_to_end(&mut answer).await.unwrap();
        assert_eq!(answer, b"no thanks");
    }
}
