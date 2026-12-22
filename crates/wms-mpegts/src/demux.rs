// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Putting sections back together from packets.

use crate::packet::{Header, valid_section};

/// The longest private section allowed by the standard.
pub const MAX_SECTION: usize = 4096;

struct Partial {
    pid: u16,
    /// What has come of the section being built; empty when none is under way.
    buf: Vec<u8>,
}

/// The most PIDs with a section held at once. A broadcast has a few hundred at the very most; a hostile stream may
/// name all 8192, each holding a section's worth of memory.
const MOST_PARTIAL: usize = 256;

/// Puts sections back together from packets of the PIDs it is asked for.
pub struct Demux {
    wanted: Box<[u64; 128]>,
    partial: Vec<Partial>,
}

impl Demux {
    /// Follows these PIDs.
    #[must_use]
    pub fn new(pids: &[u16]) -> Self {
        let mut d = Self { wanted: Box::new([0; 128]), partial: Vec::new() };
        for &p in pids {
            d.add(p);
        }
        d
    }

    /// Starts following another PID.
    pub fn add(&mut self, pid: u16) {
        if pid < 8192 {
            self.wanted[usize::from(pid >> 6)] |= 1 << (pid & 63);
        }
    }

    /// Whether this PID is followed.
    #[must_use]
    pub fn is_wanted(&self, pid: u16) -> bool {
        pid < 8192 && self.wanted[usize::from(pid >> 6)] & (1 << (pid & 63)) != 0
    }

    fn slot(&mut self, pid: u16) -> Option<usize> {
        if let Some(i) = self.partial.iter().position(|p| p.pid == pid) {
            return Some(i);
        }
        if self.partial.len() >= MOST_PARTIAL {
            return None;
        }
        self.partial.push(Partial { pid, buf: Vec::new() });
        Some(self.partial.len() - 1)
    }

    /// Takes one parsed packet. `on_section` is called with the PID and the bytes of each
    /// complete, valid section; the bytes are only valid for the call.
    pub fn feed(&mut self, h: &Header<'_>, mut on_section: impl FnMut(u16, &[u8])) {
        if !self.is_wanted(h.pid) || !h.has_payload || h.scrambled {
            return;
        }
        let mut data = h.payload;
        let Some(i) = self.slot(h.pid) else { return };
        if h.start {
            let Some((&ptr, rest)) = data.split_first() else {
                return;
            };
            let ptr = usize::from(ptr);
            if ptr > rest.len() {
                self.partial[i].buf.clear();
                return;
            }
            if !self.partial[i].buf.is_empty() {
                self.append(i, &rest[..ptr], &mut on_section);
            }
            self.partial[i].buf.clear();
            data = &rest[ptr..];
        } else if self.partial[i].buf.is_empty() {
            return;
        }
        self.append(i, data, &mut on_section);
    }

    fn append(&mut self, i: usize, data: &[u8], on_section: &mut impl FnMut(u16, &[u8])) {
        let pid = self.partial[i].pid;
        let mut buf = std::mem::take(&mut self.partial[i].buf);
        buf.extend_from_slice(data);
        let mut off = 0;
        while buf.len() - off >= 3 {
            let rest = &buf[off..];
            if rest[0] == 0xff {
                // Stuffing to the end of the packet.
                off = buf.len();
                break;
            }
            let n = 3 + (usize::from(rest[1] & 0x0f) << 8 | usize::from(rest[2]));
            if n > MAX_SECTION {
                off = buf.len();
                break;
            }
            if rest.len() < n {
                break;
            }
            if valid_section(&rest[..n]) {
                on_section(pid, &rest[..n]);
            }
            off += n;
        }
        buf.drain(..off);
        self.partial[i].buf = buf;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::{PID_EIT, PID_SDT, parse_packet};
    use crate::testutil::{packet, section};

    #[test]
    fn a_stream_of_endless_pids_holds_only_so_much() {
        let mut d = Demux::new(&[]);
        for pid in 16..2000_u16 {
            d.add(pid);
            // The start of a long section that never ends.
            let mut p = [0u8; crate::PACKET_SIZE];
            p[..8].copy_from_slice(&[0x47, 0x40 | (pid >> 8) as u8, pid as u8, 0x10, 0, 0x4e, 0x0f, 0xf0]);
            d.feed(&parse_packet(&p).unwrap(), |_, _| panic!("no section ends"));
        }
        assert_eq!(d.partial.len(), MOST_PARTIAL);
    }

    #[test]
    fn demux() {
        let sec = section(0x4e, &[0xab; 20]);
        let long = section(0x4e, &[0xcd; 300]); // over two packets
        let mut got: Vec<Vec<u8>> = Vec::new();
        let mut follow = vec![PID_EIT];
        let mut d = Demux::new(&[PID_EIT]);
        let feed = |d: &mut Demux, got: &mut Vec<Vec<u8>>, follow: &[u16], p: &[u8]| {
            let h = parse_packet(p).expect("a test packet didn't parse");
            d.feed(&h, |pid, s| {
                assert!(follow.contains(&pid), "section from PID {pid}");
                got.push(s.to_vec());
            });
        };
        let with_ptr = |ptr: u8, rest: &[u8]| {
            let mut v = vec![ptr];
            v.extend_from_slice(rest);
            v
        };

        // One section in one packet, after a pointer field of 0.
        feed(&mut d, &mut got, &follow, &packet(PID_EIT, true, false, None, &with_ptr(0, &sec)));
        // A long one across two packets.
        let first = with_ptr(0, &long[..188 - 5]);
        feed(&mut d, &mut got, &follow, &packet(PID_EIT, true, false, None, &first));
        feed(&mut d, &mut got, &follow, &packet(PID_EIT, false, false, None, &long[188 - 5..]));
        assert!(got.len() == 2 && got[0] == sec && got[1] == long, "got {} sections", got.len());

        // The tail of one section and the start of the next in a packet, said by the pointer.
        got.clear();
        feed(&mut d, &mut got, &follow, &packet(PID_EIT, true, false, None, &with_ptr(0, &long[..188 - 5])));
        let rest = &long[188 - 5..];
        let mut tail = with_ptr(rest.len() as u8, rest);
        tail.extend_from_slice(&sec);
        feed(&mut d, &mut got, &follow, &packet(PID_EIT, true, false, None, &tail));
        assert!(got.len() == 2 && got[0] == long && got[1] == sec, "pointer field: got {} sections", got.len());

        // What's refused: a damaged section, another PID, a scrambled packet, a continuation with
        // no start, a pointer past the payload, a section longer than the standard allows.
        got.clear();
        let mut bad = sec.clone();
        bad[10] ^= 0xff;
        feed(&mut d, &mut got, &follow, &packet(PID_EIT, true, false, None, &with_ptr(0, &bad)));
        feed(&mut d, &mut got, &follow, &packet(PID_SDT, true, false, None, &with_ptr(0, &sec)));
        feed(&mut d, &mut got, &follow, &packet(PID_EIT, true, true, None, &with_ptr(0, &sec)));
        let mut d2 = Demux::new(&[PID_EIT]);
        let pk = packet(PID_EIT, false, false, None, &sec);
        let h = parse_packet(&pk).expect("parses");
        d2.feed(&h, |_, _| panic!("a continuation with no start gave a section"));
        feed(&mut d, &mut got, &follow, &packet(PID_EIT, true, false, None, &[250]));
        let huge = [0x4e, 0xbf, 0xff]; // 4098 bytes said
        feed(&mut d, &mut got, &follow, &packet(PID_EIT, true, false, None, &with_ptr(0, &huge)));
        assert!(got.is_empty(), "{} sections from what should be refused", got.len());
        // Following a PID added later.
        follow.push(PID_SDT);
        d.add(PID_SDT);
        feed(&mut d, &mut got, &follow, &packet(PID_SDT, true, false, None, &with_ptr(0, &sec)));
        assert_eq!(got.len(), 1, "an added PID");
    }
}
