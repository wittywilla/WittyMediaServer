// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A bandwidth limit on one response, in bits per second.
//!
//! Players read ahead, so the first two seconds' worth goes out at once and only after that does
//! the limit bite. The HTTP layer sends a file with [`FileBody`], which waits for each piece's turn
//! before reading it, wraps any other response body with [`ThrottledBody`], or uses [`Throttle`]
//! on its own to pace writes of any other kind. A body that is dropped, which is what happens when
//! the listener stops or the client goes, stops waiting at once.

use std::{
    fs::File,
    future::Future,
    io::{self, Read},
    pin::Pin,
    task::{Context, Poll, ready},
    time::Duration,
};

use bytes::{Buf, Bytes, BytesMut};
use http_body::{Body, Frame, SizeHint};
use pin_project_lite::pin_project;
use tokio::{
    task::JoinHandle,
    time::{Instant, Sleep},
};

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

// ---------------------------------------------------------------- files

/// How many emptied buffers a file body keeps for its next pieces. Two pieces can be on their way
/// at once (one being written, one waiting behind it), so a third and fourth are spare.
const KEEP: usize = 4;

/// A few piece-sized buffers, used again once the pieces cut from them have been sent.
///
/// A piece is handed on without being copied: it is the front of a buffer, frozen. When the
/// connection has sent it and let it go, the buffer is whole again and the next read goes into the
/// same memory. A buffer is only made when every kept one still has a piece out.
#[derive(Debug, Default)]
struct Buffers {
    spare: Vec<BytesMut>,
    made: usize,
}

impl Buffers {
    /// A buffer with room for `want` bytes: a kept one whose pieces are all gone, or a new one.
    fn take(&mut self, want: usize) -> BytesMut {
        if let Some(i) = self.spare.iter_mut().position(|b| b.try_reclaim(want)) {
            return self.spare.swap_remove(i);
        }
        self.made += 1;
        BytesMut::with_capacity(want.max(CHUNK))
    }

    /// Cuts the first `n` bytes off as a piece and keeps what is left of the buffer for later.
    fn piece(&mut self, mut buffer: BytesMut, n: usize) -> Bytes {
        buffer.truncate(n);
        let piece = buffer.split().freeze();
        if self.spare.len() < KEEP {
            self.spare.push(buffer);
        }
        piece
    }
}

/// What reading one piece gives back: the file and the buffer, to be used again, and how it went.
type Reading = (File, BytesMut, io::Result<usize>);

/// Reads up to `want` bytes into `buffer` on the blocking pool's thread. The buffer is cleared
/// first, so the read goes straight into its memory, with no second copy.
fn read_piece(mut file: File, mut buffer: BytesMut, want: usize) -> Reading {
    buffer.clear();
    buffer.resize(want, 0);
    let mut filled = 0;
    let result = loop {
        match file.read(&mut buffer[filled..]) {
            Ok(0) => break Ok(filled),
            Ok(n) => {
                filled += n;
                if filled == want {
                    break Ok(filled);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => break Err(e),
        }
    };
    (file, buffer, result)
}

pin_project! {
    /// A part of a file as a response body, at no more than a given rate.
    ///
    /// The file is read in pieces of at most 64 KB, and a piece is read only when it is due, so a
    /// paced response holds no more than a piece or two in memory however slow the limit. Pieces
    /// go into a few buffers that are used again once the connection has sent them: a long file
    /// makes no new buffer for each piece, and its bytes are never copied from one buffer to
    /// another on their way out. Reading happens on the blocking pool, as all file reading in the
    /// server does.
    pub struct FileBody {
        file: Option<File>,
        left: u64,
        throttle: Option<Throttle>,
        buffers: Buffers,
        reading: Option<JoinHandle<Reading>>,
        #[pin]
        sleep: Option<Sleep>,
    }
}

impl std::fmt::Debug for FileBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileBody").field("left", &self.left).field("paced", &self.throttle.is_some()).finish()
    }
}

impl FileBody {
    /// Sends `length` bytes of `file` from where it stands now, at no more than `bits_per_sec`
    /// (zero means no limit). Seek the file to the start of the part first.
    pub fn new(file: File, length: u64, bits_per_sec: u64) -> FileBody {
        FileBody::paced(file, length, Throttle::new(bits_per_sec))
    }

    /// Like [`FileBody::new`], with a [`Throttle`] made beforehand (tests use one counting from
    /// paused time), or none for no limit.
    pub fn paced(file: File, length: u64, throttle: Option<Throttle>) -> FileBody {
        FileBody { file: Some(file), left: length, throttle, buffers: Buffers::default(), reading: None, sleep: None }
    }

    /// How many buffers the body has made so far. However long the file, this stays at one or two
    /// when pieces are let go once sent.
    pub fn buffers_made(&self) -> usize {
        self.buffers.made
    }
}

impl Body for FileBody {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        let mut this = self.project();
        loop {
            // A piece being read comes back with the file and its buffer.
            if let Some(reading) = this.reading.as_mut() {
                let done = ready!(Pin::new(reading).poll(cx));
                *this.reading = None;
                let (file, buffer, result) = match done {
                    Ok(done) => done,
                    Err(e) => {
                        *this.left = 0;
                        return Poll::Ready(Some(Err(io::Error::other(e))));
                    }
                };
                *this.file = Some(file);
                let n = match result {
                    Ok(0) => {
                        // The file is shorter than it was when the answer was begun.
                        *this.left = 0;
                        return Poll::Ready(Some(Err(io::ErrorKind::UnexpectedEof.into())));
                    }
                    Ok(n) => n,
                    Err(e) => {
                        *this.left = 0;
                        return Poll::Ready(Some(Err(e)));
                    }
                };
                *this.left -= n as u64;
                if let Some(throttle) = this.throttle.as_mut() {
                    throttle.sent(n);
                }
                return Poll::Ready(Some(Ok(Frame::data(this.buffers.piece(buffer, n)))));
            }
            if *this.left == 0 {
                return Poll::Ready(None);
            }
            let want = usize::try_from(*this.left).map_or(CHUNK, |left| left.min(CHUNK));
            // The next piece is read only once it is due.
            if let Some(sleep) = this.sleep.as_mut().as_pin_mut() {
                ready!(sleep.poll(cx));
                this.sleep.set(None);
            } else if let Some(throttle) = this.throttle.as_ref() {
                let wait = throttle.delay_for(want, Instant::now());
                if !wait.is_zero() {
                    this.sleep.set(Some(tokio::time::sleep(wait)));
                    continue;
                }
            }
            let Some(file) = this.file.take() else {
                return Poll::Ready(None);
            };
            let buffer = this.buffers.take(want);
            *this.reading = Some(tokio::task::spawn_blocking(move || read_piece(file, buffer, want)));
        }
    }

    fn is_end_stream(&self) -> bool {
        self.left == 0 && self.reading.is_none()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.left)
    }
}
