// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The stream's gatekeeper: counts scrambled packets and reads the guide going by.

use std::fmt;
use std::io::{self, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::demux::Demux;
use crate::packet::{PACKET_SIZE, PID_EIT, PID_NULL, PID_PSIP, parse_packet};
use crate::sync::{Carry, resync};
use crate::tables::{Event, parse_atsc_eit, parse_eit, parse_mgt};

/// How many packets a window of the scrambling count covers. A few stray bits must
/// not stop a clear channel.
pub const SCRAMBLE_WINDOW: usize = 2048;
/// How many scrambled packets within a window end a stream. A real encrypted
/// channel sets the bits on nearly all of its audio and video.
pub const SCRAMBLE_LIMIT: usize = 512;

/// The stream is encrypted, and the packets say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scrambled;

impl fmt::Display for Scrambled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the stream is scrambled")
    }
}

impl std::error::Error for Scrambled {}

/// Whether an I/O error is the guard stopping a scrambled stream.
#[must_use]
pub fn is_scrambled(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<Scrambled>())
}

fn scrambled_error() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, Scrambled)
}

#[derive(Default)]
struct Shared {
    fatal: AtomicBool,
    packets: AtomicU64,
}

/// A view of a [`Guard`] that can be held anywhere, such as another thread.
#[derive(Clone)]
pub struct GuardStatus(Arc<Shared>);

impl GuardStatus {
    /// Says why the guard stopped the stream, if it did.
    #[must_use]
    pub fn fatal(&self) -> Option<Scrambled> {
        self.0.fatal.load(Ordering::Relaxed).then_some(Scrambled)
    }

    /// Enough of the stream has gone by, unscrambled, to call it clear.
    #[must_use]
    pub fn verified(&self) -> bool {
        !self.0.fatal.load(Ordering::Relaxed) && self.0.packets.load(Ordering::Relaxed) >= SCRAMBLE_WINDOW as u64
    }
}

/// Watches a transport stream, passing nothing on itself: feed it what goes by.
///
/// It counts scrambled packets and stops the stream when it turns out to be
/// encrypted. It also collects the guide data going by, which costs almost nothing.
pub struct Guard {
    dem: Demux,
    carry: Carry,
    added: Vec<u16>,
    seen: usize,
    bad: usize,
    packets: u64,
    fatal: bool,
    shared: Arc<Shared>,
}

impl Default for Guard {
    fn default() -> Self {
        Self::new()
    }
}

impl Guard {
    /// A guard with nothing seen yet.
    #[must_use]
    pub fn new() -> Self {
        Self {
            dem: Demux::new(&[PID_EIT, PID_PSIP]),
            carry: Carry::new(),
            added: Vec::new(),
            seen: 0,
            bad: 0,
            packets: 0,
            fatal: false,
            shared: Arc::new(Shared::default()),
        }
    }

    /// A handle to ask whether the guard stopped the stream, from anywhere.
    #[must_use]
    pub fn status(&self) -> GuardStatus {
        GuardStatus(Arc::clone(&self.shared))
    }

    /// Says why the guard stopped the stream, if it did.
    #[must_use]
    pub const fn fatal(&self) -> Option<Scrambled> {
        if self.fatal { Some(Scrambled) } else { None }
    }

    /// Enough of the stream has gone by, unscrambled, to call it clear.
    #[must_use]
    pub const fn verified(&self) -> bool {
        !self.fatal && self.packets >= SCRAMBLE_WINDOW as u64
    }

    /// Looks at the next bytes of the stream, in pieces of any size, for scrambling only.
    pub fn inspect(&mut self, b: &[u8]) {
        self.inspect_inner(b, false, &mut |_| {});
    }

    /// Looks at the next bytes of the stream and calls `on_event` for each guide event in it.
    pub fn inspect_events(&mut self, b: &[u8], on_event: &mut dyn FnMut(Event)) {
        self.inspect_inner(b, true, on_event);
    }

    fn inspect_inner(&mut self, mut b: &[u8], wants: bool, on_event: &mut dyn FnMut(Event)) {
        if let Some(p) = self.carry.complete(&mut b) {
            self.packet(&p, wants, on_event);
        }
        while b.len() >= PACKET_SIZE {
            if b[0] != 0x47 {
                // Lost sync: look for the next packet start.
                b = resync(b);
                continue;
            }
            self.packet(&b[..PACKET_SIZE], wants, on_event);
            b = &b[PACKET_SIZE..];
        }
        self.carry.store(b);
    }

    fn packet(&mut self, p: &[u8], wants: bool, on_event: &mut dyn FnMut(Event)) {
        let Some(h) = parse_packet(p) else { return };
        if h.pid == PID_NULL {
            return;
        }
        self.seen += 1;
        self.packets += 1;
        self.shared.packets.store(self.packets, Ordering::Relaxed);
        if h.scrambled {
            self.bad += 1;
            if self.bad >= SCRAMBLE_LIMIT {
                self.fatal = true;
                self.shared.fatal.store(true, Ordering::Relaxed);
                return;
            }
        }
        if self.seen >= SCRAMBLE_WINDOW {
            self.seen = 0;
            self.bad = 0;
        }
        if h.pid == PID_EIT || h.pid == PID_PSIP || (wants && self.dem.is_wanted(h.pid)) {
            let added = &mut self.added;
            self.dem.feed(&h, |pid, s| section(pid, s, wants, added, on_event));
            for pid in self.added.drain(..) {
                self.dem.add(pid);
            }
        }
    }
}

fn section(pid: u16, s: &[u8], wants: bool, added: &mut Vec<u16>, on_event: &mut dyn FnMut(Event)) {
    if pid == PID_PSIP && s[0] == 0xc7 {
        added.extend(parse_mgt(s));
    } else if !wants {
    } else if s[0] == 0xcb {
        for e in parse_atsc_eit(s) {
            on_event(e);
        }
    } else if pid == PID_EIT {
        for e in parse_eit(s) {
            on_event(e);
        }
    }
}

/// Passes a transport stream through unchanged, while a [`Guard`] watches it. When
/// the stream turns out to be encrypted, reading fails with [`Scrambled`] (see
/// [`is_scrambled`]).
pub struct GuardReader<R> {
    inner: R,
    guard: Guard,
    on_event: Option<Box<dyn FnMut(Event) + Send>>,
}

impl<R: Read> GuardReader<R> {
    /// Watches `inner`.
    pub fn new(inner: R) -> Self {
        Self { inner, guard: Guard::new(), on_event: None }
    }

    /// Calls `f` for each guide event that goes by. Without it, guide data is not decoded.
    pub fn set_on_event(&mut self, f: impl FnMut(Event) + Send + 'static) {
        self.on_event = Some(Box::new(f));
    }

    /// A handle to ask whether the guard stopped the stream, from anywhere.
    #[must_use]
    pub fn status(&self) -> GuardStatus {
        self.guard.status()
    }

    /// Says why the guard stopped the stream, if it did.
    #[must_use]
    pub const fn fatal(&self) -> Option<Scrambled> {
        self.guard.fatal()
    }

    /// Enough of the stream has gone by, unscrambled, to call it clear.
    #[must_use]
    pub const fn verified(&self) -> bool {
        self.guard.verified()
    }

    /// The stream being watched, for a helper handing it to a server that watches it for itself.
    pub const fn get_ref(&self) -> &R {
        &self.inner
    }

    /// Gives back the stream being watched.
    pub fn into_inner(self) -> R {
        self.inner
    }
}

impl<R: Read> Read for GuardReader<R> {
    fn read(&mut self, p: &mut [u8]) -> io::Result<usize> {
        if self.guard.fatal {
            return Err(scrambled_error());
        }
        let n = self.inner.read(p)?;
        if n > 0 {
            match &mut self.on_event {
                Some(cb) => self.guard.inspect_events(&p[..n], &mut |e| cb(e)),
                None => self.guard.inspect(&p[..n]),
            }
            if self.guard.fatal {
                return Err(scrambled_error());
            }
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Rng, Stream, eit, eit_event, packet, short_event, with_pointer};
    use std::sync::Mutex;

    fn read_all_lossy(g: &mut GuardReader<Stream>, step: usize) -> (Vec<u8>, Option<io::Error>) {
        let mut out = Vec::new();
        let mut buf = vec![0u8; step];
        loop {
            match g.read(&mut buf) {
                Ok(0) => return (out, None),
                Ok(n) => out.extend_from_slice(&buf[..n]),
                Err(e) => return (out, Some(e)),
            }
        }
    }

    #[test]
    fn guard_passes_a_clear_stream_and_reads_its_guide() {
        // Some noise before the first packet: the guard finds the sync byte again. Noise that comes
        // in a piece shorter than a packet costs the packet after it, which a broadcast's guide,
        // sent again and again, can spare: the second copy is read.
        let mut ts = vec![0x00, 0x13, 0x99];
        let sec = eit(7, &[eit_event(1, &[0xc0, 0x79, 0x12, 0x45, 0x00], &[0, 0x30, 0], &[&short_event("Quiz", "")])]);
        let guide = packet(PID_EIT, true, false, None, &with_pointer(&sec));
        ts.extend_from_slice(&guide);
        for i in 0..SCRAMBLE_WINDOW {
            ts.extend_from_slice(&packet(0x100, i == 0, false, None, &[i as u8]));
        }
        ts.extend_from_slice(&guide);
        // A few scrambled packets don't stop a clear channel.
        for _ in 0..10 {
            ts.extend_from_slice(&packet(0x100, false, true, None, &[]));
        }
        let src = Stream::new(ts.clone(), &[1, 100, 187, 188, 189, 1000, 7]);
        let closed = Arc::clone(&src.closed);
        let mut g = GuardReader::new(src);
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        g.set_on_event(move |e| sink.lock().unwrap().push(e));
        let (out, err) = read_all_lossy(&mut g, 333);
        assert!(err.is_none(), "{err:?}");
        assert!(out == ts, "the guard changed the stream");
        assert!(
            g.fatal().is_none() && g.verified(),
            "a clear stream: fatal {:?}, verified {}",
            g.fatal(),
            g.verified()
        );
        let events = events.lock().unwrap();
        assert!(
            !events.is_empty() && events.len() <= 2 && events[0].title == "Quiz" && events[0].service_id == 7,
            "events: {events:?}"
        );
        assert_eq!(g.get_ref().data.len(), ts.len(), "get_ref isn't the stream");
        assert!(!closed.load(Ordering::SeqCst));
        drop(g);
        assert!(closed.load(Ordering::SeqCst), "dropping the guard didn't close the stream");
    }

    #[test]
    fn guard_stops_a_scrambled_stream() {
        let mut ts = Vec::new();
        for _ in 0..SCRAMBLE_LIMIT + 10 {
            ts.extend_from_slice(&packet(0x100, false, true, None, &[]));
        }
        let mut g = GuardReader::new(Stream::new(ts, &[]));
        let status = g.status();
        let err = io::copy(&mut g, &mut io::sink()).expect_err("a scrambled stream ended cleanly");
        assert!(
            is_scrambled(&err) && g.fatal() == Some(Scrambled) && status.fatal() == Some(Scrambled) && !g.verified(),
            "copy: {err}, fatal {:?}, verified {}",
            g.fatal(),
            g.verified()
        );
        assert!(!status.verified());
        let e = g.read(&mut [0u8; 10]).expect_err("reading on");
        assert!(is_scrambled(&e), "reading on: {e}");
    }

    /// Null packets (PID 0x1fff) are padding: they count for nothing either way.
    #[test]
    fn guard_ignores_null_packets() {
        let mut ts = Vec::new();
        for _ in 0..SCRAMBLE_WINDOW {
            ts.extend_from_slice(&packet(0x1fff, false, true, None, &[]));
        }
        let mut g = GuardReader::new(Stream::new(ts, &[]));
        io::copy(&mut g, &mut io::sink()).expect("null packets stopped the stream");
        assert!(g.fatal().is_none() && !g.verified(), "null packets: fatal {:?}, verified {}", g.fatal(), g.verified());
    }

    /// Whatever comes down the wire, in whatever pieces, the guard passes it on unchanged until it
    /// stops, and doesn't panic.
    fn check_guard(data: &[u8], piece: u8) {
        let size = usize::from(piece) + 1;
        let pieces: Vec<usize> = (0..data.len().div_ceil(size)).map(|_| size).collect();
        let mut g = GuardReader::new(Stream::new(data.to_vec(), &pieces));
        g.set_on_event(|e| assert!(!e.title.is_empty(), "an event with no title: {e:?}"));
        let (out, err) = read_all_lossy(&mut g, 4096);
        if let Some(e) = &err {
            assert!(is_scrambled(e), "{e}");
        }
        assert!(
            data.starts_with(&out) && (err.is_some() || out == data),
            "passed {} of {} bytes, changed or short",
            out.len(),
            data.len()
        );
    }

    #[test]
    fn fuzz_guard() {
        let sec = eit(1, &[eit_event(1, &[0xc0, 0x79, 0, 0, 0], &[0, 1, 0], &[&short_event("A", "")])]);
        let mut scr = packet(0x1ffb, true, false, Some(3), &[0, 0xc7, 0xb0, 0x20]);
        scr.extend_from_slice(&packet(0x100, false, true, None, &[]));
        let seeds: [(Vec<u8>, u8); 3] =
            [(packet(PID_EIT, true, false, None, &with_pointer(&sec)), 7), (scr, 188), (vec![0x47, 0x47, 0x47], 1)];
        let mut rng = Rng::new(0xfeed);
        for (seed, piece) in &seeds {
            check_guard(seed, *piece);
            for _ in 0..1500 {
                let data = rng.mutate(seed, 3000);
                check_guard(&data, rng.next() as u8);
            }
        }
    }
}
