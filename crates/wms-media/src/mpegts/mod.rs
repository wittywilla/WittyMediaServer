// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A tuner's transport stream, made ready for FFmpeg as it passes through. FFmpeg converts a live stream well when it
//! starts at a picture that can be decoded and stays on the same streams. A broadcast does neither: a tuner joins it
//! part way through a group of pictures, and a commercial break may come on streams of its own. [`Tuned`] puts both
//! right, packet by packet, and changes nothing else.

mod keyframe;
mod steady;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};

use keyframe::KeyframeStart;
use steady::Steady;

/// The length of a transport packet.
pub const PACKET: usize = 188;
/// The PID of the programme list.
const PAT: u16 = 0;
/// The PID of the North American guide.
const PSIP: u16 = 0x1ffb;
/// The PID of stuffing.
const STUFFING: u16 = 0x1fff;
/// Clocks count in 90 kHz on 33 bits.
const CLOCK: i64 = 1 << 33;
/// Times further apart than this aren't one programme's clock.
const FAR: i64 = 10 * 90_000;
/// Sound that starts this little before a picture is part of it (about a frame of sound).
const JOIN_SLACK: i64 = 90_000 / 50;
/// Pictures that may go by without one that can be decoded alone, before the stream passes as it is. Broadcasters send
/// one every half second to five seconds.
const KEYFRAME_GIVE_UP: u32 = 300;
/// Pictures after the start before a stream whose times never reach the picture's passes anyway (about four seconds).
const JOIN_GIVE_UP: u32 = 240;

/// A live transport stream as it should reach FFmpeg: it starts at its first picture that can be decoded on its own,
/// with the sound from there, and a break on other streams is carried on the programme's own.
#[derive(Debug, Default)]
pub struct Tuned {
    /// The start of a packet whose rest has not come yet.
    carry: Vec<u8>,
    steady: Steady,
    start: KeyframeStart,
    /// What the first step made of a packet; kept so that it isn't allocated for each.
    between: Vec<u8>,
}

impl Tuned {
    /// Takes the next bytes of the stream, in pieces of any size, and adds what goes on to FFmpeg to `out`.
    pub fn push(&mut self, mut bytes: &[u8], out: &mut Vec<u8>) {
        if !self.carry.is_empty() {
            let need = PACKET - self.carry.len();
            if bytes.len() < need {
                self.carry.extend_from_slice(bytes);
                return;
            }
            self.carry.extend_from_slice(&bytes[..need]);
            bytes = &bytes[need..];
            let whole = std::mem::take(&mut self.carry);
            self.packet(&whole, out);
        }
        while bytes.len() >= PACKET {
            if bytes[0] != 0x47 {
                // Out of step: on to the next byte that may start a packet.
                let next = bytes.iter().skip(1).position(|b| *b == 0x47).map_or(bytes.len(), |n| n + 1);
                bytes = &bytes[next..];
                continue;
            }
            self.packet(&bytes[..PACKET], out);
            bytes = &bytes[PACKET..];
        }
        self.carry.extend_from_slice(bytes);
    }

    fn packet(&mut self, packet: &[u8], out: &mut Vec<u8>) {
        self.between.clear();
        self.steady.packet(packet, &mut self.between);
        for packet in self.between.as_chunks::<PACKET>().0 {
            self.start.packet(packet, out);
        }
    }
}

/// Whether the programme of a stream has a picture, from the start of the stream: its tables say so, long before a
/// picture that a probe could read may come. None while the tables have not come yet.
pub fn has_picture(start: &[u8]) -> Option<bool> {
    let mut tables = Tables { wanted: HashSet::from([PAT]), ..Tables::default() };
    let first = start.iter().position(|b| *b == 0x47)?;
    for p in start[first..].as_chunks::<PACKET>().0.iter().filter_map(|p| parse(p)) {
        for table in tables.feed(&p) {
            match table[0] {
                0x00 => tables.wanted.extend(programmes(&table)),
                0x02 => return Some(streams(&table).iter().any(|s| is_picture(s.kind))),
                _ => {}
            }
        }
    }
    None
}

/// What the head of a packet says.
#[derive(Debug, Clone, Copy)]
struct Packet<'a> {
    pid: u16,
    /// A table or a picture starts in it.
    start: bool,
    scrambled: bool,
    payload: Option<&'a [u8]>,
}

/// Reads one packet; none when it is out of step or marked as damaged.
fn parse(p: &[u8]) -> Option<Packet<'_>> {
    if p.len() < PACKET || p[0] != 0x47 || p[1] & 0x80 != 0 {
        return None;
    }
    let mut at = 4;
    if p[3] & 0x20 != 0 {
        at += 1 + usize::from(p[4]);
    }
    let payload = (p[3] & 0x10 != 0 && at < PACKET).then(|| &p[at..PACKET]);
    Some(Packet { pid: pid_at(p, 1), start: p[1] & 0x40 != 0, scrambled: p[3] & 0xc0 != 0, payload })
}

/// The 13 bits of a PID.
fn pid_at(b: &[u8], at: usize) -> u16 {
    u16::from(b[at] & 0x1f) << 8 | u16::from(b[at + 1])
}

/// The packet says that a picture that can be decoded on its own starts here.
fn random_access(p: &[u8]) -> bool {
    p[3] & 0x20 != 0 && p[4] != 0 && p[5] & 0x40 != 0
}

/// The length of the header of a PES packet, and whether it has room for times.
fn pes_header(b: &[u8]) -> Option<(usize, bool)> {
    if b.len() < 9 || b[..3] != [0, 0, 1] {
        return None;
    }
    match b[3] {
        0xbc | 0xbe | 0xbf | 0xf0 | 0xf1 | 0xf2 | 0xf8 | 0xff => Some((6, false)),
        _ => Some((9 + usize::from(b[8]), true)),
    }
}

/// What a PES packet carries, after its header.
fn pes_data(b: &[u8]) -> &[u8] {
    pes_header(b).and_then(|(n, _)| b.get(n..)).unwrap_or_default()
}

/// When the picture or sound that starts here is shown.
fn pes_time(b: &[u8]) -> Option<i64> {
    let timed = pes_header(b).is_some_and(|(_, timed)| timed);
    (timed && b.len() >= 14 && b[7] & 0x80 != 0).then(|| read_time(&b[9..14]))
}

fn read_time(b: &[u8]) -> i64 {
    i64::from(b[0] >> 1 & 7) << 30
        | i64::from(b[1]) << 22
        | i64::from(b[2] >> 1) << 15
        | i64::from(b[3]) << 7
        | i64::from(b[4] >> 1)
}

/// Writes a time over another, whose marker bits stay.
fn write_time(b: &mut [u8], time: i64) {
    let byte = |shift: u32| (time >> shift & 0xff) as u8;
    b[0] = b[0] & 0xf0 | (byte(30) & 7) << 1 | 1;
    b[1] = byte(22);
    b[2] = byte(15) << 1 | 1;
    b[3] = byte(7);
    b[4] = byte(0) << 1 | 1;
}

/// How much later `a` is than `b` on a clock that starts over.
fn later(a: i64, b: i64) -> i64 {
    let d = (a - b).rem_euclid(CLOCK);
    if d > CLOCK / 2 { d - CLOCK } else { d }
}

/// The kinds of stream that are pictures.
fn is_picture(kind: u8) -> bool {
    matches!(kind, 0x01 | 0x02 | 0x10 | 0x1b | 0x24 | 0x42 | 0xea)
}

/// Whether a decoder may start at this picture: a sequence header (MPEG-1 and 2), a parameter set or an IDR slice
/// (H.264), a parameter set or a random access picture (HEVC).
fn decodable_start(kind: u8, data: &[u8]) -> bool {
    data.windows(4).filter(|w| w[..3] == [0, 0, 1]).any(|w| match kind {
        0x01 | 0x02 => w[3] == 0xb3,
        0x1b => matches!(w[3] & 0x1f, 5 | 7),
        0x24 => matches!(w[3] >> 1 & 0x3f, 16..=21 | 32 | 33),
        _ => false,
    })
}

/// One stream of a programme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Es {
    pid: u16,
    kind: u8,
}

/// Where the entries of a section end: before its checksum.
fn section_end(s: &[u8]) -> usize {
    (3 + (usize::from(s[1] & 0x0f) << 8 | usize::from(s[2]))).saturating_sub(4).min(s.len())
}

/// The PIDs of the programmes' own tables, from the programme list.
fn programmes(s: &[u8]) -> Vec<u16> {
    let entries = s.get(8..section_end(s)).unwrap_or_default();
    entries.as_chunks::<4>().0.iter().filter(|e| e[..2] != [0, 0]).map(|e| pid_at(e, 2)).collect()
}

/// The streams a programme's table names, in its order.
fn streams(s: &[u8]) -> Vec<Es> {
    let end = section_end(s);
    let mut at = 12 + (usize::from(s[10] & 0x0f) << 8 | usize::from(s[11]));
    let mut found = Vec::new();
    while at + 5 <= end {
        found.push(Es { pid: pid_at(s, at + 1), kind: s[at] });
        at += 5 + (usize::from(s[at + 3] & 0x0f) << 8 | usize::from(s[at + 4]));
    }
    found
}

/// Puts tables together from the packets that carry them.
#[derive(Debug, Default)]
struct Tables {
    wanted: HashSet<u16>,
    partial: HashMap<u16, Vec<u8>>,
}

impl Tables {
    /// The longest table the standard allows.
    const LONGEST: usize = 4096;

    /// Takes a packet, and gives the whole tables that end in it, checked. Each is at least twelve bytes long.
    fn feed(&mut self, p: &Packet<'_>) -> Vec<Vec<u8>> {
        let mut whole = Vec::new();
        let Some(mut data) = p.payload.filter(|_| !p.scrambled && self.wanted.contains(&p.pid)) else { return whole };
        if p.start {
            let before = usize::from(data[0]);
            data = &data[1..];
            let going = self.partial.remove(&p.pid);
            if before > data.len() {
                return whole;
            }
            if let Some(mut going) = going {
                going.extend_from_slice(&data[..before]);
                Self::take(&mut going, &mut whole);
            }
            data = &data[before..];
        } else if !self.partial.contains_key(&p.pid) {
            return whole;
        }
        let mut buf = self.partial.remove(&p.pid).unwrap_or_default();
        buf.extend_from_slice(data);
        Self::take(&mut buf, &mut whole);
        if !buf.is_empty() {
            self.partial.insert(p.pid, buf);
        }
        whole
    }

    /// Takes the whole tables off the front of `buf`.
    fn take(buf: &mut Vec<u8>, whole: &mut Vec<Vec<u8>>) {
        while buf.len() >= 3 {
            let n = 3 + (usize::from(buf[1] & 0x0f) << 8 | usize::from(buf[2]));
            if buf[0] == 0xff || n > Self::LONGEST {
                buf.clear();
                return;
            }
            if buf.len() < n {
                return;
            }
            let rest = buf.split_off(n);
            let table = std::mem::replace(buf, rest);
            // The tables read here all end in a checksum.
            if n >= 12 && table[1] & 0x80 != 0 && crc(&table) == 0 {
                whole.push(table);
            }
        }
    }
}

/// The checksum of tables; over a table with its own it is 0.
fn crc(b: &[u8]) -> u32 {
    b.iter().fold(0xffff_ffff, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte) << 24, |c, _| if c >> 31 == 1 { c << 1 ^ 0x04c1_1db7 } else { c << 1 })
    })
}
