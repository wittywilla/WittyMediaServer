// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Keep a programme's streams where they started through a commercial break.
//!
//! A channel made from separate feeds can bring a commercial break on streams of its
//! own: other PIDs, another PMT, even another service in the PAT. A set-top box
//! follows the tables and goes on playing. A live conversion can't: a converter
//! picks the stream's first picture and first sound when it starts, and the break's
//! come to it as new streams it never reads. The whole break was left out, and in a
//! live stream that is as long with no new picture.
//!
//! [`Steady`] keeps the programme's streams where they started. It keeps the first
//! PAT and the programme's first PMT, and when the tables change to name other
//! streams, it moves each one onto the PID of the stream that had its place (the
//! picture onto the picture's, the first sound onto the first sound's, where the kind
//! of stream is the same), and sends the first PAT and PMT in place of the new ones.
//! To the converter it is one programme whose streams carried a break. When the
//! programme's own tables come back, everything passes as it is again. A stream it
//! can't place (another kind of picture) is left out. So are packets on PIDs nobody
//! has placed (the programme's own before its tables come, a break's after it ended),
//! and a PID's continuity counter carries on across a change of what feeds it.
//!
//! A splice from one feed to another (the programme to a break, and back) is made as
//! a set-top box shows it: the last picture stays until the new feed's first picture
//! that can be decoded on its own, the new feed's other streams join from that
//! picture's time, and the new feed's clock is carried on from the old one's, so its
//! keyframe comes a frame after the last picture sent. One offset for all of a feed's
//! streams keeps its sound with its picture exactly.

use std::io::Read;

use crate::demux::Demux;
use crate::keyframe::{JOIN_GIVE_UP, JOIN_SLACK, KEYFRAME_GIVE_UP, PTS_FAR};
use crate::packet::{
    PACKET_SIZE, PID_NULL, PID_PAT, PID_PSIP, TS_MASK, decodable_start, parse_packet, pes_header, pes_payload, pes_pts,
    pts_diff, random_access, read_ts, video_type, write_ts,
};
use crate::reader::{PacketProcessor, ProcessReader};
use crate::sync::{Carry, resync};

/// A transport stream reader that keeps a programme's streams steady (see the module docs).
pub type SteadyReader<R> = ProcessReader<R, Steady>;

#[derive(Clone, Copy)]
struct EsInfo {
    pid: u16,
    typ: u8,
}

#[derive(Clone, Copy, Default)]
struct CcState {
    src: u16,
    last: u8,
    delta: u8,
    seen: bool,
}

/// A splice under way.
struct SpliceState {
    /// The new feed has a picture on the programme's; without one it starts at its first stream's PES.
    picture: bool,
    started: bool,
    /// The new feed's keyframe, on its own clock.
    key: Option<i64>,
    passing: Vec<u16>,
    pics: usize,
}

struct State {
    carry: Carry,
    added: Vec<u16>,
    /// The first PAT and the programme's first PMT, whole sections.
    pat: Option<Vec<u8>>,
    pmt: Option<Vec<u8>>,
    /// The programme's PMT PID.
    pmt_pid: Option<u16>,
    /// Its streams, in the PMT's order.
    streams: Vec<EsInfo>,
    /// The PMT PID on the air now.
    now: Option<u16>,
    remap: Vec<(u16, u16)>,
    /// The tables on the air aren't the first ones: the first are sent instead.
    moved: bool,
    /// The PAT on the air names the programme's PMT, so it goes out as it came.
    pat_is_programme: bool,
    cc: [u8; 2],
    /// The continuity counter of each PID going out.
    ccs: Vec<(u16, CcState)>,
    /// The type of the picture the tables on the air name now.
    aired: Option<u8>,
    /// The programme's picture PID and type.
    vt: Option<u16>,
    vtype: u8,
    /// The offset on the feed going out now.
    off: i64,
    /// The last picture's time sent, and a frame's length (90 kHz).
    last_v: Option<i64>,
    vdur: i64,
    /// Each sound PID going out: its last PES time sent and a PES's length (90 kHz).
    sound: Vec<(u16, i64, i64)>,
    sp: Option<SpliceState>,
}

/// A sound PES's length until two have been seen: 1024 samples at 48 kHz.
const SOUND_DUR: i64 = 1920;

/// Keeps a programme's streams on their PIDs: feed it the stream with
/// [`push`](PacketProcessor::push).
pub struct Steady {
    dem: Demux,
    st: State,
}

impl Default for Steady {
    fn default() -> Self {
        Self::new()
    }
}

impl Steady {
    /// A processor that has seen nothing yet.
    #[must_use]
    pub fn new() -> Self {
        Self {
            dem: Demux::new(&[PID_PAT]),
            st: State {
                carry: Carry::new(),
                added: Vec::new(),
                pat: None,
                pmt: None,
                pmt_pid: None,
                streams: Vec::new(),
                now: None,
                remap: Vec::new(),
                moved: false,
                pat_is_programme: false,
                cc: [0; 2],
                ccs: Vec::new(),
                aired: None,
                vt: None,
                vtype: 0,
                off: 0,
                last_v: None,
                vdur: 3003,
                sound: Vec::new(),
                sp: None,
            },
        }
    }

    /// The stream type of the picture the programme's tables name now, once they have: when it changes, whatever
    /// reads the stream has to start over.
    #[must_use]
    pub const fn picture_type(&self) -> Option<u8> {
        self.st.aired
    }

    /// Wraps `r` so a programme's streams keep their PIDs through a break.
    pub fn wrap<R: Read>(r: R) -> SteadyReader<R> {
        ProcessReader::new(r, Self::new())
    }

    fn packet(&mut self, p: &[u8], out: &mut Vec<u8>) {
        let Some(h) = parse_packet(p) else {
            out.extend_from_slice(p); // damaged: as it came, and the converter decides
            return;
        };
        let st = &mut self.st;
        if h.pid == PID_PAT || Some(h.pid) == st.pmt_pid || Some(h.pid) == st.now {
            self.dem.feed(&h, |pid, sec| st.section(pid, sec));
            for pid in st.added.drain(..) {
                self.dem.add(pid);
            }
            if st.moved && !(h.pid == PID_PAT && st.pat_is_programme) {
                // The first tables in place of the ones on the air, once for each table that starts here.
                if h.start {
                    if h.pid == PID_PAT {
                        if let Some(pat) = &st.pat {
                            emit(&mut st.cc[0], PID_PAT, pat, out);
                        }
                    } else if let (Some(pid), Some(pmt)) = (st.pmt_pid, &st.pmt) {
                        emit(&mut st.cc[1], pid, pmt, out);
                    }
                }
                return;
            }
            out.extend_from_slice(p);
            return;
        }
        if st.pmt.is_none() || h.pid < 0x20 || h.pid == PID_PSIP || h.pid == PID_NULL {
            out.extend_from_slice(p); // before the programme is known, and the network's own tables, guide and stuffing
            return;
        }
        // The programme's streams go out on their own PIDs. While the tables on the air are another's, only the
        // streams placed on the programme's go out, moved there; anything else (the programme's own packets before
        // its tables come, a break's last packets after it ended) would reach the converter as new streams, or mixed
        // into a placed one.
        let to =
            if st.moved { st.remap.iter().find(|r| r.0 == h.pid).map(|r| r.1) } else { st.own(h.pid).then_some(h.pid) };
        let Some(to) = to else { return };
        let mut q = [0u8; PACKET_SIZE];
        q.copy_from_slice(&p[..PACKET_SIZE]);
        q[1] = q[1] & 0xe0 | (to >> 8 & 0x1f) as u8;
        q[2] = to as u8;
        if !st.splice(&mut q, to) {
            return;
        }
        st.count(&mut q, h.pid, to);
        out.extend_from_slice(&q);
    }
}

/// Sends a table section in packets of its own, with continuity counters of its own.
fn emit(cc: &mut u8, pid: u16, sec: &[u8], out: &mut Vec<u8>) {
    let total = sec.len() + 1; // the pointer field first
    let mut pos = 0;
    while pos < total {
        let mut p = [0xffu8; PACKET_SIZE];
        p[0] = 0x47;
        p[1] = (pid >> 8 & 0x1f) as u8;
        if pos == 0 {
            p[1] |= 0x40;
        }
        p[2] = pid as u8;
        p[3] = 0x10 | (*cc & 0x0f);
        *cc = cc.wrapping_add(1);
        let n = (total - pos).min(PACKET_SIZE - 4);
        for j in 0..n {
            let idx = pos + j;
            p[4 + j] = if idx == 0 { 0 } else { sec[idx - 1] };
        }
        pos += n;
        out.extend_from_slice(&p);
    }
}

impl State {
    /// One of the programme's streams.
    fn own(&self, pid: u16) -> bool {
        self.streams.iter().any(|s| s.pid == pid)
    }

    fn section(&mut self, pid: u16, sec: &[u8]) {
        if sec.len() < 12 {
            return;
        }
        let end = (3 + (usize::from(sec[1] & 0x0f) << 8 | usize::from(sec[2]))).saturating_sub(4);
        if pid == PID_PAT && sec[0] == 0x00 {
            let mut pmt = None;
            let mut i = 8;
            while i + 4 <= end && i + 4 <= sec.len() {
                if sec[i] != 0 || sec[i + 1] != 0 {
                    pmt = Some(u16::from(sec[i + 2] & 0x1f) << 8 | u16::from(sec[i + 3]));
                    break;
                }
                i += 4;
            }
            let Some(pmt) = pmt else { return };
            if self.pat.is_none() {
                self.pat = Some(sec.to_vec());
                self.pmt_pid = Some(pmt);
            }
            if Some(pmt) != self.now {
                self.now = Some(pmt);
                self.added.push(pmt);
            }
            self.pat_is_programme = Some(pmt) == self.pmt_pid;
            if Some(pmt) != self.pmt_pid && self.pmt.is_some() {
                self.moved = true; // another programme's tables: from this PAT on, the programme's are sent instead
            }
        } else if sec[0] == 0x02 && (Some(pid) == self.pmt_pid || Some(pid) == self.now) {
            let list = pmt_streams(sec, end);
            if let Some(s) = list.iter().find(|s| video_type(s.typ)) {
                self.aired = Some(s.typ);
            }
            if self.pmt.is_none() {
                if Some(pid) == self.pmt_pid {
                    self.keep(sec, list);
                }
                return;
            }
            if Some(pid) == self.pmt_pid && (self.pmt.as_deref() == Some(sec) || same_picture(&list, &self.streams)) {
                // The programme's own tables again, or the programme itself changed (a new version, a sound track
                // added): its picture is where it was. They become the tables to keep, and everything passes as it is.
                if self.moved {
                    self.start_splice(true); // back from a break
                }
                self.keep(sec, list);
                self.moved = false;
                self.remap.clear();
                return;
            }
            self.place(&list);
        }
    }

    /// Moves the streams a new PMT names onto the programme's: each onto the first of the programme's streams of
    /// the same type not yet taken, in order.
    fn place(&mut self, list: &[EsInfo]) {
        let mut next: Vec<(u16, u16)> = Vec::new();
        let mut used: Vec<u16> = Vec::new();
        for st in list {
            for was in &self.streams {
                if !used.contains(&was.pid) && was.typ == st.typ {
                    used.push(was.pid);
                    match next.iter_mut().find(|n| n.0 == st.pid) {
                        Some(n) => n.1 = was.pid,
                        None => next.push((st.pid, was.pid)),
                    }
                    break;
                }
            }
        }
        // The same break's tables again (they are sent every tenth of a second) change nothing.
        let get = |m: &[(u16, u16)], k: u16| m.iter().find(|e| e.0 == k).map_or(0, |e| e.1);
        let same = next.len() == self.remap.len() && next.iter().all(|&(k, v)| get(&self.remap, k) == v);
        if !same {
            let picture = next.iter().any(|&(_, to)| Some(to) == self.vt);
            self.remap = next;
            self.start_splice(picture);
        }
        self.moved = true;
    }

    /// Takes a PMT as the programme's own: the tables sent while a break is on, and its picture.
    fn keep(&mut self, sec: &[u8], list: Vec<EsInfo>) {
        let pmt = self.pmt.get_or_insert_with(Vec::new);
        pmt.clear();
        pmt.extend_from_slice(sec);
        self.streams = list;
        self.vt = None;
        self.vtype = 0;
        if let Some(s) = self.streams.iter().find(|s| video_type(s.typ)) {
            self.vt = Some(s.pid);
            self.vtype = s.typ;
        }
    }

    /// A change of feed. Only once something has gone out: the stream's own start is `KeyframeStart`'s.
    fn start_splice(&mut self, picture: bool) {
        if self.last_v.is_none() || self.vt.is_none() {
            return;
        }
        self.sp = Some(SpliceState { picture, started: false, key: None, passing: Vec::new(), pics: 0 });
    }

    /// Holds back and re-stamps a packet going out on PID `to` (see the module docs); `false` leaves it out.
    fn splice(&mut self, q: &mut [u8; PACKET_SIZE], to: u16) -> bool {
        let Some(h) = parse_packet(q) else {
            return true;
        };
        let (start, has_payload) = (h.start, h.has_payload);
        let off = PACKET_SIZE - h.payload.len();
        let mut finished = false;
        if let Some(sp) = self.sp.as_mut() {
            if !sp.started {
                if (sp.picture && Some(to) != self.vt) || !start || !has_payload {
                    return false;
                }
                sp.pics += 1;
                let payload = &q[off..];
                if sp.picture
                    && !random_access(q)
                    && !pes_payload(payload).is_some_and(|d| decodable_start(self.vtype, d))
                    && sp.pics <= KEYFRAME_GIVE_UP
                {
                    return false;
                }
                if !sp.picture {
                    sp.passing.push(to);
                }
                sp.started = true;
                sp.key = pes_pts(payload);
                sp.pics = 0;
                if let Some(key) = sp.key {
                    self.off = pts_diff(self.last_v.unwrap_or(0) + self.vdur, key);
                }
            } else if Some(to) == self.vt && sp.picture {
                if start {
                    sp.pics += 1;
                }
            } else if !sp.passing.contains(&to) {
                if !start || !has_payload {
                    return false;
                }
                if let (Some(pts), Some(key)) = (pes_pts(&q[off..]), sp.key) {
                    let d = pts_diff(pts, key);
                    if d < -JOIN_SLACK && d > -PTS_FAR {
                        return false;
                    }
                    // The new feed's sound joins where the old feed's ended, never over it: sound laid over sound
                    // already sent is played early by players that close the overlap (#1102). Its picture's offset
                    // stays its own, so sound and picture keep the new feed's own sync.
                    if let Some(&(_, last, dur)) = self.sound.iter().find(|s| s.0 == to) {
                        let d = pts_diff((pts + self.off) & TS_MASK, last + dur);
                        if d < -dur / 2 && d > -PTS_FAR {
                            return false;
                        }
                    }
                }
                sp.passing.push(to);
            }
            let others = if sp.picture { self.streams.len().saturating_sub(1) } else { self.remap.len() };
            if sp.started && (sp.pics > JOIN_GIVE_UP || sp.passing.len() >= others) {
                finished = true;
            }
        }
        if finished {
            self.sp = None;
        }
        self.restamp(q, start, off);
        if Some(to) == self.vt
            && start
            && let Some(pts) = pes_pts(&q[off..])
        {
            match self.last_v {
                Some(lv) => {
                    let d = pts_diff(pts, lv);
                    if d > 0 && d < 9000 && d < self.vdur {
                        self.vdur = d;
                    }
                    if d > 0 {
                        self.last_v = Some(pts);
                    }
                }
                None => self.last_v = Some(pts),
            }
        } else if start && let Some(pts) = pes_pts(&q[off..]) {
            match self.sound.iter_mut().find(|s| s.0 == to) {
                Some(s) => {
                    let d = pts_diff(pts, s.1);
                    if d > 0 && d < 9000 && (s.2 == SOUND_DUR || d < s.2) {
                        s.2 = d;
                    }
                    if d > 0 || d <= -PTS_FAR {
                        s.1 = pts;
                    }
                }
                None => self.sound.push((to, pts, SOUND_DUR)),
            }
        }
        true
    }

    /// Moves a packet's PCR and its PES timestamps by the feed's offset.
    fn restamp(&self, q: &mut [u8; PACKET_SIZE], start: bool, off: usize) {
        if self.off == 0 {
            return;
        }
        if q[3] & 0x20 != 0 && q[4] >= 7 && q[5] & 0x10 != 0 {
            let base = i64::from(q[6]) << 25
                | i64::from(q[7]) << 17
                | i64::from(q[8]) << 9
                | i64::from(q[9]) << 1
                | i64::from(q[10] >> 7);
            let base = (base + self.off) & TS_MASK;
            q[6] = (base >> 25) as u8;
            q[7] = (base >> 17) as u8;
            q[8] = (base >> 9) as u8;
            q[9] = (base >> 1) as u8;
            q[10] = q[10] & 0x7f | ((base & 1) as u8) << 7;
        }
        let b = &mut q[off..];
        if !start || pes_header(b).is_none_or(|n| n <= 6) || b.len() < 14 {
            return;
        }
        let flags = b[7] >> 6;
        if flags & 2 != 0 {
            let v = (read_ts(&b[9..14]) + self.off) & TS_MASK;
            let prefix = b[9] >> 4;
            write_ts(&mut b[9..14], v, prefix);
        }
        if flags == 3 && b.len() >= 19 {
            let v = (read_ts(&b[14..19]) + self.off) & TS_MASK;
            let prefix = b[14] >> 4;
            write_ts(&mut b[14..19], v, prefix);
        }
    }

    /// Keeps a PID's continuity counter going when what feeds it changes (the programme to a break moved onto its
    /// PIDs, and back): a converter takes a jump in the counter for lost packets, and drops them as damaged. Within
    /// one source the counter's own steps, gaps included, are kept.
    fn count(&mut self, q: &mut [u8; PACKET_SIZE], from: u16, to: u16) {
        let i = match self.ccs.iter().position(|c| c.0 == to) {
            Some(i) => i,
            None => {
                self.ccs.push((to, CcState { src: from, ..CcState::default() }));
                self.ccs.len() - 1
            }
        };
        let c = &mut self.ccs[i].1;
        let mut cc = q[3] & 0x0f;
        if c.src != from && c.seen {
            let mut next = c.last;
            if q[3] & 0x10 != 0 {
                // A packet with a payload moves the counter on.
                next = c.last.wrapping_add(1) & 0x0f;
            }
            c.delta = next.wrapping_sub(cc) & 0x0f;
            c.src = from;
        }
        cc = cc.wrapping_add(c.delta) & 0x0f;
        q[3] = q[3] & 0xf0 | cc;
        c.last = cc;
        c.seen = true;
    }
}

fn pmt_streams(sec: &[u8], end: usize) -> Vec<EsInfo> {
    let mut out = Vec::new();
    let mut i = 12 + (usize::from(sec[10] & 0x0f) << 8 | usize::from(sec[11]));
    while i + 5 <= end && i + 5 <= sec.len() {
        out.push(EsInfo { pid: u16::from(sec[i + 1] & 0x1f) << 8 | u16::from(sec[i + 2]), typ: sec[i] });
        i += 5 + (usize::from(sec[i + 3] & 0x0f) << 8 | usize::from(sec[i + 4]));
    }
    out
}

/// Both lists carry their (first) picture on the same PID.
fn same_picture(a: &[EsInfo], b: &[EsInfo]) -> bool {
    let pic = |l: &[EsInfo]| l.iter().find(|s| video_type(s.typ)).map(|s| s.pid);
    let p = pic(a);
    p.is_some() && p == pic(b)
}

impl PacketProcessor for Steady {
    fn push(&mut self, mut b: &[u8], out: &mut Vec<u8>) {
        if let Some(p) = self.st.carry.complete(&mut b) {
            self.packet(&p, out);
        }
        while b.len() >= PACKET_SIZE {
            if b[0] != 0x47 {
                b = resync(b);
                continue;
            }
            self.packet(&b[..PACKET_SIZE], out);
            b = &b[PACKET_SIZE..];
        }
        self.st.carry.store(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Rng, Stream, joined, pat_for, pmt_for, sound, vinter, vkey};
    use std::io::Read;

    #[derive(Debug, PartialEq, Eq, Clone, Copy)]
    struct OutPacket {
        pid: u16,
        pts: i64,
    }

    /// Lists each packet that went out: its PID, and its PES time (-1 for none).
    fn out_packets(b: &[u8]) -> Vec<OutPacket> {
        b.as_chunks::<PACKET_SIZE>()
            .0
            .iter()
            .map(|c| {
                let h = parse_packet(c).expect("a packet");
                let pts = if h.start && h.pid != PID_PAT { pes_pts(h.payload).unwrap_or(-1) } else { -1 };
                OutPacket { pid: h.pid, pts }
            })
            .collect()
    }

    fn run(input: Vec<u8>, pieces: &[usize]) -> Vec<u8> {
        let mut r = Steady::wrap(Stream::new(input, pieces));
        let mut out = Vec::new();
        r.read_to_end(&mut out).expect("read");
        out
    }

    fn steady_out(input: Vec<u8>) -> Vec<OutPacket> {
        out_packets(&run(input, &[100, 7, 500, 188]))
    }

    fn op(pid: u16, pts: i64) -> OutPacket {
        OutPacket { pid, pts }
    }

    /// A programme on 0x100/0x101 (PMT 0x1000, service 1), a break on 0x300/0x301 (PMT 0x400, service 7) on a clock
    /// of its own, the programme again. Through Steady: the break comes on 0x100 and 0x101 under the programme's own
    /// tables, its picture from its keyframe and its sound from there, and its clock carried on a frame (3003) after
    /// the programme's last picture; back to the programme, the same.
    #[test]
    fn steady_keeps_a_break_on_the_programmes_streams() {
        let prog = pmt_for(1, 0x1000, &[(0x1b, 0x100), (0x81, 0x101)]);
        let input = joined(&[
            &pat_for(1, 0x1000),
            &prog,
            &vkey(0x100, 90000),
            &sound(0x101, 90000),
            &pat_for(7, 0x400),
            &pmt_for(7, 0x400, &[(0x1b, 0x300), (0x81, 0x301)]),
            &sound(0x301, 4_990_000),  // before the break's keyframe: left out
            &vinter(0x300, 4_997_000), // no keyframe yet: left out
            &vkey(0x300, 5_000_000),
            &sound(0x301, 5_000_000),
            &vinter(0x300, 5_003_003),
            &pat_for(1, 0x1000),
            &prog,
            &vinter(0x100, 897_000),
            &vkey(0x100, 900_000),
            &sound(0x101, 900_000),
        ]);
        let want = vec![
            op(0, -1),
            op(0x1000, -1),
            op(0x100, 90000),
            op(0x101, 90000),
            op(0, -1),
            op(0x1000, -1),
            op(0x100, 93003),
            op(0x101, 93003),
            op(0x100, 96006),
            op(0, -1),
            op(0x1000, -1),
            op(0x100, 99009),
            op(0x101, 99009),
        ];
        assert_eq!(steady_out(input), want);
    }

    /// #1102: a break whose sound starts a little before its keyframe (within the join slack) would lay that sound
    /// over the programme's last sound already sent, and a player that closes the overlap plays the sound early.
    /// The sound that would go back over what was sent is left out; the next joins after the programme's end.
    #[test]
    fn steady_never_lays_a_breaks_sound_over_the_programmes() {
        let input = joined(&[
            &pat_for(1, 0x1000),
            &pmt_for(1, 0x1000, &[(0x1b, 0x100), (0x0f, 0x101)]),
            &vkey(0x100, 90000),
            &sound(0x101, 90000),
            &sound(0x101, 91920), // the programme's sound ends at 93840
            &pat_for(7, 0x400),
            &pmt_for(7, 0x400, &[(0x1b, 0x300), (0x0f, 0x301)]),
            &vkey(0x300, 5_000_000),
            &sound(0x301, 5_000_000 - JOIN_SLACK), // 91203 once moved: over the programme's sound
            &sound(0x301, 5_000_000 - JOIN_SLACK + 1920),
            &sound(0x301, 5_000_000 - JOIN_SLACK + 3840),
        ]);
        let got: Vec<i64> = steady_out(input).iter().filter(|p| p.pid == 0x101 && p.pts >= 0).map(|p| p.pts).collect();
        assert_eq!(got, vec![90000, 91920, 93123, 95043], "the break's sound went out at {got:?}");
        assert!(got.windows(2).all(|w| w[1] > w[0]), "sound went back in time: {got:?}");
    }

    /// A break whose picture is another kind (MPEG-2 for an H.264 programme) can't take the picture's place: it is
    /// left out (the converter reads the programme's picture as H.264, and the break's would be a stream it never
    /// reads). Its sound still moves, from its first packet, its clock carried on from the programme's.
    #[test]
    fn steady_leaves_another_kind_of_picture() {
        let input = joined(&[
            &pat_for(1, 0x1000),
            &pmt_for(1, 0x1000, &[(0x1b, 0x100), (0x0f, 0x101)]),
            &vkey(0x100, 90000),
            &pat_for(7, 0x400),
            &pmt_for(7, 0x400, &[(0x02, 0x300), (0x0f, 0x301)]),
            &vkey(0x300, 700_000),
            &sound(0x301, 700_000),
        ]);
        let got = steady_out(input);
        let last = got[got.len() - 1];
        assert!(
            last.pid == 0x101 && last.pts == 93003,
            "the break's sound went out as {last:?}, want on 0x101 at 93003"
        );
        assert!(got.iter().all(|p| p.pid != 0x300), "the MPEG-2 picture went out on its own PID: {got:?}");
    }

    /// After a break, the programme comes back with tables of a new version and a sound track added: it is the
    /// programme (its picture is where it was), so its new tables go out as they are, its streams on their own PIDs,
    /// the new track too. A late packet of the break's after it ended is left out.
    #[test]
    fn steady_hands_back_to_a_changed_programme() {
        let v2 = pmt_for(1, 0x1000, &[(0x1b, 0x100), (0x81, 0x101), (0x81, 0x102)]);
        let input = joined(&[
            &pat_for(1, 0x1000),
            &pmt_for(1, 0x1000, &[(0x1b, 0x100), (0x81, 0x101)]),
            &vkey(0x100, 90000),
            &pat_for(7, 0x400),
            &pmt_for(7, 0x400, &[(0x1b, 0x300), (0x81, 0x301)]),
            &vkey(0x300, 500_000),
            &pat_for(1, 0x1000),
            &v2,
            &vkey(0x100, 900_000),
            &sound(0x101, 900_000),
            &sound(0x102, 900_000),
            &vinter(0x300, 503_003),
        ]);
        let out = run(input, &[]);
        let got = out_packets(&out);
        let pids_out: Vec<u16> = got[got.len() - 5..].iter().map(|p| p.pid).collect();
        assert_eq!(pids_out, vec![0, 0x1000, 0x100, 0x101, 0x102], "after the break: PIDs");
        let pmt = &out[out.len() - 4 * PACKET_SIZE..out.len() - 3 * PACKET_SIZE];
        assert_eq!(pmt[4..], v2[4..], "the programme's own new PMT didn't go out as it came");
    }

    /// Within the programme, its PMT changes (a new version naming another sound track) with no break: passed as it is.
    #[test]
    fn steady_follows_the_programmes_own_changes() {
        let input = joined(&[
            &pat_for(1, 0x1000),
            &pmt_for(1, 0x1000, &[(0x1b, 0x100), (0x81, 0x101)]),
            &vkey(0x100, 90000),
            &pmt_for(1, 0x1000, &[(0x1b, 0x100), (0x0f, 0x105)]),
            &vinter(0x100, 93003),
            &sound(0x105, 93003),
        ]);
        let out = run(input.clone(), &[]);
        assert!(out == input, "the programme's own change was altered: {:?}", out_packets(&out));
    }

    /// A stream that never changes its tables passes byte for byte.
    #[test]
    fn steady_passes_a_plain_stream() {
        let mut input = Vec::new();
        for i in 0..5 {
            input = joined(&[
                &input,
                &pat_for(1, 0x1000),
                &pmt_for(1, 0x1000, &[(0x1b, 0x100), (0x0f, 0x101)]),
                &vinter(0x100, 90000 + i * 3003),
                &sound(0x101, 90000 + i * 3003),
            ]);
        }
        let out = run(input.clone(), &[50, 188, 3]);
        assert!(out == input, "a stream with steady tables was changed");
    }

    /// Moving a break onto the programme's PIDs keeps each PID's continuity counter going, so the converter sees no
    /// lost packets.
    #[test]
    fn steady_keeps_the_counters_going() {
        let cc = |mut p: Vec<u8>, n: u8| {
            p[3] = p[3] & 0xf0 | n;
            p
        };
        let input = joined(&[
            &pat_for(1, 0x1000),
            &pmt_for(1, 0x1000, &[(0x1b, 0x100)]),
            &cc(vkey(0x100, 90000), 4),
            &cc(vinter(0x100, 93003), 5),
            &pat_for(7, 0x400),
            &pmt_for(7, 0x400, &[(0x1b, 0x300)]),
            &cc(vkey(0x300, 500_000), 11),
            &cc(vinter(0x300, 503_003), 12),
            &pat_for(1, 0x1000),
            &pmt_for(1, 0x1000, &[(0x1b, 0x100)]),
            &cc(vkey(0x100, 900_000), 9),
        ]);
        let out = run(input, &[]);
        let got: Vec<u8> = out
            .as_chunks::<PACKET_SIZE>()
            .0
            .iter()
            .filter(|c| parse_packet(*c).is_some_and(|h| h.pid == 0x100))
            .map(|c| c[3] & 0x0f)
            .collect();
        assert_eq!(got, vec![4, 5, 6, 7, 8], "counters on the programme's picture PID");
    }

    #[test]
    fn fuzz_steady() {
        let seed = joined(&[
            &pat_for(1, 0x1000),
            &pmt_for(1, 0x1000, &[(0x1b, 0x100)]),
            &vkey(0x100, 90000),
            &pat_for(7, 0x400),
            &pmt_for(7, 0x400, &[(0x1b, 0x300)]),
            &vkey(0x300, 500_000),
        ]);
        let mut rng = Rng::new(0x1234);
        for _ in 0..1500 {
            let b = rng.mutate(&seed, 2000);
            let _ = run(b, &[]);
        }
    }
}
