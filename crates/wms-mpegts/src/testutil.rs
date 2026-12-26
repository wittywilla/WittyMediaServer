// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Builders and readers shared by the tests.

use std::collections::VecDeque;
use std::io::{self, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::packet::{PACKET_SIZE, PID_PAT, crc32, parse_packet, pes_pts};

pub(crate) const T_VIDEO: u16 = 0x100;
pub(crate) const T_AUDIO: u16 = 0x101;
pub(crate) const T_PMT: u16 = 0x1000;

/// An AUD then an SPS: a picture that can be decoded on its own.
pub(crate) const H264_KEY: [u8; 12] = [0, 0, 0, 1, 9, 0xf0, 0, 0, 0, 1, 0x67, 0x64];
/// An AUD then a P slice.
pub(crate) const H264_INTER: [u8; 12] = [0, 0, 0, 1, 9, 0xf0, 0, 0, 0, 1, 0x41, 0x9a];

/// Makes one 188-byte packet: payload only, or an adaptation field of `adapt` bytes first.
pub(crate) fn packet(pid: u16, start: bool, scrambled: bool, adapt: Option<usize>, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![0u8; PACKET_SIZE];
    p[0] = 0x47;
    p[1] = (pid >> 8 & 0x1f) as u8;
    if start {
        p[1] |= 0x40;
    }
    p[2] = pid as u8;
    let mut ctl = 1u8;
    let mut off = 4;
    if let Some(a) = adapt {
        ctl |= 2;
        p[4] = a as u8;
        off += 1 + a;
    }
    p[3] = ctl << 4;
    if scrambled {
        p[3] |= 0x80;
    }
    let mut n = 0;
    if off < PACKET_SIZE {
        n = payload.len().min(PACKET_SIZE - off);
        p[off..off + n].copy_from_slice(&payload[..n]);
    }
    for b in p.iter_mut().skip(off + n) {
        *b = 0xff;
    }
    p
}

/// Makes a long-form section of table id with body, its length and CRC filled in.
pub(crate) fn section(table: u8, body: &[u8]) -> Vec<u8> {
    let n = body.len() + 4; // and the CRC
    let mut s = vec![table, 0xb0 | (n >> 8 & 0x0f) as u8, n as u8];
    s.extend_from_slice(body);
    let crc = crc32(&s);
    s.extend_from_slice(&crc.to_be_bytes());
    s
}

pub(crate) fn with_pointer(sec: &[u8]) -> Vec<u8> {
    let mut v = vec![0];
    v.extend_from_slice(sec);
    v
}

/// One event of a DVB EIT: start, duration and descriptors.
pub(crate) fn eit_event(id: u16, start: &[u8], dur: &[u8], desc: &[&[u8]]) -> Vec<u8> {
    let d: Vec<u8> = desc.iter().flat_map(|x| x.iter().copied()).collect();
    let mut e = vec![(id >> 8) as u8, id as u8];
    e.extend_from_slice(start);
    e.extend_from_slice(dur);
    e.push(0x80 | (d.len() >> 8 & 0x0f) as u8);
    e.push(d.len() as u8);
    e.extend_from_slice(&d);
    e
}

pub(crate) fn short_event(title: &str, desc: &str) -> Vec<u8> {
    let mut body = b"eng".to_vec();
    body.push(title.len() as u8);
    body.extend_from_slice(title.as_bytes());
    body.push(desc.len() as u8);
    body.extend_from_slice(desc.as_bytes());
    let mut v = vec![0x4d, body.len() as u8];
    v.extend_from_slice(&body);
    v
}

pub(crate) fn eit(service: u16, events: &[Vec<u8>]) -> Vec<u8> {
    let mut body = vec![(service >> 8) as u8, service as u8, 0xc1, 0, 0, 0, 0, 0, 0, 0, 0x4e];
    for e in events {
        body.extend_from_slice(e);
    }
    section(0x4e, &body)
}

/// An ATSC multiple_string_structure with one string of one segment.
pub(crate) fn multiple(comp: u8, mode: u8, data: &[u8]) -> Vec<u8> {
    let mut v = vec![1, b'e', b'n', b'g', 1, comp, mode, data.len() as u8];
    v.extend_from_slice(data);
    v
}

/// One event of an ATSC EIT.
pub(crate) fn atsc_ev(id: u16, start: u32, secs: u32, title: &[u8]) -> Vec<u8> {
    let mut e = vec![0xc0 | (id >> 8) as u8, id as u8];
    e.extend_from_slice(&start.to_be_bytes());
    e.extend_from_slice(&[0xc0 | (secs >> 16 & 0x0f) as u8, (secs >> 8) as u8, secs as u8, title.len() as u8]);
    e.extend_from_slice(title);
    e.extend_from_slice(&[0xf0, 0x00]);
    e
}

/// A PAT naming one programme at `T_PMT`.
pub(crate) fn pat() -> Vec<u8> {
    pat_for(1, T_PMT)
}

/// A PAT naming `service`'s PMT PID.
pub(crate) fn pat_for(service: u16, pmt_pid: u16) -> Vec<u8> {
    let body = [0, 1, 0xc1, 0, 0, (service >> 8) as u8, service as u8, 0xe0 | (pmt_pid >> 8) as u8, pmt_pid as u8];
    packet(PID_PAT, true, false, None, &with_pointer(&section(0x00, &body)))
}

/// A PMT on `T_PMT` naming an H.264 picture at `T_VIDEO` and the streams given: (type, pid) pairs.
pub(crate) fn pmt(streams: &[(u8, u16)]) -> Vec<u8> {
    let mut all = vec![(0x1b, T_VIDEO)];
    all.extend_from_slice(streams);
    let mut body = vec![0, 1, 0xc1, 0, 0, 0xe0 | (T_VIDEO >> 8) as u8, T_VIDEO as u8, 0xf0, 0];
    for (t, pid) in all {
        body.extend_from_slice(&[t, 0xe0 | (pid >> 8) as u8, pid as u8, 0xf0, 0]);
    }
    packet(T_PMT, true, false, None, &with_pointer(&section(0x02, &body)))
}

/// A PMT for `service` at `pmt_pid`; the first stream carries the clock.
pub(crate) fn pmt_for(service: u16, pmt_pid: u16, streams: &[(u8, u16)]) -> Vec<u8> {
    let pcr = streams[0].1;
    let mut body = vec![(service >> 8) as u8, service as u8, 0xc1, 0, 0, 0xe0 | (pcr >> 8) as u8, pcr as u8, 0xf0, 0];
    for &(t, pid) in streams {
        body.extend_from_slice(&[t, 0xe0 | (pid >> 8) as u8, pid as u8, 0xf0, 0]);
    }
    packet(pmt_pid, true, false, None, &with_pointer(&section(0x02, &body)))
}

/// Starts a PES packet with a PTS (90 kHz), and data after its header.
pub(crate) fn pes(pid: u16, sid: u8, pts: i64, rai: bool, data: &[u8]) -> Vec<u8> {
    let mut h = vec![
        0,
        0,
        1,
        sid,
        0,
        0,
        0x80,
        0x80,
        5,
        (0x21 | (pts >> 30 & 7) << 1) as u8,
        (pts >> 22) as u8,
        (pts >> 14 | 1) as u8,
        (pts >> 7) as u8,
        (pts << 1 | 1) as u8,
    ];
    h.extend_from_slice(data);
    let adapt = if rai { Some(1) } else { None };
    let mut p = packet(pid, true, false, adapt, &h);
    if rai {
        p[5] = 0x40;
    }
    p
}

/// A picture that can be decoded on its own, one that can't, and sound.
pub(crate) fn vkey(pid: u16, pts: i64) -> Vec<u8> {
    pes(pid, 0xe0, pts, false, &H264_KEY)
}

pub(crate) fn vinter(pid: u16, pts: i64) -> Vec<u8> {
    pes(pid, 0xe0, pts, false, &H264_INTER)
}

pub(crate) fn sound(pid: u16, pts: i64) -> Vec<u8> {
    pes(pid, 0xc0, pts, false, &[0xff, 0xf1])
}

/// Joins pieces of a stream.
pub(crate) fn joined(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// The PTS of each PES start of a PID in the output, in order.
pub(crate) fn pts_of(b: &[u8], pid: u16) -> Vec<i64> {
    let mut out = Vec::new();
    for p in b.as_chunks::<PACKET_SIZE>().0 {
        if let Some(h) = parse_packet(p)
            && h.pid == pid
            && h.start
        {
            out.push(pes_pts(h.payload).unwrap_or(-1));
        }
    }
    out
}

/// A reader that hands out data in pieces of the given sizes, then the rest.
pub(crate) struct Stream {
    pub(crate) data: Vec<u8>,
    pos: usize,
    pieces: VecDeque<usize>,
    pub(crate) closed: Arc<AtomicBool>,
}

impl Stream {
    pub(crate) fn new(data: Vec<u8>, pieces: &[usize]) -> Self {
        Self { data, pos: 0, pieces: pieces.iter().copied().collect(), closed: Arc::new(AtomicBool::new(false)) }
    }
}

impl Read for Stream {
    fn read(&mut self, p: &mut [u8]) -> io::Result<usize> {
        let left = self.data.len() - self.pos;
        if left == 0 {
            return Ok(0);
        }
        let mut n = left;
        if let Some(piece) = self.pieces.pop_front() {
            n = piece.min(n);
        }
        n = n.min(p.len());
        p[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

/// A small deterministic random source, for the fuzz-style tests.
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) const fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub(crate) fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    /// A damaged copy of `seed`: bytes changed, cut, grown or repeated.
    pub(crate) fn mutate(&mut self, seed: &[u8], max_len: usize) -> Vec<u8> {
        let mut b = seed.to_vec();
        for _ in 0..1 + self.below(4) {
            match self.below(5) {
                0 if !b.is_empty() => {
                    let i = self.below(b.len());
                    b[i] = self.next() as u8;
                }
                1 if !b.is_empty() => {
                    let i = self.below(b.len());
                    b[i] ^= 1 << self.below(8);
                }
                2 => {
                    let n = self.below(b.len() + 1);
                    b.truncate(n);
                }
                3 => {
                    let i = self.below(b.len() + 1);
                    b.insert(i, self.next() as u8);
                }
                _ if !b.is_empty() => {
                    let i = self.below(b.len());
                    let j = self.below(b.len());
                    b.swap(i, j);
                }
                _ => {}
            }
        }
        b.truncate(max_len);
        b
    }
}
