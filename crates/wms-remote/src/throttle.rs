// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A bandwidth limit on one response, in bits per second.
//!
//! Players read ahead, so the first two seconds' worth goes out at once and only after that does
//! the limit bite. The HTTP layer wraps a response body with [`ThrottledBody`] (or uses
//! [`Throttle`] on its own to pace writes of any other kind). A body that is dropped, which is
//! what happens when the listener stops or the client goes, stops waiting at once.

use std::{
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use bytes::{Buf, Bytes};
use http_body::{Body, Frame, SizeHint};
use pin_project_lite::pin_project;
use tokio::time::{Instant, Sleep};

/// Data sent without waiting.
pub const BURST: Duration = Duration::from_secs(2);

/// The biggest piece sent at one time.
pub const CHUNK: usize = 64 << 10;

/// A token bucket for one response: how many bytes are due by now.
#[derive(Debug, Clone)]
pub struct Throttle {
    rate: u64, // bytes per second
    start: Instant,
    sent: u64,
}

impl Throttle {
    /// A limit of `bits_per_sec`, or `None` for zero, which means no limit.
    pub fn new(bits_per_sec: u64) -> Option<Throttle> {
        let rate = bits_per_sec / 8;
        (rate > 0).then(|| Throttle { rate, start: Instant::now(), sent: 0 })
    }

    /// Like [`Throttle::new`] but counting from `start`, so tests can use paused time.
    pub fn starting_at(bits_per_sec: u64, start: Instant) -> Option<Throttle> {
        let rate = bits_per_sec / 8;
        (rate > 0).then_some(Throttle { rate, start, sent: 0 })
    }

    /// How long to wait before `n` more bytes may go out, counting the head start.
    pub fn delay_for(&self, n: usize, now: Instant) -> Duration {
        let due = Duration::from_secs_f64((self.sent + n as u64) as f64 / self.rate as f64).saturating_sub(BURST);
        due.saturating_sub(now.saturating_duration_since(self.start))
    }

    /// Notes that `n` bytes went out.
    pub fn sent(&mut self, n: usize) {
        self.sent += n as u64;
    }

    /// Waits until `n` more bytes are due, then counts them as sent.
    pub async fn pace(&mut self, n: usize) {
        let wait = self.delay_for(n, Instant::now());
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        self.sent(n);
    }
}

pin_project! {
    /// A response body that sends at no more than a given rate. Data comes out in pieces of at
    /// most 64 KB, each when it is due.
    pub struct ThrottledBody<B> {
        #[pin]
        inner: B,
        throttle: Option<Throttle>,
        // The rest of a frame that was cut, and the wait for the piece after it.
        pending: Option<Bytes>,
        #[pin]
        sleep: Option<Sleep>,
        ready: Option<Bytes>,
    }
}

impl<B> ThrottledBody<B> {
    /// Limits `inner` to `bits_per_sec`; zero means no limit and the body goes through untouched.
    pub fn new(inner: B, bits_per_sec: u64) -> ThrottledBody<B> {
        ThrottledBody { inner, throttle: Throttle::new(bits_per_sec), pending: None, sleep: None, ready: None }
    }
}

impl<B> Body for ThrottledBody<B>
where
    B: Body,
    B::Data: Buf,
{
    type Data = Bytes;
    type Error = B::Error;

    fn poll_frame(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, B::Error>>> {
        let mut this = self.project();
        let Some(throttle) = this.throttle.as_mut() else {
            return match this.inner.poll_frame(cx) {
                Poll::Ready(Some(Ok(f))) => Poll::Ready(Some(Ok(f.map_data(|mut d| d.copy_to_bytes(d.remaining()))))),
                Poll::Ready(Some(Err(e))) => Poll::Ready(Some(Err(e))),
                Poll::Ready(None) => Poll::Ready(None),
                Poll::Pending => Poll::Pending,
            };
        };
        loop {
            // A piece that has waited its turn goes out.
            if let Some(s) = this.sleep.as_mut().as_pin_mut() {
                if std::future::Future::poll(s, cx).is_pending() {
                    return Poll::Pending;
                }
                this.sleep.set(None);
                if let Some(piece) = this.ready.take() {
                    throttle.sent(piece.len());
                    return Poll::Ready(Some(Ok(Frame::data(piece))));
                }
            }
            // Cut the next piece from what is left of the last frame, or ask for a new frame.
            let piece = if let Some(rest) = this.pending.as_mut() {
                let n = rest.len().min(CHUNK);
                let piece = rest.split_to(n);
                if rest.is_empty() {
                    *this.pending = None;
                }
                piece
            } else {
                match this.inner.as_mut().poll_frame(cx) {
                    Poll::Pending => return Poll::Pending,
                    Poll::Ready(None) => return Poll::Ready(None),
                    Poll::Ready(Some(Err(e))) => return Poll::Ready(Some(Err(e))),
                    Poll::Ready(Some(Ok(frame))) => match frame.into_data() {
                        Ok(mut data) => {
                            let mut all = data.copy_to_bytes(data.remaining());
                            let n = all.len().min(CHUNK);
                            let piece = all.split_to(n);
                            if !all.is_empty() {
                                *this.pending = Some(all);
                            }
                            piece
                        }
                        // Trailers cost nothing.
                        Err(frame) => match frame.into_trailers() {
                            Ok(t) => return Poll::Ready(Some(Ok(Frame::trailers(t)))),
                            Err(_) => continue,
                        },
                    },
                }
            };
            if piece.is_empty() {
                continue;
            }
            let wait = throttle.delay_for(piece.len(), Instant::now());
            if wait.is_zero() {
                throttle.sent(piece.len());
                return Poll::Ready(Some(Ok(Frame::data(piece))));
            }
            *this.ready = Some(piece);
            this.sleep.set(Some(tokio::time::sleep(wait)));
        }
    }

    fn is_end_stream(&self) -> bool {
        self.pending.is_none() && self.ready.is_none() && self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        let mut h = SizeHint::default();
        let inner = self.inner.size_hint();
        let extra =
            self.pending.as_ref().map_or(0, |b| b.len() as u64) + self.ready.as_ref().map_or(0, |b| b.len() as u64);
        h.set_lower(inner.lower() + extra);
        if let Some(u) = inner.upper() {
            h.set_upper(u + extra);
        }
        h
    }
}
