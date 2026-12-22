// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A channel made from separate feeds can bring a commercial break on streams of its own: other PIDs, other tables,
//! even another service. A set-top box follows the tables. FFmpeg can't: it picks the first picture and sound when it
//! starts and never reads the break's, so the whole break would be missing, with the picture standing still.
//!
//! The programme's streams stay here where they started. When the tables change to name other streams, each one is
//! moved onto the PID of the programme's stream of the same kind, and the programme's own tables are sent in place of
//! the new ones. When the programme comes back everything passes as it is again. A stream that has no place (another
//! kind of picture) is left out, as are packets of streams nobody has placed.
//!
//! The change from one feed to the other is made as a set-top box shows it. The last picture stays until the new
//! feed's first picture that can be decoded on its own, its other streams join from that picture's time, and its clock
//! goes on from the old one's. One offset for all of a feed's streams keeps its sound with its picture exactly.

use std::collections::{HashMap, HashSet};

use super::{
    CLOCK, Es, FAR, JOIN_GIVE_UP, JOIN_SLACK, KEYFRAME_GIVE_UP, PACKET, PAT, PSIP, Packet, STUFFING, Tables,
    decodable_start, is_picture, later, parse, pes_data, pes_header, pes_time, programmes, random_access, read_time,
    streams, write_time,
};

/// Keeps a programme's streams on their PIDs.
#[derive(Debug, Default)]
pub(super) struct Steady {
    tables: Tables,
    /// The first programme list, and the PID of its programme's table.
    list: Option<(Vec<u8>, u16)>,
    /// The programme's own table, once it has come.
    own: Option<Vec<u8>>,
    /// The programme's streams, in the order of its table.
    streams: Vec<Es>,
    /// The PID of the table on the air now.
    now: Option<u16>,
    /// Where the streams of a break go.
    moves: HashMap<u16, u16>,
    /// The tables on the air aren't the programme's: its own are sent instead.
    moved: bool,
    /// The programme list on the air names the programme, so it goes out as it came.
    listed: bool,
    /// The counters of the tables sent from here: the list's and the programme's.
    sent: [u8; 2],
    counters: HashMap<u16, Counter>,
    /// How far the clock of the feed going out now is moved.
    offset: i64,
    /// The time of the last picture sent, and how long a picture lasts.
    last: Option<i64>,
    lasts: Option<i64>,
    splice: Option<Splice>,
}

/// The counter of a PID going out, which must go on when what feeds it changes: FFmpeg takes a jump for lost packets.
#[derive(Debug)]
struct Counter {
    from: u16,
    last: u8,
    delta: u8,
}

/// A change of feed under way.
#[derive(Debug, Default)]
struct Splice {
    /// The new feed has a picture. Without one it starts at the first thing that starts.
    picture: bool,
    started: bool,
    /// When the new feed starts, on its own clock.
    first: Option<i64>,
    passing: HashSet<u16>,
    pictures: u32,
}

impl Steady {
    /// Takes one packet and adds what goes on to `out`: whole packets, none or several.
    pub(super) fn packet(&mut self, p: &[u8], out: &mut Vec<u8>) {
        let Some(h) = parse(p) else {
            // Damaged: FFmpeg decides.
            out.extend_from_slice(p);
            return;
        };
        let own_map = self.list.as_ref().map(|(_, map)| *map);
        if h.pid == PAT || Some(h.pid) == own_map || Some(h.pid) == self.now {
            self.table(&h);
            if !self.moved || (h.pid == PAT && self.listed) {
                out.extend_from_slice(p);
            } else if h.start {
                // The programme's table in place of the one on the air, once for each that starts.
                self.send(h.pid == PAT, out);
            }
            return;
        }
        if self.own.is_none() || h.pid < 0x20 || h.pid == PSIP || h.pid == STUFFING {
            out.extend_from_slice(p);
            return;
        }
        let to = if self.moved {
            self.moves.get(&h.pid).copied()
        } else {
            self.streams.iter().any(|s| s.pid == h.pid).then_some(h.pid)
        };
        let Some(to) = to.filter(|to| self.passes(p, &h, *to)) else { return };
        let at = out.len();
        out.extend_from_slice(p);
        let q = &mut out[at..];
        q[1] = q[1] & 0xe0 | (to >> 8) as u8;
        q[2] = (to & 0xff) as u8;
        self.restamp(q);
        self.count(q, h.pid, to);
        self.follow(q, to);
    }

    fn picture(&self) -> Option<Es> {
        self.streams.iter().copied().find(|s| is_picture(s.kind))
    }

    /// A change of feed; only once a picture has gone out, since the stream's own start is another matter.
    fn start_splice(&mut self, picture: bool) {
        if self.last.is_some() && self.picture().is_some() {
            self.splice = Some(Splice { picture, ..Splice::default() });
        }
    }

    /// Whether a packet going out on `to` passes the change of feed under way, if there is one.
    fn passes(&mut self, p: &[u8], h: &Packet<'_>, to: u16) -> bool {
        let picture = self.picture();
        let Some(sp) = self.splice.as_mut() else { return true };
        let is_picture = picture.is_some_and(|v| v.pid == to);
        let starts = h.payload.filter(|_| h.start);
        if !sp.started {
            let Some(data) = starts.filter(|_| !sp.picture || is_picture) else { return false };
            sp.pictures += 1;
            let kind = picture.map_or(0, |v| v.kind);
            if sp.picture
                && !random_access(p)
                && !decodable_start(kind, pes_data(data))
                && sp.pictures <= KEYFRAME_GIVE_UP
            {
                return false;
            }
            if !sp.picture {
                sp.passing.insert(to);
            }
            sp.started = true;
            sp.first = pes_time(data);
            sp.pictures = 0;
            if let (Some(first), Some(last)) = (sp.first, self.last) {
                self.offset = later(last + self.lasts.unwrap_or(3003), first);
            }
        } else if sp.picture && is_picture {
            sp.pictures += u32::from(h.start);
        } else if !sp.passing.contains(&to) {
            let Some(data) = starts else { return false };
            if let (Some(time), Some(first)) = (pes_time(data), sp.first) {
                let d = later(time, first);
                if d < -JOIN_SLACK && d > -FAR {
                    return false;
                }
            }
            sp.passing.insert(to);
        }
        let others = if sp.picture { self.streams.len().saturating_sub(1) } else { self.moves.len() };
        if sp.pictures > JOIN_GIVE_UP || sp.passing.len() >= others {
            self.splice = None;
        }
        true
    }

    /// Moves the clock and the times in a packet by the feed's offset.
    fn restamp(&self, q: &mut [u8]) {
        if self.offset == 0 {
            return;
        }
        let moved = |time: i64| (time + self.offset).rem_euclid(CLOCK);
        if q[3] & 0x20 != 0 && q[4] >= 7 && q[5] & 0x10 != 0 {
            let base = q[6..10].iter().fold(0, |n, b| n << 8 | i64::from(*b)) << 1 | i64::from(q[10] >> 7);
            let base = moved(base);
            q[6..10].copy_from_slice(&((base >> 1) as u32).to_be_bytes());
            q[10] = q[10] & 0x7f | ((base & 1) as u8) << 7;
        }
        let Some(h) = parse(q).filter(|h| h.start) else { return };
        let Some(length) = h.payload.map(<[u8]>::len) else { return };
        let b = &mut q[PACKET - length..];
        if length < 14 || !pes_header(b).is_some_and(|(_, timed)| timed) {
            return;
        }
        let flags = b[7] >> 6;
        if flags & 2 != 0 {
            let time = moved(read_time(&b[9..14]));
            write_time(&mut b[9..14], time);
        }
        if flags == 3 && length >= 19 {
            let time = moved(read_time(&b[14..19]));
            write_time(&mut b[14..19], time);
        }
    }

    /// Goes on with the counter of `to` across a change of what feeds it. Within one feed its own steps are kept.
    fn count(&mut self, q: &mut [u8], from: u16, to: u16) {
        let count = q[3] & 0x0f;
        let c = self.counters.entry(to).or_insert(Counter { from, last: count, delta: 0 });
        if c.from != from {
            // A packet that carries something moves the counter on.
            let next = c.last + u8::from(q[3] & 0x10 != 0);
            c.delta = next.wrapping_sub(count) & 0x0f;
            c.from = from;
        }
        c.last = (count + c.delta) & 0x0f;
        q[3] = q[3] & 0xf0 | c.last;
    }

    /// Remembers when the last picture was, and how long one lasts.
    fn follow(&mut self, q: &[u8], to: u16) {
        if self.picture().is_none_or(|v| v.pid != to) {
            return;
        }
        let Some(time) = parse(q).filter(|h| h.start).and_then(|h| h.payload).and_then(pes_time) else { return };
        let Some(last) = self.last else {
            self.last = Some(time);
            return;
        };
        let d = later(time, last);
        if d > 0 {
            self.last = Some(time);
            if d < self.lasts.unwrap_or(3003) {
                self.lasts = Some(d);
            }
        }
    }

    /// Sends one of the programme's own tables, with a counter of its own.
    fn send(&mut self, list: bool, out: &mut Vec<u8>) {
        let Some((own_list, map)) = &self.list else { return };
        let (pid, table) = if list { (PAT, Some(own_list)) } else { (*map, self.own.as_ref()) };
        let Some(table) = table else { return };
        let counter = &mut self.sent[usize::from(!list)];
        let data: Vec<u8> = std::iter::once(0).chain(table.iter().copied()).collect();
        for (n, part) in data.chunks(PACKET - 4).enumerate() {
            let start = if n == 0 { 0x40 } else { 0 };
            out.extend([0x47, (pid >> 8) as u8 | start, (pid & 0xff) as u8, 0x10 | *counter & 0x0f]);
            *counter = counter.wrapping_add(1);
            out.extend_from_slice(part);
            out.resize(out.len() + PACKET - 4 - part.len(), 0xff);
        }
    }

    fn table(&mut self, h: &Packet<'_>) {
        self.tables.wanted.insert(h.pid);
        for table in self.tables.feed(h) {
            match table[0] {
                0x00 if h.pid == PAT => {
                    let Some(map) = programmes(&table).first().copied() else { continue };
                    let own = self.list.get_or_insert((table, map)).1;
                    self.now = Some(map);
                    self.listed = map == own;
                    // Another programme's: from this list on the programme's own tables are sent instead.
                    self.moved |= !self.listed && self.own.is_some();
                }
                0x02 => self.map(h.pid, table),
                _ => {}
            }
        }
    }

    /// A programme's table came: the programme's own, or a break's.
    fn map(&mut self, pid: u16, table: Vec<u8>) {
        let own_pid = self.list.as_ref().is_some_and(|(_, map)| *map == pid);
        let found = streams(&table);
        let Some(own) = &self.own else {
            if own_pid {
                (self.own, self.streams) = (Some(table), found);
            }
            return;
        };
        // The programme itself, as it was or changed (a sound track added): its picture is where it was.
        let picture = found.iter().find(|s| is_picture(s.kind)).map(|s| s.pid);
        if own_pid && (*own == table || (picture.is_some() && picture == self.picture().map(|s| s.pid))) {
            if self.moved {
                self.start_splice(true);
            }
            (self.own, self.streams) = (Some(table), found);
            self.moved = false;
            self.moves.clear();
            return;
        }
        self.place(&found);
    }

    /// Moves the streams of a break onto the programme's: each onto the first of its kind that isn't taken.
    fn place(&mut self, found: &[Es]) {
        let mut taken = HashSet::new();
        let mut moves = HashMap::new();
        for es in found {
            if let Some(own) = self.streams.iter().find(|own| own.kind == es.kind && !taken.contains(&own.pid)) {
                taken.insert(own.pid);
                moves.insert(es.pid, own.pid);
            }
        }
        // The same table again, which comes ten times a second, changes nothing.
        if moves != self.moves {
            self.moves = moves;
            self.start_splice(self.picture().is_some_and(|v| taken.contains(&v.pid)));
        }
        self.moved = true;
    }
}
