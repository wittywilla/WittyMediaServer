// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Transport stream packets, section checksums and the PES / timestamp helpers.

/// The size of one transport stream packet.
pub const PACKET_SIZE: usize = 188;

/// PID of the program association table.
pub const PID_PAT: u16 = 0x0000;
/// PID of the DVB service description table.
pub const PID_SDT: u16 = 0x0011;
/// PID of the DVB event information table.
pub const PID_EIT: u16 = 0x0012;
/// PID of the ATSC PSIP base tables.
pub const PID_PSIP: u16 = 0x1FFB;
/// PID of null (stuffing) packets.
pub const PID_NULL: u16 = 0x1FFF;

/// What a packet's first four bytes say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header<'a> {
    /// The packet's PID.
    pub pid: u16,
    /// A payload unit (PES packet or section) starts in this packet.
    pub start: bool,
    /// The scrambling control bits are set.
    pub scrambled: bool,
    /// The packet carries a payload.
    pub has_payload: bool,
    /// The payload, empty when there is none.
    pub payload: &'a [u8],
}

/// Reads one packet. `None` for anything out of sync, too short or marked as damaged.
#[must_use]
pub fn parse_packet(p: &[u8]) -> Option<Header<'_>> {
    if p.len() < PACKET_SIZE || p[0] != 0x47 {
        return None;
    }
    if p[1] & 0x80 != 0 {
        return None; // transport error
    }
    let ctl = (p[3] >> 4) & 3;
    let mut off = 4;
    if ctl & 2 != 0 {
        off += 1 + usize::from(p[4]);
    }
    let payload: &[u8] = if ctl & 1 != 0 && off < PACKET_SIZE { &p[off..PACKET_SIZE] } else { &[] };
    Some(Header {
        pid: u16::from(p[1] & 0x1f) << 8 | u16::from(p[2]),
        start: p[1] & 0x40 != 0,
        scrambled: p[3] & 0xc0 != 0,
        has_payload: !payload.is_empty(),
        payload,
    })
}

const CRC_TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u32) << 24;
        let mut k = 0;
        while k < 8 {
            c = if c & 0x8000_0000 != 0 { (c << 1) ^ 0x04c1_1db7 } else { c << 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

/// The MPEG-2 section checksum (CRC-32/MPEG-2).
#[must_use]
pub fn crc32(b: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &c in b {
        crc = (crc << 8) ^ CRC_TABLE[usize::from((crc >> 24) as u8 ^ c)];
    }
    crc
}

/// An entry of the PAT.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Program {
    /// The programme number.
    pub number: u16,
    /// The PID of its PMT.
    pub pmt_pid: u16,
}

/// An elementary stream in a PMT.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ES {
    /// The stream type.
    pub typ: u8,
    /// The stream's PID.
    pub pid: u16,
}

/// Says what a programme is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PMT {
    /// The programme number.
    pub program: u16,
    /// The PID carrying the programme clock.
    pub pcr: u16,
    /// Its streams.
    pub streams: Vec<ES>,
    /// A conditional access descriptor: the programme may be encrypted.
    pub ca: bool,
}

/// An entry of DVB's SDT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    /// The service id.
    pub id: u16,
    /// Its name.
    pub name: String,
    /// Its provider.
    pub provider: String,
    /// The service type.
    pub typ: u8,
    /// Conditional access: encrypted.
    pub free_ca: bool,
}

/// Checks a section's CRC when it has one. Long-form sections end in a CRC; the
/// short ones (DVB's TDT/TOT and a few others) have none.
pub(crate) fn valid_section(b: &[u8]) -> bool {
    if b[1] & 0x80 == 0 {
        return true;
    }
    b.len() >= 12 && crc32(b) == 0
}

/// The mask for 33-bit timestamps.
pub(crate) const TS_MASK: i64 = (1 << 33) - 1;

/// `a - b` on the 33-bit clock, wrapping.
#[must_use]
pub fn pts_diff(a: i64, b: i64) -> i64 {
    const WRAP: i64 = 1 << 33;
    let mut d = (a - b) % WRAP;
    if d > WRAP / 2 {
        d -= WRAP;
    } else if d < -WRAP / 2 {
        d += WRAP;
    }
    d
}

/// The packet's adaptation field says a picture that can be decoded on its own starts here.
#[must_use]
pub fn random_access(p: &[u8]) -> bool {
    if p[3] & 0x20 == 0 || p[4] == 0 {
        return false;
    }
    p[5] & 0x40 != 0
}

/// The length of a PES header with its optional fields, or `None` if this is not a PES packet.
#[must_use]
pub fn pes_header(b: &[u8]) -> Option<usize> {
    if b.len() < 9 || b[0] != 0 || b[1] != 0 || b[2] != 1 {
        return None;
    }
    match b[3] {
        0xbc | 0xbe | 0xbf | 0xf0 | 0xf1 | 0xf2 | 0xf8 | 0xff => Some(6),
        _ => Some(9 + usize::from(b[8])),
    }
}

/// The data after a PES header, `None` when the header does not fit.
#[must_use]
pub fn pes_payload(b: &[u8]) -> Option<&[u8]> {
    let n = pes_header(b)?;
    b.get(n..)
}

/// The PES packet's presentation time stamp, if it has one.
#[must_use]
pub fn pes_pts(b: &[u8]) -> Option<i64> {
    match pes_header(b) {
        Some(n) if n > 6 && b.len() >= 14 && b[7] & 0x80 != 0 => Some(read_ts(&b[9..14])),
        _ => None,
    }
}

pub(crate) fn read_ts(b: &[u8]) -> i64 {
    i64::from(b[0] >> 1 & 7) << 30
        | i64::from(b[1]) << 22
        | i64::from(b[2] >> 1) << 15
        | i64::from(b[3]) << 7
        | i64::from(b[4] >> 1)
}

pub(crate) fn write_ts(b: &mut [u8], v: i64, prefix: u8) {
    b[0] = prefix << 4 | ((v >> 30 & 7) as u8) << 1 | 1;
    b[1] = (v >> 22) as u8;
    b[2] = ((v >> 15 & 0x7f) as u8) << 1 | 1;
    b[3] = (v >> 7) as u8;
    b[4] = ((v & 0x7f) as u8) << 1 | 1;
}

/// The PMT stream types of pictures a tuner carries.
#[must_use]
pub const fn video_type(t: u8) -> bool {
    matches!(t, 0x01 | 0x02 | 0x1b | 0x24 | 0x10 | 0x42 | 0xea)
}

/// Looks at the start of a picture's data for what a decoder may start from: a
/// sequence header (MPEG-1/2), a sequence parameter set or IDR slice (H.264), a
/// parameter set or random access picture (HEVC).
#[must_use]
pub fn decodable_start(typ: u8, b: &[u8]) -> bool {
    let mut i = 0;
    while i + 3 < b.len() {
        if b[i] != 0 || b[i + 1] != 0 || b[i + 2] != 1 {
            i += 1;
            continue;
        }
        let c = b[i + 3];
        match typ {
            0x01 | 0x02 if c == 0xb3 => return true,
            0x1b => {
                let t = c & 0x1f;
                if t == 5 || t == 7 {
                    return true;
                }
            }
            0x24 => {
                let t = c >> 1 & 0x3f;
                if (16..=21).contains(&t) || t == 32 || t == 33 {
                    return true;
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{PACKET_SIZE, valid_section};
    use crate::testutil::{H264_INTER, H264_KEY, packet, section};

    struct Case {
        name: &'static str,
        p: Vec<u8>,
        ok: bool,
        pid: u16,
        start: bool,
        scr: bool,
        payload: usize,
    }

    fn case(name: &'static str, p: Vec<u8>, ok: bool, pid: u16, start: bool, scr: bool, payload: usize) -> Case {
        Case { name, p, ok, pid, start, scr, payload }
    }

    #[test]
    fn parse_packet() {
        let good = packet(0x100, true, false, None, &[1, 2, 3]);
        let mut with_err = good.clone();
        with_err[1] |= 0x80;
        let mut long_adapt = packet(0x12, false, false, Some(0), &[]);
        long_adapt[4] = 250;
        let mut adapt_only = packet(0x12, false, false, Some(0), &[]);
        adapt_only[3] = 2 << 4;
        let mut sync_lost = good.clone();
        sync_lost[0] = 0x46;
        let mut longer = good.clone();
        longer.extend_from_slice(&[1, 2, 3]);
        let full = PACKET_SIZE - 4;
        let cases = [
            case("payload only", good.clone(), true, 0x100, true, false, full),
            case("too short", good[..PACKET_SIZE - 1].to_vec(), false, 0, false, false, 0),
            case("out of sync", sync_lost, false, 0, false, false, 0),
            case("transport error", with_err, false, 0, false, false, 0),
            case(
                "adaptation field first",
                packet(0x1ffb, false, false, Some(10), &[9]),
                true,
                0x1ffb,
                false,
                false,
                full - 11,
            ),
            case(
                "adaptation field filling the packet",
                packet(0x12, false, false, Some(183), &[]),
                true,
                0x12,
                false,
                false,
                0,
            ),
            case("adaptation field longer than the packet", long_adapt, true, 0x12, false, false, 0),
            case("adaptation only", adapt_only, true, 0x12, false, false, 0),
            case("scrambled", packet(0x44, false, true, None, &[]), true, 0x44, false, true, full),
            case("longer than a packet", longer, true, 0x100, true, false, full),
        ];
        for tc in &cases {
            let got = super::parse_packet(&tc.p);
            assert_eq!(got.is_some(), tc.ok, "{}: ok", tc.name);
            let Some(h) = got else { continue };
            assert!(
                h.pid == tc.pid
                    && h.start == tc.start
                    && h.scrambled == tc.scr
                    && h.payload.len() == tc.payload
                    && h.has_payload == (tc.payload > 0),
                "{}: {:?}",
                tc.name,
                h
            );
        }
    }

    #[test]
    fn crc32() {
        // The check value of CRC-32/MPEG-2.
        assert_eq!(super::crc32(b"123456789"), 0x0376_e6e7);
        // A section with its CRC after it checks to zero.
        let s = section(0x42, b"hello");
        assert!(super::crc32(&s) == 0 && valid_section(&s));
        let mut bad = section(0x42, b"hello");
        bad[5] ^= 1;
        assert!(!valid_section(&bad), "a damaged section passed");
        // Short sections have no CRC to check.
        assert!(valid_section(&[0x70, 0x00, 0x05, 1, 2, 3, 4, 5]));
    }

    #[test]
    fn decodable_start() {
        let cases: [(u8, &[u8], bool); 9] = [
            (0x02, &[0, 0, 1, 0xb3, 1], true),
            (0x02, &[0, 0, 1, 0x00, 1], false),
            (0x1b, &H264_KEY, true),
            (0x1b, &[0, 0, 1, 0x65, 0x88], true),
            (0x1b, &H264_INTER, false),
            (0x24, &[0, 0, 1, 0x40, 1], true),
            (0x24, &[0, 0, 1, 0x26, 1], true),
            (0x24, &[0, 0, 1, 0x02, 1], false),
            (0x1b, &[0, 0, 1], false),
        ];
        for (typ, data, want) in cases {
            assert_eq!(super::decodable_start(typ, data), want, "type {typ:#x} {data:02x?}");
        }
    }

    #[test]
    fn pts_diff_wraps() {
        let wrap = 1i64 << 33;
        assert_eq!(super::pts_diff(100, wrap - 100), 200, "across the wrap");
        assert_eq!(super::pts_diff(wrap - 100, 100), -200, "back across the wrap");
    }
}
