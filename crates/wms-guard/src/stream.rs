// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The marks of the stream formats: ASF, MPEG transport streams, MPEG program streams (DVD) and Blu-ray source
//! packets. Detection only.

use crate::source::{Source, read_up_to};

/// How many transport packets are sampled at each place.
const TS_SAMPLE_PACKETS: usize = 3000;
/// A DVD sector, and a program stream's pack.
pub(crate) const SECTOR: u64 = 2048;
/// How many packs of a program stream are looked at, at the start and in the middle.
const PS_PACKS: u64 = 512;

const ASF_HEADER: [u8; 16] =
    [0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C];
/// The Content Encryption and Extended Content Encryption objects.
const ASF_ENCRYPTION: [u8; 16] =
    [0xFB, 0xB3, 0x11, 0x22, 0x23, 0xBD, 0xD2, 0x11, 0xB4, 0xB7, 0x00, 0xA0, 0xC9, 0x55, 0xFC, 0x6E];
const ASF_EXT_ENCRYPTION: [u8; 16] =
    [0x14, 0xE6, 0x8A, 0x29, 0x22, 0x26, 0x17, 0x4C, 0xB9, 0x35, 0xDA, 0xE0, 0x7E, 0xE9, 0x28, 0x9C];

/// Whether a head starts an ASF file.
pub(crate) fn is_asf_head(b: &[u8]) -> bool {
    b.starts_with(&ASF_HEADER)
}

/// Whether a head starts a program stream pack.
pub(crate) fn is_ps_head(b: &[u8]) -> bool {
    b.starts_with(&[0, 0, 1, 0xBA])
}

pub(crate) fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// ASF names its encryption in the header objects, at the start.
pub(crate) fn asf_protected(head: &[u8]) -> bool {
    contains(head, &ASF_ENCRYPTION) || contains(head, &ASF_EXT_ENCRYPTION)
}

/// Whether four packets of `unit` bytes (188, or 192 with a four-byte time stamp) in a row start with the sync byte.
pub(crate) fn is_transport_stream(b: &[u8], unit: usize) -> bool {
    let lead = unit - 188;
    b.len() >= unit * 4 && (0..4).all(|i| b[lead + i * unit] == 0x47)
}

/// Samples packets from the middle too: only part of a recording may be scrambled. A clear stream has its
/// scrambling bits at zero in every packet.
pub(crate) fn ts_protected(src: &dyn Source, head: &[u8]) -> bool {
    let unit: usize = if is_transport_stream(head, 188) { 188 } else { 192 };
    let count = |b: &[u8]| {
        let (mut scrambled, mut total) = (0usize, 0usize);
        for p in b.chunks_exact(unit) {
            let p = &p[unit - 188..];
            if p[0] == 0x47 {
                total += 1;
                if p[3] & 0xC0 != 0 {
                    scrambled += 1;
                }
            }
        }
        (scrambled, total)
    };
    let (mut s, mut t) = count(&head[..head.len().min(TS_SAMPLE_PACKETS * unit)]);
    let size = src.size();
    if size > head.len() as u64 * 2 {
        // Line up on a packet boundary near the middle.
        let mid = size / 2;
        let mid = mid - mid % unit as u64;
        if let Some(buf) = read_up_to(src, mid, (TS_SAMPLE_PACKETS * unit) as u64) {
            let (s2, t2) = count(&buf);
            s += s2;
            t += t2;
        }
    }
    t > 0 && s * 20 > t // more than 5% of what was sampled
}

/// CSS scrambling on the first PES of a DVD pack: the scrambling control bits of its header.
pub(crate) fn pack_scrambled(pack: &[u8]) -> bool {
    if pack.len() < 20 || pack[..4] != [0, 0, 1, 0xBA] || pack[4] & 0xC0 != 0x40 {
        return false;
    }
    let mut p = 14 + usize::from(pack[13] & 7);
    while p + 9 <= pack.len() {
        if pack[p..p + 3] != [0, 0, 1] {
            return false;
        }
        let id = pack[p + 3];
        let len = usize::from(u16::from_be_bytes([pack[p + 4], pack[p + 5]]));
        if matches!(id, 0xBB | 0xBE | 0xBF) {
            // System header, padding, navigation: no scrambling flag.
            p += 6 + len;
            continue;
        }
        return pack[p + 6] & 0x30 != 0;
    }
    false
}

/// Whether any pack in `buf` (sector by sector) is scrambled.
pub(crate) fn any_pack_scrambled(buf: &[u8]) -> bool {
    buf.as_chunks::<{ SECTOR as usize }>().0.iter().any(|p| pack_scrambled(p))
}

/// A program stream copied off a disc with its scrambling still on it: packs at the start and in the middle.
pub(crate) fn ps_protected(src: &dyn Source) -> bool {
    let size = src.size();
    [0, size / 2].into_iter().any(|from| {
        let from = from - from % SECTOR;
        read_up_to(src, from, PS_PACKS * SECTOR).is_some_and(|b| any_pack_scrambled(&b))
    })
}

/// A Blu-ray stream is written in aligned units of 32 source packets of 192 bytes.
pub(crate) const SOURCE_PACKET: usize = 192;
pub(crate) const ALIGNED_UNIT: usize = 32 * SOURCE_PACKET;

/// How AACS shows in a unit. Only the first 16 bytes of an encrypted unit are in the clear: its first packet header
/// survives, with the copy-permission bits at its very start set, and every other packet is noise with no sync byte.
/// Damaged rips keep their sync bytes, and clear streams have those bits at zero, so it takes both.
pub(crate) fn unit_encrypted(u: &[u8]) -> bool {
    if u.len() < ALIGNED_UNIT || u[0] & 0xC0 == 0 {
        return false;
    }
    let lost = (1..32).filter(|i| u[i * SOURCE_PACKET + 4] != 0x47).count();
    lost >= 16
}

/// Whether a unit is wholly clear: every source packet has its sync byte and the copy bits are zero.
pub(crate) fn unit_clear(u: &[u8]) -> bool {
    u.len() >= ALIGNED_UNIT && u[0] & 0xC0 == 0 && (0..32).all(|i| u[i * SOURCE_PACKET + 4] == 0x47)
}

/// Whether a buffer of units (or of source packets) is encrypted: two encrypted units, or more than 16 packets
/// with their scrambling bits set.
pub(crate) fn units_scrambled(buf: &[u8]) -> bool {
    let units = buf.as_chunks::<ALIGNED_UNIT>().0.iter().filter(|u| unit_encrypted(*u)).count();
    let packets = buf.as_chunks::<SOURCE_PACKET>().0.iter().filter(|p| p[4] == 0x47 && p[7] & 0xC0 != 0).count();
    units >= 2 || packets > 16
}

/// Samples a Blu-ray stream at its start and in the middle, as a clear intro can front an encrypted film.
/// None if nothing could be read.
pub(crate) fn m2ts_scrambled(src: &dyn Source) -> Option<bool> {
    let size = src.size();
    let mut sampled = false;
    for at in [0, size / 2 / ALIGNED_UNIT as u64 * ALIGNED_UNIT as u64] {
        let Some(buf) = read_up_to(src, at, (ALIGNED_UNIT * 8) as u64) else { continue };
        if buf.len() < ALIGNED_UNIT {
            continue;
        }
        sampled = true;
        if units_scrambled(&buf) {
            return Some(true);
        }
    }
    sampled.then_some(false)
}
