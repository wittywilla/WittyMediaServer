// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! MP4 and QuickTime: the boxes that say a track's samples are encrypted.

use crate::source::{Source, read_up_to};

/// The biggest movie or fragment header that is read.
pub(crate) const MOOV_MAX: u64 = 32 << 20;
/// The most boxes looked at in one list.
const MAX_BOXES: usize = 4096;
/// How deep the movie's containers are followed.
const MAX_DEPTH: u32 = 8;

/// Whether the head of a file looks like an MP4.
pub(crate) fn is_mp4_head(b: &[u8]) -> bool {
    b.len() >= 12 && matches!(&b[4..8], b"ftyp" | b"moov" | b"mdat" | b"styp" | b"free" | b"skip" | b"wide" | b"moof")
}

/// Calls `f` with the kind, content start and content size of each box in a range, until it says stop.
pub(crate) fn walk_boxes(src: &dyn Source, from: u64, to: u64, mut f: impl FnMut([u8; 4], u64, u64) -> bool) {
    let mut off = from;
    let mut boxes = 0;
    while off + 8 <= to && boxes < MAX_BOXES {
        boxes += 1;
        let mut h = [0u8; 16];
        if !matches!(src.read_at(off, &mut h[..8]), Ok(8)) {
            return;
        }
        let mut n = u64::from(u32::from_be_bytes([h[0], h[1], h[2], h[3]]));
        let mut head = 8;
        match n {
            1 => {
                if !matches!(src.read_at(off + 8, &mut h[8..16]), Ok(8)) {
                    return;
                }
                n = u64::from_be_bytes([h[8], h[9], h[10], h[11], h[12], h[13], h[14], h[15]]);
                head = 16;
            }
            0 => n = to - off,
            _ => {}
        }
        if n < head || n > to - off {
            return;
        }
        if !f([h[4], h[5], h[6], h[7]], off + head, n - head) {
            return;
        }
        off += n;
    }
}

/// Walks the top-level boxes to where an encrypted track says so: the kind of each track's samples, and the key
/// information of the movie. It goes by structure, because words like these can also turn up in a title.
pub(crate) fn protected(src: &dyn Source) -> bool {
    let mut found = false;
    walk_boxes(src, 0, src.size(), |kind, off, n| {
        if &kind != b"moov" && &kind != b"moof" {
            return true;
        }
        let Some(buf) = read_up_to(src, off, n.min(MOOV_MAX)) else { return false };
        found = movie_protected(&buf);
        !found && &kind != b"moov"
    });
    found
}

/// Reads one movie or fragment header held in memory.
fn movie_protected(b: &[u8]) -> bool {
    let src: &[u8] = b;
    let mut found = false;
    walk(&src, 0, b.len() as u64, 0, &mut found);
    found
}

fn walk(src: &&[u8], from: u64, to: u64, depth: u32, found: &mut bool) {
    walk_boxes(src, from, to, |kind, off, n| {
        match &kind {
            b"pssh" | b"senc" | b"sinf" => *found = true,
            b"trak" | b"mdia" | b"minf" | b"stbl" | b"traf" if depth < MAX_DEPTH => {
                walk(src, off, off + n, depth + 1, found);
            }
            b"stsd" if n >= 16 => {
                // A version and flags, the number of entries, then the entries.
                walk_boxes(src, off + 8, off + n, |entry, _, _| {
                    if matches!(&entry, b"encv" | b"enca" | b"enct" | b"encs" | b"drms" | b"drmi") {
                        *found = true;
                    }
                    !*found
                });
            }
            _ => {}
        }
        !*found
    });
}
